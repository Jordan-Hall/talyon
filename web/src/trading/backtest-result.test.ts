import { describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { BacktestResult, costsLine, groupLines, hoursCopy, moneyLine, moneySeries, qualityLabel, signedR, tradeDetail, tradesButton, trustLines } from "./backtest-result";

describe("backtest result words", () => {
  it("shows R with a sign and an arrow", () => {
    expect(signedR(1.234)).toBe("▲ +1.23R");
    expect(signedR(-0.5)).toBe("▼ −0.50R");
    expect(signedR(0.001)).toBe("0.00R");
  });

  it("says which costs the replay charged", () => {
    expect(costsLine({})).toBe("After an assumed spread and slippage.");
    expect(costsLine({ costs: { swap_long: -45, commission_per_lot_side: 0 }, swap_r: -0.18 }))
      .toBe("After an assumed spread, slippage and swap (▼ −0.18R). Swap and commission are rough figures for the market, not your broker's.");
    expect(costsLine({ costs: { commission_per_lot_side: 3.5 }, swap_r: -0.2, commission_r: 0.1 }))
      .toContain("spread, slippage, swap and commission (▼ −0.30R)");
  });

  it("names the data the replay ran on", () => {
    expect(qualityLabel({})).toBe("Bars only");
    expect(qualityLabel({ data_quality: "m1" })).toBe("M1 path");
    expect(qualityLabel({ data_quality: "ticks" })).toBe("Real ticks");
    expect(qualityLabel({ data_quality: "bars" })).toBe("Bars only");
  });
  it("puts the money results in one line with signs and arrows", () => {
    expect(moneyLine({})).toBe("");
    expect(moneyLine({ money: { trades_sized: 12, start_balance: 10000, end_balance: 10420, risk_pct: 0.5, return_pct: 4.2, max_drawdown_pct: 3.1, sharpe: 1.2, sortino: -0.5, calmar: 0.9, sqn: 1.4 } }))
      .toBe("From 10,000 at 0.5% a trade: 10,420 (▲ +4.20%), largest drop ▼ −3.10%. Sharpe 1.20 · Sortino −0.50 · Calmar 0.90 · SQN 1.40.");
    // The engine names the money's currency: the account's, or USD from its own prices.
    expect(moneyLine({ money: { trades_sized: 1, start_balance: 10000, end_balance: 10420, risk_pct: 0.5, return_pct: 4.2, currency: "GBP" } }))
      .toBe("From £10,000 at 0.5% a trade: £10,420 (▲ +4.20%).");
  });

  it("draws the balance from the start balance and the drop below its peak, skipping a trade still open", () => {
    const result = { money: { trades_sized: 4, start_balance: 1000 }, sample: [
      { profit: 50, outcome: "target" }, { profit: -30, outcome: "stop" }, { profit: -40, outcome: "stop" },
      { profit: 100, outcome: "target" }, { profit: 7, outcome: "open" },
    ] };
    expect(moneySeries(result)).toEqual({ balance: [1000, 1050, 1020, 980, 1080], drawdown: [0, 0, -30, -70, 0] });
    expect(moneySeries({ money: { trades_sized: 0, start_balance: 1000 }, sample: [{ profit: 0 }] })).toEqual({ balance: [], drawdown: [] });
  });

  it("says how far to trust a result, ending with the quality check", () => {
    expect(trustLines({})).toEqual([]);
    expect(trustLines({ robustness: { words: ["Chance this result is luck: 12%."], passes_gate: true } }))
      .toEqual(["Chance this result is luck: 12%.", "Would pass the quality check."]);
    expect(trustLines({ robustness: { words: [], passes_gate: false, gate_reason: "Too few trades in the held-out part." } }))
      .toEqual(["Too few trades in the held-out part."]);
  });

  it("names each part of a group test and each trade's numbers", () => {
    const names = (id: string) => ({ "g-london": "Gold · London" })[id] ?? "";
    expect(groupLines({ parts: [{ id: "g-london", trades: 12, total_r: 3.4 }, { id: "g-asia", trades: 1, total_r: -1 }] }, names))
      .toEqual(["Gold · London: 12 trades · ▲ +3.40R", "g-asia: 1 trade · ▼ −1.00R"]);
    expect(tradeDetail({ strategy: "g-london", side: "Sell", entry: 2350.1, stop: 2355, target: 2340, exit: 2340, r: 2 }, names))
      .toBe("Gold · London · Sell · entry 2,350.1 · stop 2,355 · target 2,340 · exit 2,340 · ▲ +2.00R");
  });

  it("says all the trades only when the engine listed all of them", () => {
    expect(tradesButton({ trades_listed_all: true }, 42)).toBe("Show all 42 trades");
    expect(tradesButton({ trades_listed_all: true }, 1)).toBe("Show all 1 trade");
    expect(tradesButton({}, 200)).toBe("Show the 200 listed trades");
  });

  it("makes an hours copy its own strategy, not a session copy", () => {
    const copy = hoursCopy({ id: "g-london", name: "Gold · London", split_from: "g", enabled: true }, [2, 2, 2, 2, 2, 0, 0], "s1");
    expect(copy.split_from).toBe("");
    expect(copy.enabled).toBe(false);
  });

  it("says when order flow was estimated from volume", () => {
    const note = "Order flow in this test is estimated from volume: the live exchange feed is not replayed.";
    expect(renderToStaticMarkup(createElement(BacktestResult, { result: { trades: 0, flow_note: note } }))).toContain(note);
    expect(renderToStaticMarkup(createElement(BacktestResult, { result: { trades: 0 } }))).not.toContain("estimated from volume");
  });
});
