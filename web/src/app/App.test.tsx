import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { acceptDisclaimer } from "../legal/disclaimer";
import { App } from "./App";
import { AppProvider } from "./context";

const user = {
  id: 1,
  tenant_id: "tmt",
  email: "sam@example.com",
  name: "Sam",
  role: "customer",
};
const tokens = (n: number) => ({
  access_token: `acc-${n}`,
  access_expires_in: 900,
  refresh_token: `ref-${n}`,
  refresh_expires_in: 86400,
  user,
});
const call = {
  type: "signal",
  id: 41,
  kind: "call",
  channel_id: -100,
  channel: "TMT Gold",
  message_id: 1,
  edited: false,
  voice: false,
  at_ms: 1790000000000,
  text: "XAUUSD BUY 4390\nSL 4380\nTP 4400",
  call: {
    symbol: "XAUUSD",
    side: "buy",
    entries: [4390],
    entry_is_range: false,
    market: false,
    stop: 4380,
    hard_stop: null,
    targets: [4400],
    stop_distance_pips: null,
    size_multiple: 1,
  },
  actions: [],
  repeat: false,
};

let refreshes = 0;
const routes: Record<string, () => unknown> = {
  "POST /v1/auth/refresh": () => tokens(++refreshes),
  "GET /v1/signals?before=0&limit=30": () => ({
    events: [call],
    latest_id: 41,
  }),
  "GET /v1/signals?before=0&limit=3": () => ({ events: [call], latest_id: 41 }),
  "GET /v1/signals?before=0&limit=1": () => ({ events: [call], latest_id: 41 }),
};

beforeEach(() => {
  refreshes = 0;
  window.localStorage.clear();
  acceptDisclaimer();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const key = `${init?.method ?? "GET"} ${String(input)}`;
      const route = routes[key];
      return route
        ? new Response(JSON.stringify(route()), { status: 200 })
        : new Response(JSON.stringify({ error: "not found" }), { status: 404 });
    }),
  );
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function renderAt(path: string, brand: Brand) {
  window.history.replaceState(null, "", path);
  return render(
    <AppProvider hub={new Hub(brand.id)} brand={brand}>
      <App />
    </AppProvider>,
  );
}

const closed: Brand = {
  id: "tmt",
  name: "Partner Brand",
  accent: "#3366FF",
  logo_url: null,
  registration: "closed",
};

const site = {
  name: "Own Name",
  app: "own",
  signal_free: false,
  training: true,
  partners: false,
  package: "own-app",
  package_files: "OwnApp",
};

it("gives a brand no downloads, training or name but its own", async () => {
  renderAt("/app", closed);
  expect(await screen.findByRole("heading", { name: "Download Partner Brand" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: /Windows, macOS & Linux/ })).toBeNull();
  expect(screen.queryByText("Training Academy")).toBeNull();
  expect(document.body.innerHTML).not.toMatch(/Talyon|talyon|talyon/i);
});

