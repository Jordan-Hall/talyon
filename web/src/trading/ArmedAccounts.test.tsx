import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const hub = { call: vi.fn() };
vi.mock("../app/context", () => ({ useApp: () => ({ hub }) }));
import { ArmedAccounts } from "./ArmedAccounts";

afterEach(() => {
  cleanup();
  hub.call.mockReset();
});

it("shows where an account is armed and asks that device to disarm", async () => {
  let disarming = false;
  hub.call.mockImplementation(async (path: string) => {
    if (path.endsWith("/disarm")) {
      disarming = true;
      return { asked: true };
    }
    return { leases: [{ login: 10000001, server: "demo-server", device_name: "Pixel 7", disarming }] };
  });
  render(<ArmedAccounts />);
  fireEvent.click(await screen.findByRole("button", { name: "Disarm 10000001" }));
  await waitFor(() => screen.getByText(/Waiting for Pixel 7/));
  expect(hub.call).toHaveBeenCalledWith("/v1/me/account-lease/disarm", expect.anything(), {
    method: "POST",
    body: { login: 10000001, server: "demo-server" },
  });
  expect((screen.getByRole("button") as HTMLButtonElement).disabled).toBe(true);
});

it("shows nothing while no device is armed", async () => {
  hub.call.mockResolvedValue({ leases: [] });
  const { container } = render(<ArmedAccounts />);
  await waitFor(() => expect(hub.call).toHaveBeenCalled());
  expect(container.innerHTML).toBe("");
});
