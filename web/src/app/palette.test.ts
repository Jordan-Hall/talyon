import { afterEach, describe, expect, it } from "vitest";

import { applyPalette, parsePaletteChoice, readPaletteChoice, writePaletteChoice } from "./palette";

afterEach(() => {
  window.localStorage.clear();
  document.documentElement.removeAttribute("data-palette");
  document.documentElement.removeAttribute("style");
});

describe("colours for profit and loss", () => {
  it("is green and red until the member chooses otherwise", () => {
    expect(readPaletteChoice()).toBe("standard");
    expect(parsePaletteChoice(null)).toBe("standard");
    expect(parsePaletteChoice("purple")).toBe("standard");
    expect(parsePaletteChoice("colourBlind")).toBe("colourBlind");
  });

  it("remembers the choice in this browser", () => {
    writePaletteChoice("colourBlind");
    expect(readPaletteChoice()).toBe("colourBlind");
    writePaletteChoice("standard");
    expect(readPaletteChoice()).toBe("standard");
  });

  it("puts the chart colours on the page as CSS variables", () => {
    const root = document.documentElement;
    applyPalette("standard", true, root);
    expect(root.getAttribute("data-palette")).toBe("standard");
    expect(root.style.getPropertyValue("--chart-up")).toBe("#3FBF7F");
    expect(root.style.getPropertyValue("--chart-down")).toBe("#E0524F");
    // The site's own profit and loss colours are left to the style sheet.
    expect(root.style.getPropertyValue("--good")).toBe("");

    applyPalette("colourBlind", true, root);
    expect(root.getAttribute("data-palette")).toBe("colourBlind");
    expect(root.style.getPropertyValue("--chart-up")).toBe("#4C92F2");
    expect(root.style.getPropertyValue("--chart-down")).toBe("#F0902F");
    expect(root.style.getPropertyValue("--good")).toBe("#4C92F2");
    expect(root.style.getPropertyValue("--bad")).toBe("#F0902F");

    applyPalette("standard", false, root);
    expect(root.style.getPropertyValue("--chart-up")).toBe("#087C59");
    expect(root.style.getPropertyValue("--good")).toBe("");
  });
});
