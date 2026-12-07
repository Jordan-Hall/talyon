import { describe, expect, it } from "vitest";

import {
  DEFAULT_POPOUT_BOUNDS,
  buildPopoutUrl,
  cleanPopoutBounds,
  openChartPopout,
  parsePopoutParams,
  popoutFeatures,
  popoutOutcome,
  popoutWindowName,
} from "./popout";

describe("pop-out chart address", () => {
  it("builds an address the site can route", () => {
    expect(buildPopoutUrl({ symbol: "XAUUSD", timeframe: "M15" })).toBe("/chart?symbol=XAUUSD&tf=M15&popout=1");
    expect(buildPopoutUrl({ symbol: "BTCUSD", timeframe: "H4", digits: 2 })).toBe(
      "/chart?symbol=BTCUSD&tf=H4&digits=2&popout=1",
    );
  });

  it("round-trips the market, the candle length and the digits", () => {
    for (const chart of [
      { symbol: "XAUUSD", timeframe: "M15" as const },
      { symbol: "EURUSD", timeframe: "D1" as const, digits: 5 },
      { symbol: "US30.cash", timeframe: "H1" as const, digits: 0 },
      { symbol: "GER40#", timeframe: "M1" as const },
    ]) {
      const url = buildPopoutUrl(chart);
      const parsed = parsePopoutParams(url.slice(url.indexOf("?")));
      expect(parsed).toEqual({ popout: true, ...chart });
    }
  });

  it("is not a pop-out without popout=1", () => {
    expect(parsePopoutParams("").popout).toBe(false);
    expect(parsePopoutParams("?symbol=XAUUSD&tf=M15").popout).toBe(false);
    expect(parsePopoutParams("?popout=yes").popout).toBe(false);
    expect(parsePopoutParams("?view=abc").popout).toBe(false);
  });

  it("falls back safely on a bad market, candle length or digits", () => {
    expect(parsePopoutParams("?popout=1")).toEqual({ popout: true });
    expect(parsePopoutParams("?popout=1&symbol=<script>&tf=M15")).toEqual({ popout: true, timeframe: "M15" });
    expect(parsePopoutParams("?popout=1&symbol=XAUUSD&tf=M7")).toEqual({ popout: true, symbol: "XAUUSD" });
    expect(parsePopoutParams("?popout=1&symbol=" + "A".repeat(40))).toEqual({ popout: true });
    expect(parsePopoutParams("?popout=1&symbol=xauusd&tf=h1")).toEqual({
      popout: true,
      symbol: "XAUUSD",
      timeframe: "H1",
    });
    expect(parsePopoutParams("?popout=1&symbol=XAUUSD&digits=99")).toEqual({ popout: true, symbol: "XAUUSD" });
    expect(parsePopoutParams("?popout=1&symbol=XAUUSD&digits=-1")).toEqual({ popout: true, symbol: "XAUUSD" });
    expect(parsePopoutParams("?popout=1&symbol=XAUUSD&digits=2.5")).toEqual({ popout: true, symbol: "XAUUSD" });
    expect(parsePopoutParams("%%%not a query")).toEqual({ popout: false });
  });
});

