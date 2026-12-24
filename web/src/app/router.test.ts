import { expect, it } from "vitest";

import { parseRoute } from "./router";

it("sends every address that moved to its one new place", () => {
  expect(parseRoute("/channels")).toEqual({ page: "redirect", to: "/signals/performance" });
  expect(parseRoute("/journal")).toEqual({ page: "redirect", to: "/history" });
  expect(parseRoute("/positions")).toEqual({ page: "redirect", to: "/trade" });
  expect(parseRoute("/trade-management")).toEqual({ page: "redirect", to: "/rules/management" });
  // Every account is added, logged in and managed in one place.
  for (const old of ["/account", "/trade/local"]) expect(parseRoute(old)).toEqual({ page: "redirect", to: "/settings/accounts" });
  expect(parseRoute("/preferences")).toEqual({ page: "redirect", to: "/settings" });
  expect(parseRoute("/crm")).toEqual({ page: "redirect", to: "/admin" });
  expect(parseRoute("/journal/")).toEqual({ page: "redirect", to: "/history" });
});

it("gives Signals, History and Trades one page each, with their parts inside", () => {
  expect(parseRoute("/signals")).toEqual({ page: "signals", view: "inbox" });
  expect(parseRoute("/signals/performance")).toEqual({ page: "signals", view: "performance" });
  expect(parseRoute("/signals/settings")).toEqual({ page: "signals", view: "settings" });
  expect(parseRoute("/history")).toEqual({ page: "history", view: "journal" });
  expect(parseRoute("/history/account")).toEqual({ page: "history", view: "account" });
  expect(parseRoute("/trade")).toEqual({ page: "trading", tab: "Trades" });
  // New order is an action on Trades, not a place of its own.
  expect(parseRoute("/orders/new")).toEqual({ page: "trading", tab: "New order" });
  expect(parseRoute("/chart?symbol=XAUUSD")).toEqual({ page: "chart" });
});

it("gives rules, settings and admin a page for each part", () => {
  expect(parseRoute("/rules")).toEqual({ page: "rules", view: "non-negotiables" });
  expect(parseRoute("/rules/management")).toEqual({ page: "rules", view: "management" });
  expect(parseRoute("/rules/guardian")).toEqual({ page: "rules", view: "guardian" });
  expect(parseRoute("/settings")).toEqual({ page: "settings", view: null });
  expect(parseRoute("/settings/accounts")).toEqual({ page: "settings", view: "accounts" });
  expect(parseRoute("/admin/roles")).toEqual({ page: "crm", section: "roles" });
  expect(parseRoute("/alerts")).toEqual({ page: "trading", tab: "Alerts" });
  expect(parseRoute("/calendar")).toEqual({ page: "trading", tab: "Calendar" });
  expect(parseRoute("/strategies")).toEqual({ page: "trading", tab: "Strategies" });
});

it("still answers every address the site had before", () => {
  const before = [
    "/", "/sign-in", "/create-account", "/reset-password", "/signals", "/channels", "/channels/-100", "/chart", "/markets", "/app",
    "/account", "/account/security", "/account/details", "/licences", "/terms", "/partners", "/affiliates", "/training", "/training/tools", "/training/drills",
    "/training/pine", "/paper", "/crm", "/trade-management", "/preferences", "/monitor", "/shared-charts", "/scripts", "/trade", "/trade/local", "/positions", "/orders/new",
    "/history", "/strategies", "/settings", "/calendar", "/alerts", "/journal", "/journal/new", "/journal/settings", "/journal/41",
    "/journals/7", "/live-calls", "/live-calls/3", "/events", "/events/mine", "/events/2", "/hubs/2", "/traders", "/traders/me", "/traders/5",
  ];
  for (const path of before) expect(parseRoute(path).page, path).not.toBe("not-found");
  expect(parseRoute("/nowhere").page).toBe("not-found");
});
