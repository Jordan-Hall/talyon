import { describe, expect, it, vi, afterEach } from "vitest";
import {
  accountMatches,
  newestState,
  reviewedTrade,
  stateDecoder,
  positionDecoder,
  orderDecoder,
  dealDecoder,
  statusDecoder,
  barDecoder,
  Trading,
  jsonObjectDecoder,
  type CoreState,
} from "./trading";
import { Hub } from "./hub";

it.each(['member','call'] satisfies ('member'|'call')[])('refuses %s dispatch when authentication completes for a replaced sign-in', async (method) => {
  const hub=new Hub('test');
  let finish: ((token:string)=>void)|undefined;
  vi.spyOn(hub.session,'accessToken').mockImplementation(()=>new Promise(resolve=>{finish=resolve;}));
  const fetch=vi.fn();vi.stubGlobal('fetch',fetch);
  try {
    const result=new Trading(hub)[method]('/v1/scripts',jsonObjectDecoder);
    const rejected=expect(result).rejects.toThrow('sign-in changed');
    hub.session.forget();finish?.('old-token');await rejected;
    expect(fetch).not.toHaveBeenCalled();
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it.each(['member','call'] satisfies ('member'|'call')[])('refuses an old %s response after sign-in replacement without replay', async (method) => {
  const hub=new Hub('test');vi.spyOn(hub.session,'accessToken').mockResolvedValue('old-token');
  let finish: ((response:Response)=>void)|undefined;
  const fetch=vi.fn(()=>new Promise<Response>(resolve=>{finish=resolve;}));vi.stubGlobal('fetch',fetch);
  try {
    const result=new Trading(hub)[method]('/v1/scripts',jsonObjectDecoder);
    const rejected=expect(result).rejects.toThrow('sign-in changed');
    await Promise.resolve();expect(fetch).toHaveBeenCalledTimes(1);
    hub.session.forget();finish?.(new Response('{"source":"private"}'));await rejected;
    expect(fetch).toHaveBeenCalledTimes(1);
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it('routes installed-app script collaboration to the configured secure Hub origin', async () => {
  const hub=new Hub('test');vi.spyOn(hub.session,'accessToken').mockResolvedValue('member-token');
  vi.stubGlobal('location',{protocol:'isolated-app:'});vi.stubEnv('VITE_HUB_ORIGIN','https://hub.example.invalid');
  const fetch=vi.fn().mockResolvedValue(new Response('{"scripts":[]}'));vi.stubGlobal('fetch',fetch);
  try {
    await new Trading(hub).member('/v1/scripts?scope=installed&q=',jsonObjectDecoder);
    expect(fetch).toHaveBeenCalledWith('https://hub.example.invalid/v1/scripts?scope=installed&q=',expect.any(Object));
    expect(fetch.mock.calls[0]?.[1].headers.Authorization).toBe('Bearer member-token');
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();vi.unstubAllEnvs();}
});

const snapshot: CoreState = {
  account_mode: "demo",
  login: 17,
  server: "Demo-A",
  currency: "USD",
  balance: 1000,
  equity: 1000,
  margin: 0,
  margin_free: 1000,
  timestamp_ms: 100,
  positions: [],
  orders: [],
  trade_groups: [],
  unfinished: [],
  warning: "",
  quotes: {},
  specs: {},
  engine: {
    armed: true,
    transport_up: true,
    lease_mine: true,
    uncertain: [],
    find_only: false,
  },
};
describe("mobile trading wire contract", () => {
  it("rejects another account even when its login number matches", () => {
    expect(accountMatches(snapshot, { login: 17, server: "Demo-A" })).toBe(
      true,
    );
    expect(accountMatches(snapshot, { login: 17, server: "Demo-B" })).toBe(
      false,
    );
    expect(
      accountMatches({ ...snapshot, login: 0 }, { login: 0, server: "Demo-A" }),
    ).toBe(false);
  });
  it("keeps the new book when a slow state read comes back after a mutation", () => {
    const updated = { ...snapshot, timestamp_ms: 200, balance: 1100 };
    const slow = { ...snapshot, engine: { ...snapshot.engine, armed: false } };
    expect(newestState(updated, slow)).toEqual(updated);
    expect(newestState(updated, { ...snapshot, login: 18 })).toEqual({
      ...snapshot,
      login: 18,
    });
  });
  it("sends the immutable reviewed broker version and account for position management", () => {
    const trade = {
      ticket: 42,
      symbol: "XAUUSD",
      side: "buy",
      volume: 0.1,
      price_open: 2500,
      sl: 2480,
      tp: 2540,
      profit: 9,
      swap: 0,
      commission: 0,
      comment: "",
    };
    const request = reviewedTrade(
      snapshot,
      trade,
      { action: "partial", volume: 0.05 },
      "mobile:123",
    );
    expect(request).toEqual({
      mutation_id: "mobile:123",
      account: { login: 17, server: "Demo-A", currency: "USD" },
      ticket: 42,
      expected: {
        symbol: "XAUUSD",
        direction: "buy",
        volume: 0.1,
        entry: 2500,
        sl: 2480,
        tp: 2540,
        stop_limit: 0,
        expiry: 0,
      },
      operation: { action: "partial", volume: 0.05 },
    });
  });
  it("preserves special pending order identity and expiry", () => {
    const trade = {
      ticket: 7,
      symbol: "XAUUSD",
      kind: "buy_stop_limit",
      volume: 0.2,
      price: 2510,
      sl: 2490,
      tp: 2540,
      stop_limit: 2505,
      expiry: 1234,
      comment: "",
    };
    expect(
      reviewedTrade(snapshot, trade, { action: "cancel" }, "mobile:abc")
        .expected,
    ).toEqual({
      symbol: "XAUUSD",
      direction: "buy_stop_limit",
      volume: 0.2,
      entry: 2510,
      sl: 2490,
      tp: 2540,
      stop_limit: 2505,
      expiry: 1234,
    });
  });
  it("refuses malformed external broker numbers", () => {
    expect(() => stateDecoder({ ...snapshot, login: "17" }, "")).toThrow();
    expect(() => stateDecoder({ ...snapshot, equity: Infinity }, "")).toThrow();
  });
  it("rejects rounded broker identities before they can become reviewed mutations", () => {
    const position = { ticket: 42, symbol: 'XAUUSD', side: 'buy', volume: 0.01, price_open: 2000, sl: 1990, tp: 0 };
    const order = { ticket: 43, symbol: 'XAUUSD', kind: 'buy_limit', volume: 0.01, price: 2000, sl: 1990, tp: 0 };
    const deal = { ticket: 44, symbol: 'XAUUSD', side: 'buy', entry: 'out', volume: 0.01, price: 2000, profit: 1, time: 100 };
    const rounded: unknown = JSON.parse('{"ticket":9223372036854775807}').ticket;
    for (const invalid of [rounded, -1, 1.5]) {
      expect(() => stateDecoder({ ...snapshot, login: invalid }, '')).toThrow();
      expect(() => positionDecoder({ ...position, ticket: invalid }, '')).toThrow();
      expect(() => orderDecoder({ ...order, ticket: invalid }, '')).toThrow();
      expect(() => dealDecoder({ ...deal, ticket: invalid }, '')).toThrow();
    }
    for (const invalid of [rounded, 0, 1.5])
      expect(() => statusDecoder({ connected: true, account_id: invalid, transport: 'native' }, '')).toThrow();
    // A paper account is numbered below zero, so it can never be taken for a real one.
    expect(statusDecoder({ connected: true, account_id: -3, transport: 'native' }, '').account_id).toBe(-3);
    expect(stateDecoder({ ...snapshot, login: 0 }, '').login).toBe(0);
    expect(positionDecoder({ ...position, ticket: Number.MAX_SAFE_INTEGER }, '').ticket).toBe(Number.MAX_SAFE_INTEGER);
  });
});

describe("authenticated event stream", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("handles split UTF-8 frames and multiline SSE while carrying a header token", async () => {
    const hub = new Hub("test");
    vi.spyOn(hub.session, "accessToken").mockResolvedValue("test-token");
    const encoder = new TextEncoder(),
      source = encoder.encode(
        'event: signal_queued\r\ndata: {"text":"gold £"}\r\n\r\nevent: tick\ndata: {"bid":1}\n\n',
      );
    const fetch = vi.fn().mockResolvedValue(
      new Response(
        new ReadableStream({
          start(c) {
            c.enqueue(source.slice(0, 47));
            c.enqueue(source.slice(47));
            c.close();
          },
        }),
        { status: 200 },
      ),
    );
    vi.stubGlobal("fetch", fetch);
    const received: unknown[] = [];
    await new Trading(hub).events(new AbortController().signal, (name, data) =>
      received.push({ name, data }),
    );
    expect(received).toEqual([
      { name: "signal_queued", data: { text: "gold £" } },
      { name: "tick", data: { bid: 1 } },
    ]);
    expect(fetch.mock.calls[0]?.[1].headers.Authorization).toBe(
      "Bearer test-token",
    );
  });
});

it('refuses a queued core action from an old workspace before obtaining replacement credentials',async()=>{
  const hub=new Hub('test'),api=new Trading(hub);
  const token=vi.spyOn(hub.session,'accessToken').mockResolvedValue('new-token');
  const fetch=vi.fn();vi.stubGlobal('fetch',fetch);
  try {
    hub.session.forget();
    await expect(api.core('/settings',jsonObjectDecoder,'PUT',{paused:false})).rejects.toThrow('sign-in changed');
    expect(token).not.toHaveBeenCalled();expect(fetch).not.toHaveBeenCalled();
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it('cancels a late private event response after sign-in replacement without publishing events',async()=>{
  const hub=new Hub('test'),api=new Trading(hub);
  vi.spyOn(hub.session,'accessToken').mockResolvedValue('old-token');
  let finish:((response:Response)=>void)|undefined;
  const fetch=vi.fn(()=>new Promise<Response>(resolve=>{finish=resolve;}));vi.stubGlobal('fetch',fetch);
  const cancelled=vi.fn(),receive=vi.fn();
  try {
    const result=api.events(new AbortController().signal,receive);
    const rejected=expect(result).rejects.toThrow('sign-in changed');
    await Promise.resolve();expect(fetch).toHaveBeenCalledTimes(1);
    hub.session.forget();
    finish?.(new Response(new ReadableStream({cancel:cancelled})));
    await rejected;expect(cancelled).toHaveBeenCalledOnce();expect(receive).not.toHaveBeenCalled();expect(fetch).toHaveBeenCalledOnce();
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it('stops remaining buffered account events when an observer replaces the sign-in',async()=>{
  const hub=new Hub('test'),api=new Trading(hub);
  vi.spyOn(hub.session,'accessToken').mockResolvedValue('old-token');
  const cancelled=vi.fn();
  vi.stubGlobal('fetch',vi.fn().mockResolvedValue(new Response(new ReadableStream({start(controller){controller.enqueue(new TextEncoder().encode('event: tick\ndata: {"private":1}\n\nevent: tick\ndata: {"private":2}\n\n'));},cancel:cancelled}))));
  const receive=vi.fn(()=>hub.session.forget());
  try {
    await expect(api.events(new AbortController().signal,receive)).rejects.toThrow('sign-in changed');
    expect(receive).toHaveBeenCalledOnce();expect(receive).toHaveBeenCalledWith('tick',{private:1});expect(cancelled).toHaveBeenCalledOnce();
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it('requires reported broker candle volume and preserves a reported zero',()=>{
  const price={time:1,open:1,high:2,low:0.5,close:1.5};
  expect(()=>barDecoder(price,'bar')).toThrow();
  expect(barDecoder({...price,volume:0},'bar').volume).toBe(0);
});

it('freezes the reviewed core payload before awaiting authentication',async()=>{
  const hub=new Hub('test'),api=new Trading(hub);
  let authenticate:((token:string)=>void)|undefined;
  vi.spyOn(hub.session,'accessToken').mockImplementation(()=>new Promise(resolve=>{authenticate=resolve;}));
  const fetch=vi.fn().mockResolvedValue(new Response('{}'));vi.stubGlobal('fetch',fetch);
  const body={mutation_id:'reviewed-1',account:{login:'9007199254740993',server:'Demo'},volume:0.1};
  try {
    const result=api.core('/mobile/order',jsonObjectDecoder,'POST',body);
    body.mutation_id='changed';body.account.login='17';body.volume=10;
    authenticate?.('member-token');await result;
    expect(fetch).toHaveBeenCalledOnce();
    expect(fetch.mock.calls[0]?.[1].body).toBe(JSON.stringify({mutation_id:'reviewed-1',account:{login:'9007199254740993',server:'Demo'},volume:0.1}));
  } finally {vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it('refuses malformed broker candle geometry and imprecise or unsupported timestamps',()=>{
  const candle={time:1,open:1,high:2,low:0.5,close:1.5,volume:0};
  for(const replacement of [{time:0.5},{time:-1},{time:9007199254740992},{time:253402300800},{high:0},{low:2},{open:3},{close:3},{high:1e308},{volume:-1}]) expect(()=>barDecoder({...candle,...replacement},'bar')).toThrow();
  expect(barDecoder({time:1,open:-2,high:-1,low:-3,close:-1.5,volume:0},'bar').close).toBe(-1.5);
});
