// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { Trading } from "../api/trading";
import { bestDayWords, ModularGuardianPanel } from "./ModularDeskPanels";

afterEach(cleanup);

const off = { enabled: false, preset_name: "Off", initial_balance: 0, consistency_cap_pct: 0, blocked_utc_hours: [19], hard_block: true };
const status = { level: "off", daily_loss_used_pct: 0, daily_buffer_cash: null, total_dd_used_pct: 0, total_buffer_cash: null, blocked_reasons: [], floor: null };

function show(custom_limits: boolean) {
  const core = vi.fn(async (path: string, _d: unknown, method = "GET", body?: Record<string, unknown>) => {
    if (path === "/propguard/presets") return { presets: [off] };
    if (path === "/propguard/best-day") return { best_day: { best: 900, total: 1000, share_pct: 90, cap_pct: 50, within: false, needed: 800 } };
    if (method === "PUT") return { ok: true, rules: body, status: { ...status, level: "clear", floor: 48_000, custom_limits } };
    return { rules: off, status: { ...status, custom_limits } };
  });
  render(<ModularGuardianPanel api={{ core } as unknown as Trading} ready report={(e) => { throw e; }} />);
  return core;
}

it("does not offer limits in money where the engine would ignore them", async () => {
  show(false);
  await screen.findByRole("button", { name: "Off" });
  expect(screen.queryByText(/My own limits/)).toBeNull();
});

it("sends only what was typed, with nothing filled in for the trader", async () => {
  const core = show(true);
  fireEvent.click(await screen.findByRole("button", { name: /My own limits/ }));
  const turnOn = screen.getByRole("button", { name: "Turn on my limits" }) as HTMLButtonElement;
  expect(turnOn.disabled).toBe(true);
  const type = (label: RegExp, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
  type(/Starting balance/, "50,000");
  type(/fall in total/, "2000");
  fireEvent.click(screen.getByLabelText(/moves up when a day ends/));
  type(/stops moving up at/, "50000");
  type(/Best day may be/, "50");
  fireEvent.change(screen.getByLabelText(/day starts at/), { target: { value: "chicago" } });
  fireEvent.click(turnOn);
  await waitFor(() => expect(core.mock.calls.some((c) => c[2] === "PUT")).toBe(true));
  expect(core.mock.calls.find((c) => c[2] === "PUT")![3]).toMatchObject({
    enabled: true, initial_balance: 50000, max_trade_risk_pct: 0, max_open_risk_pct: 0, news_blackout_minutes: 0,
    consistency_cap_pct: 50, day_reset: "chicago", blocked_utc_hours: [19],
    custom: { daily_loss: 0, total_loss: 2000, trail_day_end: true, lock_at: 50000, highest_day_end: 0 },
  });
  await screen.findByText("48,000.00");
  await screen.findByText(/90% of the 1,000.00 profit, above the 50% allowed. 800.00 more profit/);
});

it("has no share to show without a profit", () => {
  expect(bestDayWords({ best: 0, total: -20, share_pct: null, cap_pct: 40, within: false, needed: 20 })).toContain("no profit to compare");
});
