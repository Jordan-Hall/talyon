// A signal in plain English. The channel's own words are shown beside this,
// so nothing here invents a detail the hub did not read.

import type { Action, Call, Signal } from "../api/types";

const NAMES: Record<string, string> = {
  XAUUSD: "Gold",
  XAGUSD: "Silver",
  BTCUSD: "Bitcoin",
  ETHUSD: "Ether",
  US30: "Dow Jones",
  NAS100: "Nasdaq 100",
  US100: "Nasdaq 100",
  SPX500: "S&P 500",
  US500: "S&P 500",
  GER40: "DAX",
  UK100: "FTSE 100",
  USOIL: "US oil",
  UKOIL: "Brent oil",
};

/** "Gold (XAUUSD)", or the symbol itself when it has no everyday name. */
export function marketName(symbol: string): string {
  const upper = symbol.toUpperCase();
  const name = NAMES[upper];
  return name ? `${name} (${upper})` : upper;
}

/** A price as the channel would write it: no trailing zeros, no grouping. */
export function price(n: number): string {
  return n.toLocaleString("en-GB", { maximumFractionDigits: 5, useGrouping: false });
}

function list(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

function share(fraction: number): string {
  const known: Record<string, string> = { "0.5": "half", "0.25": "a quarter", "0.75": "three quarters" };
  const key = String(Math.round(fraction * 100) / 100);
  const thirds = Math.abs(fraction - 1 / 3) < 0.01 ? "a third" : Math.abs(fraction - 2 / 3) < 0.01 ? "two thirds" : null;
  return known[key] ?? thirds ?? `${Math.round(fraction * 100)}%`;
}

function entry(call: Call): string {
  if (call.market || call.entries.length === 0) return "now, at the market price";
  if (call.entry_is_range && call.entries.length >= 2) {
    const lo = Math.min(...call.entries);
    const hi = Math.max(...call.entries);
    return `between ${price(lo)} and ${price(hi)}`;
  }
  return `at ${list(call.entries.map(price))}`;
}

function size(multiple: number): string | null {
  if (Math.abs(multiple - 1) < 1e-9 || multiple <= 0) return null;
  if (Math.abs(multiple - 0.5) < 1e-9) return "Use half your usual size.";
  if (Math.abs(multiple - 2) < 1e-9) return "Use twice your usual size.";
  return `Use ${price(multiple)} times your usual size.`;
}

/** The sentences for a new trade. */
export function describeCall(call: Call): string[] {
  const market = marketName(call.symbol);
  const out: string[] = [];
  out.push(call.side ? `${call.side === "buy" ? "Buy" : "Sell"} ${market} ${entry(call)}.` : `A trade in ${market} ${entry(call)}. The channel did not say buy or sell.`);
  if (call.stop !== null) {
    out.push(`Stop ${price(call.stop)}.`);
  } else if (call.stop_distance_pips !== null) {
    out.push(`Stop ${price(call.stop_distance_pips)} pips from the entry.`);
  } else {
    out.push("No stop given.");
  }
  if (call.hard_stop !== null) out.push(`Emergency stop ${price(call.hard_stop)}.`);
  if (call.targets.length === 1) out.push(`Target ${price(call.targets[0] ?? 0)}.`);
  if (call.targets.length > 1) out.push(`Targets ${list(call.targets.map(price))}.`);
  if (call.targets.length === 0) out.push("No target given.");
  const s = size(call.size_multiple);
  if (s) out.push(s);
  return out;
}

/** One instruction about a trade already called. */
export function describeAction(a: Action): string {
  switch (a.type) {
    case "set_stop":
      return `Move the stop to ${price(a.price)}.`;
    case "stop_pips":
      return `Put the stop ${price(a.pips)} pips from the entry.`;
    case "stop_to_target":
      return `Move the stop to target ${a.target}.`;
    case "breakeven":
      return "Move the stop to the entry price (breakeven).";
    case "close_at":
      return `Close the trade at ${String(a.hour).padStart(2, "0")}:${String(a.minute).padStart(2, "0")} UK time.`;
    case "trail":
      return `Trail the stop ${price(a.pips)} pips behind the price.`;
    case "set_targets":
      return a.targets.length === 1 ? `Change the target to ${price(a.targets[0] ?? 0)}.` : `Change the targets to ${list(a.targets.map(price))}.`;
    case "partial_close":
      return `Close ${share(a.fraction)} of the trade.`;
    case "close_all":
      return "Close the whole trade now.";
    case "cancel":
      return "Cancel any orders that have not filled.";
    case "cancel_at_candle_close":
      return `Cancel any orders that have not filled when the current ${a.minutes}-minute candle closes.`;
    case "entry_missed":
      return "The entry was missed. Orders that have not filled are cancelled; anything that filled keeps running.";
    case "target_hit":
      return `Target ${a.target} was hit.`;
    case "stop_on_close":
      return `The stop only counts if a ${a.minutes}-minute candle closes beyond ${price(a.level)}.`;
    case "cancel_pending":
      return "Cancel any entries that have not filled.";
    case "other":
      return "Another update from the channel. Read their message below.";
  }
}

/** What a signal says, in plain English, one sentence per line. */
export function describe(signal: Signal): string[] {
  const out: string[] = [];
  switch (signal.kind) {
    case "call":
      out.push(...(signal.call ? describeCall(signal.call) : ["A new trade. Read the channel's message below."]));
      if (signal.repeat) out.push("Same levels as the channel's last call.");
      break;
    case "management":
      out.push(...(signal.actions.length ? signal.actions.map(describeAction) : ["An update to a trade. Read the channel's message below."]));
      break;
    case "cancel":
      out.push(...(signal.actions.length ? signal.actions.map(describeAction) : ["Cancel any orders that have not filled."]));
      break;
    case "status":
      out.push("A status update from the trading desk.");
      break;
    case "other":
      out.push("An update from the channel. Read their message below.");
      break;
  }
  return out;
}

/** A short label for the kind of signal. */
export function kindLabel(signal: Signal): string {
  switch (signal.kind) {
    case "call":
      return signal.call?.side === "sell" ? "Sell" : signal.call?.side === "buy" ? "Buy" : "New trade";
    case "management":
      return "Update";
    case "cancel":
      return "Cancel";
    case "status":
      return "Status";
    case "other":
      return "Update";
  }
}
