import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { TRACKS } from "../site/TrainingLanding";
import { FIXED, NUMBERED, parseRoute } from "./router";
import { PAGES, resolveRouteSeo, SECTIONS } from "./seo";
import table from "./pages.json";

const site = { name: "Talyon", training: true, partners: true };
const at = (path: string, host = "talyon.example") => resolveRouteSeo(path, site, host);

describe("what each page calls itself", () => {
  it("is the same list the hub writes into the page", () => {
    const hub = readFileSync("../crates/talyon-hub/src/api/pages.json", "utf8");
    expect(JSON.parse(hub)).toEqual(table);
  });

  it("covers real pages only, and every address the app answers", () => {
    for (const p of PAGES) expect(parseRoute(p.path).page, p.path).not.toBe("not-found");
    const first = (path: string) => path.split("/")[1]!;
    const answered = [...Object.keys(FIXED), ...NUMBERED.map(([pattern]) => pattern.source.replace(/^\^|\\/g, ""))].map(first);
    expect([...new Set(answered.filter(Boolean))].sort()).toEqual([...SECTIONS].sort());
    for (const [slug] of TRACKS) expect(PAGES.some((p) => p.path === `/training/course/${slug}`), slug).toBe(true);
  });

  it("fits a search result, and has a picture for each link preview", () => {
    for (const p of table.pages) {
      if (p.index) expect(at(p.path).title.length, p.path).toBeLessThanOrEqual(62);
      expect(at(p.path).description.length, p.path).toBeLessThanOrEqual(160);
      expect(existsSync(`public/social/${p.image}-1.jpg`), p.image).toBe(true);
    }
  });

  it("keeps private pages and the app's own addresses out of search", () => {
    for (const path of ["/trade", "/sign-in", "/settings/accounts", "/nope"]) expect(at(path).indexable, path).toBe(false);
    expect(at("/", "live.talyon.example").indexable).toBe(false);
    expect(at("/chart?symbol=XAUUSD")).toMatchObject({ indexable: true, canonicalPath: "/chart" });
  });

  it("names the training page once, whichever address opened it", () => {
    expect(at("/", "training.talyon.example")).toEqual(at("/training"));
  });

  it("offers nothing the brand does not have", () => {
    expect(resolveRouteSeo("/partners", { name: "Acme", training: false, partners: false }, "acme.example").indexable).toBe(false);
  });
});
