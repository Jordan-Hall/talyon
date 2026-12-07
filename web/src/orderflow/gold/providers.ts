// Where a member's own gold data can come from in a browser
// (docs/ORDERFLOW_GOLD.md, "Providers"). Provider names appear only in the
// chooser: there the member is picking their own subscription.

export type ProviderId = "dxfeed" | "databento" | "rithmic" | "cqg" | "barchart";

export interface Provider {
  id: ProviderId;
  name: string;
  /** Null when this browser can connect; otherwise why not, in plain words. */
  unavailable: string | null;
}

const APPROVAL = "Not available yet: this provider must approve this platform before members can connect.";

export const PROVIDERS: readonly Provider[] = [
  { id: "dxfeed", name: "dxFeed (dxLink)", unavailable: null },
  { id: "databento", name: "Databento", unavailable: "Not available in a browser: this provider sends live data only over a connection type web pages cannot open. Use the Android app." },
  { id: "rithmic", name: "Rithmic", unavailable: APPROVAL },
  { id: "cqg", name: "CQG", unavailable: APPROVAL },
  { id: "barchart", name: "Barchart", unavailable: `${APPROVAL} Its trades also do not say which side was the buyer or seller.` },
];

export function provider(id: ProviderId): Provider {
  return PROVIDERS.find((p) => p.id === id) ?? PROVIDERS[0]!;
}

/** The same buying steps as the Android app's GoldDataGuide, for the provider a browser can connect to. */
export const BUY_STEPS: readonly string[] = [
  "Open dxFeed's page for individuals and create an account.",
  "Ask for real-time CME (COMEX) gold futures with market depth, for non-professional use.",
  "Say you want a dxLink token and the wss:// address that goes with it.",
  "Sign the CME non-professional declaration when dxFeed sends it.",
  "Paste the address and the key below, then press Test connection.",
];
export const BUY_LINK = "https://dxfeed.com/support-for-individuals/";
export const BUY_PRICE =
  "dxFeed sells data from $19 a month for the trading platforms on its list (its page, 30 Nov 2026). This platform is not on that list, so ask for a dxLink token and its price, with CME's fee, before you pay. CME's personal rate usually needs an active futures trading account. You pay dxFeed; we take nothing.";

/**
 * The address and key in a provider's whole message, so one paste fills both
 * boxes. A key is taken only when it is labelled, or when nothing else in the
 * message could be one. Twin of Android's GoldDataGuide.splitPasted.
 */
export function splitPasted(text: string): { address: string; token: string } | null {
  const url = /wss:\/\/[^\s"'<>]+/g;
  const address = text.match(url)?.[0].replace(/[.,;)]+$/, "");
  if (!address) return null;
  const rest = text.replace(url, " ");
  const long = rest.split(/[\s"'<>]+/).filter((w) => w.length >= 16 && !w.includes("@") && !w.includes("://"));
  const labelled = /(?:token|key)\b\s*(?:is)?\s*[:=]?\s*([^\s"'<>]{8,})/i.exec(rest)?.[1];
  const token = labelled && (/\d/.test(labelled) || labelled.length >= 16) ? labelled : long.length === 1 ? long[0]! : null;
  return token ? { address, token } : null;
}

export const LEGAL_TEXT =
  "You need your own real-time CME data subscription for non-professional use. Your key stays in this browser. We never see it and it is never sent to our servers.";

/**
 * Checks the address the provider gave the member. Only `wss://` is
 * accepted, and never one with a user name or password in it. The reason
 * never repeats the address, which can carry a key.
 */
export function checkAddress(address: string): { ok: true; url: string } | { ok: false; reason: string } {
  const text = address.trim();
  if (!text) return { ok: false, reason: "Enter the address your provider gave you. It starts with wss://." };
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return { ok: false, reason: "That is not a web address. It should start with wss://." };
  }
  if (url.protocol !== "wss:") return { ok: false, reason: "Only secure addresses starting with wss:// are accepted." };
  if (url.username || url.password) return { ok: false, reason: "Put your key in the key box, not in the address." };
  if (!url.hostname) return { ok: false, reason: "That address has no server name." };
  return { ok: true, url: url.toString() };
}
