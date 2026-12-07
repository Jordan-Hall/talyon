import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Admin } from "../api/admin";
import { Hub } from "../api/hub";
import { Session } from "../api/session";
import type { Tokens } from "../api/types";
import { lastMonth, OrderflowUsageDownload } from "./orderflow-usage";

const tokens: Tokens = {
  access_token: "access",
  access_expires_in: 900,
  refresh_token: "refresh",
  refresh_expires_in: 1000,
  user: { id: 1, tenant_id: "tmt", email: "staff@example.com", name: "Staff", role: "staff", provider: false, must_change_password: false },
};
function admin(tenant?: string) {
  const session = new Session({
    brand: "tmt",
    store: { get: () => null, set: () => undefined, clear: () => undefined },
    lock: (_name, run) => run(),
    refresh: async () => tokens,
    logout: async () => undefined,
  });
  session.accept(tokens);
  return new Admin(new Hub("tmt", session), tenant);
}
const CSV = "member_id,email,minutes\n7,a@example.com,120\n";

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it("asks the hub for one month's usage with the bearer token", async () => {
  const fetcher = vi.fn(async (_url: string, _init?: RequestInit) => new Response(CSV, { headers: { "Content-Type": "text/csv" } }));
  vi.stubGlobal("fetch", fetcher);
  expect(await admin().orderflowUsageCsv("2026-09")).toBe(CSV);
  const [url, init] = fetcher.mock.calls[0]!;
  expect(url).toBe("/v1/admin/orderflow/usage?month=2026-09");
  const headers = init!.headers as Record<string, string>;
  expect(headers.Authorization).toBe("Bearer access");
  expect(headers.Accept).toBe("text/csv");
  expect(headers["X-Tenant"]).toBeUndefined();
  await admin("other").orderflowUsageCsv("2026-10");
  expect((fetcher.mock.calls[1]![1]!.headers as Record<string, string>)["X-Tenant"]).toBe("other");
});

it("refuses a malformed month without asking the hub", () => {
  const fetcher = vi.fn();
  vi.stubGlobal("fetch", fetcher);
  for (const m of ["", "2026-13", "2026-9", "26-09", "2026-09&x=1"]) expect(() => admin().orderflowUsageCsv(m)).toThrow("Choose a month.");
  expect(fetcher).not.toHaveBeenCalled();
});

it("defaults to last month and saves the file", async () => {
  expect(lastMonth(new Date(Date.UTC(2026, 0, 15)))).toBe("2025-12");
  vi.stubGlobal("fetch", vi.fn(async () => new Response(CSV)));
  const saveFile = vi.fn();
  render(<OrderflowUsageDownload admin={admin()} now={() => new Date(Date.UTC(2026, 9, 3))} saveFile={saveFile} />);
  expect((screen.getByLabelText("Month") as HTMLInputElement).value).toBe("2026-09");
  fireEvent.click(screen.getByRole("button", { name: "Download order-flow usage (CSV)" }));
  await vi.waitFor(() => expect(saveFile).toHaveBeenCalledWith(CSV, "orderflow-usage-2026-09.csv"));
  expect(screen.getByRole("status").textContent).toBe("✓ Saved orderflow-usage-2026-09.csv");
});

it("says plainly when the download fails", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ error: "forbidden" }), { status: 403 })));
  render(<OrderflowUsageDownload admin={admin()} saveFile={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Download order-flow usage (CSV)" }));
  expect((await screen.findByRole("status")).textContent).toBe("▲ The usage report did not download. Forbidden.");
});
