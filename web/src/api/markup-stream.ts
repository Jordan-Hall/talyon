import type {Hub} from './hub';
import {hubPath} from './hub-origin';

export function watchHubMarkups(hub: Hub, changed: () => void): () => void {
  let stop = watchMarkupStream(() => hub.session.accessToken(), changed);
  const unsubscribe = hub.session.subscribe(() => {
    stop(); changed();
    stop = watchMarkupStream(() => hub.session.accessToken(), changed);
  });
  return () => { unsubscribe(); stop(); };
}

/** Live frames invalidate snapshots; authenticated HTTP reads remain authoritative. */
const MARKUP_FRAMES: readonly string[] = ['hello', 'chart', 'markup', 'markup_deleted', 'chart_gone'];

export function watchMarkupStream(token: () => Promise<string>, changed: () => void, frames = MARKUP_FRAMES): () => void {
  const controller = new AbortController();
  let retry: ReturnType<typeof setTimeout> | undefined;
  let delay = 1000;
  const connect = async () => {
    let reader: ReadableStreamDefaultReader<Uint8Array> | undefined;
    try {
      const access = await token();
      if (controller.signal.aborted) return;
      const response = await fetch(hubPath('/v1/stream/sse'), {
        headers: {Accept: 'text/event-stream', Authorization: `Bearer ${access}`},
        credentials: 'same-origin', cache: 'no-store', signal: controller.signal,
      });
      if (!response.ok || !response.headers.get('content-type')?.startsWith('text/event-stream') || !response.body) throw new Error('Live chart stream unavailable');
      reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';
      while (!controller.signal.aborted) {
        const chunk = await reader.read();
        if (controller.signal.aborted) break;
        if (chunk.done) break;
        buffer += decoder.decode(chunk.value, {stream: true});
        if (buffer.length > 1024 * 1024) throw new Error('Live chart frame exceeds the supported size');
        let separator: RegExpExecArray | null;
        while (!controller.signal.aborted && (separator = /\r?\n\r?\n/.exec(buffer)) !== null) {
          const frame = buffer.slice(0, separator.index);
          buffer = buffer.slice(separator.index + separator[0].length);
          const data = frame.split(/\r?\n/).filter(line => line.startsWith('data:')).map(line => line.slice(5).replace(/^ /, '')).join('\n');
          if (!data) continue;
          const value: unknown = JSON.parse(data);
          if (typeof value !== 'object' || value === null || !('type' in value)) continue;
          if (value.type === 'reauth') { changed(); return; }
          if (typeof value.type === 'string' && frames.includes(value.type)) {
            delay = 1000;
            if (!controller.signal.aborted) changed();
          }
        }
      }
    } catch {
      // Snapshot polling continues when the stream is unavailable.
    } finally {
      if (reader) { try { await reader.cancel(); } catch { /* Connection already closed. */ } reader.releaseLock(); }
      if (!controller.signal.aborted) {
        retry = setTimeout(() => { void connect(); }, delay);
        delay = Math.min(delay * 2, 30000);
      }
    }
  };
  void connect();
  return () => { controller.abort(); if (retry !== undefined) clearTimeout(retry); };
}
