// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ComputerDock } from "./ComputerDock";
import type { Hub } from "../api/hub";

afterEach(cleanup);
const tools = [{ id: "claude", name: "Claude Code", state: "ready", models: ["sonnet"] }];

function setup(decide: () => Promise<unknown>) {
  const order: string[] = [];
  const call = vi.fn(async (path: string, decoder: (v: unknown, p: string) => unknown, init?: { body: { op: string; args: { after_seq?: number } } }) => {
    if (path === "/v1/me/computers") return decoder({ computers: [{ id: 5, name: "Study PC", online: true, tools }] }, "");
    const { op, args } = init!.body;
    order.push(op);
    if (op === "threads") return decoder({ threads: [{ id: "t1", title: "Gold today" }] }, "");
    if (op === "events") {
      if (args.after_seq) return new Promise(() => {});
      return decoder({ seq: 2, running: false, events: [
        { seq: 1, kind: "text", text: "A level may help." },
        { seq: 2, kind: "proposal", id: "p1", name: "propose_drawing", args: { symbol: "XAUUSD", kind: "level", price: 4000 } },
      ] }, "");
    }
    if (op === "decide") return decide();
    return {};
  });
  const onSuggestion = vi.fn(async () => {});
  render(<ComputerDock hub={{ call } as unknown as Hub} symbols={["XAUUSD"]} price={(_, v) => v.toFixed(2)} context={() => ({})} onSuggestion={onSuggestion} onClose={() => {}} />);
  return { order, onSuggestion };
}

it("claims a suggestion before carrying it out", async () => {
  const { order, onSuggestion } = setup(async () => ({}));
  fireEvent.change(await screen.findByLabelText("Chat").then(async (e) => { await screen.findByText("Gold today"); return e; }), { target: { value: "t1" } });
  expect(await screen.findByText("Draw a level on XAUUSD at 4000.00")).toBeTruthy();
  expect(onSuggestion).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Draw it" }));
  await waitFor(() => expect(onSuggestion).toHaveBeenCalledWith(expect.objectContaining({ kind: "level", price: 4000 })));
  expect(order).toContain("decide");
});

it("does nothing when another device answered first", async () => {
  const { onSuggestion } = setup(async () => { throw new Error("already answered"); });
  fireEvent.change(await screen.findByLabelText("Chat").then(async (e) => { await screen.findByText("Gold today"); return e; }), { target: { value: "t1" } });
  fireEvent.click(await screen.findByRole("button", { name: "Draw it" }));
  await screen.findByRole("alert");
  expect(onSuggestion).not.toHaveBeenCalled();
});
