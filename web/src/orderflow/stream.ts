// Live order flow from the hub's stream (docs/ORDERFLOW.md, "Hub interface").
//
// Over the WebSocket `/v1/stream` the client sends `orderflow_subscribe`
// after every (re)connect and `orderflow_unsubscribe` when it stops. Over SSE
// the subscription is in the query (`?orderflow=BTCUSD&venues=…`) and frames
// come as event `orderflow`. Order-flow frames are lossy and never a resume
// point, so a reconnect simply subscribes again and the backlog refills.
//
// The hub reads the bearer token only from the Authorization header, which a
// browser cannot put on a WebSocket, so the browser goes straight to SSE
// (fetch, with the header), like the chart markup stream. The socket path is
// for hosts that can set the header; given one, it falls back to SSE if its
// first socket never opens.

import { hubPath } from "../api/hub-origin";
import { decodeMessage, type Kind, type Message, type RefusalReason } from "./frames";

export interface Subscription {
  sym: string;
  venues: readonly number[];
  kinds: readonly Kind[];
  /** Seconds of backlog, at most 3600. */
  back_s: number;
}

export function subscribeMessage(s: Subscription): { type: "orderflow_subscribe"; sym: string; venues: number[]; kinds: Kind[]; back_s: number } {
  return {
    type: "orderflow_subscribe",
    sym: s.sym,
    venues: [...s.venues],
    kinds: [...s.kinds],
    back_s: Math.max(0, Math.min(3600, Math.round(s.back_s))),
  };
}

export const UNSUBSCRIBE = { type: "orderflow_unsubscribe" } as const;

export function ssePath(s: Subscription): string {
  const m = subscribeMessage(s);
  return `/v1/stream/sse?orderflow=${encodeURIComponent(m.sym)}&venues=${m.venues.join(",")}&kinds=${m.kinds.join(",")}&back_s=${m.back_s}${typeof DecompressionStream === "undefined" ? "" : "&z=1"}`;
}

export type StreamState =
  | { kind: "connecting" }
  | { kind: "open"; via: "socket" | "events" }
  | { kind: "retrying"; inMs: number }
  | { kind: "refused"; reason: RefusalReason }
  | { kind: "stopped" };

export interface StreamSink {
  message(m: Message): void;
  state(s: StreamState): void;
  /** A frame that failed its checks was dropped. */
  broken?(): void;
}

