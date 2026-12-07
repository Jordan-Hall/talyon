// Logging in to an MT5 account the brand already knows: only the MT5 password
// is asked for, the hub is asked for the rest, and the password never goes
// to the hub.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Hub } from "../api/hub";
import { LocalAccountProvider, type LocalAccountConnectors } from "../api/local-account-provider";
import { BROKER_SERVERS, switchWords } from "../trading/mt5-accounts";
import { LocalAccountPanel, type Mt5Directory } from "./LocalAccountPanel";

const SECRET = "PRIVATE-MT5-PASSWORD";
const profile = { client_build: 6182, server_build: 5100, environment: {}, account: { login: 17, mode: "demo", server: "VantageMarkets-Demo" } };
const accounts = [
  { id: 12, login: 17, server: "VantageMarkets-Demo", broker: "", mode: "demo", created_ms: 0 },
  { id: 13, login: 88, server: "VantageMarkets-Live 9", broker: "", mode: "real", created_ms: 0 },
];

interface Sent {
  method: string;
  url: string;
  body: string;
  headers: string;
}
let sent: Sent[] = [];

beforeEach(() => {
  sent = [];
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? "GET";
      sent.push({ method, url, body: typeof init?.body === "string" ? init.body : "", headers: JSON.stringify(init?.headers ?? {}) });
      const reply =
        method === "GET" && url === "/v1/accounts"
          ? { accounts }
          : method === "POST" && url === "/v1/accounts"
            ? { account: { id: 14, login: 555, server: "VantageMarkets-Live 3", broker: "", mode: "real", created_ms: 0 } }
            : method === "GET" && /^\/v1\/accounts\/\d+\/native-profile$/.test(url)
              ? { address: "mt5.broker.example:1950", profile }
              : null;
      return reply
        ? new Response(JSON.stringify(reply), { status: 200 })
        : new Response(JSON.stringify({ error: "not found" }), { status: 404 });
    }),
  );
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function snapshotFor(login: string, server: string) {
  return { engine: "mt5-native", account: { login, server, balance: 1000 }, liveBook: { positions: [], orders: [] }, prices: { quotes: [] } };
}

function fixture() {
  const hub = new Hub("brand");
  vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
  const directory: Mt5Directory = {
    accounts: () => hub.accounts(),
    addAccount: (account) => hub.addAccount(account),
    nativeProfile: (id) => hub.nativeProfile(id),
  };
  const native = vi.fn(async (options: Parameters<LocalAccountConnectors["native"]>[0]) => {
    const server = accounts.find((a) => String(a.login) === options.login)?.server ?? "";
    return {
      readState: () => snapshotFor(options.login, server),
      readHistory: async () => {
        throw new Error("not used");
      },
      events: () => new Promise<void>(() => {}),
      close: () => {},
    } as unknown as Awaited<ReturnType<LocalAccountConnectors["native"]>>;
  });
  const webterminal: LocalAccountConnectors["webterminal"] = vi.fn(async () => {
    throw new Error("The web has one MT5 connection.");
  });
  const provider = new LocalAccountProvider({ native, webterminal });
  render(<LocalAccountPanel provider={provider} sessionSignal={new AbortController().signal} directory={directory} brandName="TMT" />);
  return { native, webterminal, provider };
}

it("offers Log in on each registered account and asks only for the MT5 password", async () => {
  const { native, webterminal } = fixture();
  const row = await screen.findByRole("listitem", { name: "17 on VantageMarkets-Demo" });
  expect(screen.getByRole("listitem", { name: "88 on VantageMarkets-Live 9" })).toBeTruthy();
  expect(screen.getByText("Your MT5 password stays in this browser and is never sent to our servers.")).toBeTruthy();
  // Nothing about how the connection is made is asked for, and no jargon is shown.
  for (const label of [/host/i, /port/i, /profile/i, /^Connection$/, /endpoint/i]) expect(screen.queryByLabelText(label)).toBeNull();
  expect(document.body.textContent).not.toMatch(/WASM|HMAC|session cipher|compatibility profile/i);
  expect(screen.queryByText("Advanced")).toBeNull();

  fireEvent.click(within(row).getByRole("button", { name: "Log in" }));
  const form = within(row).getByRole("form", { name: "Log in to 17 on VantageMarkets-Demo" });
  expect(within(form).queryByLabelText(/Account number/)).toBeNull();
  expect(within(form).queryByLabelText(/Server/)).toBeNull();
  const submit = within(form).getByRole("button", { name: "Log in" });
  expect(submit).toHaveProperty("disabled", true);
  fireEvent.change(within(form).getByLabelText("MT5 password"), { target: { value: SECRET } });
  fireEvent.click(submit);

  await waitFor(() => expect(native).toHaveBeenCalledTimes(1));
  expect(webterminal).not.toHaveBeenCalled();
  // The browser connects with what the hub holds for the account, and the password the member typed.
  expect(native.mock.calls[0]?.[0]).toMatchObject({
    host: "mt5.broker.example",
    port: 1950,
    login: "17",
    password: SECRET,
    profileJson: JSON.stringify(profile),
  });
  // The hub was asked for the account list and that account's connection details: no password in any request.
  expect(sent.map((r) => `${r.method} ${r.url}`)).toEqual(["GET /v1/accounts", "GET /v1/accounts/12/native-profile"]);
  for (const request of sent) {
    expect(request.url).not.toContain(SECRET);
    expect(request.body).not.toContain(SECRET);
    expect(request.headers).not.toContain(SECRET);
    expect(request.body).toBe("");
  }
  expect(await screen.findByText("17 on VantageMarkets-Demo", { selector: "strong" })).toBeTruthy();
  expect(document.body.textContent).not.toContain(SECRET);
  expect(document.body.textContent).not.toMatch(/WASM|HMAC|session cipher/i);
});

