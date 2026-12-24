import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Hub } from "../api/hub";
import { failedAt } from "../api/native-session";
import type { DeskAccount } from "../api/paper-desk";
import { Desk, deskFor, type AccountsView } from "../trading/desk";
import type { Mt5Search } from "../trading/mt5-accounts";

const { app } = vi.hoisted(() => ({ app: vi.fn() }));
vi.mock("../app/context", () => ({ useApp: app }));
import { AccountChip, AccountsSheet } from "./AccountsSheet";

const SECRET = "hunter2-Secret";
const user = { id: 7, tenant_id: "brand", email: "member@example.invalid", name: "Member", role: "customer", provider: false, must_change_password: false };
const tokens = { access_token: "a", access_expires_in: 900, refresh_token: "r", refresh_expires_in: 86400, user };
const demo = { id: 12, login: 17, server: "VantageMarkets-Demo", broker: "", mode: "demo", created_ms: 0 } as DeskAccount;
const real = { id: 13, login: 88, server: "VantageMarkets-Live 9", broker: "", mode: "real", created_ms: 0 } as DeskAccount;
const servers: Mt5Search = {
  suggested: [{ name: "Vantage", query: "vantage" }], truncated: false,
  brokers: [{ company: "Vantage Markets", servers: [{ name: "VantageMarkets-Demo", company: "Vantage Markets", mode: "demo", addresses: ["a.example:443"] }] }],
} as unknown as Mt5Search;

let hub: Hub, desk: Desk, sent: string[];
async function open(view: AccountsView, inUse: DeskAccount | null = null) {
  hub = new Hub("brand");
  hub.session.accept(tokens);
  vi.spyOn(hub, "accounts").mockResolvedValue([demo, real] as never);
  vi.spyOn(hub, "searchMt5Servers").mockImplementation(async (q) => (/^van/i.test(q) || !q ? servers : { ...servers, brokers: [] }));
  app.mockReturnValue({ hub, user, brand: { id: "brand", name: "Brand" } });
  desk = deskFor(hub);
  const shown = { ...desk.getView(), accounts: [demo, real] };
  vi.spyOn(desk, "connect").mockResolvedValue(undefined);
  if (inUse) { const now = { ...shown, link: { state: "on", account: inUse, hosted: false }, account: inUse, sheet: view }; Object.assign(desk, { getView: () => now }); }
  render(<><AccountChip /><AccountsSheet /></>);
  await act(async () => { desk.open(view); });
  if (!inUse) await waitFor(() => expect(desk.getView().accounts).toHaveLength(2));
}
beforeEach(() => {
  sent = [];
  window.localStorage.clear();
  vi.stubGlobal("fetch", vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
    sent.push(`${String(url)} ${String(init?.body ?? "")}`);
    return new Response(JSON.stringify(String(url).includes("/paper/accounts") ? { accounts: [] } : { error: "not found" }), { status: String(url).includes("/paper/accounts") ? 200 : 404 });
  }));
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

