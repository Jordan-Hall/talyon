/** Runs `tick` every `ms`, in background tabs too where the browser allows it. Returns the stop. */
export function steadyTimer(ms: number, tick: () => void): () => void {
  let worker: Worker | undefined, fallback: ReturnType<typeof setInterval> | undefined, stopped = false;
  const plain = () => { if (!stopped) fallback ??= setInterval(tick, ms); };
  try {
    worker = new Worker(new URL('./keepalive.worker.ts', import.meta.url), { type: 'module' });
    worker.onmessage = () => { if (!stopped) tick(); };
    worker.onerror = () => { worker?.terminate(); worker = undefined; plain(); };
    worker.postMessage(ms);
  } catch { plain(); }
  return () => { stopped = true; clearInterval(fallback); worker?.terminate(); worker = undefined; };
}
