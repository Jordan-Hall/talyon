// Price alerts on the broker chart: the member's alert lines, "Add alert
// here" from a long-press (or right-click) on a price, and dragging a line to
// move its alert. The same gestures as the apps' charts.
import { useRef, useState, useSyncExternalStore, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent } from "react";
import type { Trading } from "../api/trading";
import { alertStoreFor, draftAt, levelOf, moved, sameMarket, type Alert } from "./alert-rules";

const LONG_PRESS_MS = 450;
/** How near (in chart units) a press must be to grab an alert line. */
export const GRAB = 8;

/** The price at a height on the chart, the inverse of the chart's `y`. */
export function priceAtY(svgY: number, high: number, range: number): number {
  return high - ((svgY - 20) / 300) * range;
}

/** The alert line nearest a height, within reach. */
export function alertNear(alerts: readonly Alert[], svgY: number, y: (p: number) => number): Alert | null {
  let best: Alert | null = null;
  let gap = GRAB;
  for (const a of alerts) {
    const level = levelOf(a.trigger);
    if (level === null) continue;
    const d = Math.abs(y(level) - svgY);
    if (d <= gap) { gap = d; best = a; }
  }
  return best;
}

export function useChartAlerts({ api, symbol, high, range, y, round, report }: {
  api: Trading; symbol: string; high: number; range: number; y: (p: number) => number;
  round: (p: number) => number; report: (e: unknown) => void;
}) {
  const store = alertStoreFor(api);
  const all = useSyncExternalStore(store.subscribe, store.snapshot, store.snapshot);
  const alerts = all.filter(a => sameMarket(a.symbol, symbol) && levelOf(a.trigger) !== null && (a.status === "watching" || a.status === "paused"));
  const [pending, setPending] = useState<number | null>(null);
  const [drag, setDrag] = useState<{ alert: Alert; price: number } | null>(null);
  const press = useRef<{ timer: number; x: number; y: number } | null>(null);

  function svgY(e: { clientY: number; currentTarget: Element }): number {
    const box = e.currentTarget.getBoundingClientRect();
    return box.height > 0 ? ((e.clientY - box.top) / box.height) * 340 : 0;
  }
  function cancelPress() { if (press.current) { clearTimeout(press.current.timer); press.current = null; } }

  const handlers = {
    onPointerDown(e: ReactPointerEvent<SVGSVGElement>) {
      const at = svgY(e);
      const hit = alertNear(alerts, at, y);
      if (hit) {
        e.currentTarget.setPointerCapture?.(e.pointerId);
        setDrag({ alert: hit, price: levelOf(hit.trigger)! });
        return;
      }
      cancelPress();
      const timer = window.setTimeout(() => { setPending(round(priceAtY(at, high, range))); press.current = null; }, LONG_PRESS_MS);
      press.current = { timer, x: e.clientX, y: e.clientY };
    },
    onPointerMove(e: ReactPointerEvent<SVGSVGElement>) {
      if (drag) { setDrag({ ...drag, price: round(priceAtY(svgY(e), high, range)) }); return; }
      if (press.current && Math.hypot(e.clientX - press.current.x, e.clientY - press.current.y) > 6) cancelPress();
    },
    onPointerUp() {
      cancelPress();
      if (!drag) return;
      const { alert, price } = drag;
      setDrag(null);
      if (price > 0 && price !== levelOf(alert.trigger)) void store.save(moved(alert, price), alert.id).catch(report);
    },
    onPointerCancel() { cancelPress(); setDrag(null); },
    onContextMenu(e: ReactMouseEvent<SVGSVGElement>) {
      e.preventDefault();
      setPending(round(priceAtY(svgY(e), high, range)));
    },
  };

  const lines = alerts.map(a => {
    const level = drag?.alert.id === a.id ? drag.price : levelOf(a.trigger)!;
    return { id: a.id, level, paused: a.status === "paused" };
  });

  async function addHere() {
    if (pending === null) return;
    const price = pending;
    setPending(null);
    try { await store.save(draftAt(symbol, price)); } catch (e) { report(e); }
  }
  return { lines, handlers, pending, addHere, dismiss: () => setPending(null), dragging: drag !== null };
}
