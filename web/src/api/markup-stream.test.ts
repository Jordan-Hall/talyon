import {afterEach, expect, it, vi} from 'vitest';
import {watchMarkupStream} from './markup-stream';
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it('reconnects after reauth using newly retrieved credentials', async () => {
  vi.useFakeTimers();
  const token = vi.fn<() => Promise<string>>().mockResolvedValueOnce('old-token').mockResolvedValueOnce('new-token');
  const fetch = vi.fn().mockResolvedValueOnce(new Response('data: {"type":"reauth"}\n\n', {headers: {'Content-Type': 'text/event-stream'}}))
    .mockResolvedValueOnce(new Response('', {headers: {'Content-Type': 'text/event-stream'}}));
  vi.stubGlobal('fetch', fetch);
  const changed = vi.fn();
  const stop = watchMarkupStream(token, changed);
  try {
    await vi.advanceTimersByTimeAsync(0);
    expect(changed).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1000);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(fetch.mock.calls[1]).toEqual(['/v1/stream/sse', expect.objectContaining({headers: {Accept: 'text/event-stream', Authorization: 'Bearer new-token'}})]);
  } finally { stop(); }
});

it('backs off unavailable connections, retrieves a token for each attempt and cancels retries on stop', async () => {
  vi.useFakeTimers();
  const token = vi.fn(async () => 'token');
  const fetch = vi.fn(async () => new Response('', {status: 503}));
  vi.stubGlobal('fetch', fetch);
  const stop = watchMarkupStream(token, vi.fn());
  try {
    await vi.advanceTimersByTimeAsync(0);
    expect(fetch).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(999);
    expect(fetch).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(fetch).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1999);
    expect(fetch).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(fetch).toHaveBeenCalledTimes(3);
    expect(token).toHaveBeenCalledTimes(3);
    stop();
    await vi.advanceTimersByTimeAsync(60000);
    expect(fetch).toHaveBeenCalledTimes(3);
  } finally { stop(); }
});

it('stopping inside a notification prevents later frames in the same chunk from notifying', async () => {
  let feed: ReadableStreamDefaultController<Uint8Array> | undefined;
  const body = new ReadableStream<Uint8Array>({start(controller) { feed = controller; }});
  const fetch = vi.fn(async () => new Response(body, {headers: {'Content-Type': 'text/event-stream'}}));
  vi.stubGlobal('fetch', fetch);
  let stop = () => {};
  const changed = vi.fn(() => stop());
  stop = watchMarkupStream(async () => 'token', changed);
  try {
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledOnce());
    feed?.enqueue(new TextEncoder().encode('data: {"type":"markup"}\n\ndata: {"type":"reauth"}\n\n'));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(changed).toHaveBeenCalledOnce();
  } finally { stop(); }
});

it('authenticates using a header and decodes split UTF-8 SSE frames without treating signals as markup', async () => {
  let feed: ReadableStreamDefaultController<Uint8Array> | undefined;
  const body = new ReadableStream<Uint8Array>({start(controller) { feed = controller; }});
  const fetch = vi.fn(async () => new Response(body, {headers: {'Content-Type': 'text/event-stream'}}));
  vi.stubGlobal('fetch', fetch);
  const changed = vi.fn();
  const stop = watchMarkupStream(async () => 'secret-token', changed);
  try {
    await vi.waitFor(() => expect(fetch).toHaveBeenCalledOnce());
    expect(fetch.mock.calls[0]).toEqual(['/v1/stream/sse', expect.objectContaining({headers: {Accept: 'text/event-stream', Authorization: 'Bearer secret-token'}, credentials: 'same-origin'})]);
    const encoded = new TextEncoder().encode('event: chart\r\ndata: {"type":"markup","text":"金"}\r\n\r\nevent: signal\ndata: {"type":"signal"}\n\n');
    const split = encoded.indexOf(0xe9) + 1;
    feed?.enqueue(encoded.slice(0, split));
    expect(changed).not.toHaveBeenCalled();
    feed?.enqueue(encoded.slice(split));
    await vi.waitFor(() => expect(changed).toHaveBeenCalledOnce());
    stop();
    feed?.enqueue(new TextEncoder().encode('data: {"type":"chart_gone"}\n\n'));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(changed).toHaveBeenCalledOnce();
  } finally { stop(); }
});

it('does not start a connection when stopped during token retrieval', async () => {
  let deliver: ((token: string) => void) | undefined;
  const token = new Promise<string>(resolve => { deliver = resolve; });
  const fetch = vi.fn(); vi.stubGlobal('fetch', fetch);
  const stop = watchMarkupStream(() => token, vi.fn());
  stop(); deliver?.('token');
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(fetch).not.toHaveBeenCalled();
});
