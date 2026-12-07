import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { Trading } from "../api/trading";
import { Hub } from "../api/hub";
import { CloudLayers } from "./cloud-layers";
import {evaluateChartScript} from '../wasm/scripts';
vi.mock('../wasm/scripts', async importOriginal => {
  const actual = await importOriginal<typeof import('../wasm/scripts')>();
  return {...actual, evaluateChartScript: vi.fn()};
});
const emptyOutput = () => JSON.stringify({plots: [], drawings: [], inputs: [], log: [], error: null, operations: 0});
beforeEach(() => {
  vi.mocked(evaluateChartScript).mockReset().mockResolvedValue(emptyOutput());
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it.each([
  {id: 99, owner: {id: 4}, symbol: 'XAUUSD', timeframe: 'M15'},
  {id: 3, owner: {id: 99}, symbol: 'XAUUSD', timeframe: 'M15'},
  {id: 3, owner: {id: 4}, symbol: 'BTCUSD', timeframe: 'M15'},
  {id: 3, owner: {id: 4}, symbol: 'XAUUSD', timeframe: 'H1'},
  undefined,
])('clears existing owned markup when loaded detail identity changes: %j', async context => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const api = new Trading(hub);
  let notify: (() => void) | undefined;
  vi.spyOn(api, 'watchMarkups').mockImplementation(handler => { notify = handler; return () => {}; });
  let changed = false;
  const original = {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'};
  vi.stubGlobal('fetch', vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: [{...original, mine: true, copying: false}]}
      : path === '/v1/charts/3' ? {chart: changed ? context : original, copying: false, drawings: [{shape: 'hline', points: [[1, 10]], text: 'Owned level'}]}
      : {scripts: []}
  ))));
  const report = vi.fn();
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={report} /></svg>);
  await screen.findByText('Provider · Owned level');
  changed = true;
  act(() => notify?.());
  await waitFor(() => expect(report).toHaveBeenCalledWith(expect.objectContaining({message: 'The shared chart changed while its markup was loading.'})));
  expect(screen.queryByText('Provider · Owned level')).toBeNull();
});

it.each([false, undefined, 'true'])('does not restore copied drawings without confirmed detail permission: %s', async copying => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const api = new Trading(hub);
  vi.spyOn(api, 'watchMarkups').mockReturnValue(() => {});
  const fetch = vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? { charts: [{ id: 3, owner: { id: 4, name: 'Provider' }, symbol: 'XAUUSD', timeframe: 'M15', copying: true }] }
      : path === '/v1/charts/3' ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying, drawings: [{ shape: 'hline', points: [[1, 10]], text: 'Stopped copy' }] }
      : { scripts: [] }
  )));
  vi.stubGlobal('fetch', fetch);
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{ time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1 }]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await waitFor(() => expect(fetch.mock.calls.map(call => call[0])).toContain('/v1/scripts?scope=installed&q='));
  expect(screen.queryByText('Provider · Stopped copy')).toBeNull();
});

it('keeps the live subscription connected while broker bars and report callbacks change', async () => {
  const interval = vi.spyOn(globalThis, 'setInterval');
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const api = new Trading(hub);
  const stop = vi.fn();
  const watch = vi.spyOn(api, 'watchMarkups').mockReturnValue(stop);
  const bodies: string[] = [];
  vi.mocked(evaluateChartScript).mockImplementation(async body => { bodies.push(body); return emptyOutput(); });
  const fetch = vi.fn(async (path: string) => {
    return new Response(JSON.stringify(path.startsWith('/v1/scripts?') ? {scripts: [{id: 5}]} : path === '/v1/scripts/5' ? {source: 'plot(close);', install: {}} : {charts: []}));
  });
  vi.stubGlobal('fetch', fetch);
  const bar = { time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1 };
  const view = render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[bar]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await waitFor(() => expect(bodies).toHaveLength(1));
  const calls = fetch.mock.calls.length;
  view.rerender(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{ ...bar, close: 11 }]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  expect(watch).toHaveBeenCalledTimes(1);
  expect(stop).not.toHaveBeenCalled();
  expect(fetch).toHaveBeenCalledTimes(calls);
  const refresh = interval.mock.calls.find(call => call[1] === 15000)?.[0];
  expect(typeof refresh).toBe('function');
  await act(async () => { if (typeof refresh === 'function') refresh(); });
  await waitFor(() => expect(bodies).toHaveLength(2));
  expect(JSON.parse(bodies[1] ?? '')).toMatchObject({bars: [{...bar, close: 11}]});
  view.unmount();
  expect(stop).toHaveBeenCalledTimes(1);
});

