import { expect, it } from "vitest";

import { accountName, nativeConnection, nativeConnections, serverMode, switchWords } from "./mt5-accounts";

it("reads practice servers from the broker's naming and treats the rest as real money", () => {
  expect(["ICMarketsSC-Demo", "Exness-MT5Trial8", "Broker-Contest"].map(serverMode)).toEqual(["demo", "demo", "demo"]);
  expect(["VantageMarkets-Live 3", "FTMO-Server3"].map(serverMode)).toEqual(["real", "real"]);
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
