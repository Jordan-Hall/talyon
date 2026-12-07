import { describe, expect, it } from "vitest";
import { DEFAULT_ATM_TEMPLATES } from "./atm";
import {
  decodeWorkspacePayload,
  DEFAULT_OVERLAYS,
  encodeWorkspacePayload,
  summarizeViewIndicators,
  type SavedChartView,
} from "./workspace";

describe("cross-platform saved chart views workspace", () => {
  it("round-trips saved views and preserves extra fields from sibling platforms", () => {
    const view: SavedChartView = {
      id: "v-gold-london",
      name: "Gold London M15",
      symbol: "XAUUSD",
      timeframe: "M15",
      style: "candles",
      scaleMode: "linear",
      overlays: { ...DEFAULT_OVERLAYS, ema50: true, vwap: true },
      oscPane: "rsi",
      volumeDock: "right",
      drawings: [],
      updatedMs: 1_795_871_000_000,
    };

    const encoded = encodeWorkspacePayload({
      version: 3,
      activeViewId: view.id,
      views: [view],
      activeAtmId: DEFAULT_ATM_TEMPLATES[1]!.id,
      atmTemplates: DEFAULT_ATM_TEMPLATES,
      pineScripts: [
        { id: "pine-ema", title: "EMA 9/21", source: "//@version=5\nindicator(\"EMA\")\nplot(close)", inputs: { fast: 9 }, enabled: true, overlay: true },
        { id: "pine-rsi", title: "RSI 14", source: "//@version=5\nindicator(\"RSI\", overlay=false)\nplot(ta.rsi(close, 14))", inputs: {}, enabled: false, overlay: false },
      ],
      extra: { watchlist: ["XAUUSD", "BTCUSD"] },
    });

    const decoded = decodeWorkspacePayload(4, encoded);
    expect(decoded.version).toBe(4);
    expect(decoded.activeViewId).toBe("v-gold-london");
    expect(decoded.activeAtmId).toBe(DEFAULT_ATM_TEMPLATES[1]!.id);
    expect(decoded.atmTemplates).toHaveLength(3);
    expect(decoded.views).toHaveLength(1);
    expect(decoded.views[0]?.name).toBe("Gold London M15");
    expect(decoded.views[0]?.overlays.vwap).toBe(true);
    expect(decoded.pineScripts).toHaveLength(2);
    expect(decoded.pineScripts[0]?.enabled).toBe(true);
    expect(decoded.pineScripts[1]?.enabled).toBe(false);
    expect(decoded.pineScripts[1]?.overlay).toBe(false);
    expect(decoded.extra.watchlist).toEqual(["XAUUSD", "BTCUSD"]);
    expect(summarizeViewIndicators(decoded.views[0]!)).toContain("EMA20");
    expect(summarizeViewIndicators(decoded.views[0]!)).toContain("VWAP");
    expect(summarizeViewIndicators(decoded.views[0]!)).toContain("RSI");
  });

  it("ignores malformed view entries safely", () => {
    const decoded = decodeWorkspacePayload(1, {
      activeViewId: "missing",
      views: [
        { id: "", name: "No ID" },
        { id: "v1", name: "Valid BTC", symbol: "btcusd", timeframe: "H1", oscPane: "macd" },
      ],
    });
    expect(decoded.activeViewId).toBeNull();
    expect(decoded.views).toHaveLength(1);
    expect(decoded.views[0]?.symbol).toBe("BTCUSD");
    expect(decoded.views[0]?.timeframe).toBe("H1");
    expect(decoded.views[0]?.oscPane).toBe("macd");
  });
});
