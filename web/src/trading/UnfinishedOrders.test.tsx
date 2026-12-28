import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { UnfinishedOrder } from "../api/trading";
import { UnfinishedOrders } from "./UnfinishedOrders";

afterEach(cleanup);

const order: UnfinishedOrder = {
  id: "plan-1", title: "Your order on XAUUSD is only partly in place", in_place: ["Buy 0.05 lots of XAUUSD is open (#7), stop 1990"],
  missing: ["Buy 0.05 lots of XAUUSD at the market: not sent"], finish: "Send the rest", finish_note: "The rest goes at today's price.", cancel: "Leave it as it is", cancel_note: "Nothing more is sent.",
};

it("says what is in place and what is not, and sends nothing until a button is pressed", async () => {
  const core = vi.fn(async () => ({ ok: true, placed: 2, stopped: null, unknown: false, missing: [] }));
  const refresh = vi.fn();
  render(<UnfinishedOrders api={{ core } as never} orders={[order]} refresh={refresh} />);
  expect(screen.getByText("Buy 0.05 lots of XAUUSD is open (#7), stop 1990.")).toBeTruthy();
  expect(screen.getByText("Buy 0.05 lots of XAUUSD at the market: not sent.")).toBeTruthy();
  expect(core).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Send the rest" }));
  expect(await screen.findByText("Done. Everything is in place.")).toBeTruthy();
  expect(core).toHaveBeenCalledWith("/orders/plan/plan-1/finish", expect.anything(), "POST", {});
  expect(refresh).toHaveBeenCalled();
});

it("offers no finish while the broker has not answered", () => {
  render(<UnfinishedOrders api={{ core: vi.fn() } as never} orders={[{ ...order, finish: null, cancel: null }]} refresh={() => undefined} />);
  expect(screen.queryAllByRole("button")).toHaveLength(0);
});