it("switches account only after a confirmation that names the account being left", async () => {
  const { native, provider } = fixture();
  const row = await screen.findByRole("listitem", { name: "17 on VantageMarkets-Demo" });
  fireEvent.click(within(row).getByRole("button", { name: "Log in" }));
  fireEvent.change(within(row).getByLabelText("MT5 password"), { target: { value: SECRET } });
  fireEvent.click(within(within(row).getByRole("form")).getByRole("button", { name: "Log in" }));
  const switcher = await screen.findByRole("region", { name: "Switch account" });
  expect(within(switcher).getByText("17 on VantageMarkets-Demo")).toBeTruthy();
  expect(within(switcher).getByText("In use")).toBeTruthy();

  fireEvent.click(within(switcher).getByRole("button", { name: "Switch to 88 on VantageMarkets-Live 9" }));
  // Asking is not switching: the account in use stays until the member confirms.
  expect(native).toHaveBeenCalledTimes(1);
  expect(provider.state.kind).toBe("connected");
  const words = switchWords("17 on VantageMarkets-Demo", "88 on VantageMarkets-Live 9");
  const dialog = within(switcher).getByRole("alertdialog", { name: words.title });
  expect(within(dialog).getByText(words.body)).toBeTruthy();
  expect(words.body).toContain("This leaves 17 on VantageMarkets-Demo.");
  const confirm = within(dialog).getByRole("button", { name: words.confirm });
  expect(confirm).toHaveProperty("disabled", true);

  // Cancel leaves everything as it was.
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(within(switcher).queryByRole("alertdialog")).toBeNull();
  expect(native).toHaveBeenCalledTimes(1);

  fireEvent.click(within(switcher).getByRole("button", { name: "Switch to 88 on VantageMarkets-Live 9" }));
  const again = within(switcher).getByRole("alertdialog", { name: words.title });
  fireEvent.change(within(again).getByLabelText("MT5 password"), { target: { value: SECRET } });
  await act(async () => {
    fireEvent.click(within(again).getByRole("button", { name: words.confirm }));
  });
  await waitFor(() => expect(native).toHaveBeenCalledTimes(2));
  expect(native.mock.calls[1]?.[0]).toMatchObject({ login: "88", password: SECRET });
  expect(sent.at(-1)).toMatchObject({ method: "GET", url: "/v1/accounts/13/native-profile", body: "" });
  for (const request of sent) expect(`${request.url}${request.body}${request.headers}`).not.toContain(SECRET);
  expect(await within(await screen.findByRole("region", { name: "Switch account" })).findByText("88 on VantageMarkets-Live 9")).toBeTruthy();
});

it("adds an account by picking its server from the list, with no password, host or port", async () => {
  fixture();
  await screen.findByRole("listitem", { name: "17 on VantageMarkets-Demo" });
  const add = screen.getByRole("form", { name: "Add an MT5 account" });
  const server = within(add).getByLabelText<HTMLSelectElement>("Server");
  expect(server.tagName).toBe("SELECT");
  expect([...server.options].map((o) => o.value).filter(Boolean)).toEqual([...BROKER_SERVERS, "other"]);
  expect(within(add).queryByLabelText(/password/i)).toBeNull();
  fireEvent.change(within(add).getByLabelText("Account number"), { target: { value: "555" } });
  fireEvent.change(server, { target: { value: "VantageMarkets-Live 3" } });
  fireEvent.change(within(add).getByLabelText("Account type"), { target: { value: "real" } });
  fireEvent.click(within(add).getByRole("button", { name: "Add account" }));
  await waitFor(() => expect(sent.some((r) => r.method === "POST")).toBe(true));
  const post = sent.find((r) => r.method === "POST");
  expect(post?.url).toBe("/v1/accounts");
  expect(JSON.parse(post?.body ?? "{}")).toEqual({ login: 555, server: "VantageMarkets-Live 3", mode: "real" });
  // The new account is in the list, ready for its password.
  expect(await screen.findByRole("listitem", { name: "555 on VantageMarkets-Live 3" })).toBeTruthy();
});
