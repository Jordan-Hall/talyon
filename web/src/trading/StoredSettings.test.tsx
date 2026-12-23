import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { HubError } from "../api/http";

const hub = { call: vi.fn() };
vi.mock("../app/context", () => ({ useApp: () => ({ hub }) }));
import { StoredSettings } from "./StoredSettings";

afterEach(() => {
  cleanup();
  hub.call.mockReset();
});

const account = { id: 2, login: 10000001, server: "demo-server" };
const settings = {
  account_risk_cap_pct: 0,
  signal_daily_loss_pct: 0,
  default_rules: { breakeven: { enabled: false }, trailing: { enabled: false, distance_pips: 20 } },
  signal_channels: [{ id: "a" }],
};

it("puts only the edits over a newer copy saved by another device", async () => {
  let version = 4;
  let stored: Record<string, unknown> = settings;
  const puts: { base_version: number; settings: Record<string, unknown>; source: string }[] = [];
  hub.call.mockImplementation(async (path: string, _d: unknown, o?: { body: (typeof puts)[number] }) => {
    if (path === "/v1/accounts") return { accounts: [account] };
    if (!o) return { config: { version, settings: stored } };
    puts.push(o.body);
    if (puts.length === 1) {
      version = 5;
      stored = { ...settings, signal_channels: [{ id: "a" }, { id: "b" }] };
      throw new HubError(409, "version_conflict");
    }
    return {};
  });
  render(<StoredSettings />);
  const cap = await screen.findByLabelText(/^Risk cap %/);
  fireEvent.change(cap, { target: { value: "3" } });
  fireEvent.submit(cap.closest("form")!);
  await screen.findByText(/^Saved\./);
  expect(puts.map((p) => p.base_version)).toEqual([4, 5]);
  expect(puts[1]).toEqual({
    base_version: 5,
    settings: { ...settings, account_risk_cap_pct: 3, signal_channels: [{ id: "a" }, { id: "b" }] },
    source: "web",
  });
});

it("starts an account that never saved its settings from the usual ones", async () => {
  const puts: unknown[] = [];
  hub.call.mockImplementation(async (path: string, _d: unknown, o?: { body: unknown }) => {
    if (path === "/v1/accounts") return { accounts: [account] };
    if (!o) return { config: { version: 0, settings: {} }, defaults: settings };
    puts.push(o.body);
    return {};
  });
  render(<StoredSettings />);
  const cap = await screen.findByLabelText(/^Risk cap %/);
  fireEvent.change(cap, { target: { value: "2" } });
  fireEvent.submit(cap.closest("form")!);
  await screen.findByText(/^Saved\./);
  expect(puts).toEqual([{ base_version: 0, settings: { ...settings, account_risk_cap_pct: 2 }, source: "web" }]);
});

it("shows why a save was refused and keeps the edit", async () => {
  hub.call.mockImplementation(async (path: string, _d: unknown, o?: unknown) => {
    if (path === "/v1/accounts") return { accounts: [account] };
    if (!o) return { config: { version: 1, settings } };
    throw new HubError(403, "this account is locked");
  });
  render(<StoredSettings />);
  const cap = await screen.findByLabelText(/^Risk cap %/);
  fireEvent.change(cap, { target: { value: "3" } });
  fireEvent.submit(cap.closest("form")!);
  expect((await screen.findByRole("alert")).textContent).toBe("This account is locked.");
  expect((cap as HTMLInputElement).value).toBe("3");
});
