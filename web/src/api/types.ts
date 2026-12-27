// What the hub sends, as the site uses it. Field names follow the hub's JSON
// (docs/HUB.md); every decoder ignores fields it does not list.

import {
  array,
  bool,
  DecodeError,
  type Decoder,
  type Infer,
  nullable,
  num,
  object,
  oneOf,
  str,
  withDefault,
} from "./decode";

/** What this brand's public website is called and offers for download. */
export const brandSiteDecoder = object({
  name: str,
  /** Whose app feed the site downloads from; the brand's own unless it says otherwise. */
  app: str,
  signal_free: withDefault(bool, false),
  /** Whether it has a training site. */
  training: withDefault(bool, false),
  /** Whether it offers white-label brands at /partners. */
  partners: withDefault(bool, false),
  /** Whether this shared domain accepts logins for members of any active brand. */
  shared_login: withDefault(bool, false),
  /** Desktop packages; null when the brand has none. */
  package: nullable(str),
  package_files: nullable(str),
  /** Who else can vouch for a member at sign-in, on this address. */
  social: withDefault(array(str), []),
});
export type BrandSite = Omit<Infer<typeof brandSiteDecoder>, "shared_login" | "social"> & { shared_login?: boolean; social?: string[] };

export const brandDecoder = object({
  id: str,
  name: str,
  accent: withDefault(str, ""),
  logo_url: nullable(str),
  registration: withDefault(str, "closed"),
  /** Missing from older hubs: the site is then the brand's own name and app. */
  site: nullable(brandSiteDecoder),
});
export type Brand = Omit<Infer<typeof brandDecoder>, "site"> & { site?: BrandSite | null };

export function siteOf(brand: Brand): BrandSite {
  return (
    brand.site ?? { name: brand.name, app: brand.id, signal_free: false, training: false, partners: false, shared_login: false, package: null, package_files: null }
  );
}

export const userDecoder = object({
  id: num,
  tenant_id: str,
  email: str,
  name: withDefault(str, ""),
  role: withDefault(str, "customer"),
  /** Staff marked them a trader (provider): they have a trader profile to edit. */
  provider: withDefault(bool, false),
  /** Signed in with a one-time password from staff: the hub opens nothing until they choose their own. */
  must_change_password: withDefault(bool, false),
});
export type User = Infer<typeof userDecoder>;

export const tokensDecoder = object({
  access_token: str,
  access_expires_in: num,
  refresh_token: str,
  refresh_expires_in: num,
  user: userDecoder,
});
export type Tokens = Infer<typeof tokensDecoder>;

export const MFA_METHODS = ["totp", "email", "recovery"] as const;
export type MfaMethod = (typeof MFA_METHODS)[number];

export const challengeDecoder = object({
  mfa_required: bool,
  mfa_token: str,
  methods: array(oneOf(MFA_METHODS)),
});
export type Challenge = Infer<typeof challengeDecoder>;

/** A sign-in answer: signed in, or a second step to take. */
export type SignInResult = { kind: "signed-in"; tokens: Tokens } | { kind: "second-step"; challenge: Challenge };

export const signInDecoder: Decoder<SignInResult> = (v, path) => {
  if (typeof v === "object" && v !== null && "mfa_required" in v) {
    return { kind: "second-step", challenge: challengeDecoder(v, path) };
  }
  return { kind: "signed-in", tokens: tokensDecoder(v, path) };
};

export const accountDecoder = object({
  id: num,
  login: num,
  server: str,
  broker: withDefault(str, ""),
  mode: withDefault(str, "real"),
  created_ms: withDefault(num, 0),
});
export type Account = Infer<typeof accountDecoder>;

/** The brand's switches (`tenant.switches`). A switch the hub does not send is off. */
export const switchesDecoder = object({
  journal: withDefault(bool, false),
  live_calls: withDefault(bool, false),
  hubs_and_events: withDefault(bool, false),
  trader_profiles: withDefault(bool, false),
  /** Order flow from the hub (bitcoin from public exchange feeds). */
  orderflow: withDefault(bool, false),
  /** The brand's own licensed gold order-flow feed on the hub. */
  orderflow_gold_hub: withDefault(bool, false),
});
export type Switches = Infer<typeof switchesDecoder>;
export const NO_SWITCHES: Switches = { journal: false, live_calls: false, hubs_and_events: false, trader_profiles: false, orderflow: false, orderflow_gold_hub: false };

export const meDecoder = object({
  user: userDecoder,
  tenant: withDefault(object({ switches: withDefault(switchesDecoder, NO_SWITCHES) }), { switches: NO_SWITCHES }),
  accounts: array(accountDecoder),
  entitled_channels: withDefault(array(num), []),
});
export type Me = Infer<typeof meDecoder>;

