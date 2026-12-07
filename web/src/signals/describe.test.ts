import { describe as group, expect, it } from "vitest";

import { decodeJson } from "../api/decode";
import { signalPageDecoder, type Signal } from "../api/types";
import { describe, describeAction, kindLabel, marketName, price } from "./describe";

/** A signal as the hub sends it (docs/HUB.md), through the real decoder. */
function signal(extra: Record<string, unknown>): Signal {
  const body = {
    events: [
      {
        type: "signal",
        id: 812,
        kind: "call",
        channel_id: -1001234567890,
        channel: "JT Gold VIP",
        message_id: 1082,
        reply_to: null,
        edited: false,
        voice: false,
        at_ms: 1790000000000,
        received_ms: 1790000000412,
        text: "XAUUSD BUY 4390\nSL 4380\nTP 4400",
        call: {
          symbol: "XAUUSD",
          side: "buy",
          entries: [4390.0],
          entry_is_range: false,
          market: false,
          stop: 4380.0,
          hard_stop: null,
          targets: [4400.0],
          stop_distance_pips: null,
          size_multiple: 1.0,
        },
        actions: [],
        repeat: false,
        reference_price: 4389.5,
        ...extra,
      },
    ],
    latest_id: 812,
  };
  const page = decodeJson(signalPageDecoder, JSON.stringify(body));
  const first = page.events[0];
  if (!first) throw new Error("no event");
  return first;
}

group("plain-English signals", () => {
  it("reads the hub's example call", () => {
    expect(describe(signal({}))).toEqual(["Buy Gold (XAUUSD) at 4390.", "Stop 4380.", "Target 4400."]);
    expect(kindLabel(signal({}))).toBe("Buy");
  });

  it("reads ranges, market entries, several targets and a missing stop", () => {
    const call = (c: Record<string, unknown>) => ({
      symbol: "BTCUSD",
      side: "sell",
      entries: [],
      entry_is_range: false,
      market: false,
      stop: null,
      hard_stop: null,
      targets: [],
      stop_distance_pips: null,
      size_multiple: 1,
      ...c,
    });
    expect(describe(signal({ call: call({ entries: [4395, 4390], entry_is_range: true, stop: 4400, targets: [4380, 4370, 4360] }) }))).toEqual([
      "Sell Bitcoin (BTCUSD) between 4390 and 4395.",
      "Stop 4400.",
      "Targets 4380, 4370 and 4360.",
    ]);
    expect(describe(signal({ call: call({ market: true, entries: [4390] }) }))).toEqual([
      "Sell Bitcoin (BTCUSD) now, at the market price.",
      "No stop given.",
      "No target given.",
    ]);
    expect(describe(signal({ call: call({ side: null, entries: [1.0845], stop_distance_pips: 30, size_multiple: 0.5 }) }))).toEqual([
      "A trade in Bitcoin (BTCUSD) at 1.0845. The channel did not say buy or sell.",
      "Stop 30 pips from the entry.",
      "No target given.",
      "Use half your usual size.",
    ]);
  });

  it("reads every kind of trade update the hub sends", () => {
    const updates = signal({
      kind: "management",
      call: null,
      actions: [
        { type: "set_stop", price: 4385 },
        { type: "stop_pips", pips: 80 },
        { type: "stop_to_target", target: 3 },
        { type: "breakeven" },
        { type: "close_at", hour: 21, minute: 5 },
        { type: "trail", pips: 40 },
        { type: "set_targets", targets: [4410, 4420] },
        { type: "partial_close", fraction: 0.5 },
        { type: "close_all" },
        { type: "cancel" },
        { type: "cancel_at_candle_close", minutes: 15 },
        { type: "entry_missed" },
        { type: "target_hit", target: 1 },
        { type: "stop_on_close", level: 33.5, minutes: 15 },
        { type: "cancel_pending" },
        { type: "something_new", level: 1 },
      ],
    });
    expect(describe(updates)).toEqual([
      "Move the stop to 4385.",
      "Put the stop 80 pips from the entry.",
      "Move the stop to target 3.",
      "Move the stop to the entry price (breakeven).",
      "Close the trade at 21:05 UK time.",
      "Trail the stop 40 pips behind the price.",
      "Change the targets to 4410 and 4420.",
      "Close half of the trade.",
      "Close the whole trade now.",
      "Cancel any orders that have not filled.",
      "Cancel any orders that have not filled when the current 15-minute candle closes.",
      "The entry was missed. Orders that have not filled are cancelled; anything that filled keeps running.",
      "Target 1 was hit.",
      "The stop only counts if a 15-minute candle closes beyond 33.5.",
      "Cancel any entries that have not filled.",
      "Another update from the channel. Read their message below.",
    ]);
    expect(kindLabel(updates)).toBe("Update");
  });

  it("words part closes as people say them", () => {
    const part = (fraction: number) => describeAction({ type: "partial_close", fraction });
    expect(part(0.25)).toBe("Close a quarter of the trade.");
    expect(part(1 / 3)).toBe("Close a third of the trade.");
    expect(part(0.4)).toBe("Close 40% of the trade.");
  });

  it("never throws on a kind it does not know", () => {
    const odd = signal({ kind: "brand_new_kind", call: null });
    expect(describe(odd)).toEqual(["An update from the channel. Read their message below."]);
  });

  it("names markets and writes prices without padding", () => {
    expect(marketName("xauusd")).toBe("Gold (XAUUSD)");
    expect(marketName("EURUSD")).toBe("EURUSD");
    expect(price(4390)).toBe("4390");
    expect(price(1.08450)).toBe("1.0845");
    expect(price(104250.5)).toBe("104250.5");
  });

  it("uses no long dashes in anything it says", () => {
    const all = [
      ...describe(signal({})),
      ...describe(signal({ kind: "cancel", call: null, actions: [] })),
      ...describe(signal({ kind: "status", call: null })),
    ];
    expect(all.join(" ")).not.toMatch(new RegExp(`[${String.fromCharCode(0x2013, 0x2014)}]`));
  });
});
