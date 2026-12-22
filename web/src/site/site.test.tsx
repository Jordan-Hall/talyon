import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Hub } from "../api/hub";
import type { Brand } from "../api/types";
import { App } from "../app/App";
import { AppProvider } from "../app/context";
import { resolveRouteSeo } from "../app/seo";
import { parseRoute } from "../app/router";
import { OrderDemo } from "./OrderDemo";
import { ReplayDemo } from "./ReplayDemo";
import { RuleDemo } from "./RuleDemo";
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

describe("the rule demo", () => {
  it.each([
    [/2 losses in a row/, 2, "$9,832.00"],
    [/NOT near the news/, 1, "$9,938.00"],
    [/1% a trade/, 1, "$9,900.00"],
  ])("lets through what %s allows, then refuses and charges nothing for it", (rule, allowed, left) => {
    render(<RuleDemo />);
    press(rule);
    for (let i = 0; i < allowed; i++) press(/Buy/);
    expect(screen.queryByRole("alert")).toBeNull();
    press(/Sell/);
    expect(within(screen.getByRole("alert")).getByText("Not placed.")).toBeTruthy();
    expect(screen.getByText(left)).toBeTruthy();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Start again" }));
    press("Start again");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("$10,000.00")).toBeTruthy();
  });

  it("makes taking a rule off wait a day, with a way to change your mind", () => {
    render(<RuleDemo />);
    press(/NOT near/);
    press(/Buy/);
    press(/Buy/);
    press("Take this note off");
    expect(screen.getByText(/Comes off in 24 hours/)).toBeTruthy();
    press("Keep it as it is");
    expect(screen.queryByText(/Comes off in 24 hours/)).toBeNull();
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
    expect(within(nav).getAllByRole("link").map((l) => l.textContent)).toEqual(["Training", "Apps", "White label", "Sign in"]);
    expect(screen.getByText("Do you sell signals?")).toBeTruthy();
  });

  it("say nothing of them where it does not, and number the steps that are left", async () => {
    at("/", plain);
    await screen.findByRole("heading", { level: 1 });
    const html = document.body.innerHTML;
    for (const gone of ["github.com", "/partners", "/training", "Do you sell signals?", "What does it cost?", "Sign up"]) expect(html).not.toContain(gone);
    expect(document.title).toBe("Acme Gold: trading rules that say no");
    expect([...document.querySelectorAll(".st-list .st-num")].map((n) => n.textContent)).toEqual(["1", "2", "3"]);
  });

  it("show a visitor the training page, with all nine tracks", async () => {
    at("/training", { ...plain, site });
    expect(await screen.findByRole("heading", { name: "Make your mistakes in here." })).toBeTruthy();
    expect(document.querySelectorAll('a[href^="/training/course/"]')).toHaveLength(10);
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
      const { title, description } = resolveRouteSeo(parseRoute(path), "Acme", "acme.example");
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
