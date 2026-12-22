// "Make your mistakes in here": an example gold chart with the ending covered.
// Show one candle at a time and trade it with pretend money.

import { useState } from "react";
import { Candles, dollars, yOf, type Candle, type Side } from "./candles";

const START = 22;
const bars: Candle[] = [];
for (let i = 0, price = 4486; i < 44; i++) {
  const drift = i < 14 ? 0.5 : i < 22 ? -0.35 : i < 27 ? 1.1 : i < 36 ? -1.7 : 0.9;
  const open = price;
  price += drift + Math.sin(i * 1.9) * 1.5;
  const wick = 0.5 + Math.abs(Math.sin(i * 5.1)) * 1.1;
  bars.push([open, Math.max(open, price) + wick, Math.min(open, price) - wick, price]);
}
const LO = Math.min(...bars.map((b) => b[2])) - 2;
const HI = Math.max(...bars.map((b) => b[1])) + 2;
const SLOTS = bars.length + 2;

export function ReplayDemo() {
  const [shown, setShown] = useState(START);
  const [trade, setTrade] = useState<{ side: Side; entry: number; from: number } | null>(null);
  const [done, setDone] = useState<number[]>([]);
  const last = bars[shown - 1]![3];
  const ended = shown >= bars.length;
  const profit = trade ? trade.side * (last - trade.entry) * 10 : 0;
  const total = done.reduce((a, b) => a + b, 0) + profit;
  const open = (side: Side) => setTrade({ side, entry: last, from: shown });
  const next = () => {
    if (!ended) return setShown(shown + 1);
    setShown(START);
    setTrade(null);
    setDone([]);
  };
  const say = trade
    ? `${trade.side > 0 ? "▲ You bought" : "▼ You sold"} at ${trade.entry.toFixed(2)}. Right now it’s ${dollars(profit, true)}.`
    : ended
      ? done.length
        ? `Finished on ${dollars(total, true)}. Would you have taken the same trades knowing nobody was watching?`
        : "You watched the whole thing and kept your money. That counts as a decision too."
      : done.length
        ? `That one closed at ${dollars(done.at(-1)!, true)}. Carry on.`
        : "What happens next? Buy, sell, or wait for another candle.";

  return (
    <div className="st-night st-replay">
      <div className="st-bar">
        <span>Gold, 15 minute candles, example prices</span>
        <span>
          Pretend money <strong>{dollars(total, true)}</strong>
        </span>
      </div>
      <div className="st-chart">
        <Candles bars={bars.slice(0, shown)} slots={SLOTS} lo={LO} hi={HI} label="Example gold chart with the later candles covered">
          {trade && <path className="entry" d={`M${(trade.from / SLOTS) * 100} ${yOf(trade.entry, LO, HI)}H${(shown / SLOTS) * 100}`} />}
        </Candles>
        <div className="st-cover" style={{ left: `${(shown / SLOTS) * 100 + 0.6}%` }}>
          <span className="st-hand">{bars.length - shown > 9 && "no peeking"}</span>
        </div>
      </div>
      <div className="st-deck">
        <div>
          {trade ? (
            <button
              type="button"
              className="st-dbtn is-light"
              onClick={() => {
                setDone([...done, profit]);
                setTrade(null);
              }}
            >
              Close the trade
            </button>
          ) : (
            !ended && (
              <>
                <button type="button" className="st-side-trade" data-side="sell" onClick={() => open(-1)}>
                  ▼ Sell
                </button>
                <button type="button" className="st-side-trade" onClick={() => open(1)}>
                  ▲ Buy
                </button>
              </>
            )
          )}
          <button type="button" className="st-dbtn" onClick={next}>
            {ended ? "Cover it up again" : "Show the next candle"}
          </button>
        </div>
        <p className="st-p" aria-live="polite">
          {say}
        </p>
      </div>
    </div>
  );
}
