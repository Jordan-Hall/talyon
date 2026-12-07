// The markets a member's own CME data covers. The engine holds the same table
// (crates/talyon-orderflow/src/markets.rs) and works out every contract;
// markets.wasm.test.ts fails if the two ever differ.

export interface CmeMarket {
  /** The chart's name for it. */
  sym: string;
  root: string;
  /** The micro contract, or "" when there is none here. */
  micro: string;
  exchange: string;
  /** In words: "gold", "S&P 500". */
  name: string;
  price_decimals: number;
  aliases: readonly string[];
}

const market = (sym: string, root: string, micro: string, exchange: string, name: string, price_decimals: number, aliases: string[]): CmeMarket =>
  ({ sym, root, micro, exchange, name, price_decimals, aliases });

export const GOLD = market("XAUUSD", "GC", "MGC", "COMEX", "gold", 1, ["XAUUSD", "GOLD"]);

export const CME_MARKETS: readonly CmeMarket[] = [
  GOLD,
  market("XAGUSD", "SI", "", "COMEX", "silver", 3, ["XAGUSD", "SILVER"]),
  market("US500", "ES", "MES", "CME", "S&P 500", 2, ["US500", "SP500", "SPX500", "USA500"]),
  market("NAS100", "NQ", "MNQ", "CME", "Nasdaq 100", 2, ["NAS100", "US100", "USTEC", "NDX100", "USTECH"]),
  market("US30", "YM", "MYM", "CBOT", "Dow Jones", 0, ["US30", "DJ30", "WS30", "USA30"]),
  market("USOIL", "CL", "MCL", "NYMEX", "US crude oil", 2, ["USOIL", "XTIUSD", "WTI", "USOUSD", "CL-OIL", "WTICASH"]),
  market("EURUSD", "6E", "", "CME", "euro", 5, ["EURUSD"]),
  market("GBPUSD", "6B", "", "CME", "pound", 4, ["GBPUSD"]),
  market("AUDUSD", "6A", "", "CME", "Australian dollar", 5, ["AUDUSD"]),
];

/** The market a broker's symbol is, whatever its suffix: "NAS100.r", "XAUUSDm". "US300" is something else. */
export function marketFor(symbol: string): CmeMarket | null {
  const raw = symbol.trim(), up = raw.toUpperCase();
  return CME_MARKETS.find((m) => m.aliases.some((a) => {
    if (!up.startsWith(a)) return false;
    const tail = raw.slice(a.length);
    return tail === "" || /^[^A-Za-z0-9]/.test(tail) || /^[a-z]$/.test(tail);
  })) ?? null;
}

const CONTRACT = new RegExp(`^(${CME_MARKETS.flatMap((m) => (m.micro ? [m.root, m.micro] : [m.root])).join("|")})([FGHJKMNQUVXZ])(\\d{1,2})$`);

/** "ESZ6" as its root, month letter and year digits. */
export function splitContract(short: string): { root: string; month: string; year: string } | null {
  const m = CONTRACT.exec(short);
  return m ? { root: m[1]!, month: m[2]!, year: m[3]! } : null;
}

/** The contract to ask for, for a member who prefers the standard or the micro one. */
export function rootFor(m: CmeMarket, preferred: "GC" | "MGC"): string {
  return preferred === "MGC" && m.micro ? m.micro : m.root;
}

export const ownLabel = (m: CmeMarket): string => `Your own data (${m.exchange} futures)`;
export const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
