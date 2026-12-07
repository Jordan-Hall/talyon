// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { InstalledNativeSocket, nativeSocketCapability } from './native-socket';
import { loadNativeCodec } from '../wasm/engines';

beforeAll(async () => {
  const bytes = await readFile(new URL('../wasm/generated/mt5_native/mt5_native_bg.wasm', import.meta.url));
  await loadNativeCodec(Uint8Array.from(bytes));
});
afterEach(() => vi.unstubAllGlobals());

function installedFixture() {
  let controller!: ReadableStreamDefaultController<Uint8Array>;
  const readable = new ReadableStream<Uint8Array>({ start(value) { controller = value; } });
  const written: Uint8Array[] = [];
  let writeSink: () => void | Promise<void> = () => undefined;
  let onClose: () => void = () => undefined;
  const writable = new WritableStream<BufferSource>({ write(value) {
    const bytes = value instanceof ArrayBuffer ? new Uint8Array(value) : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    written.push(bytes.slice());
    return writeSink();
  } });
  let resolveClosed!: () => void;
  let rejectClosed!: (error: unknown) => void;
  const closed = new Promise<void>((resolve, reject) => { resolveClosed = resolve; rejectClosed = reject; });
  const locksAtClose: boolean[] = [];
  const close = vi.fn(async () => { locksAtClose.push(readable.locked, writable.locked); onClose(); resolveClosed(); });
  const calls: unknown[][] = [];
  let opened: Promise<unknown> = Promise.resolve({ readable, writable });
  class FixtureSocket {
    opened = opened;
    closed = closed;
    close = close;
    constructor(...args: unknown[]) { calls.push(args); }
  }
  vi.stubGlobal('location', { protocol: 'isolated-app:' });
  vi.stubGlobal('isSecureContext', true); vi.stubGlobal('crossOriginIsolated', true); vi.stubGlobal('TCPSocket', FixtureSocket);
  return { controller, written, close, calls, locksAtClose, rejectClosed, setOpened: (value: Promise<unknown>) => { opened = value; }, setWrite: (value: () => Promise<void>) => { writeSink = value; }, setOnClose: (value: () => void) => { onClose = value; } };
}
async function connect(timeoutMs = 1000) {
  const module = await loadNativeCodec();
  const codec = new module.NativeFrameDecoder();
  const free = vi.spyOn(codec, 'free');
  const transport = await InstalledNativeSocket.connect({ host: 'broker.example', port: 443, createDecoder: () => codec, timeoutMs });
  return { transport, free };
}

