// @vitest-environment node
/// <reference types="node" />
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { chartColours, chartCssVars, withAlpha, type ChartPalette } from "./chartColours";

interface Tones {
  background: string;
  surface: string;
  surfaceRaised: string;
  outline: string;
  text: string;
  textMuted: string;
}
interface Pair {
  up: string;
  down: string;
}
interface Tokens {
  base: {
    color: {
      dark: Tones;
      light: Tones;
      direction: Record<ChartPalette, { dark: Pair; light: Pair }>;
      status: { caution: Record<ChartPalette, { dark: { bg: string }; light: { bg: string } }> };
    };
  };
}

// The shared tokens every client is checked against (Android: BrandTokensTest).
const tokens = JSON.parse(
  readFileSync(new URL("../../../design/tokens.json", import.meta.url), "utf8"),
) as Tokens;

const THEMES = [
  ["dark", true],
  ["light", false],
] as const;
const PALETTES: ChartPalette[] = ["standard", "colourBlind"];

describe("chart colours come from design/tokens.json", () => {
  for (const [theme, dark] of THEMES) {
    for (const palette of PALETTES) {
      it(`${palette} palette on the ${theme} theme`, () => {
        const c = chartColours(dark, palette);
        const direction = tokens.base.color.direction[palette][theme];
        const tones = tokens.base.color[theme];
        expect(c.up).toBe(direction.up);
        expect(c.down).toBe(direction.down);
        expect(c.background).toBe(tones.background);
        expect(c.axisBackground).toBe(tones.background);
        expect(c.surface).toBe(tones.surface);
        expect(c.surfaceRaised).toBe(tones.surfaceRaised);
        expect(c.outline).toBe(tones.outline);
        expect(c.text).toBe(tones.text);
        expect(c.textMuted).toBe(tones.textMuted);
        expect(c.caution).toBe(tokens.base.color.status.caution[palette][theme].bg);
      });
    }
  }

  it("is green for profit and red for loss unless the member asks otherwise", () => {
    expect(chartColours(true, "standard").up).toBe("#3FBF7F");
    expect(chartColours(true, "standard").down).toBe("#E0524F");
    expect(chartColours(true, "colourBlind").up).toBe("#4C92F2");
    expect(chartColours(true, "colourBlind").down).toBe("#F0902F");
  });

  it("changes only the direction and caution colours between palettes", () => {
    for (const [, dark] of THEMES) {
      const a = chartColours(dark, "standard");
      const b = chartColours(dark, "colourBlind");
      expect({ ...b, up: a.up, down: a.down, caution: a.caution }).toEqual(a);
    }
  });

  it("uses the Android chart's axis text, grid and last-price colours", () => {
    // android/shared/.../ui/Theme.kt Palette.axisText / grid, ChartCanvas.kt LastPrice.
    expect(chartColours(true, "standard").axisText).toBe("#A8B2C1");
    expect(chartColours(false, "standard").axisText).toBe("#55606F");
    expect(chartColours(true, "standard").grid).toBe(withAlpha("#39424F", 0x22 / 255));
    expect(chartColours(false, "standard").grid).toBe(withAlpha("#39424F", 0x1f / 255));
    expect(chartColours(true, "standard").lastPrice).toBe("#E0B25C");
  });
});

describe("withAlpha", () => {
  it("turns a token colour into a see-through one", () => {
    expect(withAlpha("#3FBF7F", 0.25)).toBe("rgba(63, 191, 127, 0.25)");
    expect(withAlpha("#000000", 1)).toBe("rgba(0, 0, 0, 1)");
  });

  it("leaves anything that is not #RRGGBB alone", () => {
    expect(withAlpha("rgba(1, 2, 3, 0.5)", 0.2)).toBe("rgba(1, 2, 3, 0.5)");
  });
});

describe("chartCssVars", () => {
  it("names every colour the chart's style sheet reads", () => {
    const c = chartColours(true, "colourBlind");
    const vars = chartCssVars(c);
    expect(vars["--chart-up"]).toBe(c.up);
    expect(vars["--chart-down"]).toBe(c.down);
    expect(vars["--chart-bg"]).toBe(c.background);
    expect(vars["--chart-up-soft"]).toBe(withAlpha(c.up, 0.16));
    expect(vars["--chart-down-soft"]).toBe(withAlpha(c.down, 0.16));
    for (const [name, value] of Object.entries(vars)) {
      expect(name.startsWith("--chart-")).toBe(true);
      expect(value.length).toBeGreaterThan(0);
    }
  });
});
