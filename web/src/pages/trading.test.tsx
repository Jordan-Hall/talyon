import { afterEach, expect, it, vi } from "vitest";
import {
  cleanup,
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { TradingPage } from "./trading";
import { Hub } from "../api/hub";
import { intentKey, rememberIntent, settleIntent } from "../trading/intent";
const { app } = vi.hoisted(() => ({ app: vi.fn() }));
vi.mock("../app/context", () => ({ useApp: app }));
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  settleIntent(intentKey("brand", 7, 12));
});
it('displays opted-in economic releases from the actual account event adapter without mutation requests', async () => {
  const hub = new Hub('brand'); vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  vi.spyOn(hub, 'accounts').mockResolvedValue([{ id: 12, login: 17, server: 'Demo-A', broker: '', mode: 'demo', created_ms: 0 }]);
  app.mockReturnValue({ hub, user: { id: 7 } });
  let events!: ReadableStreamDefaultController<Uint8Array>;
  const fetch = vi.fn(async (path: string, options?: RequestInit) => {
    if (path.endsWith('/events')) return new Response(new ReadableStream<Uint8Array>({ start(controller) { events = controller; } }), { status: 200 });
    const value = path.endsWith('/status') ? { connected: true, account_id: 12, transport: 'native' }
      : path.endsWith('/execution') ? { account: { paused: false, pause_reason: '', hard_stop: null } }
      : { login: 17, server: 'Demo-A', account_mode: 'demo', currency: 'USD', balance: 1000, equity: 1000, timestamp_ms: Date.now(), positions: [], orders: [], specs: {}, quotes: {}, engine: { armed: false, transport_up: true, lease_mine: true, find_only: false, uncertain: [] } };
    expect(options?.method ?? 'GET').toBe('GET');
    return new Response(JSON.stringify(value), { status: 200 });
  });
  vi.stubGlobal('fetch', fetch); const view = render(<TradingPage />);
  await waitFor(() => expect(events).toBeDefined());
  fireEvent.click(screen.getByLabelText('Show in-page release notices'));
  const payload = { release_id: `news-${'a'.repeat(64)}`, scheduled_ts: Date.now() / 1000, title: 'US CPI release', currency: 'USD', importance: 'high', actual: '3.6', forecast: '3.2', previous: '3.0' };
  await act(async () => { events.enqueue(new TextEncoder().encode(`event: news_released\ndata: ${JSON.stringify(payload)}\n\n`)); });
  expect(await screen.findByText('US CPI release')).toBeTruthy();
  await act(async () => { events.enqueue(new TextEncoder().encode(`event: news_released\ndata: ${JSON.stringify({ ...payload, actual: '3.7' })}\n\n`)); });
  expect(screen.getAllByText('US CPI release').length).toBe(1); expect(screen.getByText('Actual 3.6')).toBeTruthy();
  expect(fetch.mock.calls.every(([, options]) => (options?.method ?? 'GET') === 'GET')).toBe(true);
  view.unmount(); events.close();
});