describe('installed native socket with actual WASM framing', () => {
  it('refuses ordinary browser tabs before creating a decoder or socket', async () => {
    const fixture = installedFixture(); vi.stubGlobal('location', { protocol: 'https:' });
    const createDecoder = vi.fn();
    expect(nativeSocketCapability().available).toBe(false);
    await expect(InstalledNativeSocket.connect({ host: 'broker.example', port: 443, createDecoder })).rejects.toThrow('installed Chrome');
    expect(createDecoder).not.toHaveBeenCalled(); expect(fixture.calls).toEqual([]);
  });
  it('decodes fragmented real frames, writes bytes once and finishes clean EOF', async () => {
    const fixture = installedFixture();
    const module = await loadNativeCodec();
    const frame = module.native_frame(50, 65535, 2, new Uint8Array([1, 2, 3]));
    fixture.controller.enqueue(frame.subarray(0, 3)); fixture.controller.enqueue(frame.subarray(3, 7)); fixture.controller.enqueue(frame.subarray(7)); fixture.controller.close();
    const { transport, free } = await connect();
    expect(await transport.read()).toEqual({ command: 50, sequence: 65535, flags: 2, body: new Uint8Array([1, 2, 3]) });
    await transport.write(new Uint8Array([9, 8]));
    expect(fixture.written).toEqual([new Uint8Array([9, 8])]);
    expect(await transport.read()).toBeNull(); expect(transport.connected).toBe(false);
    await transport.close();
    expect(fixture.calls).toEqual([['broker.example', 443, { noDelay: true }]]);
    expect(fixture.locksAtClose).toEqual([false, false]); expect(free).toHaveBeenCalledOnce();
  });
  it('drains a burst of tiny frames in bounded batches instead of overflowing the native queue', async () => {
    const fixture = installedFixture(); const module = await loadNativeCodec();
    const burst = new Uint8Array(9 * 300);
    for (let index = 0; index < 300; index++) burst.set(module.native_frame(10, index, 2, new Uint8Array()), index * 9);
    fixture.controller.enqueue(burst); fixture.controller.close();
    const { transport } = await connect();
    try {
      for (let index = 0; index < 300; index++) expect(await transport.read()).toMatchObject({ command: 10, sequence: index, body: new Uint8Array() });
      expect(await transport.read()).toBeNull();
    } finally { await transport.close(); }
  });
  it('rejects negative sizes and truncated EOF and frees each decoder once', async () => {
    for (const bytes of [new Uint8Array([1, 255, 255, 255, 255, 0, 0, 2, 0]), new Uint8Array([50, 1, 0])]) {
      const fixture = installedFixture(); fixture.controller.enqueue(bytes); fixture.controller.close();
      const { transport, free } = await connect();
      await expect(transport.read()).rejects.toThrow('invalid or incomplete frame');
      expect(transport.connected).toBe(false); await transport.close();
      expect(free).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce();
    }
  });
  it('cancels a pending read, prevents replay and closes without retaining locks', async () => {
    const fixture = installedFixture(); const { transport, free } = await connect();
    const controller = new AbortController();
    const read = transport.read(controller.signal); const rejected = expect(read).rejects.toMatchObject({ name: 'AbortError' });
    await expect(transport.read()).rejects.toThrow('already in progress');
    controller.abort(); await rejected; await transport.close();
    await expect(transport.write(new Uint8Array([1]))).rejects.toMatchObject({ name: 'AbortError' });
    expect(fixture.written).toEqual([]); expect(fixture.locksAtClose).toEqual([false, false]); expect(free).toHaveBeenCalledOnce();
  });
  it('rejects failed sockets and timeout while opening without leaking the decoder', async () => {
    const fixture = installedFixture(); fixture.setOpened(new Promise(() => undefined));
    const module = await loadNativeCodec(); const codec = new module.NativeFrameDecoder(); const free = vi.spyOn(codec, 'free');
    await expect(InstalledNativeSocket.connect({ host: 'broker.example', port: 443, createDecoder: () => codec, timeoutMs: 25 })).rejects.toThrow('timed out');
    expect(free).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce();
    const next = installedFixture(); const { transport } = await connect();
    const pending = transport.read(); const rejected = expect(pending).rejects.toThrow('socket failed');
    next.rejectClosed(new Error('Private socket failure')); await rejected;
    expect(transport.connected).toBe(false);
  });
  it('cancels an opening socket promptly and disposes its actual decoder', async () => {
    const fixture = installedFixture(); fixture.setOpened(new Promise(() => undefined));
    const module = await loadNativeCodec(); const codec = new module.NativeFrameDecoder(); const free = vi.spyOn(codec, 'free');
    const controller = new AbortController();
    const opening = InstalledNativeSocket.connect({ host: 'broker.example', port: 443, createDecoder: () => codec, signal: controller.signal });
    const rejected = expect(opening).rejects.toMatchObject({ name: 'AbortError' });
    controller.abort(); await rejected;
    expect(free).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce();
  });
  it('cancels a backpressured byte write without replay or retained stream locks', async () => {
    const fixture = installedFixture(); let release!: () => void;
    fixture.setWrite(() => new Promise<void>(resolve => { release = resolve; }));
    fixture.setOnClose(() => release());
    const { transport } = await connect(); const controller = new AbortController();
    const writing = transport.write(new Uint8Array([1, 2]), controller.signal);
    const rejected = expect(writing).rejects.toMatchObject({ name: 'AbortError' });
    await vi.waitFor(() => expect(fixture.written.length).toBe(1));
    await expect(transport.write(new Uint8Array([3]))).rejects.toThrow('already in progress');
    controller.abort(); await rejected; await transport.close();
    expect(fixture.written).toEqual([new Uint8Array([1, 2])]); expect(fixture.locksAtClose).toEqual([false, false]);
  });
});
