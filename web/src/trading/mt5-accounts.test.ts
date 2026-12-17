import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

import { BROKER_SERVERS, accountName, nativeConnection, nativeConnections, switchWords } from "./mt5-accounts";

it("offers the same broker servers as the Android app, in its order", () => {
  const kotlin = readFileSync(resolve(__dirname, "../../../android/shared/src/main/java/com/golddesk/mobile/data/BrokerServers.kt"), "utf8");
  const android = [...kotlin.slice(kotlin.indexOf("listOf(")).matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  expect(android.length).toBeGreaterThan(20);
  expect([...BROKER_SERVERS]).toEqual(android);
  expect(BROKER_SERVERS).toContain("VantageMarkets-Demo");
  expect(new Set(BROKER_SERVERS).size).toBe(BROKER_SERVERS.length);
});

it("asks before switching, naming the account being left", () => {
  expect(accountName({ login: 10000001, server: "VantageMarkets-Demo" })).toBe("10000001 on VantageMarkets-Demo");
  expect(switchWords("10000001 on VantageMarkets-Demo", "10000002 on VantageMarkets-Live 9")).toEqual({
    title: "Switch to 10000002 on VantageMarkets-Live 9?",
    body: "This leaves 10000001 on VantageMarkets-Demo. Enter the MT5 password for 10000002 on VantageMarkets-Live 9 to log in.",
    confirm: "Switch to 10000002 on VantageMarkets-Live 9",
  });
  expect(switchWords(null, "17 on Demo").body).toBe("This leaves the account in use. Enter the MT5 password for 17 on Demo to log in.");
});

it("turns the hub's connection details for an account into what the browser connects with", () => {
  const profile = { client_build: 6182, server_build: 5100, environment: {}, account: { login: 17, mode: "demo", server: "VantageMarkets-Demo" } };
  expect(nativeConnection({ address: "mt5.example.com:1950", profile })).toEqual({ host: "mt5.example.com", port: 1950, profileJson: JSON.stringify(profile) });
  // Several addresses: all valid endpoints are preserved in order; nativeConnection returns the first.
  expect(nativeConnection({ address: "a.example.com:1950, b.example.com:1951", profile }).host).toBe("a.example.com");
  expect(nativeConnections({ address: "a.example.com:700, b.example.com:701, a.example.com:700", profile })).toEqual([
    { host: "a.example.com", port: 700, profileJson: JSON.stringify(profile) },
    { host: "b.example.com", port: 701, profileJson: JSON.stringify(profile) },
  ]);
  expect(() => nativeConnection({ address: "no-port", profile })).toThrow();
  expect(() => nativeConnection({ address: "host:99999", profile })).toThrow();
  expect(() => nativeConnection({ address: "host:443", profile: null })).toThrow();
});
