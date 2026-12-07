import { describe, expect, it, vi } from 'vitest';
import { object, bool } from './decode';
import { WorkerTradingRuntime } from './trading-worker';
import { Trading } from './trading';
import { Hub } from './hub';

const result = object({ ok: bool });
function exchange(port: MessagePort): Promise<MessageEvent<unknown>> {
  return new Promise(resolve => port.addEventListener('message', resolve, { once: true }));
}
function fixture() {
  const channel = new MessageChannel();
  channel.port2.start();
  const runtime = new WorkerTradingRuntime(channel.port1, 'mt5-native');
  const reply = (id: number, value: unknown) => channel.port2.postMessage({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'result', id, value });
  return { runtime, port: channel.port2, reply, close: () => { runtime.close(); channel.port2.close(); } };
}

describe('browser engine worker boundary', () => {
  it('holds a stalled mutation as unknown and closes all pending work without retry', async () => {
    const channel = new MessageChannel(); channel.port2.start();
    const runtime = new WorkerTradingRuntime(channel.port1, 'mt5-native', 30);
    const sent: unknown[] = [];
    channel.port2.addEventListener('message', event => sent.push(event.data));
    try {
      const mutation = runtime.request('/core/mobile/order', result, 'POST', { mutation_id: 'held-1' });
      const read = runtime.request('/core/state', result, 'GET');
      await Promise.all([expect(mutation).rejects.toThrow('result may be unknown'), expect(read).rejects.toThrow('result may be unknown')]);
      expect(sent).toHaveLength(2);
      channel.port2.postMessage({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'result', id: 1, value: { ok: true } });
      await expect(runtime.request('/core/mobile/order', result, 'POST', {})).rejects.toThrow('disconnected');
      expect(sent).toHaveLength(2);
    } finally { runtime.close(); channel.port2.close(); }
  });
  it('detaches a throwing event observer while keeping correlated requests usable', async () => {
    const f = fixture();
    try {
      const subscribed = exchange(f.port);
      const stream = f.runtime.events(new AbortController().signal, () => { throw new Error('observer bug'); });
      const rejected = expect(stream).rejects.toThrow('observer stopped');
      await subscribed;
      const cancelled = exchange(f.port);
      f.port.postMessage({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'event', id: 1, event: 'state', value: {} });
      expect((await cancelled).data).toMatchObject({ type: 'cancel', id: 1 });
      await rejected;
      const requested = exchange(f.port);
      const read = f.runtime.request('/core/state', result, 'GET');
      await requested; f.reply(2, { ok: true });
      expect(await read).toEqual({ ok: true });
    } finally { f.close(); }
  });
  it('rejects an invalid timeout before installing port listeners', () => {
    const channel = new MessageChannel();
    try {
      for (const timeout of [0, -1, Infinity, NaN, 120001]) expect(() => new WorkerTradingRuntime(channel.port1, 'mt5-native', timeout)).toThrow('timeout');
    } finally { channel.port1.close(); channel.port2.close(); }
  });
  it('routes explicitly selected core operations to the worker without obtaining a Hub token or falling back', async () => {
    const f = fixture();
    const hub = new Hub('test');
    const token = vi.spyOn(hub.session, 'accessToken');
    try {
      const api = new Trading(hub, f.runtime);
      const message = exchange(f.port);
      const pending = api.core('/state', result);
      expect((await message).data).toMatchObject({ path: '/core/state' });
      f.reply(1, { ok: true });
      expect(await pending).toEqual({ ok: true });
      f.runtime.close();
      await expect(api.call('/connect', result, 'POST', {})).rejects.toThrow('disconnected');
      expect(token).not.toHaveBeenCalled();
    } finally { token.mockRestore(); f.close(); }
  });
  it('correlates out-of-order replies and decodes engine data', async () => {
    const f = fixture();
    try {
      const firstMessage = exchange(f.port);
      const first = f.runtime.request('/core/state', result, 'GET');
      const request1 = await firstMessage;
      const secondMessage = exchange(f.port);
      const second = f.runtime.request('/core/preview', result, 'POST', { symbol: 'XAUUSD' });
      const request2 = await secondMessage;
      expect(request1.data).toMatchObject({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'request', path: '/core/state', method: 'GET', id: 1 });
      expect(request2.data).toMatchObject({ id: 2, body: { symbol: 'XAUUSD' } });
      f.reply(2, { ok: true }); f.reply(1, { ok: false });
      expect(await second).toEqual({ ok: true }); expect(await first).toEqual({ ok: false });
      const malformed = f.runtime.request('/core/state', result, 'GET');
      f.reply(3, { ok: 'yes' });
      await expect(malformed).rejects.toThrow();
    } finally { f.close(); }
  });
  it('sends cancellation once and never replays a cancelled mutation', async () => {
    const f = fixture();
    try {
      const controller = new AbortController();
      const message = exchange(f.port);
      const pending = f.runtime.request('/core/mobile/order', result, 'POST', { mutation_id: 'review-1' }, controller.signal);
      const rejected = expect(pending).rejects.toMatchObject({ name: 'AbortError' });
      await message;
      const cancellation = exchange(f.port); controller.abort();
      expect((await cancellation).data).toMatchObject({ type: 'cancel', id: 1 });
      await rejected;
      f.reply(1, { ok: true });
    } finally { f.close(); }
  });
  it('streams account events and rejects requests when the engine shuts down', async () => {
    const f = fixture();
    try {
      const received: unknown[] = [];
      const subscribe = exchange(f.port);
      const events = f.runtime.events(new AbortController().signal, (event, value) => received.push({ event, value }));
      const ended = expect(events).rejects.toThrow('stopped');
      await subscribe;
      const request = f.runtime.request('/core/state', result, 'GET');
      const rejected = expect(request).rejects.toThrow('stopped');
      f.port.postMessage({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'event', id: 1, event: 'state', value: { login: 7 } });
      f.port.postMessage({ protocol: 'gd-trading-v1', engine: 'mt5-native', type: 'shutdown' });
      await Promise.all([ended, rejected]);
      expect(received).toEqual([{ event: 'state', value: { login: 7 } }]);
      await expect(f.runtime.request('/core/state', result, 'GET')).rejects.toThrow('disconnected');
    } finally { f.close(); }
  });
});
