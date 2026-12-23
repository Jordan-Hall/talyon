import { beforeEach, describe, expect, it, vi } from "vitest";

import { friendlyError, HubError } from "../api/http";
import { deliverOrder, type OrderIntentHeld } from "./deliver";
import { pendingIntent, settleIntent } from "./intent";

const key = "test:1:2";
const intent: OrderIntentHeld = { kind: "order", endpoint: "/mutate", request: { client_mutation_id: "web-chart:1", command: { type: "market", symbol: "XAUUSD" } } };
beforeEach(() => settleIntent(key));

describe("sending an order from the chart", () => {
  it("saves the order before it is sent, and lets go once it is answered", async () => {
    const post = vi.fn(async () => {
      expect(pendingIntent(key)).toEqual(intent);
      return { ok: true, error: "" };
    });
    expect((await deliverOrder(key, intent, post)).state).toBe("placed");
    expect(pendingIntent(key)).toBeUndefined();
  });

  it("keeps an order with no answer, and asks again with the very same request", async () => {
    const post = vi.fn().mockRejectedValueOnce(new TypeError("network")).mockResolvedValueOnce({ ok: true, error: "" });
    expect((await deliverOrder(key, intent, post)).state).toBe("unknown");
    const held = pendingIntent(key) as OrderIntentHeld;
    expect((await deliverOrder(key, held, post)).state).toBe("placed");
    expect(post.mock.calls[1]).toEqual(post.mock.calls[0]);
  });

  it("does not call an unanswered order settled because trading is off when it asks again", async () => {
    await deliverOrder(key, intent, async () => { throw new TypeError("network"); });
    const held = pendingIntent(key) as OrderIntentHeld;
    const again = await deliverOrder(key, held, async () => { throw new HubError(409, "not_armed"); });
    expect(again.state).toBe("unknown");
    expect(pendingIntent(key)).toEqual(held);
    expect((await deliverOrder(key, held, async () => ({ ok: true, error: "" }))).state).toBe("placed");
  });

  it("says which trades a close-everything left open", () => {
    expect(friendlyError(new HubError(409, "close_incomplete", "Not everything was closed. Still to check: trade #7."))).toContain("trade #7");
  });

  it("tells a refusal from a lost answer", async () => {
    expect(await deliverOrder(key, intent, async () => ({ ok: false, error: "No money" }))).toEqual({ state: "refused", words: "Refused: No money" });
    // As the hub sends a broken rule: 400, "invalid", and the rule's words.
    const rule = await deliverOrder(key, intent, async () => { throw new HubError(400, "invalid", "non-negotiable: this trade risks 1.40% of the account; your limit is 1%."); });
    expect(rule).toEqual({ state: "refused", words: "Not placed. Non-negotiable: this trade risks 1.40% of the account; your limit is 1%." });
    expect((await deliverOrder(key, intent, async () => { throw new HubError(409, "stale_quote"); })).words).toContain("out of date");
    const armed = await deliverOrder(key, intent, async () => { throw new HubError(409, "not_armed"); });
    expect(armed.state).toBe("refused");
    expect(pendingIntent(key)).toBeUndefined();
    expect((await deliverOrder(key, intent, async () => { throw new HubError(409, "uncertain"); })).state).toBe("unknown");
    expect((await deliverOrder(key, intent, async () => { throw new HubError(502, "bad gateway"); })).state).toBe("unknown");
  });
});