it('reloads on a live notification and discards a snapshot started before revocation', async () => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const api = new Trading(hub);
  let notify: (() => void) | undefined;
  vi.spyOn(api, 'watchMarkups').mockImplementation(handler => { notify = handler; return () => {}; });
  let deliver: ((response: Response) => void) | undefined;
  let revoked = false;
  const fetch = vi.fn(async (path: string) => {
    if (path.startsWith('/v1/charts?')) return new Response(JSON.stringify({charts: revoked ? [] : [{id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true}]}));
    if (path === '/v1/charts/3') return new Promise<Response>(resolve => { deliver = resolve; });
    return new Response(JSON.stringify({scripts: []}));
  });
  vi.stubGlobal('fetch', fetch);
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await waitFor(() => expect(deliver).toBeTypeOf('function'));
  revoked = true;
  act(() => notify?.());
  await act(async () => { deliver?.(new Response(JSON.stringify({ chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape: 'hline', points: [[1, 10]], text: 'Old level'}]}))); });
  await waitFor(() => expect(fetch.mock.calls.filter(call => call[0].startsWith('/v1/charts?'))).toHaveLength(2));
  expect(screen.queryByText('Provider · Old level')).toBeNull();
});

it('clears copied overlays while hidden and reloads current access on return', async () => {
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  let revoked = false;
  const fetch = vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: revoked ? [] : [{id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true}]}
      : path === '/v1/charts/3' ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape: 'hline', points: [[1, 10]], text: 'Live level'}]} : {scripts: []}
  )));
  vi.stubGlobal('fetch', fetch);
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await screen.findByText('Provider · Live level');
  visibility.mockReturnValue('hidden');
  act(() => document.dispatchEvent(new Event('visibilitychange')));
  await waitFor(() => expect(screen.queryByText('Provider · Live level')).toBeNull());
  revoked = true;
  visibility.mockReturnValue('visible');
  act(() => document.dispatchEvent(new Event('visibilitychange')));
  await waitFor(() => expect(fetch.mock.calls.filter(call => call[0].startsWith('/v1/charts?'))).toHaveLength(2));
  await waitFor(() => expect(screen.queryByText('Provider · Live level')).toBeNull());
});

it('does not fetch or render copied charts from another or missing market', async () => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const fetch = vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: [
      {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true},
      {id: 4, owner: {id: 4, name: 'Provider'}, symbol: 'BTCUSD', timeframe: 'M15', copying: true},
      {id: 5, owner: {id: 4, name: 'Provider'}, timeframe: 'M15', copying: true},
    ]} : path.startsWith('/v1/charts/') ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape: 'hline', points: [[1, 10]], text: path === '/v1/charts/3' ? 'Gold' : 'Other market'}]} : {scripts: []}
  )));
  vi.stubGlobal('fetch', fetch);
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await screen.findByText('Provider · Gold');
  expect(screen.queryAllByText('Provider · Other market')).toHaveLength(0);
  expect(fetch.mock.calls.map(call => call[0])).not.toContain('/v1/charts/4');
  expect(fetch.mock.calls.map(call => call[0])).not.toContain('/v1/charts/5');
});

