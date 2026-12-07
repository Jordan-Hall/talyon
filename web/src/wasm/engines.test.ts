// @vitest-environment node
/// <reference types="node" />
import { createCipheriv, createDecipheriv, createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { beforeAll, describe, expect, it } from 'vitest';
import { createWebTerminalCodec, loadNativeCodec, loadWebTerminalCodec } from './engines';
import { BrowserWebTerminalSession } from '../api/webterminal-session';
import { websocketPeer } from '../test/websocket-peer';
import { nativeReadSnapshot } from '../api/native-snapshot';

const STATIC_KEY = Uint8Array.from([
  0x02, 0xde, 0x02, 0xa1, 0xa6, 0x5c, 0xc7, 0x94, 0x68, 0x4f, 0xcb, 0xea, 0x1e, 0xcb, 0x0f, 0xd7,
  0x4a, 0xe6, 0x57, 0xe4, 0x36, 0x62, 0xc1, 0x1e, 0xee, 0x88, 0x5d, 0x2f, 0xd6, 0x4f, 0x49, 0x64,
]);
const SESSION_KEY = new Uint8Array(32).fill(42);
function response(key: Uint8Array, command: number, code: number, body = new Uint8Array()): Uint8Array<ArrayBuffer> {
  const plaintext = Buffer.concat([Buffer.from([0, 0, command & 255, command >> 8, code]), Buffer.from(body)]);
  const cipher = createCipheriv('aes-256-cbc', key, Buffer.alloc(16));
  const encrypted = Buffer.concat([cipher.update(plaintext), cipher.final()]);
  const header = Buffer.alloc(8); header.writeUInt32LE(encrypted.length); header.writeUInt32LE(1, 4);
  return Uint8Array.from(Buffer.concat([header, encrypted]));
}
async function authenticate() {
  const module = await loadWebTerminalCodec();
  const session = await createWebTerminalCodec();
  const auth = module.webterm_decrypt(STATIC_KEY, session.auth_request().subarray(8));
  expect(Array.from(auth.subarray(2, 4))).toEqual([0, 0]);
  expect(Array.from(auth.subarray(4))).toEqual(new Array(64).fill(0));
  const body = new Uint8Array(98); body.set(SESSION_KEY, 66);
  session.accept_auth(response(STATIC_KEY, 0, 0, body));
  return session;
}

beforeAll(async () => {
  const [webterm, native] = await Promise.all([
    readFile(new URL('./generated/mt5_webterm/mt5_webterm_bg.wasm', import.meta.url)),
    readFile(new URL('./generated/mt5_native/mt5_native_bg.wasm', import.meta.url)),
  ]);
  await Promise.all([loadWebTerminalCodec(Uint8Array.from(webterm)), loadNativeCodec(Uint8Array.from(native))]);
});

describe('actual generated WASM bindings', () => {
  it('runs the opaque native read session with independent encrypted auth and sync fixtures', async () => {
    const module = await loadNativeCodec();
    const login = 18446744073709551615n;
    const profile = `{"client_build":6182,"server_build":5830,"environment":"synthetic","account":{"login":${login},"mode":"demo","server":"SyntheticBroker-Demo"}}`;
    const session = new module.NativeReadSession(login.toString(), 'SyntheticPassword', profile);
    const decoder = new module.NativeFrameDecoder();
    const startupKey = [0x41,0xb6,0x7f,0x58,0x38,0x0c,0xf0,0x2d,0x7b,0x39,0x08,0xfe,0x21,0xbb,0x41,0x58];
    function startup(plain: Uint8Array): Uint8Array {
      let previous = 0;
      return Uint8Array.from(plain, (byte, index) => { previous = byte ^ ((previous + (startupKey[index % 16] ?? 0)) & 255); return previous; });
    }
    function accept(command: number, sequence: number, flags: number, body: Uint8Array) {
      decoder.feed(module.native_frame(command, sequence, flags, body));
      const packet = decoder.next(); if (!packet) throw new Error('Missing native fixture packet');
      try { return session.accept(packet.command, packet.sequence, packet.flags, packet.body); } finally { packet.free(); }
    }
    function tlv(tag: number, bytes: Uint8Array): Buffer { const head = Buffer.alloc(5); head[0] = tag; head.writeInt32LE(bytes.length, 1); return Buffer.concat([head, bytes]); }
    function program(words: bigint[]): Buffer { const result = Buffer.alloc(words.length * 8); words.forEach((word, index) => result.writeBigUInt64LE(word, index * 8)); return result; }
    try {
      const hello = Buffer.from(session.hello(1, 2)); expect(hello[0]).toBe(0);
      const challenge = Buffer.alloc(32); challenge.fill(3, 8, 24);
      expect(accept(0, hello.readUInt16LE(5), 2, startup(challenge))).toBeUndefined();
      const auth = Buffer.from(session.auth(new Uint8Array(16).fill(4), 5));
      const result = Buffer.alloc(44); result.writeInt16LE(5830, 24); result.writeInt16LE(5830, 26);
      const body = Buffer.concat([result, tlv(7, Buffer.alloc(16)), tlv(0, Buffer.from('SyntheticBroker-Demo', 'utf16le')), tlv(28, program([113n << 11n,123n,456n,106n << 11n,0n,0n])), tlv(35, program([127n << 17n,654n,321n,114n << 17n,0n,0n]))]);
      accept(1, auth.readUInt16LE(5), 2, startup(body)); expect(session.phase).toBe('authenticated');
      const sync = Buffer.from(session.sync(1000));
      const loginBytes = Buffer.alloc(8); loginBytes.writeBigUInt64LE(login);
      const digest = createHash('md5').update(Buffer.concat([loginBytes, Buffer.from('SyntheticPassword'.slice(0,16), 'utf16le'), Buffer.from('MQ', 'utf16le')])).digest();
      const cipher = createCipheriv('aes-128-cbc', digest, Buffer.alloc(16)); cipher.setAutoPadding(false);
      const key = Buffer.concat([cipher.update(Buffer.alloc(16)), cipher.final()]);
      let previous = 0; let position = 0;
      function encrypt(plain: Uint8Array): Uint8Array { return Uint8Array.from(plain, byte => { const output = byte ^ ((previous + (key[position++ % key.length] ?? 0)) & 255); previous = byte; return output; }); }
      const account = Buffer.alloc(3001); account[4] = 37; account.writeBigUInt64LE(login,5); account.writeDoubleLE(812.5,5+1836);
      const order = Buffer.alloc(636); order.writeBigUInt64LE(login,0); order.writeBigUInt64LE(login,260); order.writeBigInt64LE(-9223372036854775808n,272);
      Buffer.from('X', 'utf16le').copy(order,88);
      const positionRecord = Buffer.alloc(672); positionRecord.writeBigUInt64LE(login,288); positionRecord.writeBigUInt64LE(1n,224);
      positionRecord.writeBigUInt64LE(login,0); Buffer.from('X', 'utf16le').copy(positionRecord,120);
      const ordersHeader=Buffer.alloc(9); ordersHeader[0]=31; ordersHeader.writeInt32LE(1,5);
      const positionsHeader=Buffer.alloc(9); positionsHeader[0]=36; positionsHeader.writeInt32LE(1,5);
      const baseline=Buffer.concat([account,ordersHeader,order,positionsHeader,positionRecord]);
      accept(12, sync.readUInt16LE(5), 0, encrypt(baseline.subarray(0,2)));
      accept(10, 0, 2, new Uint8Array());
      accept(12, sync.readUInt16LE(5), 2, encrypt(baseline.subarray(2)));
      expect(session.phase).toBe('ready'); expect(JSON.parse(session.account_json())).toMatchObject({ login: login.toString(), balance: 812.5, read_only: false });
      const snapshot = nativeReadSnapshot(JSON.parse(session.initial_snapshot_json()), '');
      expect(snapshot).toMatchObject({ source:'native_sync_baseline', completeness:'unknown',live_freshness:'not_established',sections:{account:'provided',terms:'absent',symbols:'absent',orders:'provided',positions:'provided',routing:'absent'},account:{login:login.toString(),profile_mode:'demo',profile_server:'SyntheticBroker-Demo'},terms:null,server_timezone_minutes:null });
      expect(snapshot.orders[0]).toMatchObject({ticket:login.toString(),volume_units:login.toString(),volume_lots:'184467440737.09551615',magic:'-9223372036854775808'});
      expect(snapshot.positions[0]).toMatchObject({ticket:login.toString(),symbol:'X',position:login.toString(),volume_units:'1',volume_lots:'0.00000001'});
      expect(Buffer.from(session.read(51, new Uint8Array()))[0]).toBe(51);
      expect(() => session.read(108, new Uint8Array())).toThrow(); expect(session.phase).toBe('closed');
      expect(() => session.sync(1000)).toThrow();
    } finally { session.close(); session.free(); decoder.close(); decoder.free(); }
    expect(() => new module.NativeReadSession('01', 'secret', profile)).toThrow();
    for (const fields of [[-1,0,2],[0,0.5,2],[0,0,65536]]) {
      const invalid = new module.NativeReadSession(login.toString(), 'secret', profile);
      try { expect(() => invalid.accept(fields[0] ?? 0, fields[1] ?? 0, fields[2] ?? 0, new Uint8Array())).toThrow('invalid native packet fields'); expect(invalid.phase).toBe('closed'); }
      finally { invalid.free(); }
    }

  });

  it('runs the browser socket lifecycle with the actual WASM session and encrypted loopback peer', async () => {
    const module = await loadWebTerminalCodec();
    const commands: number[] = [];
    const fixture = await websocketPeer(packet => {
      const key = commands.length === 0 ? STATIC_KEY : SESSION_KEY;
      const decipher = createDecipheriv('aes-256-cbc', key, Buffer.alloc(16));
      const plaintext = Buffer.concat([decipher.update(packet.subarray(8)), decipher.final()]);
      const command = plaintext.readUInt16LE(2); commands.push(command);
      if (command === 0) {
        const body = new Uint8Array(98); body.set(SESSION_KEY, 66);
        return response(STATIC_KEY, 0, 0, body);
      }
      if (command === 28) {
        expect(plaintext.readBigUInt64LE(740)).toBe(18446744073709551615n);
        return response(SESSION_KEY, 28, 0);
      }
      return response(SESSION_KEY, command, 0, new Uint8Array([7, 8, 9]));
    });
    let session: BrowserWebTerminalSession | undefined;
    try {
      session = await BrowserWebTerminalSession.connect({ endpoint: 'wss://fixture.example/terminal', login: '18446744073709551615', password: 'secret', server: 'Broker-Demo', createCodec: () => new module.WebTermSession(), socketFactory: fixture.socketFactory, timeoutMs: 1000 });
      expect(await session.read(3)).toMatchObject({ command: 3, code: 0, body: new Uint8Array([7, 8, 9]) });
      expect(commands).toEqual([0, 28, 3]);
    } finally { session?.close(); await fixture.close(); }
  });
  it('authenticates, retains maximum u64 login and reads an encrypted account packet', async () => {
    const module = await loadWebTerminalCodec();
    const session = await authenticate();
    try {
      const login = module.webterm_decrypt(SESSION_KEY, session.login_request('18446744073709551615', 'secret', 'Broker-Demo').subarray(8));
      expect(new DataView(login.buffer, login.byteOffset, login.byteLength).getUint16(2, true)).toBe(28);
      expect(new DataView(login.buffer, login.byteOffset, login.byteLength).getBigUint64(740, true)).toBe(18446744073709551615n);
      session.accept_login(response(SESSION_KEY, 28, 0));
      const request = module.webterm_decrypt(SESSION_KEY, session.encode_read(3, new Uint8Array()).subarray(8));
      expect(Array.from(request.subarray(2, 4))).toEqual([3, 0]);
      const frame = session.decode(response(SESSION_KEY, 3, 0, new Uint8Array([7, 8, 9])));
      try { expect({ command: frame.command, code: frame.code, body: Array.from(frame.body) }).toEqual({ command: 3, code: 0, body: [7, 8, 9] }); }
      finally { frame.free(); }
      expect(() => session.encode_read(12, new Uint8Array())).toThrow();
      session.close();
      expect(() => session.encode_read(3, new Uint8Array())).toThrow();
    } finally { session.close(); session.free(); }
  });
  it('closes rejected authentication and refuses a noncanonical broker login', async () => {
    const rejected = await createWebTerminalCodec();
    try {
      rejected.auth_request();
      expect(() => rejected.accept_auth(response(STATIC_KEY, 0, 11))).toThrow();
      expect(() => rejected.login_request('1', 'password', 'Demo')).toThrow();
    } finally { rejected.close(); rejected.free(); }
    const session = await authenticate();
    try {
      expect(() => session.login_request('018', 'password', 'Demo')).toThrow();
      expect(() => session.login_request('18', 'password', 'Demo')).toThrow();
    } finally { session.close(); session.free(); }
  });
  it('uses the real native framing export with precise sequence and payload bytes', async () => {
    const native = await loadNativeCodec();
    expect(Array.from(native.native_frame(50, 65535, 2, new Uint8Array([1, 2])))).toEqual([50, 2, 0, 0, 0, 255, 255, 2, 0, 1, 2]);
  });
  it('bounds native decoder queues and incomplete streams using the actual generated class', async () => {
    const native = await loadNativeCodec();
    const decoder = new native.NativeFrameDecoder();
    try {
      const frame = native.native_frame(10, 17, 2, new Uint8Array([1]));
      expect(decoder.feed(frame.subarray(0, 5))).toBe(0);
      expect(decoder.feed(frame.subarray(5))).toBe(1);
      const packet = decoder.next(); expect(packet).toBeDefined();
      try { expect(packet?.sequence).toBe(17); expect(Array.from(packet?.body ?? [])).toEqual([1]); }
      finally { packet?.free(); }
      decoder.finish(); expect(() => decoder.feed(frame)).toThrow();
    } finally { decoder.close(); decoder.free(); }
    const overloaded = new native.NativeFrameDecoder();
    try {
      const frame = native.native_frame(10, 1, 2, new Uint8Array());
      const burst = new Uint8Array(frame.length * 129);
      for (let index = 0; index < 129; index++) burst.set(frame, index * frame.length);
      expect(() => overloaded.feed(burst)).toThrow();
      expect(overloaded.next()).toBeUndefined(); expect(() => overloaded.feed(frame)).toThrow();
    } finally { overloaded.close(); overloaded.free(); }
    const truncated = new native.NativeFrameDecoder();
    try { truncated.feed(new Uint8Array([10, 1])); expect(() => truncated.finish()).toThrow(); }
    finally { truncated.close(); truncated.free(); }
  });
});
