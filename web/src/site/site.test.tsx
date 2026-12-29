import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { App } from "../app/App";
import { AppProvider } from "../app/context";
import { resolveRouteSeo } from "../app/seo";
import { LimitDemo } from "./LimitDemo";
import { OrderDemo } from "./OrderDemo";
import { earlierName } from "../pages/getApp";
import { ReplayDemo } from "./ReplayDemo";
import { streak } from "./TrainingLanding";

const site = { name: "Own Name", app: "own", signal_free: true, training: true, partners: true, package: "own-app", package_files: "OwnApp" };
const plain: Brand = { id: "acme", name: "Acme Gold", accent: "#3366FF", logo_url: null, registration: "closed" };

beforeEach(() => {
  window.localStorage.clear();
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "not found" }), { status: 404 })));
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

function at(path: string, brand: Brand) {
  window.history.replaceState(null, "", path);
  return wrap(<App />, brand);
}
const wrap = (page: ReactNode, brand = plain) =>
  render(
    <AppProvider hub={new Hub(brand.id)} brand={brand}>
      {page}
    </AppProvider>,
  );
const press = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

describe("the limit demo", () => {
  const size = (lots: number, stop: number) => {
    fireEvent.change(screen.getByLabelText(/Trade size/), { target: { value: String(lots) } });
    fireEvent.change(screen.getByLabelText(/Distance to your stop/), { target: { value: String(stop) } });
  };

  it("refuses an order over the limit, and lets it through once it fits", () => {
    render(<LimitDemo />);
    expect(screen.getByText("Not placed.")).toBeTruthy();
    expect(screen.getByText("1.23%")).toBeTruthy();
    size(0.1, 410);
    expect(screen.getByText("Within your limit.")).toBeTruthy();
    expect(screen.getByText(/lose \$41.00/)).toBeTruthy();
  });

  it("allows a trade that risks exactly the limit, and follows a new one", () => {
    render(<LimitDemo />);
    press("2%");
    size(0.2, 1000);
    expect(screen.getByText("Within your limit.")).toBeTruthy();
    press("0.5%");
    expect(screen.getByText("Not placed.")).toBeTruthy();
  });
});

it("starts an order with no stop or target, and moves one only when asked", () => {
  render(<OrderDemo />);
  expect(screen.getByText(/We don’t add them for you/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Stop/ })).toBeNull();
  press("Add a stop");
  fireEvent.keyDown(screen.getByRole("button", { name: /Stop, lose \$45.00/ }), { key: "ArrowDown" });
  const handle = screen.getByRole("button", { name: /Stop, lose \$50.00/ });
  for (let i = 0; i < 30; i++) fireEvent.keyDown(handle, { key: "ArrowUp" });
  expect(screen.getByRole("button", { name: /Stop, lose \$5.00/ })).toBeTruthy();
  press("Remove the stop");
  expect(screen.queryByRole("button", { name: /Stop, lose/ })).toBeNull();
});

it("uncovers the replay to the end and starts it again", () => {
  render(<ReplayDemo />);
  press(/Buy/);
  press("Close the trade");
  expect(screen.getByText("$0.00")).toBeTruthy();
  for (let i = 0; i < 22; i++) press("Show the next candle");
  expect(screen.queryByRole("button", { name: /Buy/ })).toBeNull();
  press("Cover it up again");
  expect(screen.getByRole("button", { name: /Buy/ })).toBeTruthy();
});

it("works out what a losing streak costs", () => {
  expect(streak(2, 6)).toEqual({ left: 89, need: 13 });
  expect(streak(10, 20)).toEqual({ left: 12, need: 723 });
});

