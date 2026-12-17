// MT5 accounts on the web: the broker's servers to pick from, the words for
// switching account, and the connection details the hub holds for an account.
// Nothing here ever sees an MT5 password.

import { object, str, unknownValue, type Infer } from "../api/decode";
import { Problem } from "../api/http";

/**
 * The broker's MT5 servers, offered as a list so nobody has to type one. One
 * wrong character in a server name looks exactly like a wrong password.
 *
 * The same list as the Android app (android/.../data/BrokerServers.kt,
 * `BrokerServers.vantage`), in the same order; a test holds the two together.
 */
export const BROKER_SERVERS: readonly string[] = [
  "VantageMarkets-Demo",
  "VantageMarkets-Live",
  "VantageMarkets-Live 2",
  "VantageMarkets-Live 3",
  "VantageMarkets-Live 4",
  "VantageMarkets-Live 5",
  "VantageMarkets-Live 6",
  "VantageMarkets-Live 7",
  "VantageMarkets-Live 8",
  "VantageMarkets-Live 9",
  "VantageMarkets-Live 10",
  "VantageMarkets-Live 11",
  "VantageMarkets-Live 12",
  "VantageMarkets-Live 13",
  "VantageMarkets-Live 14",
  "VantageMarkets-Live 15",
  "VantageMarkets-Live 17",
  "VantageMarkets-Live 19",
  "VantageMarkets-Live 21",
  "VantageGlobalPrimeAU-Demo",
  "VantageGlobalPrimeAU-Live",
  "VantageGlobalPrimeLLP-Demo",
  "VantageGlobalPrimeLLP-Live",
  "VantageGlobalPrimeLLP-Live 2",
  "VantageMarketsFutures-Demo",
  "VantageMarketsFutures-Live",
  "VantageMarketsMU-Demo",
  "VantageMarketsMU-Live",
  "VantageTradingLtd-Demo",
  "VantageTradingLtd-Live",
  "VantageTradingLtd-Live 2",
];

/** How an account is named wherever one is picked or left. */
export function accountName(account: { login: number | string; server: string }): string {
  return `${account.login} on ${account.server}`;
}

export interface SwitchWords {
  title: string;
  body: string;
  confirm: string;
}

/**
 * The question asked before switching account. It names the account being
 * left, as the Android app does ("This leaves …"); on the web the account
 * switched to needs its MT5 password, because none is ever kept.
 */
export function switchWords(leaving: string | null, to: string): SwitchWords {
  return {
    title: `Switch to ${to}?`,
    body: `This leaves ${leaving?.trim() || "the account in use"}. Enter the MT5 password for ${to} to log in.`,
    confirm: `Switch to ${to}`,
  };
}

/** What `GET /v1/accounts/:id/native-profile` sends: where the broker is, and how to speak to it. */
export const nativeProfileDecoder = object({ address: str, profile: unknownValue });
export type NativeProfileBundle = Infer<typeof nativeProfileDecoder>;

export interface NativeEndpoint {
  host: string;
  port: number;
  profileJson: string;
}

/** All valid broker addresses and connection settings for one account, in fallback order. */
export function nativeConnections(bundle: NativeProfileBundle): NativeEndpoint[] {
  if (typeof bundle.profile !== "object" || bundle.profile === null) {
    throw new Problem("This broker server is not set up for the web yet.");
  }
  const profileJson = JSON.stringify(bundle.profile);
  const endpoints: NativeEndpoint[] = [];
  for (const part of bundle.address.split(",")) {
    const trimmed = part.trim();
    const cut = trimmed.lastIndexOf(":");
    const host = cut > 0 ? trimmed.slice(0, cut).trim() : "";
    const port = cut > 0 ? Number(trimmed.slice(cut + 1)) : NaN;
    if (host && Number.isInteger(port) && port >= 1 && port <= 65535) {
      if (!endpoints.some((e) => e.host === host && e.port === port)) {
        endpoints.push({ host, port, profileJson });
      }
    }
  }
  if (endpoints.length === 0) {
    throw new Problem("This broker server is not set up for the web yet.");
  }
  return endpoints;
}

/** The broker's primary address and connection settings for one account, ready for the browser's own MT5 connection. */
export function nativeConnection(bundle: NativeProfileBundle): NativeEndpoint {
  return nativeConnections(bundle)[0]!;
}
