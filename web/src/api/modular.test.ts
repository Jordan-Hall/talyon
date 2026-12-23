import { describe, expect, it, vi } from "vitest";
import { batchWords, createModularClient } from "./modular";

describe("batches", () => {
  it("sends the distance the engine needs to move winners to breakeven", async () => {
    const core = vi.fn(async () => ({ ok: true }) as never);
    await createModularClient({ core }).runBatch("move_winners_to_be");
    expect(core).toHaveBeenCalledWith("/orders/batch", expect.anything(), "POST", { kind: "move_winners_to_be", cushion_price: 0 });
  });

  it("names every part the broker refused", () => {
    expect(batchWords("Close winners", { ok: true, executed: [{ ok: true, ticket: 1 }] })).toBe("Close winners: 1 done.");
    expect(batchWords("Close winners", { ok: true, executed: [] })).toBe("Close winners: nothing to do.");
    expect(batchWords("Close winners", { ok: false, executed: [{ ok: true, ticket: 1 }, { ok: false, ticket: 2, error: "market closed" }] }))
      .toBe("Close winners: 1 done, 1 did not go through: #2 (market closed).");
  });
});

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
    await client.flipPosition(42);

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