export interface Timers {
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const realTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

export interface Stream {
  /** Change what is subscribed (venues, kinds, backlog) without reconnecting. */
  update(s: Subscription): void;
  stop(): void;
}

/** An `orderflow_z` event's frames, one JSON text each: base64, raw deflate, a line per frame. */
export async function inflateFrames(data: string): Promise<string[]> {
  const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
  const body = new Response(bytes).body;
  if (!body) return [];
  const text = await new Response(body.pipeThrough(new DecompressionStream("deflate-raw"))).text();
  return text.split("\n").filter((l) => l !== "");
}

/** Retry later for a server that is not running order flow; give up on the rest. */
function retryAfterRefusal(reason: RefusalReason): number | null {
  return reason === "not_running" ? 30_000 : null;
}

function handleText(data: string, sink: StreamSink, onRefused: (r: RefusalReason) => void): "reauth" | void {
  let value: unknown;
  try { value = JSON.parse(data); } catch { sink.broken?.(); return; }
  if (typeof value === "object" && value !== null && (value as { type?: unknown }).type === "reauth") return "reauth";
  let m: Message | null;
  try { m = decodeMessage(value); } catch { sink.broken?.(); return; }
  if (!m) return;
  if (m.type === "orderflow_refused") onRefused(m.reason);
  sink.message(m);
}

// ---- WebSocket ------------------------------------------------------------

export interface SocketLike {
  readonly readyState: number;
  send(data: string): void;
  close(): void;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
}

const OPEN = 1;

/**
 * Order flow over the hub WebSocket. `open` makes a socket for the stream URL.
 * `unusable` is called when the very first socket closes without opening
 * (the browser could not authenticate it); the caller then uses SSE.
 */
export function socketStream(open: () => SocketLike, first: Subscription, sink: StreamSink, unusable: () => void, timers: Timers = realTimers): Stream {
  let sub = first;
  let socket: SocketLike | null = null;
  let stopped = false;
  let everOpened = false;
  let delay = 1000;
  let retry: unknown;
  const send = (m: object) => { if (socket && socket.readyState === OPEN) socket.send(JSON.stringify(m)); };
  const schedule = (ms: number) => {
    sink.state({ kind: "retrying", inMs: ms });
    retry = timers.set(() => { retry = undefined; connect(); }, ms);
  };
  const connect = () => {
    if (stopped) return;
    sink.state({ kind: "connecting" });
    let s: SocketLike;
    try { s = open(); } catch { if (!everOpened) { stopped = true; unusable(); } else schedule(delay); return; }
    socket = s;
    let refusedFor: number | null | undefined;
    s.onopen = () => {
      everOpened = true;
      delay = 1000;
      send(subscribeMessage(sub));
      sink.state({ kind: "open", via: "socket" });
    };
    s.onmessage = (ev) => {
      if (typeof ev.data !== "string") return;
      const r = handleText(ev.data, sink, (reason) => {
        refusedFor = retryAfterRefusal(reason);
        sink.state({ kind: "refused", reason });
      });
      if (r === "reauth") s.close();
    };
    s.onerror = () => { /* onclose follows */ };
    s.onclose = () => {
      if (socket === s) socket = null;
      if (stopped) return;
      if (!everOpened) { stopped = true; unusable(); return; }
      if (refusedFor === null) return; // refused for good: stay closed
      schedule(refusedFor ?? delay);
      delay = Math.min(delay * 2, 30_000);
    };
  };
  connect();
  return {
    update(next) {
      sub = next;
      if (socket && socket.readyState === OPEN) { send(UNSUBSCRIBE); send(subscribeMessage(sub)); }
    },
    stop() {
      if (stopped && !socket) return;
      stopped = true;
      if (retry !== undefined) timers.clear(retry);
      if (socket) { send(UNSUBSCRIBE); socket.close(); socket = null; }
      sink.state({ kind: "stopped" });
    },
  };
}

// ---- SSE ------------------------------------------------------------------

/**
 * Order flow over SSE with the bearer header (fetch, like the chart markup
 * stream). Only events named `orderflow` (or unnamed frames whose `type` is
 * order flow) are read.
 */
export function eventStream(token: () => Promise<string>, first: Subscription, sink: StreamSink, timers: Timers = realTimers): Stream {
  let sub = first;
  let controller = new AbortController();
  let stopped = false;
  let delay = 1000;
  let retry: unknown;
  const connect = async (ctl: AbortController) => {
    let reader: ReadableStreamDefaultReader<Uint8Array> | undefined;
    let next: number | null = delay;
    try {
      sink.state({ kind: "connecting" });
      const access = await token();
      if (ctl.signal.aborted) return;
      const response = await fetch(hubPath(ssePath(sub)), {
        headers: { Accept: "text/event-stream", Authorization: `Bearer ${access}` },
        credentials: "same-origin", cache: "no-store", signal: ctl.signal,
      });
      if (!response.ok || !response.headers.get("content-type")?.startsWith("text/event-stream") || !response.body) throw new Error("order flow stream unavailable");
      reader = response.body.getReader();
      sink.state({ kind: "open", via: "events" });
      const decoder = new TextDecoder();
      let buffer = "";
      for (;;) {
        const chunk = await reader.read();
        if (ctl.signal.aborted || chunk.done) break;
        buffer += decoder.decode(chunk.value, { stream: true });
        if (buffer.length > 8 * 1024 * 1024) throw new Error("order flow frame too large");
        let sep: RegExpExecArray | null;
        while (!ctl.signal.aborted && (sep = /\r?\n\r?\n/.exec(buffer)) !== null) {
          const block = buffer.slice(0, sep.index);
          buffer = buffer.slice(sep.index + sep[0].length);
          let event = "message";
          const data: string[] = [];
          for (const line of block.split(/\r?\n/)) {
            if (line.startsWith("event:")) event = line.slice(6).trim();
            else if (line.startsWith("data:")) data.push(line.slice(5).replace(/^ /, ""));
          }
          if (!data.length) continue;
          const text = data.join("\n");
          if (event !== "orderflow" && event !== "orderflow_z" && event !== "message" && event !== "reauth") continue;
          delay = 1000;
          let texts = [text];
          if (event === "orderflow_z") {
            try { texts = await inflateFrames(text); } catch { sink.broken?.(); continue; }
            if (ctl.signal.aborted) return;
          }
          for (const t of texts) {
            const r = handleText(t, sink, (reason) => {
              next = retryAfterRefusal(reason);
              sink.state({ kind: "refused", reason });
            });
            if (r === "reauth") { next = 0; return; }
            if (next === null) return;
          }
        }
      }
    } catch {
      // Retried below.
    } finally {
      if (reader) { try { await reader.cancel(); } catch { /* closed already */ } }
      if (!ctl.signal.aborted && !stopped && next !== null) {
        const wait = next;
        sink.state({ kind: "retrying", inMs: wait });
        retry = timers.set(() => { retry = undefined; void connect(ctl); }, wait);
        if (wait === delay) delay = Math.min(delay * 2, 30_000);
      }
    }
  };
  void connect(controller);
  return {
    update(next) {
      // SSE carries the subscription in its URL: reconnect with the new one.
      sub = next;
      if (stopped) return;
      controller.abort();
      if (retry !== undefined) { timers.clear(retry); retry = undefined; }
      controller = new AbortController();
      void connect(controller);
    },
    stop() {
      if (stopped) return;
      stopped = true;
      controller.abort();
      if (retry !== undefined) timers.clear(retry);
      sink.state({ kind: "stopped" });
    },
  };
}

// ---- choosing ---------------------------------------------------------------

let socketUnusable = false;

/** For tests: forget that the socket failed. */
export function resetTransportChoice(): void { socketUnusable = false; }

/**
 * Open order flow over SSE, or over a socket when the host passes
 * `makeSocket` (one that can carry the bearer header).
 */
export function openOrderflowStream(
  token: () => Promise<string>,
  sub: Subscription,
  sink: StreamSink,
  makeSocket: (() => SocketLike) | null = null,
  timers: Timers = realTimers,
): Stream {
  let current: Stream;
  let latest = sub;
  let stopped = false;
  const toEvents = () => {
    socketUnusable = true;
    if (!stopped) current = eventStream(token, latest, sink, timers);
  };
  current = !socketUnusable && makeSocket ? socketStream(makeSocket, sub, sink, toEvents, timers) : eventStream(token, sub, sink, timers);
  return {
    update(next) { latest = next; current.update(next); },
    stop() { stopped = true; current.stop(); },
  };
}
