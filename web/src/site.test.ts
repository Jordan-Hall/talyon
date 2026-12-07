import { describe, expect, it } from "vitest";

import { parseRoute } from "./app/router";
import { accentColour, brandSource, contrast, textOn } from "./brand/brand";
import { cleanBars, isTimeframe } from "./chart/bars";
import { parseNewAccount } from "./pages/account";
import { detectPlatform, sizeLabel } from "./pages/getApp";

describe("brand", () => {
  it("comes from the domain in production, whatever the address says", () => {
    expect(brandSource("?brand=tmt", false)).toEqual({ kind: "domain" });
    expect(brandSource("", false, "tmt")).toEqual({ kind: "domain" });
  });

  it("can be picked with ?brand= in development only, and only a valid id", () => {
    expect(brandSource("?brand=tmt", true)).toEqual({ kind: "slug", slug: "tmt" });
    expect(brandSource("", true, "talyon")).toEqual({ kind: "slug", slug: "talyon" });
    expect(brandSource("?brand=../admin", true)).toEqual({ kind: "domain" });
    expect(brandSource("?brand=TMT", true)).toEqual({ kind: "domain" });
  });

  it("uses only a real colour, with readable text on it", () => {
    expect(accentColour("#D9A441")).toBe("#d9a441");
    expect(accentColour("red; background: url(x)")).toBeNull();
    expect(accentColour("#fff")).toBeNull();
    expect(textOn("#d9a441")).toBe("#000000");
    expect(textOn("#1f3a8a")).toBe("#ffffff");
    for (const accent of ["#d9a441", "#1f3a8a", "#3366ff", "#00ff00", "#777777"]) {
      expect(contrast(accent, textOn(accent))).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe("pages", () => {
  it("maps addresses to pages", () => {
    expect(parseRoute("/")).toEqual({ page: "home" });
    expect(parseRoute("/signals/")).toEqual({ page: "signals", view: "inbox" });
    expect(parseRoute("/channels/-1001234567890")).toEqual({ page: "channel", id: -1001234567890 });
    expect(parseRoute("/channels/abc")).toEqual({ page: "not-found" });
    expect(parseRoute("/channels/99999999999999999999")).toEqual({ page: "not-found" });
    expect(parseRoute("/admin")).toEqual({ page: "not-found" });
  });
});

describe("MT5 accounts", () => {
  it("takes the number and server, and never a password", () => {
    expect(parseNewAccount(" 5551234 ", " VantageInternational-Live 3 ", "demo")).toEqual({
      login: 5551234,
      server: "VantageInternational-Live 3",
      mode: "demo",
    });
    expect(Object.keys(parseNewAccount("1", "S1", "real"))).toEqual(["login", "server", "mode"]);
  });

  it("explains what is wrong with a number or server", () => {
    expect(() => parseNewAccount("12ab", "Vantage-Live", "real")).toThrow(/digits MT5 shows/);
    expect(() => parseNewAccount("0", "Vantage-Live", "real")).toThrow(/digits MT5 shows/);
    expect(() => parseNewAccount("123", "", "real")).toThrow(/server name/);
    expect(() => parseNewAccount("123", "bad\u0007name", "real")).toThrow(/server name/);
  });
});

describe("charts", () => {
  it("draws clean bars: sorted, one per time, sane prices", () => {
    const bars = cleanBars([
      { time: 300, open: 2, high: 3, low: 1, close: 2.5 },
      { time: 100, open: 1, high: 2, low: 0.5, close: 1.5 },
      { time: 300, open: 2, high: 4, low: 1, close: 3 },
      { time: 200, open: 1, high: 0.9, low: 1.2, close: 1.1 },
      { time: 0, open: 1, high: 1, low: 1, close: 1 },
      { time: 400, open: 1, high: 1, low: -1, close: 1 },
    ]);
    expect(bars.map((b) => b.time)).toEqual([100, 200, 300]);
    expect(bars[1]).toEqual({ time: 200, open: 1, high: 1.2, low: 0.9, close: 1.1 });
    expect(bars[2]?.close).toBe(3);
  });

  it("knows the apps' timeframes", () => {
    expect(isTimeframe("H1")).toBe(true);
    expect(isTimeframe("H2")).toBe(false);
  });
});

describe("get the app", () => {
  it("says the download size in megabytes", () => {
    expect(sizeLabel(24_600_000)).toBe("25 MB");
    expect(sizeLabel(8_460_000)).toBe("8.5 MB");
    expect(sizeLabel(0)).toBeNull();
  });

  it("detects visitor platforms from user agent strings", () => {
    expect(detectPlatform("Mozilla/5.0 (Linux; Android 15; Pixel 7)")).toBe("android");
    expect(detectPlatform("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
    expect(detectPlatform("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6)")).toBe("macos");
    expect(detectPlatform("Mozilla/5.0 (X11; Linux x86_64)")).toBe("linux");
    expect(detectPlatform("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0)")).toBe("ios");
    expect(detectPlatform("")).toBe("other");
  });
});
