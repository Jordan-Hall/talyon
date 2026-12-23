import { describe, expect, it } from "vitest";

import { DecodeError, decodeJson } from "./decode";
import { friendlyError, HubError, Problem } from "./http";
import { accountDecoder, appReleaseDecoder, barDecoder, signInDecoder, signalDecoder } from "./types";

describe("reading the hub's replies", () => {
  it("tells tokens from a second sign-in step", () => {
    const tokens = decodeJson(
      signInDecoder,
      JSON.stringify({
        access_token: "a",
        access_expires_in: 900,
        refresh_token: "r",
        refresh_expires_in: 2592000,
        user: { id: 1, tenant_id: "talyon", email: "a@b.co", name: "", role: "customer", role_name: "Customer" },
        tenant: { id: "talyon" },
      }),
    );
    expect(tokens.kind).toBe("signed-in");
    const step = decodeJson(signInDecoder, JSON.stringify({ mfa_required: true, mfa_token: "m", methods: ["totp", "recovery"], expires_in: 600 }));
    expect(step).toEqual({ kind: "second-step", challenge: { mfa_required: true, mfa_token: "m", methods: ["totp", "recovery"] } });
  });

  it("refuses a reply that is not the expected shape", () => {
    expect(() => decodeJson(signInDecoder, JSON.stringify({ access_token: 5 }))).toThrow(DecodeError);
    expect(() => decodeJson(signInDecoder, "<html>")).toThrow(DecodeError);
    expect(() => decodeJson(signalDecoder, JSON.stringify({ id: "1" }))).toThrow(DecodeError);
    expect(() => decodeJson(barDecoder, JSON.stringify({ time: 1, open: 1, high: 1, low: 1, close: null }))).toThrow(DecodeError);
  });

  it("fills fields the hub leaves out and ignores ones it adds", () => {
    const a = decodeJson(accountDecoder, JSON.stringify({ id: 3, login: 123456, server: "VantageInternational-Live 3", extra: { x: 1 } }));
    expect(a).toEqual({ id: 3, login: 123456, server: "VantageInternational-Live 3", broker: "", mode: "real", created_ms: 0 });
    const r = decodeJson(appReleaseDecoder, JSON.stringify({ version_code: 2609301200, version_name: "1.0.40", url: "https://elsewhere/app.apk" }));
    expect(r).toEqual({ version_code: 2609301200, version_name: "1.0.40", size: 0, notes: "", app_name: "" });
  });
});

describe("errors in plain English", () => {
  it("keeps the hub's own words, tidied", () => {
    expect(friendlyError(new HubError(401, "email or password is wrong"))).toBe("Email or password is wrong.");
    expect(friendlyError(new HubError(503, "email is not set up on this server yet; ask the brand's staff"))).toBe(
      "Email is not set up on this server yet; ask the brand's staff.",
    );
  });

  it("shows the engine's words when it refuses a change", () => {
    const refused = new HubError(400, "invalid", "Turn off Gold first: its session copies trade the same hours.");
    expect(refused.message).toBe("invalid");
    expect(friendlyError(refused)).toBe("Turn off Gold first: its session copies trade the same hours.");
    expect(friendlyError(new HubError(400, "invalid"))).toBe("Invalid.");
    expect(friendlyError(new HubError(400, "invalid", "missing field `stop` at line 1 column 42"))).toBe("Invalid.");
    expect(friendlyError(new HubError(400, "invalid", "unknown variant `Foo`, expected one of `A`, `B`"))).toBe("Invalid.");
  });

  it("hides server internals and explains the common cases", () => {
    expect(friendlyError(new HubError(500, "internal error"))).toBe("The server had a problem. Try again in a moment.");
    expect(friendlyError(new HubError(429, "too many attempts; wait and try again"))).toBe("Too many tries. Wait a minute and try again.");
    expect(friendlyError(new HubError(401, "unauthorized"))).toBe("Please sign in again.");
    expect(friendlyError(new TypeError("Failed to fetch"))).toBe("Could not reach the server. Check your connection and try again.");
    expect(friendlyError(new Problem("Your password needs at least 10 characters."))).toBe("Your password needs at least 10 characters.");
    expect(friendlyError(new Error("stack trace details"))).toBe("Something went wrong. Try again in a moment.");
  });
});
