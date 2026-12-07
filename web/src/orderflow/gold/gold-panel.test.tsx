import { GOLD } from "./markets";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../OrderflowChart", () => ({ OrderflowChart: () => <div data-testid="chart" /> }));
vi.mock("../../wasm/policy", () => ({ loadExecutionPolicy: async () => ({}) }));

import { fixtureLines } from "../fixture";
import { OrderflowView } from "../OrderflowView";
import { resetTransportChoice } from "../stream";
import { forgetCredentials, heldCredentials, holdCredentials, loadGoldPrefs, saveGoldPrefs } from "./credentials";
import { FakeSocket, fakeEngine } from "./fakes";
import { GoldDataPanel } from "./GoldDataPanel";
import { checkAddress, LEGAL_TEXT, splitPasted } from "./providers";
import { GoldRunner, type RunnerDeps } from "./runner";

const TOKEN = "tok-SECRET-123";
const ADDRESS = "wss://feed.example/dxlink-ws";
const START = Date.UTC(2026, 9, 3, 14);

function deps(script?: (s: FakeSocket) => void): RunnerDeps {
  const { engine } = fakeEngine();
  return {
    engine: async () => engine,
    now: () => START,
    open: (url) => { const s = new FakeSocket(url); if (script) queueMicrotask(() => script(s)); return s; },
  };
}

function everything(store: Storage): string {
  let out = "";
  for (let i = 0; i < store.length; i++) { const k = store.key(i)!; out += `${k}=${store.getItem(k)}\n`; }
  return out;
}

beforeEach(() => { localStorage.clear(); sessionStorage.clear(); });
afterEach(() => { cleanup(); forgetCredentials(1); forgetCredentials(null); vi.unstubAllGlobals(); resetTransportChoice(); });

function panel(props: Partial<Parameters<typeof GoldDataPanel>[0]> = {}) {
  const runner = new GoldRunner(deps());
  const onSource = vi.fn();
  render(<GoldDataPanel userId={1} runner={runner} brandOffered={false} source="own" onSource={onSource} liveLine="Nothing is live for gold yet." now={() => START} testDeps={deps()} {...props} />);
  return { runner, onSource };
}

const field = (label: string) => screen.getByLabelText(label) as HTMLInputElement;

