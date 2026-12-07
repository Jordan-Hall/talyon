import { describe, expect, it } from "vitest";
import { filterPaletteItems, scorePaletteQuery, type PaletteItem } from "./CommandPalette";

const SAMPLE: PaletteItem[] = [
  { id: "sym-xau", category: "Symbol", title: "XAUUSD", subtitle: "Gold Spot", onSelect: () => {} },
  { id: "sym-btc", category: "Symbol", title: "BTCUSD", subtitle: "Bitcoin", onSelect: () => {} },
  { id: "tf-h1", category: "Timeframe", title: "1H", subtitle: "H1 candles", keywords: "60m hour", onSelect: () => {} },
  { id: "atm-1", category: "ATM Preset", title: "Scalp 0.5% · 1:2 + BE@1R", onSelect: () => {} },
  { id: "lay-2x2", category: "Layout", title: "2×2 Quad Charts", keywords: "multi four grid", onSelect: () => {} },
];

describe("CommandPalette fuzzy search", () => {
  it("ranks exact and prefix matches above loose subsequences", () => {
    expect(scorePaletteQuery("xauusd", SAMPLE[0]!)).toBe(1000);
    expect(scorePaletteQuery("gold", SAMPLE[0]!)).toBeGreaterThan(0);
    expect(scorePaletteQuery("zzz", SAMPLE[0]!)).toBe(-1);
  });

  it("filters and orders commands across symbols, ATM presets, and layouts", () => {
    const goldHits = filterPaletteItems(SAMPLE, "gold");
    expect(goldHits[0]?.id).toBe("sym-xau");

    const atmHits = filterPaletteItems(SAMPLE, "scalp");
    expect(atmHits[0]?.id).toBe("atm-1");

    const layoutHits = filterPaletteItems(SAMPLE, "quad");
    expect(layoutHits[0]?.id).toBe("lay-2x2");
  });
});
