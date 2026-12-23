import { expect, it, vi } from "vitest";
import type { BrowserDesk } from "../api/browser-desk";
import type { Hub } from "../api/hub";
import { failedAt } from "../api/native-session";
import type { Account } from "../api/types";
import { DeskStore, type Login, type OpenDesk } from "./desk-store";

const account = (id: number) => ({ id, login: 1000 + id, server: "Demo", mode: "demo" }) as unknown as Account;
const hub = { brand: "t", session: { reviewContext: {} }, nativeProfile: async () => ({ address: "one.example:443, two.example:443", profile: {} }) } as unknown as Hub;
const settle = async () => { for (let i = 0; i < 30; i++) await Promise.resolve(); };
type Fake = { close: ReturnType<typeof vi.fn>; onClosed?: () => void; isArmed: boolean; request: ReturnType<typeof vi.fn> };
const fake = (isArmed = false): Fake => ({ close: vi.fn(), isArmed, request: vi.fn(async (_p, d) => d({}, "$")) });
const store = (open: (login: Login, account: Account, armed: boolean) => Fake | Promise<Fake>) => new DeskStore(hub, (async (...a: Parameters<OpenDesk>) => (await open(...a)) as unknown as BrowserDesk), async () => undefined);
const state = (s: DeskStore) => s.getView().link.state;

it("keeps one account for every page, and one client until the account changes", async () => {
  const s = store(() => fake()), before = s.getView().trading;
  await s.connect(account(1), "pw");
  expect(state(s)).toBe("on");
  const mine = s.getView().trading;
  expect(mine).not.toBe(before);
  await s.connect(account(2), "pw");
  expect(s.getView().trading).not.toBe(mine);
  s.disconnect();
  expect(state(s)).toBe("off");
});

it("tries the broker's next address only when the first never answered", async () => {
  const hosts: string[] = [];
  const s = store((l) => { hosts.push(l.host); if (l.host === "one.example") throw failedAt(new Error("x"), "unreachable"); return fake(); });
  await s.connect(account(1), "pw");
  expect(hosts).toEqual(["one.example", "two.example"]);
});

it("never tries a refused login again", async () => {
  const open = vi.fn(() => { throw failedAt(new Error("x"), "refused"); });
  const s = store(open);
  await expect(s.connect(account(1), "pw")).rejects.toBeInstanceOf(Error);
  expect(open).toHaveBeenCalledTimes(1);
  expect(state(s)).toBe("off");
});

it("does not go on to another address once the broker answered, and stops when none do", async () => {
  const account_ = vi.fn(() => { throw failedAt(new Error("x"), "account"); });
  await expect(store(account_).connect(account(1), "pw")).rejects.toBeInstanceOf(Error);
  expect(account_).toHaveBeenCalledTimes(1);
  const silent = vi.fn(() => { throw failedAt(new Error("x"), "unreachable"); });
  await expect(store(silent).connect(account(1), "pw")).rejects.toBeInstanceOf(Error);
  expect(silent).toHaveBeenCalledTimes(2);
});

it("picks up a dropped line by itself, still armed, without restarting the pages", async () => {
  const first = fake(true), second = fake(true), armed: boolean[] = [], states: string[] = [];
  const queue = [first, second];
  const s = store((_l, _a, a) => { armed.push(a); return queue.shift()!; });
  await s.connect(account(1), "pw");
  const trading = s.getView().trading;
  s.subscribe(() => states.push(state(s)));
  first.onClosed?.();
  await settle();
  expect(states).toEqual(["reconnecting", "on"]);
  expect(armed).toEqual([false, true]);
  expect(s.getView().trading).toBe(trading);
});

it("stops when the broker refuses to let it back in, and says so", async () => {
  const first = fake();
  const open = vi.fn(() => { if (open.mock.calls.length > 1) throw failedAt(new Error("x"), "refused"); return first; });
  const s = store(open);
  await s.connect(account(1), "pw");
  first.onClosed?.();
  await settle();
  expect(open).toHaveBeenCalledTimes(2);
  expect(s.getView().link).toMatchObject({ state: "lost", words: expect.stringMatching(/password/) });
});

it("asks for a new login after a drop when a one-time code was used", async () => {
  const first = fake(), open = vi.fn(() => first), s = store(open);
  await s.connect(account(1), "pw", "123456");
  first.onClosed?.();
  await settle();
  expect(open).toHaveBeenCalledTimes(1);
  expect(state(s)).toBe("lost");
});

it("logs out for good: a login that lands afterwards is closed", async () => {
  let land!: (d: Fake) => void;
  const desk = fake(), s = store(() => new Promise<Fake>((r) => { land = r; }));
  const going = s.connect(account(1), "pw").catch((e: unknown) => e);
  await settle();
  s.disconnect();
  land(desk);
  await going;
  expect(desk.close).toHaveBeenCalled();
  expect(state(s)).toBe("off");
});
