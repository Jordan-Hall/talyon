import { loginFailure, type LoginFailure } from './native-session';
import { BrowserNativeReadRuntime, type BrowserNativeReadState } from './browser-runtime';
import { BrowserWebTerminalReadRuntime, type BrowserWebTerminalReadState } from './browser-webterminal-runtime';
import { Problem } from './http';
import type { NativeTradeCommand, NativeTradeResult } from './native-session';
type NativeOptions = Omit<Parameters<typeof BrowserNativeReadRuntime.connect>[0], 'signal'>;
type WebTerminalOptions = Omit<Parameters<typeof BrowserWebTerminalReadRuntime.connect>[0], 'signal'>;
export type LocalAccountSelection = {
    readonly engine: 'mt5-native';
    readonly options: NativeOptions;
} | {
    readonly engine: 'mt5-webterminal';
    readonly options: WebTerminalOptions;
};
export type LocalAccountState = {
    readonly kind: 'disconnected';
} | {
    readonly kind: 'connecting';
    readonly engine: LocalAccountSelection['engine'];
} | {
    readonly kind: 'failed';
    readonly message: string;
} | {
    readonly kind: 'connected';
    readonly snapshot: BrowserNativeReadState | BrowserWebTerminalReadState;
};
type NativeRuntime = Pick<BrowserNativeReadRuntime, 'readState' | 'readHistory' | 'events' | 'close'> & Partial<Pick<BrowserNativeReadRuntime, 'sendTrade'>>;
type WebTerminalRuntime = Pick<BrowserWebTerminalReadRuntime, 'readState' | 'readHistory' | 'events' | 'close'> & Partial<Pick<BrowserWebTerminalReadRuntime, 'sendTrade'>>;
export interface LocalAccountConnectors {
    readonly native: (options: NativeOptions & {
        signal: AbortSignal;
    }) => Promise<NativeRuntime>;
    readonly webterminal: (options: WebTerminalOptions & {
        signal: AbortSignal;
    }) => Promise<WebTerminalRuntime>;
}
type Active = {
    readonly engine: 'mt5-native';
    readonly runtime: NativeRuntime;
    readonly epoch: number;
    readonly controller: AbortController;
} | {
    readonly engine: 'mt5-webterminal';
    readonly runtime: WebTerminalRuntime;
    readonly epoch: number;
    readonly controller: AbortController;
};
export type LocalHistoryRequest = ({
    readonly engine: 'mt5-native';
} & Omit<Parameters<NativeRuntime['readHistory']>[0], 'signal'>) | ({
    readonly engine: 'mt5-webterminal';
} & Omit<Parameters<WebTerminalRuntime['readHistory']>[0], 'signal'>);
export type LocalHistoryResult = {
    readonly engine: 'mt5-native';
    readonly value: Awaited<ReturnType<NativeRuntime['readHistory']>>;
} | {
    readonly engine: 'mt5-webterminal';
    readonly value: Awaited<ReturnType<WebTerminalRuntime['readHistory']>>;
};
export type LocalTradeRequest =
    | {
        readonly engine: 'mt5-native';
        readonly command: NativeTradeCommand;
        readonly bid: number;
        readonly ask: number;
    }
    | {
        readonly engine: 'mt5-webterminal';
        readonly symbol: string;
        readonly tradeAction: number;
        readonly volume: number;
        readonly digits: number;
        readonly tradeType: number;
        readonly price: number;
        readonly sl?: number;
        readonly tp?: number;
        readonly orderTicket?: number;
        readonly positionTicket?: number;
        readonly comment?: string;
    };

export type LocalTradeResult =
    | { readonly engine: 'mt5-native'; readonly value: NativeTradeResult }
    | { readonly engine: 'mt5-webterminal'; readonly value: { code: number; command: number } };

