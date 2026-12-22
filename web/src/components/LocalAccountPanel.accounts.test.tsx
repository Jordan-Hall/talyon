// Logging in to an MT5 account the brand already knows: only the MT5 password
// is asked for, the hub is asked for the rest, and the password never goes
// to the hub.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { Hub } from "../api/hub";
import { failedAt, type LoginFailure } from "../api/native-session";
import { LocalAccountProvider, type LocalAccountConnectors } from "../api/local-account-provider";
import { switchWords } from "../trading/mt5-accounts";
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
let address = "";
const icMarkets = {
  company: "Raw Trading Ltd",
  servers: [
    { name: "ICMarketsSC-Demo", company: "Raw Trading Ltd", mode: "demo", addresses: ["203.0.113.3:443"] },
    { name: "ICMarketsSC-MT5-2", company: "Raw Trading Ltd", mode: "real", addresses: ["203.0.113.2:443"] },
    { name: "ICMarketsSC-Old", company: "Raw Trading Ltd", mode: "real", addresses: [] },
  ],
};
function servers(q: string) {
  const brokers = q === "IC Markets" ? [icMarkets] : [];
  return { brokers, servers: brokers.flatMap((b) => b.servers), truncated: false, suggested: q ? [] : [{ name: "IC Markets", query: "IC Markets" }] };
}

beforeEach(() => {
  sent = [];
  address = "mt5.broker.example:1950";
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
              ? { address, profile }
              : method === "GET" && url.startsWith("/v1/mt5/servers?q=")
                ? servers(decodeURIComponent(url.split("q=")[1] ?? ""))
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
    searchMt5Servers: (q) => hub.searchMt5Servers(q),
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
  expect(sent.filter((r) => !r.url.startsWith("/v1/mt5/servers")).map((r) => `${r.method} ${r.url}`)).toEqual(["GET /v1/accounts", "GET /v1/accounts/12/native-profile"]);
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

it("adds an account by picking a broker and then its server, with no password, host or port", async () => {
  fixture();
  await screen.findByRole("listitem", { name: "17 on VantageMarkets-Demo" });
  const add = screen.getByRole("form", { name: "Add an MT5 account" });
  expect(within(add).queryByLabelText(/password/i)).toBeNull();
  fireEvent.change(within(add).getByLabelText("Account number"), { target: { value: "555" } });
  fireEvent.click(await within(add).findByRole("button", { name: "IC Markets" }));
  const list = await within(add).findByRole("region", { name: "Raw Trading Ltd" });
  expect(within(list).getByRole("button", { name: /ICMarketsSC-Old/ })).toHaveProperty("disabled", true);
  fireEvent.click(within(list).getByRole("button", { name: /ICMarketsSC-MT5-2/ }));
  // The kind of account follows the server; it stays the member's to change.
  expect(within(add).getByLabelText<HTMLSelectElement>("Account type").value).toBe("real");
  fireEvent.click(within(add).getByRole("button", { name: "Add account" }));
  await waitFor(() => expect(sent.some((r) => r.method === "POST")).toBe(true));
  const post = sent.find((r) => r.method === "POST");
  expect(JSON.parse(post?.body ?? "{}")).toEqual({ login: 555, server: "ICMarketsSC-MT5-2", mode: "real", broker: "Raw Trading Ltd" });
  // The new account is in the list, ready for its password.
  expect(await screen.findByRole("listitem", { name: "555 on VantageMarkets-Live 3" })).toBeTruthy();
});

it("lets a server the list lacks be typed", async () => {
  fixture();
  const add = await screen.findByRole("form", { name: "Add an MT5 account" });
  fireEvent.change(within(add).getByLabelText("Broker or server"), { target: { value: "Tiny-Demo" } });
  fireEvent.click(await within(add).findByRole("button", { name: /Use “Tiny-Demo”/ }));
  expect(within(add).getByText("Tiny-Demo")).toBeTruthy();
  expect(within(add).getByLabelText<HTMLSelectElement>("Account type").value).toBe("demo");
});

it("asks for more letters instead of saying a broker does not exist", async () => {
  fixture();
  const add = await screen.findByRole("form", { name: "Add an MT5 account" });
  fireEvent.change(within(add).getByLabelText("Broker or server"), { target: { value: "zz" } });
  expect(await within(add).findByText("Type at least 3 letters.")).toBeTruthy();
  fireEvent.change(within(add).getByLabelText("Broker or server"), { target: { value: "zzz" } });
  expect(await within(add).findByText(/^No broker by that name/)).toBeTruthy();
});

/** Each login ends as a session's would: at that step, or not at all. */
async function logInWith(failures: (LoginFailure | null)[]) {
  address = "a.example:1950,b.example:443,c.example:443";
  const made = fixture();
  const works = made.native.getMockImplementation()!;
  for (const failure of failures) made.native.mockImplementationOnce(async (o) => { if (failure) throw failedAt(new Error("closed"), failure); return works(o); });
  const row = await screen.findByRole("listitem", { name: "17 on VantageMarkets-Demo" });
  fireEvent.click(within(row).getByRole("button", { name: "Log in" }));
  fireEvent.change(within(row).getByLabelText("MT5 password"), { target: { value: SECRET } });
  await act(async () => { fireEvent.click(within(within(row).getByRole("form")).getByRole("button", { name: "Log in" })); });
  return made.native;
}

it("tries the broker's next access point when one does not answer", async () => {
  const native = await logInWith(["unreachable", null]);
  await waitFor(() => expect(native).toHaveBeenCalledTimes(2));
  expect(native.mock.calls.map((c) => c[0].host)).toEqual(["a.example", "b.example"]);
  expect(await screen.findByRole("region", { name: "Switch account" })).toBeTruthy();
});

it("sends a refused password once, however many access points the broker has", async () => {
  const native = await logInWith(["refused"]);
  expect(await screen.findByText("Could not log in. Check the MT5 password and try again.")).toBeTruthy();
  expect(native).toHaveBeenCalledTimes(1);
});

it("does not blame the password when the account would not open or nothing answered", async () => {
  const native = await logInWith(["account"]);
  expect(await screen.findByText(/accepted the login, but the account could not be opened/)).toBeTruthy();
  expect(native).toHaveBeenCalledTimes(1);
  cleanup();
  const all = await logInWith(["unreachable", "unreachable", "unreachable"]);
  expect(await screen.findByText(/did not answer/)).toBeTruthy();
  expect(all).toHaveBeenCalledTimes(3);
});
