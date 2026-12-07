import {afterEach, expect, it, vi} from 'vitest';
import {Hub} from './hub';
import {Markup} from './markup';

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });

it('refuses all chart mutations without a valid reviewed version before sending', async () => {
  const fetcher = vi.fn(); vi.stubGlobal('fetch', fetcher);
  const api = client();
  const body = {shape: 'hline' as const, points: [[1790784000, 2300]] as [number, number][], text: 'Level', colour: '#abcdef', width: 2, alert: true, timeframe: 'M15'};
  for (const version of [0, -1, 1.5, NaN, Number.MAX_SAFE_INTEGER + 1]) {
    expect(() => api.updateChart(7, {visibility: 'private', live: false, timeframe: 'M15'}, version)).toThrow();
    expect(() => api.deleteChart(7, version)).toThrow();
    await expect(api.drawing(7, 'level', body, version)).rejects.toThrow();
    await expect(api.deleteDrawing(7, 'level', version)).rejects.toThrow();
  }
  expect(fetcher).not.toHaveBeenCalled();
});

function client(): Markup {
  const hub = new Hub('markup-http-test');
  hub.session.accept({access_token: 'test-access', access_expires_in: 900, refresh_token: 'test-refresh', refresh_expires_in: 86400,
    user: {id: 1, tenant_id: 'markup-http-test', email: 'test@example.com', name: 'Test', role: 'customer', provider: false, must_change_password: false}});
  return new Markup(hub);
}

it('binds sharing updates to the captured version and validates the acknowledgement', async () => {
  const api = client();
  const chart = {id: 7, owner: {id: 1, name: 'Test'}, symbol: 'XAUUSD', timeframe: 'M15', visibility: 'followers', live: true, version: 3};
  const fetcher = vi.fn(async (_input: RequestInfo | URL, _options?: RequestInit) => new Response(JSON.stringify({chart}), {status: 200}));
  vi.stubGlobal('fetch', fetcher);
  expect((await api.updateChart(7, {visibility: 'followers', live: true, timeframe: 'M15'}, 2)).chart.version).toBe(3);
  expect(fetcher.mock.calls[0]?.[0]).toBe('/v1/charts/7?expected_version=2');
  for (const patch of [{id: 8}, {version: 2}, {visibility: 'private'}, {live: false}, {timeframe: 'H1'}]) {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({chart: {...chart, ...patch}}), {status: 200})));
    await expect(api.updateChart(7, {visibility: 'followers', live: true, timeframe: 'M15'}, 2)).rejects.toThrow();
  }
});

it('confirms only the requested drawing deletion through the authenticated HTTP path', async () => {
  const fetcher = vi.fn(async (_input: RequestInfo | URL, _options?: RequestInit) => new Response(JSON.stringify({deleted: 'level-1', version: 3}), {status: 200, headers: {'content-type': 'application/json'}}));
  vi.stubGlobal('fetch', fetcher);
  expect(await client().deleteDrawing(7, 'level-1', 2)).toEqual({deleted: 'level-1', version: 3});
  expect(fetcher).toHaveBeenCalledTimes(1);
  const [url, options] = fetcher.mock.calls[0] ?? [];
  expect(url).toBe('/v1/charts/7/drawings/level-1?expected_version=2');
  expect(options).toMatchObject({method: 'DELETE'});
});

it('rejects missing, mismatched or unsafe deletion acknowledgements', async () => {
  const api = client();
  for (const response of [{}, {deleted: 'other', version: 3}, {deleted: 'level', version: 2}, {deleted: 'level', version: -1}, {deleted: 'level', version: 1.5}, {deleted: 'level', version: Number.MAX_SAFE_INTEGER + 1}]) {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify(response), {status: 200})));
    await expect(api.deleteDrawing(7, 'level', 2)).rejects.toThrow();
  }
});

it('does not send deletion requests with invalid chart or drawing identifiers', async () => {
  const fetcher = vi.fn(); vi.stubGlobal('fetch', fetcher);
  const api = client();
  for (const [chart, drawing] of [[0, 'level'], [1.5, 'level'], [7, '../level'], [7, '']] as const) await expect(api.deleteDrawing(chart, drawing, 2)).rejects.toThrow();
  expect(fetcher).not.toHaveBeenCalled();
});

it('confirms drawing saves only when returned geometry and metadata match the write', async () => {
  const api = client();
  const body = {shape: 'hline' as const, points: [[1790784000, 2300]] as [number, number][], text: 'Level', colour: '#abcdef', width: 2, alert: true, timeframe: 'M15'};
  const drawing = {...body, id: 'level', kind: 'alert', estimated: false, colour: '#ABCDEF'};
  vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({drawing, version: 3}), {status: 200})));
  expect((await api.drawing(7, 'level', body, 2)).drawing.id).toBe('level');
  for (const patch of [{id: 'other'}, {text: 'Other'}, {width: 3}, {points: [[1790784000, 2400]]}, {alert: false}, {timeframe: 'H1'}]) {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({drawing: {...drawing, ...patch}, version: 3}), {status: 200})));
    await expect(api.drawing(7, 'level', body, 2)).rejects.toThrow();
  }
  vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', {status: 200})));
  await expect(api.drawing(7, 'level', body, 2)).rejects.toThrow();
});

it('refuses malformed drawing writes before sending HTTP requests', async () => {
  const api = client();
  const fetcher = vi.fn(); vi.stubGlobal('fetch', fetcher);
  const body = {shape: 'hline' as const, points: [[1790784000, 2300]] as [number, number][], text: 'Level', colour: '#abcdef', width: 2, alert: true, timeframe: 'M15'};
  for (const patch of [{points: [[0, 2300]] as [number, number][]}, {points: [[1790784000, 1e9]] as [number, number][]}, {text: 'x'.repeat(201)}, {text: 'Hidden\u202e'}, {colour: 'red'}, {width: 11}, {timeframe: 'H2'}, {shape: 'text' as const, alert: true}]) {
    await expect(api.drawing(7, 'level', {...body, ...patch}, 2)).rejects.toThrow();
  }
  expect(fetcher).not.toHaveBeenCalled();
});
