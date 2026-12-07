// Prices around the live quote, and where this account's trades sit. Broker
// feeds carry no order-book sizes, so none are shown.

import { useMemo } from "react";
import { buildPriceLadder, chooseClusterStep } from "./orderflow-calc";
import type { Bar } from "../api/types";
import type { LiveChartTrade } from "./UnifiedChart";

interface PriceLadderProps {
  symbol: string;
  bars: Bar[];
  liveQuote?: { bid: number; ask: number } | null | undefined;
  liveTrades?: LiveChartTrade[] | undefined;
  onClose: () => void;
}

export function PriceLadder({ symbol, bars, liveQuote, liveTrades = [], onClose }: PriceLadderProps) {
  const step = useMemo(() => chooseClusterStep(bars, 6), [bars]);
  const bid = liveQuote?.bid ?? 0;
  const ask = liveQuote?.ask ?? 0;
  const rows = useMemo(() => buildPriceLadder(bid, ask, step, 9), [bid, ask, step]);
  const decimals = bid >= 1000 ? 2 : bid >= 10 ? 3 : 5;
  const marks = (price: number) =>
    liveTrades.flatMap((t) => {
      const near = (x: number) => x > 0 && Math.abs(x - price) <= step / 2;
      return [near(t.entry) && "Entry", near(t.sl) && "Stop", near(t.tp) && "Target"].filter(Boolean);
    });

  return (
    <aside className="uc-dom-dock" aria-label={`${symbol} price ladder`}>
      <div className="uc-dom-head">
        <strong>Price ladder, {symbol}</strong>
        <button type="button" className="uc-btn" onClick={onClose} aria-label="Close price ladder">
          ✕
        </button>
      </div>
      {rows.length === 0 ? (
        <p className="uc-dom-foot">Waiting for a live price.</p>
      ) : (
        <div className="uc-dom-rows">
          {rows.map((r) => {
            const trade = marks(r.price);
            return (
              <div
                key={r.price}
                className={`uc-dom-row${r.bid ? " is-best-bid" : ""}${r.ask ? " is-best-ask" : ""}${trade.length ? " has-trade" : ""}`}
              >
                <span className="uc-dom-px">{r.price.toFixed(decimals)}</span>
                <span>{[r.bid && "Bid", r.ask && "Ask", ...new Set(trade)].filter(Boolean).join(", ")}</span>
              </div>
            );
          })}
        </div>
      )}
    </aside>
  );
}
