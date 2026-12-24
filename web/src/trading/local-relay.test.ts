import { beforeEach, describe, expect, it } from "vitest";
import { buildLocalRelayWsUrl, parseLocalRelayUrl, readLocalRelayUrl, writeLocalRelayUrl } from "./local-relay";

describe("local loopback relay config", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("accepts loopback ws/wss URLs with an explicit port and normalizes trailing slashes", () => {
    expect(parseLocalRelayUrl(" ws://127.0.0.1:9443/ ")).toBe("ws://127.0.0.1:9443");
    expect(parseLocalRelayUrl("ws://localhost:8080/tunnel/")).toBe("ws://localhost:8080/tunnel");
    expect(parseLocalRelayUrl("wss://[::1]:9443")).toBe("wss://[::1]:9443");
    expect(parseLocalRelayUrl("")).toBeNull();
  });

  it("rejects remote hosts, missing ports, credentials, and non-ws schemes", () => {
    for (const bad of [
      "https://127.0.0.1:9443",
      "ws://example.com:9443",
      "wss://evil.example:443",
      "ws://127.0.0.1",
      "ws://user:pass@127.0.0.1:9443",
      "ws://127.0.0.1:9443?foo=1",
      "ws://127.0.0.1:9443#frag",
      "not a url",
    ]) {
      expect(() => parseLocalRelayUrl(bad), bad).toThrow();
    }
  });

  it("persists to localStorage and builds the broker tunnel query URL", () => {
    expect(readLocalRelayUrl()).toBeNull();
    expect(writeLocalRelayUrl("ws://127.0.0.1:9443/")).toBe("ws://127.0.0.1:9443");
    expect(readLocalRelayUrl()).toBe("ws://127.0.0.1:9443");
    expect(buildLocalRelayWsUrl("ws://127.0.0.1:9443", "mt5.broker.example", 443)).toBe(
      "ws://127.0.0.1:9443/?host=mt5.broker.example&port=443",
    );
    expect(writeLocalRelayUrl("")).toBeNull();
    expect(readLocalRelayUrl()).toBeNull();
  });
});