describe("each brand's pages", () => {
  it("offer training, white label and the code only where the brand has them", async () => {
    at("/", { ...plain, registration: "open", site });
    const nav = await screen.findByRole("navigation", { name: "Main" });
    expect(within(nav).getAllByRole("link").map((l) => l.textContent)).toEqual(["Training", "Download", "For communities", "Sign in"]);
    expect(screen.getByText("Do you sell signals?")).toBeTruthy();
  });

  it("say nothing of them, or of Talyon, where it does not", async () => {
    at("/", plain);
    await screen.findByRole("heading", { level: 1 });
    const html = document.body.innerHTML;
    for (const gone of ["github.com", "/partners", "/training", "Do you sell signals?", "Who else is using it?", "Traders pay nothing", "Talyon", "Sign up"]) expect(html).not.toContain(gone);
    expect(document.title).toBe("Acme Gold: the MT5 trading desk that enforces your rules");
    expect([...document.querySelectorAll(".st-thirds .st-num")].map((n) => n.textContent)).toEqual(["1", "2", "3"]);
  });

  it("show Talyon's AI benchmarks on Talyon's own site only", async () => {
    at("/benchmarks", { ...plain, name: "Talyon", site: { ...site, name: "Talyon" } });
    expect(await screen.findByRole("heading", { level: 1, name: "Talyon-TradeBench v1.4" })).toBeTruthy();
    cleanup();
    at("/benchmarks", { ...plain, site });
    expect(await screen.findByRole("heading", { name: "Page not found" })).toBeTruthy();
    expect(document.body.textContent).not.toContain("Talyon");
  });

  it("show a visitor the training page, with all nine tracks", async () => {
    at("/training", { ...plain, site });
    expect(await screen.findByRole("heading", { name: "Make your mistakes in here." })).toBeTruthy();
    expect(document.querySelectorAll('a[href^="/training/course/"]')).toHaveLength(10);
  });

  it("keep the title each page is listed under once the page has loaded", async () => {
    for (const [path, title] of [["/training/tools", /calculators/], ["/training/course/gold-fundamentals", /How to trade gold/], ["/licences", /font licences/]] as const) {
      at(path, { ...plain, site });
      await screen.findByRole("heading", { level: 1 });
      await vi.waitFor(() => expect(document.querySelector(".page")).toBeTruthy());
      expect(document.title).toMatch(title);
      cleanup();
    }
  });

  it("offer no Android download when there is none", async () => {
    at("/app", { ...plain, site });
    fireEvent.click(await screen.findByRole("button", { name: "Android phone" }));
    expect(await screen.findByRole("heading", { name: "No Android app to download yet." })).toBeTruthy();
    expect(screen.queryByText("Download for Android")).toBeNull();
    expect(document.body.textContent).not.toContain("ready now");
  });

  it("describe themselves without promising a stop the trader did not ask for", () => {
    for (const path of ["/", "/training", "/app", "/partners", "/affiliates"]) {
      const { title, description } = resolveRouteSeo(path, { name: "Acme", training: true, partners: true }, "acme.example");
      expect(`${title} ${description}`).not.toMatch(/always sit|WinUI|SwiftUI|GTK/);
    }
  });
});

it("follows the device's light or dark setting until the visitor picks one", () => {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query.includes("dark"),
    addEventListener() {},
    removeEventListener() {},
  }));
  const isDark = () => document.querySelector(".st[data-dark='true']") !== null;
  const first = at("/", plain);
  expect(isDark()).toBe(true);
  fireEvent.change(screen.getByLabelText("Theme"), { target: { value: "light" } });
  expect(isDark()).toBe(false);
  first.unmount();
  at("/", plain);
  expect(isDark()).toBe(false);
});

it("opens the phone menu, and Escape closes it and gives the keyboard back", () => {
  at("/", plain);
  const menu = screen.getByRole("button", { name: "Menu" });
  fireEvent.click(menu);
  expect(menu.getAttribute("aria-expanded")).toBe("true");
  fireEvent.keyDown(document, { key: "Escape" });
  expect(menu.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(menu);
});

it("shows Talyon's own pages its pictures, and says it is new", async () => {
  at("/", { ...plain, name: "Talyon", site: { ...site, name: "Talyon" } });
  expect(await screen.findByText("Who else is using it?")).toBeTruthy();
  expect(screen.getByAltText(/open practice trade/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "I take too many trades" }));
  expect(screen.getByText("At most 2 trades a day")).toBeTruthy();
});

it("says what the downloads are called only while it differs from the site's name", () => {
  expect(earlierName("TradingFieldGuide", "Talyon")).toBe("Trading Field Guide");
  expect(earlierName("OwnApp", "Own App")).toBeNull();
  expect(earlierName("Talyon", "Talyon")).toBeNull();
});

