import { friendlyError, HubError } from "../api/http";
import { definitiveRefusal, pendingIntent, rememberIntent, settleIntent, type PendingIntent } from "./intent";

export type OrderIntentHeld = Extract<PendingIntent, { kind: "order" }>;
export type OrderOutcome = { state: "placed" | "refused" | "unknown"; words: string };

/** Refusals the hub sends as a code. A broken non-negotiable comes in its own words already. */
const CODES: Record<string, string> = {
  not_armed: "Trading is off for this account. Turn it on in Trade.",
  lease_held_by: "Another device is in charge of this account.",
  stale_state: "Your account’s details are out of date. Wait a moment and try again.",
  stale_quote: "The price is out of date, or this market is closed.",
  risk_cap_exceeded: "This would put more at risk than your limit allows.",
};
const refusalWords = (e: unknown) => (e instanceof HubError && CODES[e.message]) || friendlyError(e);

/**
 * Sends one order. It is saved first and only let go of once there is a real
 * answer, so an order whose answer was lost can be asked about with the same
 * request, which the hub never places twice.
 */
export async function deliverOrder(
  key: string,
  intent: OrderIntentHeld,
  post: (endpoint: string, request: OrderIntentHeld["request"]) => Promise<{ ok: boolean; error: string }>,
): Promise<OrderOutcome> {
  // Asked before with no answer: being turned away now says nothing about whether that one went through.
  const askedBefore = pendingIntent(key) !== undefined;
  rememberIntent(key, intent);
  try {
    const res = await post(intent.endpoint, intent.request);
    settleIntent(key);
    return res.ok
      ? { state: "placed", words: "Your broker confirmed the order." }
      : { state: "refused", words: `Refused: ${res.error || "your broker gave no reason"}` };
  } catch (e) {
    if (askedBefore && e instanceof HubError && e.status === 409)
      return { state: "unknown", words: `Still no answer about this order, so it may have been placed. ${refusalWords(e)}` };
    if (!definitiveRefusal(e)) return { state: "unknown", words: "No answer yet. The order may have been placed." };
    settleIntent(key);
    return { state: "refused", words: `Not placed. ${refusalWords(e)}` };
  }
}
