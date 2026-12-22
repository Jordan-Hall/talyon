// "Put the order where you mean it": an example order whose stop and target can
// be added, dragged or moved with the arrow keys. Neither is there until asked for.

import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { Candles, dollars, losingSeries, yOf } from "./candles";

type Kind = "stop" | "target";
/** Price units shown above and below the order. */
const REACH = 9;
const LIMITS: Record<Kind, [min: number, max: number]> = { stop: [-8, -0.5], target: [0.5, 8] };
const { bars } = losingSeries([], 0, 34);
const ORDER = bars.at(-1)![3] - 1;

export function OrderDemo() {
  const [levels, setLevels] = useState<Record<Kind, number | null>>({ stop: null, target: null });
  const [sent, setSent] = useState(false);
  const panel = useRef<HTMLDivElement>(null);
  const put = (kind: Kind, at: number | null) => {
    const [min, max] = LIMITS[kind];
    setLevels((l) => ({ ...l, [kind]: at === null ? null : Math.round(Math.min(max, Math.max(min, at)) * 10) / 10 }));
    setSent(false);
  };
  const drag = (kind: Kind) => (e: PointerEvent<HTMLButtonElement>) => {
    const box = panel.current?.getBoundingClientRect();
    if (!box?.height || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    put(kind, REACH - ((e.clientY - box.top) / box.height) * REACH * 2);
  };
  const key = (kind: Kind, at: number) => (e: KeyboardEvent) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    put(kind, at + (e.key === "ArrowUp" ? 0.5 : -0.5));
  };
  const top = (at: number) => `${yOf(at, -REACH, REACH)}%`;
  const { stop, target } = levels;
  const say = sent
    ? "On the real chart, this is when your order goes to the broker. Not before."
    : stop === null && target === null
      ? "No stop and no target. We don’t add them for you."
      : "Nothing has been sent yet. Press Apply when you’re happy.";

  return (
    <div className="st-wrap st-pad st-split st-middle">
      <div className="st-stack">
        <h2 className="st-h2">Put the order where you mean it.</h2>
        <p className="st-p st-soft">
          Trade on the chart itself. Press a price to set an order there, add a stop or a target if you want one, then drag
          them until the money looks right.
        </p>
        <p className="st-p st-soft">Try it: add a stop, then drag its handle, or use the up and down keys.</p>
        <div className="st-row">
          <button type="button" className="st-dbtn" onClick={() => put("stop", stop === null ? -4.5 : null)}>
            {stop === null ? "Add a stop" : "Remove the stop"}
          </button>
          <button type="button" className="st-dbtn" onClick={() => put("target", target === null ? 6 : null)}>
            {target === null ? "Add a target" : "Remove the target"}
          </button>
          <button type="button" className="st-dbtn is-light" onClick={() => setSent(true)}>
            Apply
          </button>
        </div>
        <p className="st-p st-say" aria-live="polite">
          {say}
        </p>
      </div>
      <div className="st-order" ref={panel}>
        <Candles bars={bars} slots={48} lo={ORDER - REACH} hi={ORDER + REACH} />
        <div className="st-level" data-kind="entry" style={{ top: top(0) }}>
          <span>▲ Buy at 4,493.60</span>
        </div>
        {(["stop", "target"] as const).map((kind) => {
          const at = levels[kind];
          if (at === null) return null;
          const text = kind === "stop" ? `Stop, lose ${dollars(-at * 10)}` : `Target, make ${dollars(at * 10)}`;
          return (
            <div key={kind} className="st-level" data-kind={kind} style={{ top: top(at) }}>
              <button
                type="button"
                aria-label={`${text}. Drag, or use the up and down keys.`}
                onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
                onPointerMove={drag(kind)}
                onKeyDown={key(kind, at)}
              >
                ↕ {text}
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}
