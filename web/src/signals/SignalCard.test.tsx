import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import type { Signal } from "../api/types";
import { SignalCard } from "./SignalCard";

afterEach(cleanup);

const hostile: Signal = {
  id: 1,
  kind: "call",
  channel_id: 5,
  channel: '<img src=x onerror="alert(1)">VIP',
  message_id: 1,
  edited: true,
  voice: false,
  at_ms: 1790000000000,
  text: '<script>alert("x")</script><img src=x onerror=alert(2)> BUY GOLD',
  call: {
    symbol: "<b>XAU</b>",
    side: "buy",
    entries: [4390],
    entry_is_range: false,
    market: false,
    stop: 4380,
    hard_stop: null,
    targets: [4400],
    stop_distance_pips: null,
    size_multiple: 1,
  },
  actions: [],
  repeat: false,
};

it("shows channel and signal text as text, never as markup", () => {
  const { container } = render(<SignalCard signal={hostile} />);
  expect(container.querySelector("img")).toBeNull();
  expect(container.querySelector("script")).toBeNull();
  expect(container.querySelector("b")).toBeNull();
  expect(screen.getByText('<img src=x onerror="alert(1)">VIP')).toBeTruthy();
  expect(container.textContent).toContain('<script>alert("x")</script>');
  expect(container.textContent).toContain("Buy <B>XAU</B> at 4390.");
  expect(container.textContent).toContain("The channel corrected this message.");
});
