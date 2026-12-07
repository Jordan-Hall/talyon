import { afterEach, describe, expect, it, vi } from "vitest";
import { Hub } from "./hub";
import { dataFileName, Privacy } from "./privacy";
import { Session } from "./session";

function signedIn() {
  const cleared = { value: false };
  const session = new Session({
    brand: "tmt",
    store: { get: () => "refresh", set: () => {}, clear: () => { cleared.value = true; } },
    lock: (_name, run) => run(),
    refresh: async () => {
      throw new Error("Unexpected refresh");
    },
    logout: async () => {},
  });
  session.accept({
    access_token: "member-access",
    access_expires_in: 900,
    refresh_token: "refresh",
    refresh_expires_in: 86400,
    user: { id: 17, tenant_id: "tmt", email: "member@example.com", name: "Member", role: "customer", provider: false, must_change_password: false },
  });
  return { privacy: new Privacy(new Hub("tmt", session)), cleared };
}

afterEach(() => vi.unstubAllGlobals());

describe("your data", () => {
  it("downloads the member's data from the hub, signed in", async () => {
    const fetcher = vi.fn(async () => new Response('{"format":"gd-hub personal data export v1","data":{}}'));
    vi.stubGlobal("fetch", fetcher);
    const v = await signedIn().privacy.myData();
    expect(v).toEqual({ format: "gd-hub personal data export v1", data: {} });
    const [url, init] = (fetcher.mock.calls[0] ?? []) as unknown as [string, RequestInit];
    expect(url).toBe("/v1/me/data");
    expect(init?.headers).toEqual(expect.objectContaining({ Authorization: "Bearer member-access" }));
  });

  it("deletes with the password and the word, then forgets the session", async () => {
    const fetcher = vi.fn(async () => new Response('{"ok":true}'));
    vi.stubGlobal("fetch", fetcher);
    const { privacy, cleared } = signedIn();
    await privacy.deleteAccount("my-password", " DELETE ");
    const [url, init] = (fetcher.mock.calls[0] ?? []) as unknown as [string, RequestInit];
    expect(url).toBe("/v1/me/delete");
    expect(init?.method).toBe("POST");
    expect(init?.body).toBe(JSON.stringify({ password: "my-password", confirm: "DELETE" }));
    expect(cleared.value).toBe(true);
  });

  it("keeps the session when the hub refuses", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response('{"error":"password is wrong"}', { status: 400 })));
    const { privacy, cleared } = signedIn();
    await expect(privacy.deleteAccount("wrong", "DELETE")).rejects.toBeTruthy();
    expect(cleared.value).toBe(false);
  });

  it("names the file by brand and day", () => {
    expect(dataFileName("tmt", new Date("2026-10-04T12:00:00Z"))).toBe("my-data-tmt-2026-10-04.json");
  });
});