const cancelled = () => new DOMException('The local account operation was cancelled.', 'AbortError');
/** Only how far the login got, never what the broker or the browser said about it. */
export class LocalConnectionProblem extends Problem {
    constructor(readonly failure: LoginFailure | undefined) { super(CONNECTION_FAILURE); }
}
const CONNECTION_FAILURE = 'The local account could not connect. Review the selected broker connection and try again.';
/** Owns only the selected broker read session. It never routes credentials or trading to Hub. */
export class LocalAccountProvider {
    private epoch = 0;
    private controller: AbortController | undefined;
    private active: Active | undefined;
    private current: LocalAccountState = { kind: 'disconnected' };
    private readonly observers = new Set<(state: LocalAccountState) => void>();
    constructor(private readonly connectors: LocalAccountConnectors = { native: options => BrowserNativeReadRuntime.connect(options), webterminal: options => BrowserWebTerminalReadRuntime.connect(options) }) { }
    get state(): LocalAccountState { return structuredClone(this.current); }
    subscribe(observer: (state: LocalAccountState) => void): () => void { this.observers.add(observer); observer(this.state); return () => { this.observers.delete(observer); }; }
    private publish(state: LocalAccountState): void {
        this.current = state;
        for (const observer of [...this.observers]) {
            try {
                observer(this.state);
            }
            catch {
                this.observers.delete(observer);
            }
        }
    }
    private valid(active: Active): boolean { return this.active === active && active.epoch === this.epoch && !active.controller.signal.aborted; }
    async disconnect(): Promise<void> {
        ++this.epoch;
        const old = this.active;
        this.active = undefined;
        const controller = this.controller;
        this.controller = undefined;
        controller?.abort();
        this.publish({ kind: 'disconnected' });
        if (old)
            await Promise.resolve(old.runtime.close()).catch(() => undefined);
    }
    async connect(selection: LocalAccountSelection, signal?: AbortSignal): Promise<void> {
        void this.disconnect();
        if (signal?.aborted)
            throw cancelled();
        const epoch = ++this.epoch, controller = new AbortController();
        this.controller = controller;
        const abort = () => {
            if (epoch === this.epoch)
                void this.disconnect();
        };
        signal?.addEventListener('abort', abort, { once: true });
        controller.signal.addEventListener('abort', () => signal?.removeEventListener('abort', abort), { once: true });
        this.publish({ kind: 'connecting', engine: selection.engine });
        let opened: Active | undefined;
        try {
            if (epoch !== this.epoch || controller.signal.aborted || signal?.aborted)
                throw cancelled();
            const active: Active = selection.engine === 'mt5-native' ? { engine: selection.engine, runtime: await this.connectors.native({ ...selection.options, signal: controller.signal }), epoch, controller } : { engine: selection.engine, runtime: await this.connectors.webterminal({ ...selection.options, signal: controller.signal }), epoch, controller };
            opened = active;
            if (epoch !== this.epoch || controller.signal.aborted || signal?.aborted)
                throw cancelled();
            this.active = active;
            this.publish({ kind: 'connected', snapshot: active.runtime.readState() });
            void active.runtime.events(controller.signal, () => {
                if (this.valid(active)) {
                    try {
                        this.publish({ kind: 'connected', snapshot: active.runtime.readState() });
                    }
                    catch {
                        void this.disconnect();
                    }
                }
            }).then(() => {
                if (this.valid(active))
                    void this.disconnect();
            }, () => {
                if (this.valid(active))
                    void this.disconnect();
            });
        }
        catch (error) {
            if (opened)
                await Promise.resolve(opened.runtime.close()).catch(() => undefined);
            if (epoch !== this.epoch || controller.signal.aborted || signal?.aborted)
                throw cancelled();
            this.active = undefined;
            this.controller = undefined;
            controller.abort();
            this.publish({ kind: 'failed', message: CONNECTION_FAILURE });
            throw new LocalConnectionProblem(loginFailure(error));
        }
    }
    readSnapshot(): BrowserNativeReadState | BrowserWebTerminalReadState {
        const active = this.active;
        if (!active || !this.valid(active))
            throw new Problem('Connect a local account before reading.');
        try {
            return active.runtime.readState();
        }
        catch {
            void this.disconnect();
            throw new Problem('The local account disconnected. Reconnect before reading.');
        }
    }
    async readHistory(request: LocalHistoryRequest, signal?: AbortSignal): Promise<LocalHistoryResult> {
        const active = this.active;
        if (!active || !this.valid(active) || active.engine !== request.engine)
            throw new Problem('The selected local account changed. Review it before reading candles.');
        if (signal?.aborted)
            throw cancelled();
        const owner = signal ? AbortSignal.any([signal, active.controller.signal]) : active.controller.signal;
        try {
            let result: LocalHistoryResult;
            if (active.engine === 'mt5-native' && request.engine === 'mt5-native')
                result = { engine: active.engine, value: await active.runtime.readHistory({ ...request, signal: owner }) };
            else if (active.engine === 'mt5-webterminal' && request.engine === 'mt5-webterminal')
                result = { engine: active.engine, value: await active.runtime.readHistory({ ...request, signal: owner }) };
            else
                throw cancelled();
            if (!this.valid(active) || owner.aborted)
                throw cancelled();
            return result;
        }
        catch {
            if (!this.valid(active) || owner.aborted)
                throw cancelled();
            throw new Problem('The local candle read failed. Review the account connection before trying again.');
        }
    }
    async sendTrade(request: LocalTradeRequest, signal?: AbortSignal): Promise<LocalTradeResult> {
        const active = this.active;
        if (!active || !this.valid(active) || active.engine !== request.engine)
            throw new Problem('The selected local account is not connected.');
        if (signal?.aborted)
            throw cancelled();
        const owner = signal ? AbortSignal.any([signal, active.controller.signal]) : active.controller.signal;
        if (active.engine === 'mt5-native' && request.engine === 'mt5-native') {
            if (!active.runtime.sendTrade)
                throw new Problem('Client-side native trade execution is unavailable in this runtime.');
            const value = await active.runtime.sendTrade(request.command, request.bid, request.ask, owner);
            return { engine: 'mt5-native', value };
        }
        if (active.engine === 'mt5-webterminal' && request.engine === 'mt5-webterminal') {
            if (!active.runtime.sendTrade)
                throw new Problem('Client-side WebTerminal trade execution is unavailable in this runtime.');
            const value = await active.runtime.sendTrade({ ...request, signal: owner });
            return { engine: 'mt5-webterminal', value };
        }
        throw cancelled();
    }
}