it('filters individual markup timeframes while retaining unrestricted and case-insensitive matches', async () => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  vi.stubGlobal('fetch', vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: [{id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true}]}
      : path === '/v1/charts/3' ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [
        {shape: 'hline', points: [[1, 10]], text: 'All frames', timeframe: ''},
        {shape: 'hline', points: [[1, 11]], text: 'Wrong frame', timeframe: 'H1'},
        {shape: 'hline', points: [[1, 12]], text: 'Matching frame', timeframe: 'm15'},
      ]} : {scripts: []}
  ))));
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  await screen.findByText('Provider · All frames');
  expect(screen.getByText('Provider · Matching frame')).toBeTruthy();
  expect(screen.queryByText('Provider · Wrong frame')).toBeNull();
});

it.each(['hline', 'rect'])('preserves provider attribution and estimated provenance for %s markup', async shape => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  vi.stubGlobal('fetch', vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: [{id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true}]}
      : path === '/v1/charts/3' ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape, points: shape === 'rect' ? [[1, 10], [2, 11]] : [[1, 10]], text: 'Demand', estimated: true, width: 3}]} : {scripts: []}
  ))));
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  const label = await screen.findByText('Provider · Demand · Estimated');
  expect(label.previousElementSibling?.getAttribute('stroke-width')).toBe('3');
});

it.each([
  {points: [[1, 10], [2, 11]], endX: '100', endY: '109'},
  {points: [[2, 11], [1, 10]], endX: '1', endY: '10'},
  {points: [[2, 11], [2, 10]], endX: '2', endY: '10'},
])('renders provider rays with native endpoint behavior: $points', async ({points, endX, endY}) => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  vi.stubGlobal('fetch', vi.fn(async (path: string) => new Response(JSON.stringify(
    path.startsWith('/v1/charts?') ? {charts: [{id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15', copying: true}]}
      : path === '/v1/charts/3' ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape: 'ray', points, text: 'Ray'}]} : {scripts: []}
  ))));
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} plotWidth={100} x={t => t} y={p => p} report={vi.fn()} /></svg>);
  const label = await screen.findByText('Provider · Ray');
  const line = label.previousElementSibling;
  expect(line?.getAttribute('x2')).toBe(endX);
  expect(line?.getAttribute('y2')).toBe(endY);
});