it("restores the owned connected account and checks an exact pending one-click intent after SPA remount", async () => {
  const hub = new Hub("brand");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
  vi.spyOn(hub, "accounts").mockImplementation(async () => {
    await new Promise((resolve) => setTimeout(resolve, 30));
    return [
      {
        id: 99,
        login: 88,
        server: "Other",
        broker: "",
        mode: "demo",
        created_ms: 0,
      },
      {
        id: 12,
        login: 17,
        server: "Demo-A",
        broker: "",
        mode: "demo",
        created_ms: 0,
      },
    ];
  });
  app.mockReturnValue({ hub, user: { id: 7 } });
  const key = intentKey("brand", 7, 12),
    request = {
      client_mutation_id: "web:prior-send",
      command: {
        type: "market",
        symbol: "XAUUSD",
        side: "buy",
        volume: 0.02,
        sl: 2490,
        tp: 2540,
        comment: "web",
      },
    };
  rememberIntent(key, { kind: "order", endpoint: "/one-click", request });
  const fetch = vi.fn().mockImplementation(async (path: string) => {
    if (path.endsWith("/events"))
      return new Response(
        new ReadableStream({
          start(c) {
            c.enqueue(
              new TextEncoder().encode("event: snapshot\ndata: {}\n\n"),
            );
          },
        }),
        { status: 200 },
      );
    const body = path.endsWith("/status")
      ? { connected: true, account_id: 12, transport: "native" }
      : path.endsWith("/state")
        ? {
            login: 17,
            server: "Demo-A",
            account_mode: "demo",
            currency: "USD",
            balance: 1000,
            equity: 1000,
            timestamp_ms: Date.now(),
            positions: [],
            orders: [],
            quotes: {
              XAUUSD: {
                symbol: "XAUUSD",
                time_ms: Date.now(),
                bid: 2499,
                ask: 2500,
              },
            },
            specs: {
              XAUUSD: {
                digits: 2,
                tick_size: 0.01,
                tick_value: 1,
                volume_min: 0.01,
                volume_step: 0.01,
                volume_max: 100,
                point: 0.01,
              },
            },
            engine: {
              armed: true,
              transport_up: true,
              lease_mine: true,
              find_only: false,
              uncertain: [],
            },
          }
        : { ok: true };
    return new Response(JSON.stringify(body), { status: 200 });
  });
  vi.stubGlobal("fetch", fetch);
  const first = render(<TradingPage />);
  await screen.findByText(/web:prior-send/, {}, { timeout: 10000 });
  first.unmount();
  render(<TradingPage />);
  const check = await screen.findByRole(
    "button",
    { name: "Confirm / check same order" },
    { timeout: 10000 },
  );
  await waitFor(() => expect(check.hasAttribute("disabled")).toBe(false), {
    timeout: 10000,
  });
  fireEvent.click(check);
  await waitFor(
    () =>
      expect(
        fetch.mock.calls.some((c) => c[0] === "/v1/trading/core/one-click"),
      ).toBe(true),
    { timeout: 10000 },
  );
  const sent = fetch.mock.calls.find(
    (c) => c[0] === "/v1/trading/core/one-click",
  );
  expect(JSON.parse(String(sent?.[1].body))).toEqual(request);
  expect(fetch.mock.calls.some((c) => c[0] === "/v1/trading/core/mutate")).toBe(
    false,
  );
}, 30000);

it('clears private account choices and the trading password on same-member sign-in replacement',async()=>{
  const hub=new Hub('brand');
  const tokens={access_token:'old-token',access_expires_in:900,refresh_token:'old-refresh',refresh_expires_in:86400,user:{id:7,tenant_id:'brand',email:'member@example.invalid',name:'Member',role:'customer',provider:false, must_change_password: false}};
  hub.session.accept(tokens);
  vi.spyOn(hub,'accounts').mockResolvedValueOnce([{id:12,login:17,server:'Private-old-server',broker:'',mode:'demo',created_ms:0}]).mockImplementation(()=>new Promise(()=>{}));
  app.mockReturnValue({hub,user:{id:7}});
  vi.stubGlobal('fetch',vi.fn().mockResolvedValue(new Response(JSON.stringify({connected:false,account_id:null,transport:null}))));
  render(<TradingPage/>);
  expect(await screen.findByRole('option',{name:'17 \u00b7 Private-old-server \u00b7 demo'})).toBeTruthy();
  fireEvent.change(screen.getByLabelText('Trading password'),{target:{value:'private-password'}});
  expect(screen.getByLabelText<HTMLInputElement>('Trading password').value).toBe('private-password');
  act(()=>hub.session.accept({...tokens,access_token:'new-token',refresh_token:'new-refresh'}));
  expect(screen.queryByRole('option',{name:'17 \u00b7 Private-old-server \u00b7 demo'})).toBeNull();
  expect(screen.getByLabelText<HTMLInputElement>('Trading password').value).toBe('');
});