it("keeps each desktop download on its own published file and name", async () => {
  const published: Record<string, object> = {
    "/pkg/windows/latest.json": { brand: "own", version: "1.3.0", url: "https://x.test/pkg/windows/Talyon-Setup-x64.exe" },
    "/pkg/macos/latest.json": { brand: "own", version: "1.0.2", url: "https://x.test/pkg/macos/TradingFieldGuide-macOS.zip" },
  };
  vi.stubGlobal("fetch", vi.fn(async (url: string) => new Response(JSON.stringify(published[url] ?? {}), { status: published[url] ? 200 : 404 })));
  const talyon = { ...plain, name: "Talyon", site: { ...site, name: "Talyon", package_files: "Talyon" } };
  const link = (name: string) => screen.findByRole("link", { name }).then((a) => a.getAttribute("href"));
  at("/app?os=macos", talyon);
  expect(await screen.findByText("Trading Field Guide")).toBeTruthy();
  expect(await link("Download for Mac")).toBe("https://x.test/pkg/macos/TradingFieldGuide-macOS.zip");
  cleanup();
  at("/app?os=windows", talyon);
  expect(await screen.findByText(/Version 1.3.0/)).toBeTruthy();
  expect(await link("Download for Windows")).toBe("https://x.test/pkg/windows/Talyon-Setup-x64.exe");
  expect(screen.queryByText(/our earlier name/)).toBeNull();
  cleanup();
  // Another brand's site never offers this one's file.
  at("/app?os=macos", { ...plain, site: { ...site, app: "other" } });
  expect(await link("Download for Mac")).toBe("/pkg/macos/OwnApp-macOS.zip");
});

it("says the Windows app can trade only when its release file does", async () => {
  const talyon = { ...plain, name: "Talyon", site: { ...site, name: "Talyon", package_files: "Talyon" } };
  const publish = (more: object) =>
    vi.stubGlobal("fetch", vi.fn(async (url: string) =>
      url === "/pkg/windows/latest.json"
        ? new Response(JSON.stringify({ brand: "own", version: "1.3.0", url: "https://x.test/Talyon-Setup-x64.exe", ...more }))
        : new Response("{}", { status: 404 })));
  publish({});
  at("/app?os=windows", talyon);
  expect(await screen.findByText(/Version 1.3.0/)).toBeTruthy();
  expect(screen.getByText(/view only in it for now/)).toBeTruthy();
  expect(screen.getByText("Its own app. Broker accounts are view only")).toBeTruthy();
  cleanup();
  publish({ trading: true });
  at("/app?os=windows", talyon);
  expect(await screen.findByText(/It can place real trades/)).toBeTruthy();
  expect(screen.queryByText(/accounts are view only/)).toBeNull();
  cleanup();
  at("/", talyon);
  expect(await screen.findByText(/the app for Android or Windows/)).toBeTruthy();
});

it("calls Linux a real app only from the version that is one", async () => {
  const talyon = { ...plain, name: "Talyon", site: { ...site, name: "Talyon", package_files: "Talyon" } };
  const publish = (more: object) =>
    vi.stubGlobal("fetch", vi.fn(async (url: string) =>
      url === "/pkg/linux/latest.json"
        ? new Response(JSON.stringify({ brand: "own", version: "1.3.0", url: "https://x.test/Talyon-x86_64.AppImage", size: 588, ...more }))
        : new Response("{}", { status: 404 })));
  publish({});
  at("/app?os=linux", talyon);
  expect(await screen.findByRole("heading", { name: "A real Linux app." })).toBeTruthy();
  expect(screen.getByText(/view only in it for now/)).toBeTruthy();
  // The file in the feed is the small one for old systems, so its size is not the app's.
  expect(screen.getByText(/Version 1.3.0\. Needs .*Ubuntu 24.04/)).toBeTruthy();
  expect(screen.getByRole("rowheader", { name: "Linux" })).toBeTruthy();
  expect(screen.getByRole("rowheader", { name: "Mac" })).toBeTruthy();
  cleanup();
  publish({ trading: true });
  at("/app?os=linux", talyon);
  expect(await screen.findByText(/can place real trades/)).toBeTruthy();
  cleanup();
  publish({ version: "1.0.2" });
  at("/app?os=linux", talyon);
  expect(await screen.findByText(/The full Linux app is being built/)).toBeTruthy();
  expect(screen.getByRole("rowheader", { name: "Mac and Linux" })).toBeTruthy();
});

it("judges the Android app's name by its own release file, not the desktop files", async () => {
  const talyon = { ...plain, name: "Talyon", site: { ...site, name: "Talyon", package: "trading-field-guide", package_files: "Talyon" } };
  const publish = (more: object) =>
    vi.stubGlobal("fetch", vi.fn(async (url: string) =>
      String(url).startsWith("/v1/app/own/")
        ? new Response(JSON.stringify({ version_code: 5, version_name: "1.0.5", size: 1, ...more }))
        : new Response("{}", { status: 404 })));
  publish({});
  at("/app?os=android", talyon);
  expect(await screen.findByText("Trading Field Guide")).toBeTruthy();
  cleanup();
  publish({ app_name: "Talyon" });
  at("/app?os=android", talyon);
  expect(await screen.findByText(/Version 1.0.5/)).toBeTruthy();
  expect(screen.queryByText(/our earlier name/)).toBeNull();
});
