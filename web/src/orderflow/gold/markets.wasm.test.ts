// @vitest-environment node
/// <reference types="node" />
import { readFile } from "node:fs/promises";
import { describe, expect, it } from "vitest";
import { loadExecutionPolicy } from "../../wasm/policy";
import { alignmentLabel } from "../align";
import { brokerSymbolFor } from "../ladder";
import { unitName } from "../words";
import { contractWords, goldEngine, type GoldEngineModule } from "./engine";
import { CME_MARKETS, GOLD, marketFor, rootFor } from "./markets";

const wasm = async () => loadExecutionPolicy(Uint8Array.from(await readFile(new URL("../../wasm/generated/talyon_core/talyon_core_bg.wasm", import.meta.url))));

describe("the markets a member's own data covers", () => {
  it("are the engine's", async () => {
    const m = (await wasm()) as unknown as { cme_markets(): string; cme_market(s: string): string };
    const engine = JSON.parse(m.cme_markets()) as Record<string, unknown>[];
    expect(CME_MARKETS.map(({ aliases: _, ...x }) => x)).toEqual(engine.map(({ tick: _, ...x }) => x));
    for (const s of ["XAUUSD.r", "XAUUSDm", "gold.i", "NAS100.r", "US500.cash", "DJ30", "CL-OIL", "EURUSD+", "GBPUSDc", "XAGUSD", ...CME_MARKETS.flatMap((x) => x.aliases),
      "", "UKOIL", "GER40", "USDJPY", "US300", "GOLDMAN", "EURUSDT", "BTCUSD"]) {
      expect(marketFor(s)?.sym ?? null, s).toBe((JSON.parse(m.cme_market(s)) as { sym: string } | null)?.sym ?? null);
    }
  });

  it("each open an engine session on a contract of their own", async () => {
    const e = goldEngine((await wasm()) as unknown as GoldEngineModule);
    const now = Date.UTC(2026, 10, 30);
    for (const x of CME_MARKETS) for (const pref of ["GC", "MGC"] as const) {
      const c = e.contract(now, rootFor(x, pref));
      const s = e.session(c.short);
      expect(s.meta()).toMatchObject({ sym: c.short, pd: x.price_decimals, source: `${x.exchange} ${x.name} futures order flow` });
      s.close();
      expect(unitName(c.short)).toBe("contracts");
      expect(contractWords(c.short, now)).toMatch(/ 202[67] \(/);
    }
    expect(e.contract(now, "ES")).toMatchObject({ short: "ESZ6", dxlink: "/ESZ26:XCME" });
  });

  it("match a broker's symbol only to itself", () => {
    expect(brokerSymbolFor("US30", ["US300", "DJ30.r"])).toBe("DJ30.r");
    expect(brokerSymbolFor("US30", ["US300"])).toBeNull();
    expect(brokerSymbolFor("EURUSD", ["EURUSDT"])).toBeNull();
    expect(brokerSymbolFor("USOIL", ["CL-OIL"])).toBe("CL-OIL");
    expect(unitName("EURUSD")).toBe("lots");
    expect(unitName("BTCUSD")).toBe("BTC");
  });

  it("show the offset in their own price units", () => {
    expect(alignmentLabel("CME euro futures order flow", -0.00215, 5)).toBe("CME euro futures order flow, aligned to your chart by −0.00215");
    expect(alignmentLabel("CBOT Dow Jones futures order flow", 41, 0)).toBe("CBOT Dow Jones futures order flow, aligned to your chart by +41.0");
    expect(alignmentLabel("COMEX gold futures order flow", -3, GOLD.price_decimals)).toBe("COMEX gold futures order flow, aligned to spot by −$3.00");
  });
});
