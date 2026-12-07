// @vitest-environment node
/// <reference types="node" />
import { describe, expect, it, vi } from 'vitest';
import { BrowserWebTerminalSession, type WebTermSessionCodec } from './webterminal-session';
import { websocketPeer } from '../test/websocket-peer';

// The codec fixture tests lifecycle sequencing only; Rust and actual-WASM tests
// own encrypted protocol correctness.
async function peer(reply: (command: number) => number | null) {
  const received: number[] = [];
  const socket = await websocketPeer(packet => {
    const command = packet[0] ?? -1; received.push(command);
    const response = reply(command);
    return response === null ? null : new Uint8Array([response, 0]);
  });
  return { ...socket, received };
}
function codec(): WebTermSessionCodec {
  return {
    auth_request: vi.fn(() => new Uint8Array([0])),
    accept_auth: vi.fn(raw => { if (raw[0] !== 0) throw new Error('Bad auth'); }),
    login_request: vi.fn(() => new Uint8Array([28])),
    accept_login: vi.fn(raw => { if (raw[0] !== 28) throw new Error('Bad login'); }),
    decode: vi.fn(raw => ({ command: raw[0] ?? -1, code: raw[1] ?? -1, body: raw.slice(2), free: vi.fn() })),
    encode_read: vi.fn(command => new Uint8Array([command])),
    close: vi.fn(), free: vi.fn(),
  };
}
const credentials = { endpoint: 'wss://broker.example/terminal', login: '17', password: 'secret', server: 'Demo' };

describe('browser-owned WebTerminal read lifecycle', () => {
  it('reports browser connection constraints without exposing socket errors or retaining a codec', async () => {
    const wasm = codec();
    await expect(BrowserWebTerminalSession.connect({ ...credentials, createCodec: () => wasm, socketFactory: () => { throw new Error('secret socket diagnostic'); } })).rejects.toThrow('certificate must be trusted');
    expect(wasm.close).toHaveBeenCalledOnce(); expect(wasm.free).toHaveBeenCalledOnce();
    const createCodec = vi.fn(codec);
    const controller = new AbortController(); controller.abort();
    await expect(BrowserWebTerminalSession.connect({ ...credentials, createCodec, signal: controller.signal })).rejects.toMatchObject({ name: 'AbortError' });
    expect(createCodec).not.toHaveBeenCalled();
  });
  it('authenticates in order over a real socket and blocks trade commands', async () => {
    const fixture = await peer(command => command);
    const wasm = codec();
    let session: BrowserWebTerminalSession | undefined;
    try {
      session = await BrowserWebTerminalSession.connect({ ...credentials, createCodec: () => wasm, socketFactory: fixture.socketFactory });
      expect(wasm.login_request).toHaveBeenCalledWith('17', 'secret', 'Demo');
      session.subscribe(() => { throw new Error('Observer failed'); });
      expect(await session.read(3)).toMatchObject({ command: 3, code: 0 });
      expect(session.connected).toBe(true);
      for (const command of [8, 17, 12]) await expect(session.read(command)).rejects.toThrow('read commands only');
      expect(fixture.received).toEqual([0, 28, 3]);
    } finally { session?.close(); await fixture.close(); }
    expect(wasm.close).toHaveBeenCalledOnce(); expect(wasm.free).toHaveBeenCalledOnce();
  });
  it('rejects authentication and disposes secrets without attempting login', async () => {
    const fixture = await peer(() => 9);
    const wasm = codec();
    try {
      await expect(BrowserWebTerminalSession.connect({ ...credentials, createCodec: () => wasm, socketFactory: fixture.socketFactory })).rejects.toThrow('session auth');
      expect(wasm.login_request).not.toHaveBeenCalled();
      expect(wasm.close).toHaveBeenCalledOnce(); expect(wasm.free).toHaveBeenCalledOnce();
    } finally { await fixture.close(); }
  });
  it('closes cancelled reads so late same-command responses cannot satisfy a new read', async () => {
    const fixture = await peer(command => command === 3 ? null : command);
    const wasm = codec();
    let session: BrowserWebTerminalSession | undefined;
    try {
      session = await BrowserWebTerminalSession.connect({ ...credentials, createCodec: () => wasm, socketFactory: fixture.socketFactory });
      const controller = new AbortController();
      const pending = session.read(3, undefined, controller.signal);
      const rejected = expect(pending).rejects.toMatchObject({ name: 'AbortError' });
      await expect(session.read(3)).rejects.toThrow('already in progress');
      controller.abort(); await rejected;
      await expect(session.read(3)).rejects.toThrow('disconnected');
      expect(wasm.close).toHaveBeenCalledOnce();
    } finally { session?.close(); await fixture.close(); }
  });
  it('times out authentication and rejects insecure endpoints before creating secrets', async () => {
    const fixture = await peer(() => null);
    const wasm = codec();
    try {
      await expect(BrowserWebTerminalSession.connect({ ...credentials, createCodec: () => wasm, socketFactory: fixture.socketFactory, timeoutMs: 40 })).rejects.toThrow('timed out');
      const createCodec = vi.fn(codec);
      await expect(BrowserWebTerminalSession.connect({ ...credentials, endpoint: 'ws://broker.example', createCodec })).rejects.toThrow('secure');
      expect(createCodec).not.toHaveBeenCalled();
      expect(wasm.close).toHaveBeenCalledOnce();
    } finally { await fixture.close(); }
  });
});
