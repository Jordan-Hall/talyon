import type { WebTermSessionCodec } from '../api/webterminal-session';
import { Problem } from '../api/http';
import { moduleOnce } from './module-once';
import type { NativeFrameCodec } from '../api/native-socket';
import type { NativeReadSessionCodec } from '../api/native-session';
export { BrowserNativeSession } from '../api/native-session';
export { InstalledNativeSocket, nativeSocketCapability } from '../api/native-socket';

type WasmInput = BufferSource | WebAssembly.Module;

/** Loads actual generated bindings; these modules provide codecs, not a trading engine. */
export const loadWebTerminalCodec = moduleOnce(async (input?: WasmInput) => {
  try {
    const module = await import('./generated/mt5_webterm/mt5_webterm.js');
    await module.default(input === undefined ? undefined : { module_or_path: input });
    return module;
  } catch {
    throw new Problem('The WebTerminal WASM module could not load. Retry after checking the application installation and connection.');
  }
});

export const loadNativeCodec = moduleOnce(async (input?: WasmInput) => {
  try {
    const module = await import('./generated/mt5_native/mt5_native.js');
    await module.default(input === undefined ? undefined : { module_or_path: input });
    return module;
  } catch {
    throw new Problem('The native MT5 WASM module could not load. Retry after checking the application installation and connection.');
  }
});

export async function createWebTerminalCodec(): Promise<WebTermSessionCodec> {
  const module = await loadWebTerminalCodec();
  return new module.WebTermSession();
}
export async function createNativeFrameCodec(): Promise<NativeFrameCodec> {
  const module = await loadNativeCodec();
  return new module.NativeFrameDecoder();
}


/** Adapts TCP packet values to the opaque Rust session and releases completed replies. */
export function nativeReadCodec(module: Awaited<ReturnType<typeof loadNativeCodec>>, login: string, password: string, profileJson: string): NativeReadSessionCodec {
  const session = new module.NativeReadSession(login, password, profileJson);
  let freed = false;
  return {
    get phase() { return freed ? 'closed' : session.phase; },
    hello: (nonce, random) => session.hello(nonce, random),
    auth: (challenge, nonce, otp) => session.auth(challenge, nonce, otp),
    sync: seconds => session.sync(seconds),
    read: (command, body) => session.read(command, body),
    trade: (requestId, commandJson, bid, ask) => session.trade(requestId, commandJson, bid, ask),
    take_trade_results_json: () => session.take_trade_results_json(),
    account_json: () => session.account_json(),
    initial_snapshot_json: () => session.initial_snapshot_json(),
    live_book_json: () => session.live_book_json(),
    quote_prices_json: () => session.quote_prices_json(),
    desk_snapshot_json: (nowMs, only) => session.desk_snapshot_json(nowMs, only),
    desk_follow: names => session.desk_follow(names),
    take_desk_ticks_json: () => session.take_desk_ticks_json(),
    quote_subscription: ids => module.native_quote_subscription(ids),
    accept: packet => {
      const decoded = session.accept(packet.command, packet.sequence, packet.flags, packet.body);
      if (!decoded) return undefined;
      try { return { command: decoded.command, sequence: decoded.sequence, flags: decoded.flags, body: decoded.body }; }
      finally { decoded.free(); }
    },
    close: () => { if (!freed) { session.close(); } },
    free: () => { if (!freed) { freed = true; session.free(); } },
  };
}
export async function createNativeReadCodec(login: string, password: string, profileJson: string): Promise<NativeReadSessionCodec> {
  return nativeReadCodec(await loadNativeCodec(), login, password, profileJson);
}
