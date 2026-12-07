// @vitest-environment node
/// <reference types="node" />
import { createCipheriv, createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { BrowserNativeSession } from './native-session';
import { Problem } from './http';
import { nativeReadSnapshot } from './native-snapshot';
import { nativeLiveBook } from './native-live-book';
import { BrowserNativeReadRuntime } from './browser-runtime';
import { loadNativeCodec, nativeReadCodec } from '../wasm/engines';

const LOGIN = 18446744073709551615n;
const PASSWORD = 'SyntheticPassword';
const PROFILE = `{"client_build":6182,"server_build":5830,"environment":"synthetic","account":{"login":${LOGIN},"mode":"demo","server":"SyntheticBroker-Demo"}}`;
beforeAll(async () => { const bytes = await readFile(new URL('../wasm/generated/mt5_native/mt5_native_bg.wasm', import.meta.url)); await loadNativeCodec(Uint8Array.from(bytes)); });
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
function peer(options: { authStatus?: number; syncLogin?: bigint; suppressHello?: boolean; suppressReads?: boolean; incompleteSync?: boolean; helloDelayMs?: number; authDelayMs?: number } = {}) {
  let controller!: ReadableStreamDefaultController<Uint8Array>;
  const readable = new ReadableStream<Uint8Array>({ start(value) { controller = value; } });
  const requests: { command: number; sequence: number; body: Uint8Array }[] = [];
  const startupKey = [0x41,0xb6,0x7f,0x58,0x38,0x0c,0xf0,0x2d,0x7b,0x39,0x08,0xfe,0x21,0xbb,0x41,0x58];
  function startup(plain: Uint8Array): Uint8Array { let previous = 0; return Uint8Array.from(plain, (byte, index) => { previous = byte ^ ((previous + (startupKey[index % 16] ?? 0)) & 255); return previous; }); }
  function frame(command: number, sequence: number, flags: number, body: Uint8Array): Uint8Array { const header = Buffer.alloc(9); header[0] = command; header.writeInt32LE(body.length,1); header.writeUInt16LE(sequence,5); header.writeUInt16LE(flags,7); return Uint8Array.from(Buffer.concat([header,body])); }
  let stopped = false;
  function sendRaw(raw: Uint8Array): void { if (stopped) return; controller.enqueue(raw.subarray(0,4)); controller.enqueue(raw.subarray(4)); }
  function tlv(tag: number, body: Uint8Array): Buffer { const header = Buffer.alloc(5); header[0] = tag; header.writeInt32LE(body.length,1); return Buffer.concat([header,body]); }
  function program(words: bigint[]): Buffer { const bytes = Buffer.alloc(words.length*8); words.forEach((word,index) => bytes.writeBigUInt64LE(word,index*8)); return bytes; }
  const login = Buffer.alloc(8); login.writeBigUInt64LE(LOGIN);
  const digest = createHash('md5').update(Buffer.concat([login,Buffer.from(PASSWORD.slice(0,16),'utf16le'),Buffer.from('MQ','utf16le')])).digest();
  const aes = createCipheriv('aes-128-cbc',digest,Buffer.alloc(16)); aes.setAutoPadding(false);
  const key = Buffer.concat([aes.update(Buffer.alloc(16)),aes.final()]);
  let txPrevious = 0; let txPosition = 0; let rxPrevious = 0; let rxPosition = 0;
  function encrypt(bytes: Uint8Array): Uint8Array { return Uint8Array.from(bytes, byte => { const output = byte ^ ((txPrevious + (key[txPosition++ % key.length] ?? 0)) & 255); txPrevious = byte; return output; }); }
  function decrypt(bytes: Uint8Array): Uint8Array { return Uint8Array.from(bytes, byte => { const plain = byte ^ ((rxPrevious + (key[rxPosition++ % key.length] ?? 0)) & 255); rxPrevious = plain; return plain; }); }
  const send = (command: number, sequence: number, body: Uint8Array, flags = 2): void => sendRaw(frame(command,sequence,flags,encrypt(body)));
  const writable = new WritableStream<BufferSource>({ write(value) {
    const raw = value instanceof ArrayBuffer ? Buffer.from(value) : Buffer.from(value.buffer,value.byteOffset,value.byteLength);
    const command = raw[0] ?? -1; const sequence = raw.readUInt16LE(5); const body = raw.subarray(9);
    const plaintext = command >= 10 ? decrypt(body) : Uint8Array.from(body);
    requests.push({command,sequence,body:plaintext});
    if (command === 0) {
      if (options.suppressHello) return;
      const challenge = Buffer.alloc(32); challenge.fill(3,8,24); const respond = () => sendRaw(frame(0,sequence,2,startup(challenge))); if (options.helloDelayMs) setTimeout(respond,options.helloDelayMs); else respond();
    } else if (command === 1) {
      const result = Buffer.alloc(44); result.writeInt32LE(options.authStatus ?? 0,4); result.writeInt16LE(5830,24); result.writeInt16LE(5830,26);
      const response = Buffer.concat([result,tlv(7,Buffer.alloc(16)),tlv(0,Buffer.from('SyntheticBroker-Demo','utf16le')),tlv(28,program([113n<<11n,123n,456n,106n<<11n,0n,0n])),tlv(35,program([127n<<17n,654n,321n,114n<<17n,0n,0n]))]);
      const respond = () => sendRaw(frame(1,sequence,2,startup(response))); if (options.authDelayMs) setTimeout(respond,options.authDelayMs); else respond();
    } else if (command === 12) {
      const account = Buffer.alloc(3001); account[4] = 37; account.writeBigUInt64LE(options.syncLogin ?? LOGIN,5); account.writeDoubleLE(812.5,5+1836);
      send(12,sequence,account.subarray(0,2),0); sendRaw(frame(10,0,2,new Uint8Array()));
      if (!options.incompleteSync) send(12,sequence,account.subarray(2));
    } else if (command === 10) sendRaw(frame(10,sequence,2,new Uint8Array()));
    else if (!options.suppressReads) send(command,sequence,Buffer.from(`reply:${command}`));
  } });
  let resolveClosed!: () => void;
  const closed = new Promise<void>(resolve => { resolveClosed = resolve; });
  const calls: unknown[][] = [];
  const locksAtClose: boolean[] = [];
  const close = vi.fn(async () => { stopped = true; locksAtClose.push(readable.locked,writable.locked); resolveClosed(); });
  let opened: Promise<unknown> = Promise.resolve({readable,writable});
  class FixtureSocket { opened = opened; closed = closed; close = close; constructor(...args: unknown[]) { calls.push(args); } }
  vi.stubGlobal('location',{protocol:'isolated-app:'}); vi.stubGlobal('isSecureContext',true); vi.stubGlobal('crossOriginIsolated',true); vi.stubGlobal('TCPSocket',FixtureSocket);
  return { requests, calls, close, locksAtClose, send, end: () => controller.close(), setOpened: (value: Promise<unknown>) => { opened = value; } };
}
async function settings(timeoutMs = 1000, signal?: AbortSignal) {
  const module = await loadNativeCodec();
  let codecFree = vi.fn(); let decoderFree = vi.fn();
  const createCodec = vi.fn((login: string,password: string,profile: string) => { const codec = nativeReadCodec(module,login,password,profile); codecFree = vi.spyOn(codec,'free'); return codec; });
  const createDecoder = vi.fn(() => { const decoder = new module.NativeFrameDecoder(); decoderFree = vi.spyOn(decoder,'free'); return decoder; });
  return { options: {host:'broker.example',port:443,login:LOGIN.toString(),password:PASSWORD,profileJson:PROFILE,createCodec,createDecoder,timeoutMs,...(signal ? {signal} : {})}, createCodec, createDecoder, codecFree: () => codecFree, decoderFree: () => decoderFree };
}

describe('browser-owned native read lifecycle with actual WASM', () => {
  it('binds actual encrypted quote prices to observed catalog precision and invalidates changed identities', async () => {
    const fixture=peer(); const configuration=await settings(); const session=await BrowserNativeSession.connect(configuration.options);
    const runtime=new BrowserNativeReadRuntime(session,new AbortController().signal);
    try {
      expect(runtime.readState().prices.quotes).toEqual([]);
      const catalog=new Uint8Array(3353), view=new DataView(catalog.buffer);
      catalog[0]=7;view.setInt32(1,1,true);view.setUint16(45,88,true);view.setInt32(1461,2,true);view.setInt32(1481,1001,true);
      fixture.send(55,0,catalog);
      await vi.waitFor(()=>expect(session.quotePrices.catalog_identities_count).toBe(1));
      fixture.send(51,0,Uint8Array.from(Buffer.from('9bfe25fd1f40fc54d98f8e783f44e2fdfc8807','hex')));
      await vi.waitFor(()=>expect(session.quotePrices.quotes).toHaveLength(1));
      expect(runtime.readState().prices.quotes[0]).toMatchObject({symbol_id:1001,symbol:'X',digits:2,price:{state:'quoted',bid:1234.5,ask:1234.6}});
      const detached=session.quotePrices;detached.quotes.length=0;expect(session.quotePrices.quotes).toHaveLength(1);
      view.setInt32(1461,3,true);fixture.send(55,0,catalog);
      await vi.waitFor(()=>expect(session.quotePrices.quotes).toEqual([]));
      expect(session.initialSnapshot.symbols).toEqual([]);expect(runtime.readState().authority.execution).toBe('unavailable');
      fixture.send(51,0,new Uint8Array(65537));await vi.waitFor(()=>expect(session.connected).toBe(false));
      expect(()=>session.quotePrices).toThrow();
    } finally {await runtime.close();await session.close();}
  });
  it('owns exact live book pushes separately from the immutable baseline and closes malformed updates', async () => {
    const fixture = peer(); const configuration = await settings(); const session = await BrowserNativeSession.connect(configuration.options);
    const runtime = new BrowserNativeReadRuntime(session, new AbortController().signal);
    try {
      expect(session.liveBook).toMatchObject({source: 'native_sync_and_pushes', completeness: 'unknown', live_freshness: 'not_established', orders: []});
      const bytes = new Uint8Array(793); const view = new DataView(bytes.buffer);
      bytes[0] = 31; view.setInt32(1, 1, true); view.setBigUint64(157, LOGIN, true);
      view.setUint16(157 + 88, 88, true); view.setInt32(157 + 184, 8, true); view.setBigUint64(157 + 260, LOGIN, true);
      view.setBigInt64(157 + 272, -9223372036854775808n, true);
      fixture.send(55, 0, bytes);
      await vi.waitFor(() => expect(session.liveBook.orders).toHaveLength(1));
      const observed = session.liveBook;
      expect(runtime.readState().liveBook.orders[0]?.kind).toBe(8);
      expect(runtime.readState().authority.execution).toBe('unavailable');
      expect(observed.orders[0]).toMatchObject({ticket: LOGIN.toString(), kind: 8, volume_units: LOGIN.toString(), magic: '-9223372036854775808'});
      expect(session.initialSnapshot.orders).toEqual([]);
      expect(() => nativeLiveBook({...observed, orders: [...observed.orders, ...observed.orders]}, '')).toThrow();
      expect(() => nativeLiveBook({...observed, completeness: 'complete'}, '')).toThrow();
      const detached = session.liveBook; const first = detached.orders[0]; if (!first) throw new Error('Missing order'); first.volume_units = '0';
      expect(session.liveBook.orders[0]?.volume_units).toBe(LOGIN.toString());
      view.setInt32(9, 2, true); bytes.fill(0, 157 + 88, 157 + 152); fixture.send(55, 0, bytes);
      await vi.waitFor(() => expect(session.liveBook.orders).toEqual([]));
      fixture.send(55, 0, new Uint8Array([31, 0, 0, 0, 0, 0]));
      await vi.waitFor(() => expect(session.connected).toBe(false));
      expect(() => session.liveBook).toThrow();
      expect(() => runtime.readState()).toThrow();
    } finally { await runtime.close(); await session.close(); }
  });
  it('authenticates full-u64, preserves independent ciphers and isolates observers without remote requests', async () => {
    const fixture = peer(); const configuration = await settings(); const fetch = vi.fn(); vi.stubGlobal('fetch',fetch);
    const module = await loadNativeCodec();
    const accountRead = vi.spyOn(module.NativeReadSession.prototype,'account_json');
    const random = vi.spyOn(globalThis.crypto,'getRandomValues');
    const session = await BrowserNativeSession.connect(configuration.options);
    try {
      expect(session.account).toMatchObject({login:LOGIN.toString(),balance:812.5,server:'SyntheticBroker-Demo'});
      const codec = accountRead.mock.contexts[0]; if (!(codec instanceof module.NativeReadSession)) throw new Error('Missing actual native session');
      const initial = nativeReadSnapshot(JSON.parse(codec.initial_snapshot_json()), '');
      expect(initial.sections).toEqual({account:'provided',terms:'absent',symbols:'absent',orders:'absent',positions:'absent',routing:'absent'});
      expect(initial.completeness).toBe('unknown'); expect(initial.live_freshness).toBe('not_established');
      expect(session.initialSnapshot).toEqual(initial);
      const detached = session.initialSnapshot; detached.account.balance = -1;
      expect(session.initialSnapshot.account.balance).toBe(812.5);
      session.subscribe(() => { throw new Error('observer'); }); session.subscribe(async () => { throw new Error('async observer'); }); session.subscribe(frame => frame.body.fill(0));
      expect(Buffer.from((await session.read(51,new Uint8Array([7]))).body).toString()).toBe('reply:51');
      expect(Buffer.from((await session.read(52,new Uint8Array([8]))).body).toString()).toBe('reply:52');
      await session.ping(); expect(session.connected).toBe(true);
      expect(fixture.requests.map(value => value.command)).toEqual([0,1,12,51,52,10]);
      expect(fixture.requests[3]?.body).toEqual(new Uint8Array([7])); expect(fixture.requests[4]?.body).toEqual(new Uint8Array([8]));
      expect(random.mock.calls.map(args => args[0].byteLength)).toEqual([1,4,16,2]); expect(fetch).not.toHaveBeenCalled();
    } finally { await session.close(); }
    expect(configuration.codecFree()).toHaveBeenCalledOnce(); expect(configuration.decoderFree()).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce(); expect(fixture.locksAtClose).toEqual([false,false]);
    expect(() => session.initialSnapshot).toThrow('closed');
  });
  it('refuses ordinary tabs and invalid profiles before dialing or retaining codec authority', async () => {
    const fixture = peer(); const configuration = await settings(); vi.stubGlobal('location',{protocol:'https:'});
    await expect(BrowserNativeSession.connect(configuration.options)).rejects.toThrow('installed Chrome'); expect(configuration.createCodec).not.toHaveBeenCalled(); expect(fixture.calls).toEqual([]);
    vi.stubGlobal('location',{protocol:'isolated-app:'});
    await expect(BrowserNativeSession.connect({...configuration.options,login:'01'})).rejects.toThrow('compatibility profile'); expect(fixture.calls).toEqual([]);
  });
  it('closes rejected/certificate authentication and mismatched account sync without read requests', async () => {
    for (const failure of [{authStatus:1},{authStatus:1003},{syncLogin:12345n}]) {
      const fixture = peer(failure); const configuration = await settings();
      await expect(BrowserNativeSession.connect(configuration.options)).rejects.toThrow(failure.authStatus === 1003 ? 'certificate authentication' : 'refused');
      expect(configuration.codecFree()).toHaveBeenCalledOnce(); expect(configuration.decoderFree()).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce(); expect(fixture.requests.some(request => request.command === 51)).toBe(false);
    }
  });
  it('bounds the entire sync phase even when nonfinal fragments arrive', async () => {
    vi.useFakeTimers(); const fixture = peer({incompleteSync:true}); const configuration = await settings(20);
    const connection = BrowserNativeSession.connect(configuration.options); const rejected = expect(connection).rejects.toThrow('Native sync timed out');
    await vi.advanceTimersByTimeAsync(0); expect(fixture.requests.some(request => request.command === 12)).toBe(true);
    await vi.advanceTimersByTimeAsync(10);
    const sync = fixture.requests.find(request => request.command === 12); if (!sync) throw new Error('Missing sync');
    fixture.send(12,sync.sequence,new Uint8Array(),0);
    await vi.advanceTimersByTimeAsync(11); await rejected;
    expect(fixture.close).toHaveBeenCalledOnce(); expect(configuration.codecFree()).toHaveBeenCalledOnce();
  });
  it('shares one startup deadline across delayed handshake phases and sanitizes external errors', async () => {
    vi.useFakeTimers(); const fixture = peer({helloDelayMs:15,authDelayMs:15}); const configuration = await settings(25);
    const connecting = BrowserNativeSession.connect(configuration.options); const rejected = expect(connecting).rejects.toThrow('Native auth timed out');
    await vi.advanceTimersByTimeAsync(0); await vi.advanceTimersByTimeAsync(15);
    expect(fixture.requests.map(request => request.command)).toEqual([0,1]);
    await vi.advanceTimersByTimeAsync(11); await rejected;
    expect(configuration.codecFree()).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce();
    vi.useRealTimers(); const failing = peer(); const other = await settings();
    const opened = Promise.reject(new Problem('credential: private-password')); void opened.catch(() => undefined); failing.setOpened(opened);
    await expect(BrowserNativeSession.connect(other.options)).rejects.toThrow('connection failed');
    expect(other.codecFree()).toHaveBeenCalledOnce();
  });
  it('cancels opening and read waits, refuses trades and never replays a packet', async () => {
    const fixture = peer(); fixture.setOpened(new Promise(() => undefined)); const controller = new AbortController(); const configuration = await settings(1000,controller.signal);
    const connection = BrowserNativeSession.connect(configuration.options); const rejected = expect(connection).rejects.toMatchObject({name:'AbortError'});
    await vi.waitFor(() => expect(fixture.calls.length).toBe(1)); controller.abort(); await rejected;
    expect(configuration.codecFree()).toHaveBeenCalledOnce(); expect(configuration.decoderFree()).toHaveBeenCalledOnce();
    const active = peer({suppressReads:true}); const activeConfiguration = await settings(); const session = await BrowserNativeSession.connect(activeConfiguration.options);
    const readController = new AbortController(); const pending = session.read(51,new Uint8Array([9]),readController.signal); const readRejected = expect(pending).rejects.toMatchObject({name:'AbortError'});
    await vi.waitFor(() => expect(active.requests.filter(request => request.command === 51).length).toBe(1)); readController.abort(); await readRejected; await session.close();
    expect(active.requests.filter(request => request.command === 51).length).toBe(1); expect(session.connected).toBe(false); expect(activeConfiguration.codecFree()).toHaveBeenCalledOnce();
    const tradeFixture = peer(); const tradeConfiguration = await settings(); const tradeSession = await BrowserNativeSession.connect(tradeConfiguration.options);
    await expect(tradeSession.read(108)).rejects.toThrow('read-only'); expect(tradeFixture.requests.map(request => request.command)).toEqual([0,1,12]); expect(tradeSession.connected).toBe(false);
  });
  it('projects verified account updates and fails closed when a pushed account changes identity', async () => {
    const fixture = peer(); const configuration = await settings(); const session = await BrowserNativeSession.connect(configuration.options);
    const update = (login: bigint, balance: number, flags: number): Uint8Array => {
      const body = Buffer.alloc(5 + 216 + 2996); body[0] = 19; body.writeInt32LE(1,1); body.writeBigUInt64LE(login,221); body.writeDoubleLE(balance,221+1836); body.writeInt32LE(flags,221+456); return body;
    };
    fixture.send(55,0,update(LOGIN,900,8)); await vi.waitFor(() => expect(session.account.balance).toBe(900));
    fixture.send(55,0,update(LOGIN,910,0)); await vi.waitFor(() => expect(session.account.balance).toBe(910)); expect(session.account.read_only).toBe(true);
    fixture.send(55,0,update(LOGIN-1n,920,0)); await vi.waitFor(() => expect(session.connected).toBe(false)); await session.close();
    expect(configuration.codecFree()).toHaveBeenCalledOnce(); expect(fixture.close).toHaveBeenCalledOnce();
  });
  it('correlates replies by sequence and closes on read deadline/EOF', async () => {
    const fixture = peer({suppressReads:true}); const configuration = await settings(); const session = await BrowserNativeSession.connect(configuration.options);
    try {
      const pending = session.read(51); await vi.waitFor(() => expect(fixture.requests.some(request => request.command === 51)).toBe(true));
      await expect(session.read(51)).rejects.toThrow('already in progress');
      const request = fixture.requests.find(request => request.command === 51); if (!request) throw new Error('Missing read');
      fixture.send(51,request.sequence+1,new Uint8Array([1])); fixture.send(51,request.sequence,new Uint8Array([2]));
      expect((await pending).body).toEqual(new Uint8Array([2]));
      const unfinished = session.read(52); const rejected = expect(unfinished).rejects.toThrow('Reconnect before'); fixture.end(); await rejected; expect(session.connected).toBe(false);
    } finally { await session.close(); }
    vi.useFakeTimers(); const stalled = peer({suppressReads:true}); const stallConfiguration = await settings(20); const stallSession = await BrowserNativeSession.connect(stallConfiguration.options);
    const pending = stallSession.read(51); const rejected = expect(pending).rejects.toThrow('timed out'); await vi.advanceTimersByTimeAsync(21); await rejected; await stallSession.close(); expect(stalled.requests.filter(request => request.command === 51).length).toBe(1);
  });
});
