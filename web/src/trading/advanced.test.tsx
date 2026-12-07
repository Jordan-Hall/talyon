import { afterEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { ChannelRulesEditor, LowAccountOverrides } from "./advanced";
import { Trading } from "../api/trading";
import { Hub } from "../api/hub";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
describe("account trading controls", () => {
  it("preserves the current channel mode and unmodelled fields while editing rules", async () => {
    const hub = new Hub("test");
    vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
    const live = {
      signal_channels: [
        {
          id: 1,
          name: "Gold",
          mode: "auto",
          provider_exit: { secret_rule: 17 },
          exit: { broker_target: 2, other: 99 },
        },
      ],
      other_setting: 42,
    };
    const fetch = vi
      .fn()
      .mockImplementation(
        async (_path: string, init: RequestInit) =>
          new Response(
            JSON.stringify(
              init.method === "GET" ? live : JSON.parse(String(init.body)),
            ),
            { status: 200 },
          ),
      );
    vi.stubGlobal("fetch", fetch);
    const onSaved = vi.fn().mockResolvedValue(undefined);
    render(
      <ChannelRulesEditor
        api={new Trading(hub)}
        channel={{
          id: 1,
          name: "Gold",
          mode: "off",
          range_layers: 3,
          max_layers: 6,
          exit: { broker_target: 3 },
        }}
        ready={true}
        report={vi.fn()}
        onSaved={onSaved}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Save channel rules" }));
    await waitFor(() => expect(onSaved).toHaveBeenCalledOnce());
    const submitted = JSON.parse(String(fetch.mock.calls[1]?.[1].body));
    expect(submitted.signal_channels[0]).toMatchObject({
      mode: "auto",
      provider_exit: { secret_rule: 17 },
      exit: { broker_target: 3, other: 99 },
    });
    expect(submitted.other_setting).toBe(42);
  });
  it("requires a small-account acknowledgement before an override is enabled", async () => {
    const hub = new Hub("test");
    vi.spyOn(hub.session, "accessToken").mockResolvedValue("member-token");
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue(
        new Response(
          JSON.stringify({
            account: { login: 17, server: "Demo", currency: "USD" },
            equity: 100,
            strategies: [
              {
                id: "s",
                name: "Gold strategy",
                enabled: false,
                eligible: true,
                threshold_cash: 500,
                currency: "USD",
              },
            ],
          }),
          { status: 200 },
        ),
      ),
    );
    render(
      <LowAccountOverrides
        api={new Trading(hub)}
        ready={true}
        report={vi.fn()}
      />,
    );
    const button = await screen.findByRole("button", {
      name: "Enable override",
    });
    expect(button.hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(button.hasAttribute("disabled")).toBe(false);
  });
});