it("offers a brand's own desktop packages from the domain it was opened on", async () => {
  renderAt("/app", { ...closed, site });
  expect(await screen.findByRole("heading", { name: /Windows, macOS & Linux/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("tab", { name: "Linux" }));
  expect(document.body.innerHTML).toContain(`${window.location.origin}/pkg/install.sh`);
  fireEvent.click(screen.getByRole("tab", { name: "Arch (Pacman)" }));
  expect(document.body.textContent).toContain("printf '\\n[own-app]");
  expect(document.body.textContent).toContain("/pkg/arch/$arch\\n'");
  expect(document.body.innerHTML).not.toMatch(/Talyon|talyon|talyon/i);
});

it("shows the public app and native desktop showcase at / for signed-out visitors", async () => {
  renderAt("/", closed);
  expect(
    await screen.findByRole("heading", { name: "Trade with discipline." }),
  ).toBeTruthy();
  expect(window.location.pathname).toBe("/");
  // The landing page of 29 Nov: one downloads section with the Android app and the desktop apps.
  expect(screen.getByRole("heading", { name: /app on every device/i })).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Android App" })).toBeTruthy();
  expect(screen.getAllByRole("link", { name: /Sign in/i }).length).toBeGreaterThan(0);
});

it("sends a signed-out visitor to sign in, and hides sign-up when the brand has it closed", async () => {
  renderAt("/signals", closed);
  expect(await screen.findByRole("heading", { name: "Sign in" })).toBeTruthy();
  expect(window.location.pathname).toBe("/sign-in");
  expect(screen.queryByRole("link", { name: "Create account" })).toBeNull();
  expect(
    screen.getByText("Need a login? Ask Partner Brand for one."),
  ).toBeTruthy();
});

it("restores a remembered session once and shows signals in plain English", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  renderAt("/signals", closed);
  expect(await screen.findByText("Buy Gold (XAUUSD) at 4390.")).toBeTruthy();
  expect(screen.getByText("Stop 4380.")).toBeTruthy();
  expect(refreshes).toBe(1);
  expect(window.localStorage.getItem("gd.session.tmt")).toBe("ref-1");
  expect(
    screen.getByRole("link", { name: "Signals" }).getAttribute("aria-current"),
  ).toBe("page");
});

it("opens a signed-in member on Home: what to do first, and no sample data", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  renderAt("/", closed);
  expect(await screen.findByText("Buy Gold (XAUUSD) at 4390.")).toBeTruthy();
  expect(window.location.pathname).toBe("/");
  expect(screen.getAllByRole("heading", { level: 1 }).map((h) => h.textContent)).toEqual(["Home"]);
  expect(screen.getAllByRole("link", { name: "Home" }).some((l) => l.getAttribute("aria-current") === "page")).toBe(true);
  for (const section of ["Latest signals", "Calendar"]) expect(screen.getByRole("region", { name: section })).toBeTruthy();
  expect(screen.getByRole("link", { name: "Open Latest signals" }).getAttribute("href")).toBe("/signals");
  // This test's hub answers nothing about accounts or news: both say so, and no figure is made up.
  expect(await screen.findByText(/The calendar did not load, so check for news before you trade/)).toBeTruthy();
  expect(screen.queryByText("Equity")).toBeNull();
});

it("offers sign-up when the brand has it open, with no MT5 password anywhere", async () => {
  renderAt("/create-account", { ...closed, registration: "open", site });
  expect(
    await screen.findByRole("heading", { name: "Create your account" }),
  ).toBeTruthy();
  expect(screen.getAllByLabelText(/password/i, { selector: "input" })).toHaveLength(1);
  // Signed out, the app page is one tap away and says plainly when a brand has no build.
  fireEvent.click(screen.getByRole("link", { name: "Apps" }));
  expect(
    await screen.findByRole("heading", { name: /Windows, macOS & Linux/ }),
  ).toBeTruthy();
  expect(window.location.pathname).toBe("/app");
});

