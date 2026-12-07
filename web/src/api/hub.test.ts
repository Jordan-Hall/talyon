import { afterEach, describe, expect, it, vi } from "vitest";

import { Hub } from "./hub";
import { Session, type TokenStore } from "./session";
import type { Tokens } from "./types";

type Call = { url: string; method: string; body: unknown; auth: string | null };

function fakeFetch(reply: (c: Call) => { status: number; body: unknown }) {
  const calls: Call[] = [];
  const f = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const headers = new Headers(init?.headers);
    const call: Call = {
      url: String(input),
      method: init?.method ?? "GET",
      body: typeof init?.body === "string" ? JSON.parse(init.body) : undefined,
      auth: headers.get("Authorization"),
    };
    calls.push(call);
    const r = reply(call);
    return new Response(JSON.stringify(r.body), { status: r.status, headers: { "Content-Type": "application/json" } });
  });
  vi.stubGlobal("fetch", f);
  return calls;
}

afterEach(() => vi.unstubAllGlobals());

function store(): TokenStore {
  let v: string | null = null;
  return { get: () => v, set: (t) => (v = t), clear: () => (v = null) };
}

const tokens: Tokens = {
  access_token: "acc",
  access_expires_in: 900,
  refresh_token: "ref",
  refresh_expires_in: 100,
  user: { id: 1, tenant_id: "tmt", email: "a@b.co", name: "", role: "customer", provider: false, must_change_password: false },
};

function signedInHub(): Hub {
  const session = new Session({
    brand: "tmt",
    store: store(),
    lock: (_n, run) => run(),
    refresh: async () => tokens,
    logout: async () => undefined,
  });
  session.accept(tokens);
  return new Hub("tmt", session);
}

describe("Hub", () => {
  it("signs in to this site's brand, as the website", async () => {
    const calls = fakeFetch(() => ({ status: 200, body: tokens }));
    const hub = new Hub("tmt", new Session({ brand: "tmt", store: store(), lock: (_n, run) => run(), refresh: async () => tokens, logout: async () => undefined }));
    const r = await hub.signIn(" a@b.co ", "pw-123456789");
    expect(r.kind).toBe("signed-in");
    expect(calls[0]?.url).toBe("/v1/auth/login");
    expect(calls[0]?.body).toEqual({ tenant: "tmt", email: "a@b.co", password: "pw-123456789", device: "Website" });
    expect(hub.session.currentUser?.tenant_id).toBe("tmt");
  });

  it("links an MT5 account with its number and server only", async () => {
    const calls = fakeFetch(() => ({ status: 200, body: { account: { id: 9, login: 5551234, server: "Vantage-Live" } } }));
    await signedInHub().addAccount({ login: 5551234, server: " Vantage-Live ", mode: "real" });
    expect(calls[0]?.method).toBe("POST");
    expect(calls[0]?.auth).toBe("Bearer acc");
    expect(calls[0]?.body).toEqual({ login: 5551234, server: "Vantage-Live", mode: "real" });
    expect(JSON.stringify(calls[0]?.body).toLowerCase()).not.toContain("pass");
  });

  it("reads history newest first with before and an optional channel", async () => {
    const calls = fakeFetch(() => ({ status: 200, body: { events: [], latest_id: 0 } }));
    const hub = signedInHub();
    await hub.signalHistory(0, 30);
    await hub.signalHistory(120, 30, -100123);
    expect(calls.map((c) => c.url)).toEqual(["/v1/signals?before=0&limit=30", "/v1/signals?before=120&limit=30&channel=-100123"]);
  });

  it("offers the app from this site's own address, and nothing when none is published", async () => {
    fakeFetch(() => ({ status: 404, body: { error: "not found" } }));
    const hub = signedInHub();
    expect(await hub.latestApp()).toBeNull();
    expect(hub.appDownloadPath).toBe("/v1/app/tmt/app.apk");
  });
});
