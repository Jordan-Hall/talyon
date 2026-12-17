import { describe, expect, it } from "vitest";
import { DISCLAIMER_VERSION, acceptDisclaimer, disclaimerAccepted, disclaimerParagraphs } from "./disclaimer";

function store(initial?: string) {
  const m = new Map<string, string>();
  if (initial !== undefined) m.set("gd.disclaimer.accepted", initial);
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v) };
}

describe("risk disclaimer", () => {
  it("names the brand and disclaims liability for bugs and losses", () => {
    const text = disclaimerParagraphs("Acme").join(" ");
    expect(text).toContain("Acme");
    expect(text).toMatch(/no liability/);
    expect(text).toMatch(/bugs/);
    expect(text).toMatch(/"as is"/);
  });
  it("is asked until accepted, and again for a newer version", () => {
    const s = store();
    expect(disclaimerAccepted(s)).toBe(false);
    acceptDisclaimer(s);
    expect(disclaimerAccepted(s)).toBe(true);
    expect(disclaimerAccepted(store(String(DISCLAIMER_VERSION - 1)))).toBe(false);
  });
});