export const channelDecoder = object({
  id: num,
  name: withDefault(str, ""),
  default_symbol: withDefault(str, ""),
});
export type Channel = Infer<typeof channelDecoder>;

export const channelRecordDecoder = object({
  channel_id: num,
  calls: withDefault(num, 0),
  filled: withDefault(num, 0),
  won: withDefault(num, 0),
  lost: withDefault(num, 0),
  lapsed: withDefault(num, 0),
  open: withDefault(num, 0),
  win_rate: nullable(num),
  total_r: withDefault(num, 0),
  average_r: nullable(num),
});
export type ChannelRecord = Infer<typeof channelRecordDecoder>;

export const recordsDecoder = object({
  days: num,
  records: array(channelRecordDecoder),
  note: withDefault(str, ""),
});
export type Records = Infer<typeof recordsDecoder>;

export const callDecoder = object({
  symbol: str,
  side: nullable(oneOf(["buy", "sell"] as const)),
  entries: withDefault(array(num), []),
  entry_is_range: withDefault(bool, false),
  market: withDefault(bool, false),
  stop: nullable(num),
  hard_stop: nullable(num),
  targets: withDefault(array(num), []),
  stop_distance_pips: nullable(num),
  size_multiple: withDefault(num, 1),
});
export type Call = Infer<typeof callDecoder>;

/** gd-hub's `ManageAction`, one variant per `type`. */
export type Action =
  | { type: "set_stop"; price: number }
  | { type: "stop_pips"; pips: number }
  | { type: "stop_to_target"; target: number }
  | { type: "breakeven" }
  | { type: "close_at"; hour: number; minute: number }
  | { type: "trail"; pips: number }
  | { type: "set_targets"; targets: number[] }
  | { type: "partial_close"; fraction: number }
  | { type: "close_all" }
  | { type: "cancel" }
  | { type: "cancel_at_candle_close"; minutes: number }
  | { type: "entry_missed" }
  | { type: "target_hit"; target: number }
  | { type: "stop_on_close"; level: number; minutes: number }
  | { type: "cancel_pending" }
  /** One this site does not know yet: shown as a general update. */
  | { type: "other"; name: string };

export const actionDecoder: Decoder<Action> = (v, path) => {
  const { type } = object({ type: str })(v, path);
  const record = v as Readonly<Record<string, unknown>>;
  const field = (name: string): number => num(record[name], `${path}.${name}`);
  switch (type) {
    case "set_stop":
      return { type, price: field("price") };
    case "stop_pips":
    case "trail":
      return { type, pips: field("pips") };
    case "stop_to_target":
    case "target_hit":
      return { type, target: field("target") };
    case "close_at":
      return { type, hour: field("hour"), minute: field("minute") };
    case "set_targets":
      return { type, targets: object({ targets: array(num) })(v, path).targets };
    case "partial_close":
      return { type, fraction: field("fraction") };
    case "cancel_at_candle_close":
      return { type, minutes: field("minutes") };
    case "stop_on_close":
      return { type, level: field("level"), minutes: field("minutes") };
    case "breakeven":
    case "close_all":
    case "cancel":
    case "entry_missed":
    case "cancel_pending":
      return { type };
    default:
      return { type: "other", name: type };
  }
};

export const SIGNAL_KINDS = ["call", "management", "cancel", "status"] as const;
export type SignalKind = (typeof SIGNAL_KINDS)[number] | "other";

export const signalDecoder = object({
  id: num,
  kind: (v, path): SignalKind => {
    const k = str(v, path);
    return (SIGNAL_KINDS as readonly string[]).includes(k) ? (k as SignalKind) : "other";
  },
  channel_id: num,
  channel: withDefault(str, ""),
  message_id: withDefault(num, 0),
  edited: withDefault(bool, false),
  voice: withDefault(bool, false),
  at_ms: num,
  text: withDefault(str, ""),
  call: nullable(callDecoder),
  actions: withDefault(array(actionDecoder), []),
  repeat: withDefault(bool, false),
});
export type Signal = Infer<typeof signalDecoder>;

export const signalPageDecoder = object({
  events: array(signalDecoder),
  latest_id: withDefault(num, 0),
});

export const appReleaseDecoder = object({
  version_code: num,
  version_name: str,
  size: withDefault(num, 0),
  notes: withDefault(str, ""),
  app_name: withDefault(str, ""),
});
export type AppRelease = Infer<typeof appReleaseDecoder>;

export const barDecoder = object({
  time: num,
  open: num,
  high: num,
  low: num,
  close: num,
  // The chart's AI reads it. Bars built on this device may not have it.
  volume: withDefault(num, 0),
});
export type Bar = Omit<Infer<typeof barDecoder>, "volume"> & { volume?: number };

export const errorDecoder = object({ error: str });

export { DecodeError };