it("closes navigation after route changes and Escape without losing section access", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  renderAt("/signals", closed);
  await screen.findByText("Buy Gold (XAUUSD) at 4390.");
  fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
  fireEvent.keyDown(screen.getByRole("dialog", { name: "Partner Brand" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
  fireEvent.click(within(screen.getByRole("navigation", { name: "Menu" })).getByRole("link", { name: /^Settings/ }));
  expect(await screen.findByRole("heading", { level: 1, name: "Settings" })).toBeTruthy();
  expect(window.location.pathname).toBe("/settings");
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("finds a page from anywhere with Ctrl+K", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  renderAt("/signals", closed);
  await screen.findByText("Buy Gold (XAUUSD) at 4390.");
  fireEvent.keyDown(document, { key: "k", ctrlKey: true });
  const box = await screen.findByRole("searchbox", { name: "Search" });
  expect(document.activeElement).toBe(box);
  fireEvent.change(box, { target: { value: "drawdown" } });
  expect(within(screen.getByRole("list", { name: "Results" })).getAllByRole("link")[0]?.textContent).toContain("Account Guardian");
  fireEvent.change(box, { target: { value: "licences" } });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(window.location.pathname).toBe("/settings/about"));
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("moves a place between the bar and the menu, and remembers it", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  const view = renderAt("/signals", closed);
  await screen.findByText("Buy Gold (XAUUSD) at 4390.");
  const bar = () => within(screen.getByRole("navigation", { name: "Main" })).getAllByRole("link").map((l) => l.textContent);
  fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose what is on the bar" }));
  // Five are on, so a sixth waits until one comes off.
  expect(screen.getByRole<HTMLInputElement>("switch", { name: "Rules and non-negotiables" }).disabled).toBe(true);
  fireEvent.click(screen.getByRole("switch", { name: "History" }));
  fireEvent.click(screen.getByRole("switch", { name: "Rules and non-negotiables" }));
  expect(bar()).toEqual(["Home", "Signals", "Chart", "Trades", "Rules"]);
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  expect(within(screen.getByRole("navigation", { name: "Menu" })).getByRole("link", { name: /^History/ })).toBeTruthy();
  view.unmount();
  renderAt("/signals", closed);
  await screen.findByText("Buy Gold (XAUUSD) at 4390.");
  expect(bar()).toEqual(["Home", "Signals", "Chart", "Trades", "Rules"]);
});

it("requires sign-in before exposing the local broker connection form", async () => {
  renderAt("/trade/local", closed);
  expect(await screen.findByRole("heading", {name: "Sign in"})).toBeTruthy();
  expect(window.location.pathname).toBe("/sign-in");
  expect(screen.queryByRole("heading", {name: "Log in to MT5"})).toBeNull();
});

it("gives a member the Android app's five tabs, with every other place beside them and in the menu", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  renderAt("/signals", closed);
  await screen.findByText("Buy Gold (XAUUSD) at 4390.");
  const tabs = within(screen.getByRole("navigation", { name: "Main" })).getAllByRole("link");
  expect(tabs.map((l) => l.textContent)).toEqual(["Home", "Signals", "Chart", "Trades", "History"]);
  expect(tabs.filter((l) => l.getAttribute("aria-current") === "page").map((l) => l.textContent)).toEqual(["Signals"]);
  const more = within(screen.getByRole("navigation", { name: "More" })).getAllByRole("link");
  expect(more.map((l) => l.textContent)).toEqual(["Rules", "Strategies", "Scripts", "Learn", "Settings"]);
  fireEvent.click(screen.getByRole("button", { name: "Open menu" }));
  const menu = within(screen.getByRole("navigation", { name: "Menu" })).getAllByRole("link");
  // Everything but the views a brand has not opened, and no address twice.
  const to = menu.map((l) => l.getAttribute("href"));
  for (const path of ["/rules", "/rules/guardian", "/strategies", "/scripts", "/chart?scripts=studio", "/chart?scripts=marketplace", "/training", "/settings", "/ai", "/alerts", "/calendar", "/markets", "/signals/settings"]) expect(to).toContain(path);
  for (const path of ["/admin", "/live-calls", "/events", "/traders"]) expect(to).not.toContain(path);
  expect(new Set(to).size).toBe(to.length);
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  // Signals is one page: its views are inside it.
  expect(within(screen.getByRole("navigation", { name: "Signals views" })).getAllByRole("link").map((l) => l.textContent)).toEqual([
    "Inbox",
    "Channels",
    "Channel settings",
  ]);
});

it("sends each address that moved to its new place and marks where that is", async () => {
  window.localStorage.setItem("gd.session.tmt", "ref-0");
  const current = () =>
    screen
      .getAllByRole("link")
      .filter((l) => l.getAttribute("aria-current") === "page" && l.className === "nav-link")
      .map((l) => l.textContent);
  const view = renderAt("/channels", closed);
  await waitFor(() => expect(window.location.pathname).toBe("/signals/performance"));
  await waitFor(() => expect(current()).toEqual(["Signals"]));
  view.unmount();
  const history = renderAt("/journal", closed);
  await waitFor(() => expect(window.location.pathname).toBe("/history"));
  await waitFor(() => expect(current()).toEqual(["History"]));
  history.unmount();
  const management = renderAt("/trade-management", closed);
  await waitFor(() => expect(window.location.pathname).toBe("/rules/management"));
  await waitFor(() => expect(current()).toEqual(["Rules"]));
  expect(await screen.findByRole("heading", { level: 1, name: "Trade management" }, { timeout: 10_000 })).toBeTruthy();
  // The trading desk's tab strip is gone: its parts are destinations now.
  expect(screen.queryByRole("navigation", { name: "Trading sections" })).toBeNull();
  management.unmount();
});