it.each(["access revoked", "copy stopped"])("removes copied drawings when %s even if scripts fail", async (change) => {
  const interval = vi.spyOn(globalThis, "setInterval");
  const hub = new Hub("test");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
  let changed = false;
  vi.stubGlobal("fetch", vi.fn(async (path: string) => {
    if (path.startsWith("/v1/charts?")) {
      if (changed && change === "access revoked")
        return new Response(JSON.stringify({error: "forbidden"}), {status: 403});
      return new Response(JSON.stringify({charts: changed ? [] : [{id: 3, owner: {id: 4, name: "Provider"}, symbol: "XAUUSD", timeframe: "M15", copying: true}]}));
    }
    if (path === "/v1/charts/3")
      return new Response(JSON.stringify({ chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true, drawings: [{shape: "hline", points: [[1, 10]], text: "Shared level"}]}));
    if (changed) return new Response(JSON.stringify({error: "unavailable"}), {status: 503});
    return new Response(JSON.stringify({scripts: []}));
  }));
  const report = vi.fn();
  render(<svg><CloudLayers api={new Trading(hub)} symbol="XAUUSD" tf="M15"
    bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]}
    x={(t) => t} y={(p) => p} report={report} /></svg>);
  await screen.findByText("Provider · Shared level");
  changed = true;
  const refresh = interval.mock.calls[0]?.[0];
  expect(typeof refresh).toBe("function");
  if (typeof refresh === "function") refresh();
  await waitFor(() => expect(screen.queryByText("Provider · Shared level")).toBeNull());
  await waitFor(() => expect(report).toHaveBeenCalled());
});
it("renders copied provider markup and installed script output without broker commands", async () => {
  vi.mocked(evaluateChartScript).mockResolvedValue(JSON.stringify({
    plots: [{title: 'Moving average', colour: '#ffffff', width: 1, points: [[1, 10], [2, 11]]}],
    drawings: [], inputs: [], log: [], error: null, operations: 2,
  }));
  const hub = new Hub("test");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
  const fetch = vi.fn().mockImplementation(async (path: string) => {
    const body = path.startsWith("/v1/charts?")
      ? {
          charts: [
            {
              id: 3,
              owner: { id: 4, name: "Provider" },
              symbol: "XAUUSD",
              timeframe: "M15",
              copying: true,
            },
          ],
        }
      : path === "/v1/charts/3"
        ? { chart: {id: 3, owner: {id: 4, name: 'Provider'}, symbol: 'XAUUSD', timeframe: 'M15'}, copying: true,
            drawings: [
              {
                shape: "hline",
                points: [[1, 10]],
                text: "Gold level",
                colour: "#fff",
                width: 1,
              },
            ],
          }
        : path.startsWith("/v1/scripts?")
          ? { scripts: [{ id: 5 }] }
          : path === "/v1/scripts/5"
            ? { source: "plot(close);", install: { period: 20 } }
            : {
                error: null,
                plots: [
                  {
                    title: "Moving average",
                    colour: "#fff",
                    width: 1,
                    points: [
                      [1, 10],
                      [2, 11],
                    ],
                  },
                ],
                drawings: [],
              };
    return new Response(JSON.stringify(body), { status: 200 });
  });
  vi.stubGlobal("fetch", fetch);
  render(
    <svg>
      <CloudLayers
        api={new Trading(hub)}
        symbol="XAUUSD"
        tf="M15"
        bars={[{ time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1 }]}
        x={(t) => t}
        y={(p) => p}
        report={vi.fn()}
      />
    </svg>,
  );
  await screen.findByText("Provider · Gold level");
  await waitFor(() => expect(screen.getByText("Moving average")).toBeTruthy());
  const paths = fetch.mock.calls.map((c) => c[0]);
  expect(paths.some(path => String(path).includes("/core/"))).toBe(false);
  expect(
    paths.some(
      (p) =>
        String(p).includes("/mutate") || String(p).includes("/trade-action"),
    ),
  ).toBe(false);
  expect(JSON.parse(vi.mocked(evaluateChartScript).mock.calls[0]![0])).toMatchObject({
    source: "plot(close);",
    inputs: { period: 20 },
    symbol: "XAUUSD",
    tf: "M15",
  });
});

it.each([null, {enabled: false, offset: 0, period: 23, inputs: 9}])('uses the exact installed input map and skips a removed installation: %j', async install => {
  const hub = new Hub('test');
  vi.spyOn(hub.session, 'accessToken').mockResolvedValue('member-token');
  const api = new Trading(hub);
  vi.spyOn(api, 'watchMarkups').mockReturnValue(() => {});
  const serverRunner = vi.spyOn(api, 'core');
  const runner = vi.mocked(evaluateChartScript);
  const details = vi.spyOn(api, 'member').mockImplementation(async path => {
    if (path.startsWith('/v1/scripts?')) return {scripts: [{id: 5}]} as never;
    if (path === '/v1/scripts/5') return {source: 'plot(close);', install} as never;
    return {charts: []} as never;
  });
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={vi.fn()}/></svg>);
  await waitFor(() => expect(details).toHaveBeenCalledWith('/v1/scripts/5', expect.any(Function)));
  if (install === null) {
    await act(async () => {});
    expect(runner).not.toHaveBeenCalled();
  } else {
    await waitFor(() => expect(runner).toHaveBeenCalledTimes(1));
    expect(JSON.parse(runner.mock.calls[0]![0])).toMatchObject({inputs: install});
  }
  expect(serverRunner).not.toHaveBeenCalled();
});

