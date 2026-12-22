// MT5 accounts on the web: the broker's servers to pick from, the words for
// switching account, and the connection details the hub holds for an account.
// Nothing here ever sees an MT5 password.

import { array, bool, object, oneOf, str, unknownValue, type Infer } from "../api/decode";
import { Problem } from "../api/http";

const mt5ServerDecoder = object({ name: str, company: str, mode: oneOf(["demo", "real"]), addresses: array(str) });
export type Mt5Server = Infer<typeof mt5ServerDecoder>;

/** What `GET /v1/mt5/servers` sends: brokers best match first, each with its servers. */
export const mt5SearchDecoder = object({
  brokers: array(object({ company: str, servers: array(mt5ServerDecoder) })),
  suggested: array(object({ name: str, query: str })),
  truncated: bool,
});
export type Mt5Search = Infer<typeof mt5SearchDecoder>;

/** Demo or real money by the broker's own naming; the hub's rule, for a name that was typed. */
export function serverMode(server: string): "demo" | "real" {
  return /demo|trial|contest/i.test(server) ? "demo" : "real";
}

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
