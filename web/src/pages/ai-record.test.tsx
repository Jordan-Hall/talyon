// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { AiCall, AiRecord, AiTally } from "../api/ai";
import { AiRecordCard } from "./ai-record";

afterEach(cleanup);

const tally = (over: Partial<AiTally> = {}): AiTally => ({
  calls: 3, open: 1, finished: 2, won: 1, lost: 1, at_target: 1, at_stop: 1, out_of_time: 0, unknown: 0,
  win_rate: 0.5, net_r: -0.4, average_r: -0.2, profit_factor: 0.6, max_drawdown_r: 1, worst_losing_run: 1,
  enough: false, verdict: "Too few to judge: 2 of the 50 finished calls it takes.", ...over,
});
const call = (over: Partial<AiCall>): AiCall => ({
  symbol: "XAUUSD", mode: "auto", side: "buy", made_by: "rule", rule: "r", confidence: 0.6, entry: 4200, stop: 4190,
  target: 4220, scheduled: true, state: "open", opened_ms: 1, expires_ms: 2, closed_ms: null, exit_price: null, r: null, ...over,
});
const record = (over: Partial<AiRecord> = {}): AiRecord => ({
  since_ms: 1, enough_calls: 50, total: tally(), groups: [{ ...tally(), symbol: "XAUUSD", made_by: "rule" }],
  open: [call({})], finished: [call({ opened_ms: 0, side: "sell", state: "stop", r: -1.2 })],
  sweep_minutes: 15, swept_markets: ["XAUUSD"], ...over,
});

it("lists losing calls and says when there are too few to judge", async () => {
  render(<AiRecordCard api={{ record: async () => record() }} />);
  await screen.findAllByText(/Too few to judge: 2 of the 50/);
  expect(screen.getByText("Hit its stop")).toBeTruthy();
  expect(screen.getByText("−1.2R")).toBeTruthy();
  expect(screen.getAllByText("−0.4R")).toHaveLength(2);
  expect(screen.getByText("Still open")).toBeTruthy();
});

it("shows no figures before the first call", async () => {
  const none = tally({ calls: 0, open: 0, finished: 0, verdict: "No calls yet." });
  render(<AiRecordCard api={{ record: async () => record({ total: none, groups: [], open: [], finished: [] }) }} />);
  await screen.findByText("No calls yet.");
  expect(screen.queryByText("Profit factor")).toBeNull();
});

it("stays out of the way on a hub without a track record, and says when it could not load", async () => {
  const { container, rerender } = render(<AiRecordCard api={{ record: () => Promise.reject({ status: 404 }) }} />);
  await waitFor(() => expect(container.innerHTML).toBe(""));
  rerender(<AiRecordCard api={{ record: () => Promise.reject({ status: 500 }) }} />);
  await screen.findByText(/could not be loaded/);
});

it("keeps a withdrawn rule's calls and says it was withdrawn", async () => {
  const gone = record({
    groups: [{ ...tally(), symbol: "GER40", made_by: "rule", withdrawn: true }],
    finished: [call({ opened_ms: 0, state: "stop", r: -1.2, withdrawn: true })],
  });
  render(<AiRecordCard api={{ record: async () => gone }} />);
  await screen.findByText("A rule, since withdrawn");
  expect(screen.getByText("By a rule, since withdrawn")).toBeTruthy();
  expect(screen.getByText("−1.2R")).toBeTruthy();
});
