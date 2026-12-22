// The home page demo: pick a rule, place trades that always lose, and watch the
// rule refuse the next one. Example prices, and nothing leaves the page.

import { useEffect, useRef, useState } from "react";
import { Candles, dollars, losingSeries, yOf, type Side } from "./candles";

interface Rule {
  hand: string;
  /** Trades that go through before the rule refuses one. */
  allowed: number;
  /** Minutes past midnight when the demo opens. */
  start: number;
  move: number;
  stop: boolean;
  why: string;
  after: string;
}
const RULES: Rule[] = [
  {
    hand: "2 losses in a row = DONE",
    allowed: 2,
    start: 580,
    move: 8.4,
    stop: false,
    why: "That was 2 losses in a row, so trading is stopped for the day. You wrote that rule.",
    after: "Two in a row. You want it back, don’t you? Press again.",
  },
  {
    hand: "NOT near the news!!",
    allowed: 1,
    start: 750,
    move: 6.2,
    stop: false,
    why: "US inflation figures are out in 25 min. You wrote: no entries within 30 min of big news.",
    after: "It’s 13:05 and big news lands at 13:30. Press again.",
  },
  {
    hand: "1% a trade. MAX.",
    allowed: 1,
    start: 605,
    move: 10,
    stop: true,
    why: "You doubled your size to win it back. This trade would risk 2.02% of the account and your limit is 1%.",
    after: "Stopped out for 1%. Press again and we’ll double your size, like people do.",
  },
];
const MARKETS = [
  { name: "XAUUSD", price: 4493.6, unit: 1, digits: 2 },
  { name: "BTCUSD", price: 97840, unit: 40, digits: 0 },
  { name: "EURUSD", price: 1.1204, unit: 0.0002, digits: 5 },
  { name: "NAS100", price: 25440, unit: 5, digits: 1 },
];

export function RuleDemo() {
  const [ruleAt, setRuleAt] = useState(0);
  const [marketAt, setMarketAt] = useState(0);
  const [trades, setTrades] = useState<Side[]>([]);
  const [refused, setRefused] = useState(false);
  const [taking, setTaking] = useState(false);
  const again = useRef<HTMLButtonElement>(null);
  const buy = useRef<HTMLButtonElement>(null);
  // Buy and Sell switch off when an order is refused, so the keyboard goes to the note.
  useEffect(() => {
    if (refused) again.current?.focus({ preventScroll: true });
  }, [refused]);

  const rule = RULES[ruleAt]!;
  const market = MARKETS[marketAt]!;
  const restart = () => {
    setTrades([]);
    setRefused(false);
    setTaking(false);
  };
  const place = (side: Side) => {
    if (trades.length >= rule.allowed) setRefused(true);
    else setTrades([...trades, side]);
  };

  const { bars, marks } = losingSeries(trades, rule.move, 30);
  const low = Math.min(...bars.map((b) => b[2]));
  const high = Math.max(...bars.map((b) => b[1]));
  const pad = (high - low) * 0.14;
  const lo = low - pad;
  const hi = high + pad;
  const slots = 48;
  const x = (i: number) => (i / slots) * 100;
  const y = (v: number) => yOf(v, lo, hi);
  const priceAt = (u: number, m = market) =>
    (m.price + u * m.unit).toLocaleString("en-GB", { minimumFractionDigits: m.digits, maximumFractionDigits: m.digits });
  const minutes = rule.start + marks.length * 35;
  const clock = [Math.floor(minutes / 60), minutes % 60].map((n) => String(n).padStart(2, "0")).join(":");
  const say = refused
    ? "Your broker never saw that order."
    : marks.length === 0
      ? "Press Buy or Sell. This demo always goes against you, so you can see what happens next."
      : marks.length < rule.allowed
        ? "One loss. It happens. Have another go."
        : rule.after;

  return (
    <div className="st-demo" id="demo">
      <div className="st-notes" role="group" aria-label="Pick a rule to test">
        {RULES.map((r, i) => (
          <button
            key={r.hand}
            type="button"
            className="st-note st-pick"
            aria-pressed={i === ruleAt}
            onClick={() => {
              setRuleAt(i);
              restart();
            }}
          >
            <span className="st-hand">{r.hand}</span>
            <small>{i === ruleAt ? "On" : "Try this one"}</small>
          </button>
        ))}
      </div>
      <div className="st-monitor">
        <div className="st-screen">
          <div className="st-markets" role="group" aria-label="Market">
            {MARKETS.map((m, i) => (
              <button
                key={m.name}
                type="button"
                aria-pressed={i === marketAt}
                onClick={() => {
                  setMarketAt(i);
                  restart();
                }}
              >
                {m.name} <span>{priceAt(i === marketAt ? bars.at(-1)![3] : 0, m)}</span>
              </button>
            ))}
          </div>
          <div className="st-bar">
            <span>{clock}, 5 minute candles, example prices</span>
            <span>
              Paper account <strong>{dollars(10_000 - marks.length * rule.move * 10)}</strong>
            </span>
          </div>
          <div className="st-chart">
            <div className="st-plot">
              <Candles bars={bars} slots={slots} lo={lo} hi={hi} label="Example candle chart. It moves against each trade you place.">
                <path className="entry" d={marks.map((m) => `M${x(m.from)} ${y(m.entry)}H${x(m.to)}`).join("")} />
                {rule.stop && <path className="stop" d={marks.map((m) => `M${x(m.from)} ${y(m.exit)}H${x(m.to)}`).join("")} />}
              </Candles>
              {marks.map((m) => (
                <span
                  key={m.from}
                  className="st-loss"
                  style={{ left: `${x((m.from + m.to) / 2)}%`, top: `min(${y(Math.min(m.entry, m.exit))}%, calc(100% - 38px))` }}
                >
                  ▼ {dollars(-rule.move * 10)}
                </span>
              ))}
            </div>
            <div className="st-axis" aria-hidden="true">
              {[0.1, 0.3, 0.5, 0.7, 0.9].map((f) => (
                <span key={f}>{priceAt(hi - (hi - lo) * f)}</span>
              ))}
            </div>
            {refused && (
              <div className="st-refusal">
                <div className="st-note" role="alert">
                  <p className="st-hand">{rule.hand}</p>
                  <p className="st-s">
                    <strong>Not placed.</strong> {rule.why}
                  </p>
                  {taking && (
                    <p className="st-s">
                      <strong>Comes off in 24 hours. Until then it still counts.</strong>
                    </p>
                  )}
                  <div className="st-row">
                    <button
                      ref={again}
                      type="button"
                      className="st-btn"
                      onClick={() => {
                        restart();
                        // Buy is still switched off until this render is done.
                        requestAnimationFrame(() => buy.current?.focus({ preventScroll: true }));
                      }}
                    >
                      Start again
                    </button>
                    <button type="button" className="st-btn2" onClick={() => setTaking(!taking)}>
                      {taking ? "Keep it as it is" : "Take this note off"}
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>
          <div className="st-deck">
            <div>
              <button type="button" className="st-side-trade" data-side="sell" disabled={refused} onClick={() => place(-1)}>
                ▼ Sell
              </button>
              <button ref={buy} type="button" className="st-side-trade" disabled={refused} onClick={() => place(1)}>
                ▲ Buy
              </button>
            </div>
            <p className="st-s" aria-live="polite">
              {say}
            </p>
          </div>
        </div>
      </div>
    </div>
  );
}
