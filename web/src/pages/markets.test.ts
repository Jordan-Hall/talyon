import { describe, expect, it } from "vitest";
import { classifySymbol, describeSymbol, rootSymbol } from "./markets";

describe("web markets catalog helpers", () => {
  it("strips broker suffixes and classifies pairs accurately", () => {
    expect(rootSymbol("XAUUSDm")).toBe("XAUUSD");
    expect(rootSymbol("GBPJPY.pro")).toBe("GBPJPY");
    expect(classifySymbol("XAUUSD")).toBe("Metals");
    expect(classifySymbol("EURUSD.raw")).toBe("Forex");
    expect(classifySymbol("NAS100.cash")).toBe("Indices");
    expect(classifySymbol("BTCUSD")).toBe("Crypto");
    expect(classifySymbol("USOIL")).toBe("Energy");
  });

  it("produces human-friendly pair descriptions", () => {
    expect(describeSymbol("XAUUSD")).toBe("Gold vs US Dollar");
    expect(describeSymbol("GBPJPY")).toBe("British Pound vs Japanese Yen");
    expect(describeSymbol("USTEC")).toBe("Nasdaq 100 Index");
    expect(describeSymbol("USOIL")).toBe("WTI Crude Oil");
  });
});
