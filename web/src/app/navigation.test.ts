import { expect, it } from "vitest";

import { DEFAULT_TABS, PLACES, placeOf, placesFor, readTabs, searchFor, viewOf } from "./navigation";
import { parseRoute } from "./router";

const none = { journal: false, live_calls: false, hubs_and_events: false, trader_profiles: false, orderflow: false, orderflow_gold_hub: false };
const all = { journal: true, live_calls: true, hubs_and_events: true, trader_profiles: true, orderflow: true, orderflow_gold_hub: true };
const EVERY = ["users.view", "tenants.manage"];
const views = (p: ReturnType<typeof placesFor>, key: string) => p.find((x) => x.key === key)?.views.map((v) => v.label);

it("starts with the Android app's five places on the bar, in its order", () => {
  expect(DEFAULT_TABS.map((k) => PLACES.find((p) => p.key === k)?.label)).toEqual(["Home", "Signals", "Chart", "Trades", "History"]);
});

it("lists no page twice, and every address leads somewhere", () => {
  const to = PLACES.flatMap((p) => p.views.map((v) => v.to));
  expect(new Set(to).size).toBe(to.length);
  for (const t of [...to, ...PLACES.map((p) => p.to)]) expect(["not-found", "redirect"], t).not.toContain(parseRoute(t).page);
});

it("marks the place and the view of every page it lists", () => {
  // Pine Studio and the marketplace are panels of the chart, listed with the scripts.
  for (const p of PLACES) for (const v of p.views.filter((x) => !x.to.includes("?"))) {
    expect(viewOf(parseRoute(v.to)), v.to).toBe(v.to);
    expect(placeOf(parseRoute(v.to))?.key, v.to).toBe(p.key);
  }
  const at = (path: string) => placeOf(parseRoute(path))?.key;
  expect(at("/channels/-100")).toBe("signals");
  expect(at("/orders/new")).toBe("trades");
  expect(at("/journal/41")).toBe("history");
  expect(at("/live-calls/3")).toBe("learn");
  expect(at("/admin/users")).toBe("admin");
  expect(at("/sign-in")).toBeUndefined();
});

it("hides what the brand has not opened, and nothing else", () => {
  expect(views(placesFor({ switches: none, capabilities: [] }), "learn")).toEqual(["Training"]);
  expect(views(placesFor({ switches: null, capabilities: [] }), "learn")).toEqual(["Training"]);
  expect(views(placesFor({ switches: { ...none, live_calls: true }, capabilities: [] }), "learn")).toEqual(["Training", "Live calls"]);
  expect(views(placesFor({ switches: all, capabilities: [] }), "learn")).toEqual(["Training", "Live calls", "Events", "Traders"]);
});

it("shows Admin only to staff, and everything to someone who may do everything", () => {
  expect(placesFor({ switches: all, capabilities: [] }).some((p) => p.key === "admin")).toBe(false);
  const full = placesFor({ switches: all, capabilities: EVERY });
  expect(full.map((p) => p.key)).toEqual(PLACES.map((p) => p.key));
  expect(full.flatMap((p) => p.views)).toHaveLength(PLACES.flatMap((p) => p.views).length);
  expect(views(placesFor({ switches: all, capabilities: ["users.view"] }), "admin")).toEqual(["Brand admin"]);
});

it("keeps the bar as chosen, and never lets it hide the way back", () => {
  expect(readTabs(null)).toEqual(DEFAULT_TABS);
  expect(readTabs("not json")).toEqual(DEFAULT_TABS);
  expect(readTabs("[]")).toEqual(DEFAULT_TABS);
  expect(readTabs('["rules","chart"]')).toEqual(["chart", "rules"]);
  expect(readTabs('["settings","admin","nonsense","chart"]')).toEqual(["chart"]);
  expect(readTabs(JSON.stringify(PLACES.map((p) => p.key)))).toHaveLength(5);
});

it("finds a page by the words people use for it, and a market by its name", () => {
  const places = placesFor({ switches: all, capabilities: [] });
  const first = (q: string) => searchFor(q, places, ["XAUUSD", "BTCUSD", "EURUSD"])[0];
  expect(first("breakeven")?.to).toBe("/trade");
  expect(searchFor("trailing", places, [])[0]?.to).toBe("/rules/management");
  expect(first("pine")?.to).toBe("/chart?scripts=studio");
  expect(first("non-neg")?.to).toBe("/rules");
  expect(first("prop firm")?.to).toBe("/rules/guardian");
  expect(first("xauusd")).toEqual({ label: "XAUUSD", where: "Open on the chart", to: "/chart?symbol=XAUUSD" });
  expect(first("zzzz")).toBeUndefined();
  expect(searchFor("", places, []).length).toBe(places.flatMap((p) => p.views).length);
  expect(searchFor("crm", places, [])).toEqual([]);
});
