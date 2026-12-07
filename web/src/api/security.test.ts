import { afterEach, describe, expect, it, vi } from "vitest";
import { decodeJson } from "./decode";
import { Hub } from "./hub";
import { Security, securityDecoder } from "./security";
import { Session } from "./session";

function signedIn() {
  const session = new Session({
    brand: "tmt",
    store: { get: () => null, set: () => {}, clear: () => {} },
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
    user: {
      id: 17,
      tenant_id: "tmt",
      email: "member@example.com",
      name: "Member",
      role: "customer",
      must_change_password: false,
      provider: false,
    },
  });
  return new Security(new Hub("tmt", session));
}
afterEach(() => vi.unstubAllGlobals());
describe("member security", () => {
  it("rejects malformed status instead of treating two-factor as off", () => {
    expect(() =>
      decodeJson(
        securityDecoder,
        '{"totp":"false","email_codes":false,"recovery_left":0,"email_ready":false}',
      ),
    ).toThrow();
  });
  it("uses the existing password-change contract with authenticated JSON", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _init?: RequestInit) =>
        new Response('{"ok":true}'),
    );
    vi.stubGlobal("fetch", fetcher);
    await signedIn().changePassword("current-value", "a-long-new-password");
    const [url, init] = fetcher.mock.calls[0] ?? [];
    expect(url).toBe("/v1/me/password");
    expect(init?.method).toBe("POST");
    expect(init?.body).toBe(
      JSON.stringify({ current: "current-value", new: "a-long-new-password" }),
    );
    expect(init?.headers).toEqual(
      expect.objectContaining({ Authorization: "Bearer member-access" }),
    );
  });
  it("returns one-time recovery codes only after the server confirms enrolment", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(
        async () => new Response('{"ok":true,"recovery_codes":["one","two"]}'),
      ),
    );
    expect(await signedIn().confirmAuthenticator("123456")).toEqual({
      recovery_codes: ["one", "two"],
    });
  });
});
