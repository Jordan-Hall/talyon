import { describe, expect, it, vi } from "vitest";
import { createModularClient } from "./modular";

describe("createModularClient", () => {
  it("routes propguard, batch kill-switch, scanner, analytics and execution quality calls cleanly", async () => {
    const calls: Array<{ path: string; method?: string; body?: unknown }> = [];
    const client = createModularClient({
      core: vi.fn(async (path, _dec, method, body) => {
        calls.push({ path, method, body });
        return { ok: true, rules: {}, status: { level: "clear" }, presets: [], symbols: [], timeframes: [], cells: [], scorecards: [], sample_count: 0 } as never;
      }),
    });

    await client.getPropGuard();
    await client.runBatch("emergency_flatten_and_disarm");
    await client.getScannerMatrix(["XAUUSD", "BTCUSD"]);
    await client.getExcursion(30);
    await client.getExecutionQuality();
    await client.flipPosition(42, 2.5);

    expect(calls.map((c) => `${c.method ?? "GET"} ${c.path}`)).toEqual([
      "GET /propguard",
      "POST /orders/batch",
      "GET /scanner/matrix?symbols=XAUUSD%2CBTCUSD",
      "GET /analytics/excursion?days=30",
      "GET /diagnostics/execution-quality",
      "POST /positions/42/flip",
    ]);
  });
});
