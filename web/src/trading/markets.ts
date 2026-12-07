/** Index CFDs a member may pick wherever a market is chosen. Never part of anyone's defaults. */
export const INDEX_MARKETS = ["SP500", "NAS100", "GER40"] as const;
/** The FX majors. */
export const FX_MAJORS = ["EURUSD", "GBPUSD", "USDJPY", "AUDUSD", "USDCAD", "USDCHF", "NZDUSD"] as const;
/**
 * The one default market list a new member, chart or strategy starts from
 * (FX majors, indices, BTC and ETH, as gd-core `settings::DEFAULT_MARKETS`).
 * No metal or single brand's market is a default; anything else is a choice.
 */
export const DEFAULT_MARKETS = [...FX_MAJORS, ...INDEX_MARKETS, "BTCUSD", "ETHUSD"] as const;
/** The market a screen opens on when nothing else is known. */
export const DEFAULT_MARKET: string = DEFAULT_MARKETS[0];
/** Markets the strategy builder always offers, besides the account's watched ones. */
export const STRATEGY_MARKETS = [...DEFAULT_MARKETS, "XAUUSD"] as const;

/** Every name once, in first-seen order. */
export function marketChoices(...lists: readonly (readonly string[])[]): string[] {
  return [...new Set(lists.flat().filter(name => name.trim() !== ""))];
}

// gd-core model.rs `index_symbol`: broker name prefix → index.
const INDEX_NAMES = "SP500=SP500 US500=SP500 NAS100=NAS100 US100=NAS100 USTEC=NAS100 GER40=GER40 GER30=GER40"
  .split(" ").map(pair => pair.split("=") as [string, string]);
/** SP500, NAS100 or GER40 for any of their broker names (US500, USTEC, GER30.r…), as gd-core `index_symbol`; else null. */
export function indexSymbol(symbol: string): string | null {
  const s = symbol.trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
  return INDEX_NAMES.find(([name]) => s.startsWith(name))?.[1] ?? null;
}

/** The broker's markets, then each index it does not already list under one of its names (`NAS100.r`, `US500`, `GER40m`). */
export function chartMarkets(specs: readonly string[]): string[] {
  const offered = new Set(specs.map(indexSymbol));
  return marketChoices(specs, INDEX_MARKETS.filter(index => !offered.has(index)));
}