describe("pop-out window", () => {
  it("asks for a pop-up window of a sensible size", () => {
    const f = popoutFeatures(null, 0);
    expect(f.split(",")).toContain("popup=yes");
    expect(f).toContain(`width=${DEFAULT_POPOUT_BOUNDS.width}`);
    expect(f).toContain(`height=${DEFAULT_POPOUT_BOUNDS.height}`);
  });

  it("steps each further window down and right so they do not hide each other", () => {
    const first = popoutFeatures(null, 0);
    const second = popoutFeatures(null, 1);
    expect(first).not.toBe(second);
    expect(second).toContain(`left=${DEFAULT_POPOUT_BOUNDS.left + 32}`);
    expect(second).toContain(`top=${DEFAULT_POPOUT_BOUNDS.top + 32}`);
  });

  it("reopens where the window was last left", () => {
    const f = popoutFeatures({ width: 1200, height: 700, left: -1500, top: 40 }, 3);
    expect(f).toBe("popup=yes,width=1200,height=700,left=-1500,top=40");
  });

  it("ignores a remembered size that is not usable", () => {
    expect(cleanPopoutBounds(null)).toBeNull();
    expect(cleanPopoutBounds("nonsense")).toBeNull();
    expect(cleanPopoutBounds({ width: 10, height: 10, left: 0, top: 0 })).toBeNull();
    expect(cleanPopoutBounds({ width: 900, height: 600, left: Number.NaN, top: 0 })).toBeNull();
    expect(cleanPopoutBounds({ width: 900.4, height: 600, left: 12.6, top: 0 })).toEqual({
      width: 900,
      height: 600,
      left: 13,
      top: 0,
    });
  });

  it("gives each slot its own window name", () => {
    expect(popoutWindowName(0)).toBe("gd-chart-popout-0");
    expect(popoutWindowName(2)).not.toBe(popoutWindowName(1));
  });
});

describe("blocked pop-ups", () => {
  it("is blocked when the browser gives no window back", () => {
    expect(popoutOutcome(null)).toBe("blocked");
    expect(popoutOutcome(undefined)).toBe("blocked");
  });

  it("is blocked when the browser hands back a window it has already shut", () => {
    expect(popoutOutcome({ closed: true })).toBe("blocked");
  });

  it("is open when a live window comes back", () => {
    expect(popoutOutcome({ closed: false })).toBe("opened");
  });
});

describe("opening a chart window", () => {
  function fakeWindow(result: (name: string) => { closed: boolean } | null) {
    const calls: { url: string; name: string; features: string }[] = [];
    const win = {
      location: { protocol: "https:" },
      open: (url: string, name: string, features: string) => {
        calls.push({ url, name, features });
        return result(name);
      },
    } as unknown as Window;
    return { win, calls };
  }

  it("says blocked, and opens nothing, when the browser refuses", () => {
    const { win, calls } = fakeWindow(() => null);
    expect(openChartPopout({ symbol: "XAUUSD", timeframe: "M15" }, win)).toBe("blocked");
    expect(calls).toHaveLength(1);
    expect(calls[0]!.url).toBe("/chart?symbol=XAUUSD&tf=M15&popout=1");
    expect(calls[0]!.features).toContain("popup=yes");
  });

  it("says blocked when opening throws", () => {
    const win = {
      location: { protocol: "https:" },
      open: () => {
        throw new Error("refused");
      },
    } as unknown as Window;
    expect(openChartPopout({ symbol: "XAUUSD", timeframe: "M15" }, win)).toBe("blocked");
  });

  it("gives a second chart a window of its own, and reuses a slot once its window is shut", () => {
    const handles: { closed: boolean }[] = [];
    const { win, calls } = fakeWindow(() => {
      const h = { closed: false };
      handles.push(h);
      return h;
    });
    expect(openChartPopout({ symbol: "XAUUSD", timeframe: "M15" }, win)).toBe("opened");
    expect(openChartPopout({ symbol: "BTCUSD", timeframe: "H1" }, win)).toBe("opened");
    expect(calls[0]!.name).not.toBe(calls[1]!.name);
    handles[0]!.closed = true;
    expect(openChartPopout({ symbol: "EURUSD", timeframe: "H4" }, win)).toBe("opened");
    expect(calls[2]!.name).toBe(calls[0]!.name);
  });
});

it("reads the market a link to the chart asked for, and nothing it does not understand", async () => {
  const { symbolFromAddress } = await import("./popout");
  expect(symbolFromAddress("/chart?symbol=xauusd")).toBe("XAUUSD");
  expect(symbolFromAddress("/chart?symbol=US30.cash")).toBe("US30.cash");
  expect(symbolFromAddress("/chart")).toBeNull();
  expect(symbolFromAddress("/chart?symbol=<script>")).toBeNull();
});