const type = (label: string | RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const logIn = async () => { await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Log in" })); }); };

it("asks only for the password of an account it knows, and keeps it off the page and out of every request", async () => {
  await open({ at: "list" });
  fireEvent.click(await screen.findByRole("button", { name: /17, VantageMarkets-Demo/ }));
  const box = screen.getByRole("dialog", { name: "Log in to MT5" });
  expect(within(box).queryByLabelText(/account number|server|host|port/i)).toBeNull();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Log in" }).disabled).toBe(true);
  type("MT5 password", SECRET);
  await logIn();
  expect(desk.connect).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 12 }), SECRET, undefined);
  expect(document.body.innerHTML).not.toContain(SECRET);
  expect(sent.join()).not.toContain(SECRET);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("names the account it logs out of before another is logged in to", async () => {
  await open({ at: "login", id: 13 }, demo);
  expect(screen.getByText(/This logs out of 17 on VantageMarkets-Demo in this browser/)).toBeTruthy();
});

it("sends a refused password once, clears it, and says to check it", async () => {
  await open({ at: "login", id: 12 });
  vi.mocked(desk.connect).mockRejectedValue(failedAt(new Error("x"), "refused"));
  type("MT5 password", SECRET);
  await logIn();
  expect(await screen.findByText("Could not log in. Check the MT5 password and try again.")).toBeTruthy();
  expect(desk.connect).toHaveBeenCalledTimes(1);
  expect(screen.getByLabelText<HTMLInputElement>("MT5 password").value).toBe("");
});

it("does not blame the password when it was not the password", async () => {
  await open({ at: "login", id: 12 });
  for (const [why, words] of [["account", /accepted the login, but the account could not be opened/], ["unreachable", /did not answer/]] as const) {
    vi.mocked(desk.connect).mockRejectedValue(failedAt(new Error("x"), why));
    type("MT5 password", SECRET);
    await logIn();
    expect(await screen.findByText(words)).toBeTruthy();
    expect(screen.queryByText(/Check the MT5 password/)).toBeNull();
  }
});

it("adds an account by its broker and server, with no address to type", async () => {
  await open({ at: "mt5" });
  const add = vi.spyOn(hub, "addAccount").mockResolvedValue({ ...demo, id: 14, login: 555 } as never);
  fireEvent.click(await screen.findByRole("button", { name: "Vantage" }));
  fireEvent.click(await screen.findByRole("button", { name: /VantageMarkets-Demo/ }));
  expect(screen.queryByLabelText(/host|port|address/i)).toBeNull();
  type("Account number", "55x");
  type("MT5 password", SECRET);
  await logIn();
  expect(await screen.findByText("The account number is the digits MT5 shows as your login.")).toBeTruthy();
  expect(add).not.toHaveBeenCalled();
  type("Account number", " 555 ");
  type("MT5 password", SECRET);
  await logIn();
  expect(add).toHaveBeenCalledExactlyOnceWith({ login: 555, server: "VantageMarkets-Demo", mode: "demo", broker: "Vantage Markets" });
  expect(desk.connect).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 14 }), SECRET, undefined);
});

it("logs in to an account already on the list instead of adding it twice", async () => {
  await open({ at: "mt5" });
  const add = vi.spyOn(hub, "addAccount");
  fireEvent.click(await screen.findByRole("button", { name: "Vantage" }));
  fireEvent.click(await screen.findByRole("button", { name: /VantageMarkets-Demo/ }));
  type("Account number", "17");
  type("MT5 password", SECRET);
  await logIn();
  expect(add).not.toHaveBeenCalled();
  expect(desk.connect).toHaveBeenCalledWith(expect.objectContaining({ id: 12 }), SECRET, undefined);
});

it("takes a typed server the list lacks, and asks for more letters before saying there is none", async () => {
  await open({ at: "mt5" });
  type(/^Broker or server/, "Zq");
  expect(await screen.findByText("Type at least 3 letters.")).toBeTruthy();
  type(/^Broker or server/, "Zquare-Live");
  fireEvent.click(await screen.findByRole("button", { name: /Use “Zquare-Live”/ }));
  expect(screen.getByRole<HTMLInputElement>("radio", { name: "Real money" }).checked).toBe(true);
});

it("makes a paper account where every account is made", async () => {
  await open({ at: "add" });
  fireEvent.click(screen.getByRole("button", { name: /New paper account/ }));
  fireEvent.click(screen.getByRole("button", { name: /100k prop/ }));
  expect(screen.getByLabelText<HTMLInputElement>("Starting balance").value).toBe("100000");
  expect(screen.getByLabelText<HTMLInputElement>("Daily loss, %").value).toBe("5");
  type("Starting balance", "5");
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Create and use it" })); });
  expect(screen.getByRole("alert").textContent).toMatch(/The balance must be between/);
});

it("lets power users save a local loopback relay and rejects remote relay URLs", async () => {
  await open({ at: "login", id: 12 });
  expect(screen.getByRole("link", { name: /desktop, phone, or Chrome installed app/i })).toBeTruthy();
  expect(screen.getByText(/Read-only investor passwords work too/i)).toBeTruthy();
  type("Local relay URL", "wss://remote.example:443");
  fireEvent.click(screen.getByRole("button", { name: "Save relay" }));
  expect(screen.getByRole("alert").textContent).toMatch(/127\.0\.0\.1, localhost/);
  type("Local relay URL", "ws://127.0.0.1:9443/");
  fireEvent.click(screen.getByRole("button", { name: "Save relay" }));
  expect(window.localStorage.getItem("talyon.localRelayUrl")).toBe("ws://127.0.0.1:9443");
  expect(screen.getByText(/Using your local relay/i)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Use default blind relay" }));
  expect(window.localStorage.getItem("talyon.localRelayUrl")).toBeNull();
});
