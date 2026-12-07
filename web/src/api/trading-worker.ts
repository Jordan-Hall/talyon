import type { Decoder } from './decode';
import { Problem } from './http';

export type TradingMethod = 'GET' | 'POST' | 'PUT' | 'DELETE';
export type BrowserEngine = 'mt5-native' | 'mt5-webterminal';

/** An explicitly selected account runtime; member and collaboration APIs stay separate. */
export interface TradingRuntime {
  request<T>(path: string, decoder: Decoder<T>, method: TradingMethod, body?: unknown, signal?: AbortSignal): Promise<T>;
  events(signal: AbortSignal, receive: (event: string, value: unknown) => void): Promise<void>;
}

type Pending = { resolve(value: unknown): void; reject(error: unknown): void; cleanup(): void };
type Subscription = { receive(event: string, value: unknown): void; resolve(): void; reject(error: unknown): void; cleanup(): void };

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
function cancelled(): DOMException { return new DOMException('The request was cancelled.', 'AbortError'); }

/** Owns one dedicated worker port. Never retries or falls back to a remote engine. */
export class WorkerTradingRuntime implements TradingRuntime {
  private nextId = 1;
  private closed = false;
  private readonly pending = new Map<number, Pending>();
  private readonly subscriptions = new Map<number, Subscription>();
  constructor(private readonly port: MessagePort, readonly engine: BrowserEngine, private readonly requestTimeoutMs = 30_000) {
    if (!Number.isFinite(requestTimeoutMs) || requestTimeoutMs <= 0 || requestTimeoutMs > 120_000) throw new Problem('Choose a local engine request timeout between zero and 120 seconds.');
    port.addEventListener('message', this.receive);
    port.addEventListener('messageerror', this.failed);
    port.start();
  }
  private readonly failed = () => this.close(new Problem('The local trading engine stopped. Reconnect and review the account.'));
  private readonly receive = (message: MessageEvent<unknown>) => {
    const value = message.data;
    if (!record(value) || value.protocol !== 'gd-trading-v1' || value.engine !== this.engine) return;
    if (value.type === 'shutdown') { this.failed(); return; }
    if (typeof value.id !== 'number' || !Number.isSafeInteger(value.id)) return;
    if (value.type === 'event' && typeof value.event === 'string') {
      const subscription = this.subscriptions.get(value.id);
      if (subscription) {
        try { subscription.receive(value.event, value.value); }
        catch {
          this.subscriptions.delete(value.id); subscription.cleanup();
          try { this.send({ type: 'cancel', id: value.id }); } catch { /* The failed observer is already detached. */ }
          subscription.reject(new Problem('The local account observer stopped. Reopen the account view.'));
        }
      }
      return;
    }
    if (value.type !== 'result' && value.type !== 'error' && value.type !== 'end') return;
    const pending = this.pending.get(value.id);
    const subscription = this.subscriptions.get(value.id);
    const error = new Problem(typeof value.message === 'string' ? value.message : 'The local engine could not complete the request.');
    if (pending) {
      this.pending.delete(value.id); pending.cleanup();
      if (value.type === 'result') pending.resolve(value.value); else pending.reject(error);
    }
    if (subscription) {
      this.subscriptions.delete(value.id); subscription.cleanup();
      if (value.type === 'end') subscription.resolve(); else subscription.reject(error);
    }
  };
  private send(value: Record<string, unknown>): void {
    this.port.postMessage({ protocol: 'gd-trading-v1', engine: this.engine, ...value });
  }
  private allocateId(): number {
    if (!Number.isSafeInteger(this.nextId)) {
      this.close(new Problem('The local engine request counter is exhausted. Reconnect before continuing.'));
      throw new Problem('The local engine request counter is exhausted. Reconnect before continuing.');
    }
    return this.nextId++;
  }
  async request<T>(path: string, decoder: Decoder<T>, method: TradingMethod, body?: unknown, signal?: AbortSignal): Promise<T> {
    if (this.closed) throw new Problem('The local trading engine is disconnected.');
    if (signal?.aborted) throw cancelled();
    const id = this.allocateId();
    const value = await new Promise<unknown>((resolve, reject) => {
      const abort = () => {
        this.pending.delete(id); cleanup();
        try { this.send({ type: 'cancel', id }); } catch { /* Cancellation cannot replay the request. */ }
        reject(cancelled());
      };
      const timer = setTimeout(() => this.close(new Problem('The local trading engine timed out. The result may be unknown. Reconnect and review before submitting again.')), this.requestTimeoutMs);
      const cleanup = () => { clearTimeout(timer); signal?.removeEventListener('abort', abort); };
      this.pending.set(id, { resolve, reject, cleanup });
      signal?.addEventListener('abort', abort, { once: true });
      try { this.send({ type: 'request', id, path, method, body }); }
      catch (error) { this.pending.delete(id); cleanup(); reject(error); }
    });
    return decoder(value, '$');
  }
  events(signal: AbortSignal, receive: (event: string, value: unknown) => void): Promise<void> {
    if (this.closed) return Promise.reject(new Problem('The local trading engine is disconnected.'));
    if (signal.aborted) return Promise.reject(cancelled());
    let id: number;
    try { id = this.allocateId(); } catch (error) { return Promise.reject(error); }
    return new Promise<void>((resolve, reject) => {
      const abort = () => {
        this.subscriptions.delete(id); signal.removeEventListener('abort', abort);
        try { this.send({ type: 'cancel', id }); } catch { /* Cancellation cannot replay the subscription. */ }
        reject(cancelled());
      };
      this.subscriptions.set(id, { receive, resolve, reject, cleanup: () => signal.removeEventListener('abort', abort) });
      signal.addEventListener('abort', abort, { once: true });
      try { this.send({ type: 'subscribe', id }); }
      catch (error) { this.subscriptions.delete(id); signal.removeEventListener('abort', abort); reject(error); }
    });
  }
  close(error: Error = new Problem('The local trading engine is disconnected.')): void {
    if (this.closed) return;
    this.closed = true;
    this.port.removeEventListener('message', this.receive);
    this.port.removeEventListener('messageerror', this.failed);
    for (const pending of this.pending.values()) { pending.cleanup(); pending.reject(error); }
    for (const subscription of this.subscriptions.values()) { subscription.cleanup(); subscription.reject(error); }
    this.pending.clear(); this.subscriptions.clear(); this.port.close();
  }
}