it('terminates the local script job when its chart loses foreground ownership', async () => {
  const hub = new Hub('test');
  const api = new Trading(hub);
  vi.spyOn(api, 'watchMarkups').mockReturnValue(() => {});
  vi.spyOn(api, 'member').mockImplementation(async path => (
    path.startsWith('/v1/scripts?') ? {scripts: [{id: 5}]}
      : path === '/v1/scripts/5' ? {source: 'plot(close);', install: {}} : {charts: []}
  ) as never);
  let signal: AbortSignal | undefined;
  vi.mocked(evaluateChartScript).mockImplementation((_raw, options) => new Promise((_resolve, reject) => {
    signal = options?.signal;
    signal?.addEventListener('abort', () => reject(new Error('cancelled')), {once: true});
  }));
  const report = vi.fn();
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time: 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={report}/></svg>);
  await waitFor(() => expect(signal).toBeDefined());
  expect(signal!.aborted).toBe(false);
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  await act(async () => {document.dispatchEvent(new Event('visibilitychange'));});
  expect(signal!.aborted).toBe(true);
  expect(report).not.toHaveBeenCalled();
});

it('refuses unsafe candle coordinates before sending a local script job', async () => {
  const hub = new Hub('test');
  const api = new Trading(hub);
  vi.spyOn(api, 'watchMarkups').mockReturnValue(() => {});
  vi.spyOn(api, 'member').mockImplementation(async path => (
    path.startsWith('/v1/scripts?') ? {scripts: [{id: 5}]}
      : path === '/v1/scripts/5' ? {source: 'plot(close);', install: {}} : {charts: []}
  ) as never);
  const report = vi.fn();
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time: Number.MAX_SAFE_INTEGER + 1, open: 10, high: 11, low: 9, close: 10, volume: 1}]} x={t => t} y={p => p} report={report}/></svg>);
  await waitFor(() => expect(report).toHaveBeenCalledWith(expect.objectContaining({message: 'The chart candles contain times outside exact browser coordinates.'})));
  expect(evaluateChartScript).not.toHaveBeenCalled();
});

it('aborts an old member script job on sign-in replacement without retaining its output', async () => {
  const hub=new Hub('test');
  hub.session.accept({access_token:'old-token',access_expires_in:900,refresh_token:'old-refresh',refresh_expires_in:86400,user:{id:1,tenant_id:'test',email:'member@example.invalid',name:'Member',role:'customer',provider:false, must_change_password: false}});
  const api=new Trading(hub),owner=api.memberContext;
  vi.spyOn(api,'watchMarkups').mockReturnValue(()=>{});
  vi.spyOn(api,'member').mockImplementation(async path=>(
    path.startsWith('/v1/scripts?')?{scripts:api.memberContext===owner?[{id:5}]:[]}:
    path==='/v1/scripts/5'?{source:'plot(close);',install:{}}:{charts:[]}
  ) as never);
  let signal:AbortSignal|undefined;
  let finish:((output:string)=>void)|undefined;
  vi.mocked(evaluateChartScript).mockImplementation((_raw,options)=>new Promise(resolve=>{signal=options?.signal;finish=resolve;}));
  const report=vi.fn();
  render(<svg><CloudLayers api={api} symbol="XAUUSD" tf="M15" bars={[{time:1,open:10,high:11,low:9,close:10,volume:1}]} x={t=>t} y={p=>p} report={report}/></svg>);
  await waitFor(()=>expect(signal).toBeDefined());
  await act(async()=>{
    hub.session.forget();
    expect(signal?.aborted).toBe(true);
    finish?.(JSON.stringify({plots:[{title:'Old private plot',colour:'#ffffff',width:1,points:[[1,10]]}],drawings:[],inputs:[],log:[],error:null,operations:1}));
  });
  expect(screen.queryByText('Old private plot')).toBeNull();
  expect(report).not.toHaveBeenCalled();
  expect(evaluateChartScript).toHaveBeenCalledTimes(1);
});