describe("Connect your gold data", () => {
  it("shows the sources, the providers with their reasons and the exact wording", () => {
    panel();
    expect(screen.getByText(LEGAL_TEXT)).toBeTruthy();
    expect(LEGAL_TEXT).toBe("You need your own real-time CME data subscription for non-professional use. Your key stays in this browser. We never see it and it is never sent to our servers.");
    expect((screen.getByLabelText("Your own data (COMEX futures)") as HTMLInputElement).checked).toBe(true);
    expect(screen.queryByLabelText("Your brand's data")).toBeNull();
    const broker = screen.getByLabelText(/Broker depth: this broker's own liquidity, not the whole market/) as HTMLInputElement;
    expect(broker.disabled).toBe(true);
    expect(document.body.textContent).toMatch(/not available yet/);
    const options = [...document.querySelectorAll("option")];
    expect(options.find((o) => o.value === "dxfeed")?.disabled).toBe(false);
    for (const id of ["databento", "rithmic", "cqg", "barchart"]) expect(options.find((o) => o.value === id)?.disabled).toBe(true);
    expect(document.body.textContent).toMatch(/Databento: Not available in a browser/);
    expect(document.body.textContent).toMatch(/Rithmic: Not available yet: this provider must approve this platform/);
    expect(screen.getByLabelText("Price levels (glbx)")).toBeTruthy();
    expect(screen.getByLabelText("Every order (GLBX)")).toBeTruthy();
    expect(screen.getByLabelText("GC: gold, 100 oz")).toBeTruthy();
    expect(screen.getByLabelText("MGC: micro gold, 10 oz")).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/reverse/i);
  });

  it("fills both boxes from one paste, and never guesses a key", () => {
    panel();
    const msg = `Your address is ${ADDRESS}. Your token: ${TOKEN}`;
    fireEvent.paste(field("Address"), { clipboardData: { getData: () => msg } });
    expect(field("Address").value).toBe(ADDRESS);
    expect(field("Key").value).toBe(TOKEN);
    expect(splitPasted(ADDRESS)).toBeNull();
    expect(splitPasted(`${ADDRESS} abcdefgh12345678 abcdefgh87654321`)).toBeNull();
    expect(splitPasted(`${ADDRESS} abcdefgh12345678`)?.token).toBe("abcdefgh12345678");
    expect(splitPasted("token: abcdefgh12345678")).toBeNull();
  });

  it("says how to buy the data, in order, and hides the technical choices", () => {
    panel();
    const buy = screen.getByText(/how to buy it/).closest("details")!;
    expect(buy.querySelectorAll("li")).toHaveLength(5);
    expect(buy.querySelector("a")?.getAttribute("href")).toMatch(/^https:/);
    expect((screen.getByLabelText("Price levels (glbx)").closest("details") as HTMLDetailsElement).open).toBe(false);
  });

  it("offers the brand's data only when the brand does", () => {
    const { onSource } = panel({ brandOffered: true });
    fireEvent.click(screen.getByLabelText("Your brand's data"));
    expect(onSource).toHaveBeenCalledWith("brand");
  });

  it("accepts only wss:// addresses and never repeats the address", () => {
    expect(checkAddress("ws://feed.example")).toMatchObject({ ok: false });
    expect(checkAddress("https://feed.example")).toMatchObject({ ok: false });
    const withKey = checkAddress(`wss://me:${TOKEN}@feed.example`);
    expect(withKey).toEqual({ ok: false, reason: "Put your key in the key box, not in the address." });
    for (const bad of ["", "nonsense", `ws://x/?k=${TOKEN}`]) {
      const r = checkAddress(bad);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.reason).not.toContain(TOKEN);
    }
    expect(checkAddress(` ${ADDRESS} `)).toEqual({ ok: true, url: ADDRESS });
  });

  it("refuses a ws:// address before connecting", () => {
    const { runner } = panel();
    const connect = vi.spyOn(runner, "connect");
    fireEvent.change(field("Address"), { target: { value: "ws://feed.example" } });
    fireEvent.change(field("Key"), { target: { value: TOKEN } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(screen.getByRole("alert").textContent).toBe("▲ Only secure addresses starting with wss:// are accepted.");
    expect(connect).not.toHaveBeenCalled();
  });

  it("keeps the key in memory only, or in this tab when asked; never in localStorage or a request", async () => {
    const fetcher = vi.fn();
    vi.stubGlobal("fetch", fetcher);
    const { runner } = panel();
    const connect = vi.spyOn(runner, "connect");
    fireEvent.change(field("Address"), { target: { value: ADDRESS } });
    fireEvent.change(field("Key"), { target: { value: TOKEN } });
    fireEvent.click(screen.getByRole("button", { name: "Connect" }));
    await act(async () => { await Promise.resolve(); });
    expect(connect).toHaveBeenCalledWith({ address: ADDRESS, token: TOKEN, depth: "glbx", root: "GC" }, GOLD);
    expect(everything(localStorage)).not.toContain(TOKEN);
    expect(everything(localStorage)).not.toContain("feed.example");
    expect(everything(sessionStorage)).not.toContain(TOKEN);
    expect(heldCredentials(1, sessionStorage)?.creds.token).toBe(TOKEN);
    // Ticking "Remember" puts it in this tab's storage only.
    fireEvent.click(screen.getByLabelText("Remember until I close this tab"));
    expect(everything(sessionStorage)).toContain(TOKEN);
    expect(everything(localStorage)).not.toContain(TOKEN);
    // Unticking takes it out again.
    fireEvent.click(screen.getByLabelText("Remember until I close this tab"));
    expect(everything(sessionStorage)).not.toContain(TOKEN);
    fireEvent.click(screen.getByLabelText("Remember until I close this tab"));
    fireEvent.click(screen.getByRole("button", { name: "Forget my key" }));
    expect(everything(sessionStorage)).not.toContain(TOKEN);
    expect(heldCredentials(1, sessionStorage)).toBeNull();
    expect(field("Key").value).toBe("");
    expect(fetcher).not.toHaveBeenCalled();
    runner.disconnect();
  });

  it("saved choices hold only what is not secret", () => {
    saveGoldPrefs(1, { ...loadGoldPrefs(1), root: "MGC", ...({ token: TOKEN, address: ADDRESS } as object) });
    expect(everything(localStorage)).not.toContain(TOKEN);
    expect(everything(localStorage)).not.toContain(ADDRESS);
    expect(loadGoldPrefs(1).root).toBe("MGC");
    holdCredentials(1, { address: ADDRESS, token: TOKEN, depth: "glbx", root: "GC" }, false, sessionStorage);
    expect(everything(localStorage) + everything(sessionStorage)).not.toContain(TOKEN);
  });

  it("tests the connection and reports it plainly", async () => {
    panel({ testDeps: deps((s) => { s.accept(); s.receive('{"type":"FEED_DATA","channel":1,"data":[]}'); }) });
    fireEvent.change(field("Address"), { target: { value: ADDRESS } });
    fireEvent.change(field("Key"), { target: { value: TOKEN } });
    fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
    expect(await screen.findByText(/Connected. Gold prices are arriving for December 2026 \(GCZ6\)./)).toBeTruthy();
    expect(document.body.textContent).not.toContain(TOKEN);
  });
});

describe("the XAUUSD chart", () => {
  const hubWith = (offered: boolean) => ({
    session: { accessToken: async () => "t" },
    call: vi.fn(async () => ({ enabled: true, symbols: [{ sym: "BTCUSD", source: "Exchange data", pd: 2, qd: 8, lot: 10000, venues: [], res: [1000] }], brand_gold: { offered, certified: true } })),
  });
  const sse = () => {
    const body = fixtureLines().map((l) => `event: orderflow\ndata: ${JSON.stringify(l)}\n\n`).join("");
    const f = vi.fn(async (_url: string, _init?: RequestInit) => new Response(body, { headers: { "Content-Type": "text/event-stream" } }));
    vi.stubGlobal("fetch", f);
    vi.stubGlobal("WebSocket", vi.fn());
    return f;
  };

  it("own data: the panel shows and the hub is never asked for gold", { timeout: 30_000 }, async () => {
    const f = sse();
    const runner = new GoldRunner(deps());
    render(<OrderflowView hub={hubWith(false) as never} userId={1} dark={true} goldRunner={runner} />);
    await act(async () => { await new Promise((r) => setTimeout(r, 100)); });
    fireEvent.change(screen.getByLabelText("Market"), { target: { value: "XAUUSD" } });
    await act(async () => { await new Promise((r) => setTimeout(r, 100)); });
    expect(screen.getByText("Connect your gold data")).toBeTruthy();
    expect(document.body.textContent).toMatch(/Nothing is live for gold yet/);
    expect(f.mock.calls.some((c) => String(c[0]).includes("XAUUSD"))).toBe(false);
    expect(screen.queryByLabelText("Your brand's data")).toBeNull();
  });

  it("brand data: the hub's stream with sym XAUUSD", { timeout: 30_000 }, async () => {
    saveGoldPrefs(1, { ...loadGoldPrefs(1), source: "brand" });
    const f = sse();
    render(<OrderflowView hub={hubWith(true) as never} userId={1} dark={true} goldRunner={new GoldRunner(deps())} />);
    await act(async () => { await new Promise((r) => setTimeout(r, 100)); });
    fireEvent.change(screen.getByLabelText("Market"), { target: { value: "XAUUSD" } });
    await vi.waitFor(() => expect(f.mock.calls.some((c) => /\/v1\/stream\/sse\?orderflow=XAUUSD&/.test(String(c[0])))).toBe(true));
  });
});
