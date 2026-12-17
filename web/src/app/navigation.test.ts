import { expect, it } from "vitest";

import { MENU, PRIMARY, destinationOf, menuFor } from "./navigation";
import { parseRoute } from "./router";

it("has the Android app's five tabs, in its order", () => {
  expect(PRIMARY.map((d) => d.label)).toEqual(["Home", "Signals", "Chart", "Trades", "History"]);
  expect(PRIMARY.map((d) => d.to)).toEqual(["/", "/signals", "/chart", "/trade", "/history"]);
});

it("holds everything else in the menu's three groups, named as on Android", () => {
  expect(MENU.map((g) => g.title)).toEqual(["Trading tools", "Learn and connect", "Account and app"]);
  expect(MENU.map((g) => g.items.map((i) => i.label))).toEqual([
    ["AI Trading Desk", "Trade management", "Price alerts", "Calendar & news", "Strategy lab", "Markets"],
    ["Training", "Paper practice", "Live calls", "Hubs & events", "Traders"],
    ["Account", "Settings"],
  ]);
});

it("lists no destination twice, by name or by address", () => {
  const all = [...PRIMARY, ...MENU.flatMap((g) => g.items)];
  expect(new Set(all.map((d) => d.label)).size).toBe(all.length);
  expect(new Set(all.map((d) => d.to)).size).toBe(all.length);
});

it("hides a community section the brand has not opened", () => {
  const none = { journal: false, live_calls: false, hubs_and_events: false, trader_profiles: false, orderflow: false, orderflow_gold_hub: false };
  expect(menuFor(none)[1]?.items.map((i) => i.label)).toEqual(["Training", "Paper practice"]);
  expect(menuFor({ ...none, live_calls: true })[1]?.items.map((i) => i.label)).toEqual(["Training", "Paper practice", "Live calls"]);
});

it("marks one destination for every page, including the pages inside it", () => {
  const at = (path: string) => destinationOf(parseRoute(path));
  expect(at("/")).toBe("/");
  expect(at("/signals/performance")).toBe("/signals");
  expect(at("/signals/settings")).toBe("/signals");
  expect(at("/channels/-100")).toBe("/signals");
  expect(at("/chart")).toBe("/chart");
  expect(at("/trade")).toBe("/trade");
  expect(at("/orders/new")).toBe("/trade");
  expect(at("/trade/local")).toBe("/trade");
  expect(at("/history/account")).toBe("/history");
  expect(at("/journal/41")).toBe("/history");
  expect(at("/journal/new")).toBe("/history");
  expect(at("/trade-management")).toBe("/trade-management");
  expect(at("/alerts")).toBe("/alerts");
  expect(at("/calendar")).toBe("/calendar");
  expect(at("/strategies")).toBe("/strategies");
  expect(at("/scripts")).toBe("/strategies");
  expect(at("/account/security")).toBe("/account");
  expect(at("/preferences")).toBe("/preferences");
  expect(at("/app")).toBe("/preferences");
});
