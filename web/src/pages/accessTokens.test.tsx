// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const call = vi.fn();
const hub = { call };
vi.mock("../app/context", () => ({ useApp: () => ({ hub }) }));
const { AccessTokens } = await import("./accessTokens");

afterEach(() => { cleanup(); call.mockReset(); });

it("sends only the permissions ticked and shows the token once", async () => {
  call.mockImplementation(async (path: string, _d: unknown, init?: { method: string }) =>
    path.endsWith("access-tokens") && init?.method === "POST"
      ? { token: "gdt_secret", id: 4 }
      : { tokens: [{ id: 3, name: "Old one", scopes: ["read"], created_ms: 1, expires_ms: 2e12, last_used_ms: null }] });
  render(<AccessTokens />);
  await screen.findByText("Old one");
  fireEvent.click(screen.getByRole("button", { name: "Create access token" }));
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Desk" } });
  fireEvent.click(screen.getByRole("checkbox", { name: /Save and open chart views/ }));
  fireEvent.change(screen.getByLabelText("Current password"), { target: { value: "pw" } });
  fireEvent.click(screen.getByRole("button", { name: "Create access token" }));
  await screen.findByText("gdt_secret");
  const post = call.mock.calls.find((c) => c[2]?.method === "POST");
  expect(post?.[2].body).toEqual({ password: "pw", name: "Desk", scopes: ["views"], days: 90 });
  fireEvent.click(screen.getByRole("button", { name: "I have saved it" }));
  await waitFor(() => expect(screen.queryByText("gdt_secret")).toBeNull());
});

it("asks before it deletes a token", async () => {
  call.mockResolvedValue({ tokens: [{ id: 3, name: "Old one", scopes: ["read"], created_ms: 1, expires_ms: 2e12, last_used_ms: 5 }] });
  render(<AccessTokens />);
  fireEvent.click(await screen.findByRole("button", { name: "Delete Old one" }));
  expect(call.mock.calls.some((c) => c[2]?.method === "DELETE")).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "Delete Old one" }));
  await waitFor(() => expect(call.mock.calls.some((c) => c[0] === "/v1/me/access-tokens/3" && c[2]?.method === "DELETE")).toBe(true));
});
