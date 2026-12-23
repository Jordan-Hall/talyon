// "Go on, try to break it": size an example order and see whether the limit
// lets it through. The sum is the app's own: size times the distance to the stop.

import { useState } from "react";
import { dollars } from "./candles";

const ACCOUNT = 10_000;
const LIMITS = [0.5, 1, 2] as const;
/** The bar's right-hand end, in percent of the account. */
const FULL = 3;

export function LimitDemo() {
  const [limit, setLimit] = useState<number>(1);
  const [lots, setLots] = useState(0.3);
  const [stop, setStop] = useState(410);
  const loss = Math.round(lots * stop * 100) / 100;
  const percent = (loss / ACCOUNT) * 100;
  const over = percent > limit + 1e-9;
  const risk = `${percent.toFixed(2)}%`;
  const at = (v: number) => `${(v / FULL) * 100}%`;
  return (
    <div className="st-panel st-try">
      <div className="st-try-top">
        <span id="limit-label">Never risk more than</span>
        <div className="st-seg" role="group" aria-labelledby="limit-label">
          {LIMITS.map((v) => (
            <button key={v} type="button" aria-pressed={v === limit} onClick={() => setLimit(v)}>
              {v}%
            </button>
          ))}
        </div>
      </div>
      <div className="st-sliders">
        <label className="st-slide">
          <span>
            Trade size, in lots <b>{lots.toFixed(2)}</b>
          </span>
          <input type="range" min={0.05} max={0.6} step={0.01} value={lots} onChange={(e) => setLots(+e.target.value)} />
        </label>
        <label className="st-slide">
          <span>
            Distance to your stop <b>${stop.toLocaleString("en-GB")}</b>
          </span>
          <input type="range" min={100} max={1000} step={10} value={stop} onChange={(e) => setStop(+e.target.value)} />
        </label>
      </div>
      <div>
        <p className="st-figure">
          <strong className={over ? "is-bad" : "is-good"}>{risk}</strong>
          <span>You would lose {dollars(loss)} if the stop is hit</span>
        </p>
        <div className="st-gauge" aria-hidden="true">
          <div style={{ width: at(Math.min(percent, limit)) }} />
          <div className="over" style={{ left: at(limit), width: at(Math.max(0, Math.min(percent, FULL) - limit)) }} />
          <div className="limit" style={{ left: at(limit) }} />
        </div>
      </div>
      <p className="st-verdict" aria-live="polite">
        {over ? (
          <>
            <strong className="is-bad">Not placed.</strong> This trade risks {risk} of the account; your limit is {limit}%.
          </>
        ) : (
          <>
            <strong className="is-good">Within your limit.</strong> This one can go to your broker.
          </>
        )}
      </p>
    </div>
  );
}
