import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const core = vi.fn();
const desk = { listen: () => () => undefined, open: vi.fn(), unanswered: () => null };
const trading = { core: (...a: unknown[]) => core(...a) };
const link = { state: "on" };
const account = { id: 1, login: 17, server: "Demo", mode: "demo" };
vi.mock("../trading/desk", () => ({ useDesk: () => ({ desk, trading, link, account, accounts: [account] }), useDeskLive: () => ({ state: null }) }));
vi.mock("../trading/day-result", () => ({ useDayResult: () => ({ money: -120, pct: -1.2 }) }));
vi.mock("../app/context", () => ({ useApp: () => ({ brand: { id: "b", name: "Brand" } }) }));
import { draft, ruleFrom } from "../trading/rule-draft";
import { RulesPage } from "./rules";

const HOUR = 3_600_000, now = Date.now();
const rule = { id: "r1", ...ruleFrom(draft("day_pnl_pct", { value: "3", does: "stop_for_day" })) };
let book: { rules: unknown[]; pending: unknown[]; now_ms: number };
const line = (free: number) => ({ rule, text: "Stop for the day at 3% down.", free_until_ms: free, links: [], progress: null });
beforeEach(() => {
  book = { rules: [], pending: [], now_ms: now };
  core.mockReset();
  core.mockImplementation(async (path: string, decode: (v: unknown, at: string) => unknown, method = "GET", body?: { text?: string }) => {
    if (path === "/rulebook/read") return decode({ rules: [{ sentence: "never risk more than 1%", rule: { ...ruleFrom(draft("risk_pct", { value: "1" })) }, text: "Never risk more than 1%." }], unread: ["be good"] }, "$");
    if (method === "DELETE" && path.startsWith("/rulebook/rules/")) book = { ...book, pending: [{ id: "r1", effective_ms: now + 24 * HOUR, to: null, text: null }] };
    if (method === "DELETE" && path.startsWith("/rulebook/pending/")) book = { ...book, pending: [] };
    if (method === "POST" && path === "/rulebook/rules") book = { ...book, rules: [...book.rules, { rule: { id: `n${book.rules.length}`, ...body }, text: "Added.", free_until_ms: now + 24 * HOUR, links: [], progress: null }] };
    return decode(book, "$");
  });
});
afterEach(cleanup);
const press = async (name: string | RegExp) => { await act(async () => { fireEvent.click(screen.getByRole("button", { name })); }); };
const posts = () => core.mock.calls.filter((c) => c[2] === "POST" && c[0] === "/rulebook/rules").map((c) => c[3]);

it("sets no rule for the trader, and adds none until asked", async () => {
  render(<RulesPage />);
  expect(await screen.findByText("None set yet")).toBeTruthy();
  await press(/Daily drawdown ladder/);
  expect(posts()).toEqual([]);
  await press("Add 1 rule");
  expect(posts()).toHaveLength(1);
  expect(await screen.findByText(/1 rule added/)).toBeTruthy();
});

it("reads rules in the trader's own words and shows what it understood first", async () => {
  render(<RulesPage />);
  await screen.findByText("None set yet");
  await press("Add rules");
  fireEvent.change(screen.getByLabelText("In your own words"), { target: { value: "never risk more than 1%. be good" } });
  await press("Read my rules");
  expect(screen.getByText("Never risk more than 1%.")).toBeTruthy();
  expect(posts()).toEqual([]);
  await press("Set it up");
  expect(screen.getByText("You said: “be good”")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  expect(screen.getByLabelText<HTMLTextAreaElement>("In your own words").value).toContain("be good");
});

it("takes a day to remove an older rule, and lets it be kept", async () => {
  book.rules = [line(now - HOUR)];
  render(<RulesPage />);
  expect(await screen.findByText("Changes take 24 hours")).toBeTruthy();
  expect(screen.getByText("1.2% of 3%")).toBeTruthy();
  await press("Remove…");
  expect(within(screen.getByRole("dialog")).getByText(/comes off in 24 hours/)).toBeTruthy();
  await press("Remove");
  expect(await screen.findByText(/Comes off in 24 h/)).toBeTruthy();
  await press("Keep it as it is");
  expect(await screen.findByText("The rule stays as it is.")).toBeTruthy();
});

it("keeps the form and says why when a rule is refused", async () => {
  render(<RulesPage />);
  await screen.findByText("None set yet");
  await press("Add rules");
  await press("Build one step by step");
  core.mockRejectedValueOnce(new Error("no"));
  await press("Add the rule");
  expect(within(screen.getByRole("dialog")).getByRole("alert")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("% of the account"), { target: { value: "0" } });
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Add the rule" }).disabled).toBe(true);
  expect(screen.getByText(/Type a number above 0/)).toBeTruthy();
});
