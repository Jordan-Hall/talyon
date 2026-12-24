import {
  array,
  bool,
  nullable,
  num,
  object,
  str,
  unknownValue,
  withDefault,
  type Infer,
  type Decoder,
} from "./decode";
import { accountDecoder } from "./types";
import { lessonForHub, riskReviewsDecoder, trackDecoder, type TrainingLesson } from "./training";
import { partnerTermsDecoder } from "../partners/plans";
import type { Hub } from "./hub";
import { Problem, seg } from "./http";
import { telegramChatId, telegramVersion, reviewBot, type BotTokenAction } from './telegram';

const text = withDefault(str, "");
export const adminUserDecoder = object({
  id: num,
  email: text,
  name: text,
  role: text,
  role_name: text,
  status: text,
  provider: withDefault(bool, false),
});
export const memberDecoder = object({
  id: num,
  email: text,
  name: text,
  status: text,
  whatsapp: text,
  telegram: text,
  member_status: text,
  accounts: withDefault(array(accountDecoder), []),
  entitled: withDefault(bool, false),
  telegram_linked: withDefault(bool, false),
});
const adminAccountDecoder = object({
  id: num,
  user_id: num,
  login: num,
  server: str,
  broker: text,
  mode: str,
});
export const roleDecoder = object({
  key: str,
  name: text,
  builtin: bool,
  capabilities: array(str),
  users: num,
  editable_by_you: bool,
});
export const offerDecoder = object({
  channel_id: num,
  name: str,
  label: text,
  access: str,
  default_symbol: text,
  live: bool,
  trailing_allowed: withDefault(bool, true),
});
export const SWITCH_NAMES = [
  "providers_can_share",
  "members_can_share",
  "live_streaming",
  "copy_markup",
  "public_scripts",
  "journal",
  "live_calls",
  "hubs_and_events",
  "trader_profiles",
  "orderflow",
  "orderflow_gold_hub",
] as const;
export const allSwitchesDecoder = object({
  providers_can_share: withDefault(bool, false),
  members_can_share: withDefault(bool, false),
  live_streaming: withDefault(bool, false),
  copy_markup: withDefault(bool, false),
  public_scripts: withDefault(bool, false),
  journal: withDefault(bool, false),
  live_calls: withDefault(bool, false),
  hubs_and_events: withDefault(bool, false),
  trader_profiles: withDefault(bool, false),
  orderflow: withDefault(bool, false),
  orderflow_gold_hub: withDefault(bool, false),
});
export const tenantDecoder = object({
  id: str,
  name: str,
  accent: text,
  status: text,
  registration: text,
  platform: withDefault(bool, false),
  switches: allSwitchesDecoder,
});
export const capabilitiesDecoder = object({
  member_id: withDefault(nullable(str), null),
  owner: bool,
  capabilities: array(str),
  acts_on_other_brands: withDefault(bool, false),
  tenant: tenantDecoder,
});
const auditDecoder = object({
  id: num,
  tenant_id: text,
  at_ms: num,
  actor: nullable(num),
  action: str,
  target: str,
  detail: unknownValue,
});
const botGroupDecoder = object({
  chat_id: telegramChatId,
  title: text,
  invite_link: text,
});
const botDecoder = object({
  username: nullable(str),
  groups: array(botGroupDecoder),
  version: telegramVersion,
});
const deviceDecoder = object({ id: num, kind: str, created_ms: num });
export const liveAdminDecoder = object({
  id: num,
  title: str,
  description: text,
  starts_ms: num,
  duration_min: num,
  educator: nullable(object({ id: num, name: str })),
  join_url: text,
  recording_url: text,
  members_only: bool,
  status: str,
});
export const venueAdminDecoder = object({
  id: num,
  name: str,
  city: text,
  address: text,
  description: text,
  members_only: bool,
});
export const eventAdminDecoder = object({
  id: num,
  title: str,
  description: text,
  location: text,
  hub: nullable(object({ id: num, name: str, city: str })),
  starts_ms: num,
  ends_ms: num,
  capacity: nullable(num),
  going: num,
  members_only: bool,
  status: str,
  kind: withDefault(str, "in_person"),
  join_url: text,
  cutoff_min: withDefault(nullable(num), null),
  series_id: withDefault(nullable(num), null),
  repeat_every: withDefault(nullable(str), null),
  waiting: withDefault(num, 0),
});
export const attendeeDecoder = object({
  user_id: num,
  name: text,
  state: withDefault(str, "booked"),
  position: withDefault(nullable(num), null),
  joined_ms: withDefault(num, 0),
  attended: withDefault(bool, false),
});
export const attendeesDecoder = object({
  going: withDefault(array(object({ id: num, name: text })), []),
  attendees: withDefault(array(attendeeDecoder), []),
  booked: withDefault(num, 0),
  waiting: withDefault(num, 0),
  attended: withDefault(num, 0),
});
export const pathItemDecoder = object({
  kind: str,
  title: str,
  url: text,
  course_id: text,
  note: text,
});
export const traderAdminDecoder = object({
  id: num,
  name: str,
  headline: text,
  bio: text,
  specialities: array(str),
  learning_notes: text,
  path: array(pathItemDecoder),
  avatar_url: nullable(str),
});
const platformChannelDecoder = object({
  id: num,
  name: str,
  default_symbol: str,
  enabled: bool,
  // A forum topic is a channel of its own: its group, its topic and title.
  parent_id: withDefault(nullable(num), null),
  topic_id: withDefault(nullable(num), null),
  topic: withDefault(str, ""),
});
export type PlatformChannel = Infer<typeof platformChannelDecoder>;
const groupName = (name: string) => name.replace(/^General — /, "");
/**
 * The channel list as the admin shows it: each forum group's own row (its
 * General) with its topics under it, every other channel by name.
 */
export function listedChannels(rows: PlatformChannel[]): PlatformChannel[] {
  const byId = new Map(rows.map((c) => [c.id, c]));
  const group = (c: PlatformChannel) =>
    c.parent_id !== null && c.topic_id !== null && byId.has(c.parent_id)
      ? c.parent_id
      : c.id;
  const key = (c: PlatformChannel) =>
    groupName(byId.get(group(c))?.name ?? "").toLowerCase();
  return [...rows].sort(
    (a, b) =>
      key(a).localeCompare(key(b)) ||
      group(a) - group(b) ||
      Number(group(a) !== a.id) - Number(group(b) !== b.id) ||
      a.name.toLowerCase().localeCompare(b.name.toLowerCase()) ||
      a.id - b.id,
  );
}
/** "Topic in SIGNAL FORUM" for a forum topic; empty for any other channel. */
export function topicOf(c: PlatformChannel, rows: PlatformChannel[]): string {
  if (c.parent_id === null || c.topic_id === null) return "";
  const parent = rows.find((r) => r.id === c.parent_id);
  return parent ? `Topic in ${groupName(parent.name)}` : "Forum topic";
}
export type LiveAdmin = Infer<typeof liveAdminDecoder>;
export type VenueAdmin = Infer<typeof venueAdminDecoder>;
export type EventAdmin = Infer<typeof eventAdminDecoder>;
export type Attendee = Infer<typeof attendeeDecoder>;
export type Attendees = Infer<typeof attendeesDecoder>;
/** Who a staff message about an event goes to. */
export type MessageTo = "booked" | "waiting" | "everyone";
export type TraderAdmin = Infer<typeof traderAdminDecoder>;
export type AdminUser = Infer<typeof adminUserDecoder>;
export type Member = Infer<typeof memberDecoder>;
export type Role = Infer<typeof roleDecoder>;
export type Capabilities = Infer<typeof capabilitiesDecoder>;
export type Tenant = Infer<typeof tenantDecoder>;
export type Switches = Infer<typeof allSwitchesDecoder>;
export type BotGroup = Infer<typeof botGroupDecoder>;
export interface MemberInput {
  name: string;
  email: string;
  whatsapp: string;
  telegram: string;
  accounts: number[];
}

export const partnerApplicationDecoder = object({
  id: num,
  brand: str,
  contact: str,
  email: str,
  website: str,
  message: str,
  introduced_by: str,
  billing: str,
  terms: object({ plan: partnerTermsDecoder, annual_months: num }),
  status: str,
  tenant_id: nullable(str),
  address: nullable(str),
  created_ms: num,
  decided_ms: nullable(num),
});
export const affiliatesDecoder = object({
  partners: array(
    object({
      id: num, code: str, name: str, email: str, website: str, upline: nullable(num), status: str,
      created_ms: num, earned: num, owed: num,
    }),
  ),
  payments: array(
    object({ id: num, application: num, reference: str, amount: num, paid_ms: num, refunded_ms: nullable(num) }),
  ),
});
export type Affiliates = Infer<typeof affiliatesDecoder>;

export type PartnerApplication = Infer<typeof partnerApplicationDecoder>;

export const CRM_SECTIONS = [
  { key: "members", title: "Members", capability: "users.view" },
  { key: "users", title: "Users", capability: "users.view" },
  { key: "roles", title: "Roles", capability: "roles.manage" },
  { key: "accounts", title: "MT5 accounts", capability: "accounts.view" },
  { key: "channels", title: "Channel access", capability: "channels.grant" },
  { key: "branding", title: "Branding", capability: "branding.manage" },
  { key: "telegram", title: "Telegram bot", capability: "branding.manage" },
  { key: "audit", title: "Audit log", capability: "audit.view" },
  { key: "brands", title: "Platform brands", capability: "tenants.manage" },
  { key: "partners", title: "White label and partners", capability: "tenants.manage" },
  {
    key: "platform-channels",
    title: "Platform channels",
    capability: "channels.manage",
  },
  { key: "profiles", title: "Broker profiles", capability: "profiles.manage" },
  {
    key: "platform-audit",
    title: "Platform audit",
    capability: "audit.view_all",
  },
  {
    key: "operations",
    title: "Service health and speed",
    capability: "channels.manage",
  },
  { key: "live", title: "Live calls", capability: "live.manage" },
  { key: "events", title: "Hubs and events", capability: "events.manage" },
  { key: "traders", title: "Trader profiles", capability: "traders.manage" },
  {
    key: "training",
    title: "Training CMS & Safeguarding",
    capability: "channels.manage",
  },
] as const;
export type CrmSection = (typeof CRM_SECTIONS)[number]["key"];
/** What a permission lets someone do, in plain words. The key itself is only for the hub. */
const PERMISSION_WORDS: Record<string, string> = {
  "users.view": "See members and users",
  "users.manage": "Add and change members and users",
  "users.promote": "Change people’s roles",
  "roles.manage": "Make and change roles",
  "accounts.view": "See MT5 accounts",
  "channels.grant": "Give people channels",
  "channels.label": "Rename channels",
  "channels.trailing": "Allow trailing stops by channel",
  "channels.manage": "Run every signal channel",
  "channels.offer": "Offer channels to brands",
  "profiles.manage": "Manage broker profiles",
  "live.manage": "Schedule live calls",
  "events.manage": "Run hubs and events",
  "traders.manage": "Edit trader profiles",
  "branding.manage": "Change branding and the bot",
  "audit.view": "Read the audit log",
  "audit.view_all": "Read every brand’s log",
  "tenants.manage": "Manage every brand",
  "sessions.revoke": "Sign people out",
  "push.manage": "Manage devices for messages",
  "signals.view_all": "See every signal",
  "app.test_builds": "Get test versions of the app",
};

export function permissionWords(key: string): string {
  const words = PERMISSION_WORDS[key] ?? key.replace(/[._]/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

export function permissionList(keys: readonly string[]): string {
  return keys.length ? keys.map(permissionWords).join(", ") : "No staff permissions";
}

export function visibleCrmSections(capabilities: readonly string[]) {
  return CRM_SECTIONS.filter((section) =>
    capabilities.includes(section.capability),
  );
}

export class Admin {
  private readonly context: object;
  private readonly member: {id: number; tenant: string} | null;
  constructor(
    private readonly hub: Hub,
    private readonly tenant?: string,
  ) {
    this.context = hub.session.reviewContext;
    const user = hub.session.currentUser;
    this.member = user && Number.isSafeInteger(user.id) && user.id > 0 ? {id: user.id, tenant: user.tenant_id} : null;
  }
  private assertReviewContext(): void {
    const user = this.hub.session.currentUser;
    if (this.context !== this.hub.session.reviewContext || !this.member || user?.id !== this.member.id || user.tenant_id !== this.member.tenant) throw new Problem('Your sign-in changed. Refresh and review the action again.');
  }
  private async reviewAuthority(): Promise<Capabilities> {
    this.assertReviewContext();
    const powers = await this.capabilities();
    this.assertReviewContext();
    if (!this.member || powers.member_id !== String(this.member.id) || powers.tenant.id !== this.member.tenant
      || (this.tenant !== undefined && this.tenant !== this.member.tenant && !powers.acts_on_other_brands)) throw new Problem('The current member or brand could not be confirmed. Refresh and review the action again.');
    return powers;
  }
  private async write<T>(path: string, decoder: Decoder<T>, options: {method: 'POST' | 'PUT' | 'PATCH' | 'DELETE'; body?: unknown; tenant?: string}): Promise<T> {
    await this.reviewAuthority();
    return this.hub.call(path, decoder, options);
  }
  private async writeUpload<T>(path: string, decoder: Decoder<T>, file: Blob, method: 'POST' | 'PUT', tenant?: string): Promise<T> {
    await this.reviewAuthority();
    return this.hub.upload(path, decoder, file, method, tenant);
  }
  private scope(path: string) {
    return this.tenant && path.startsWith("/v1/admin/")
      ? { tenant: this.tenant }
      : {};
  }
  createUser(body: {
    email: string;
    name: string;
    role: string;
    telegram: string;
  }) {
    return this.write(
      "/v1/admin/users",
      object({ temporary_password: nullable(str) }),
      { method: "POST", body, ...this.scope("/v1/admin/users") },
    );
  }
  private get<T>(path: string, decoder: Decoder<T>) {
    return this.hub.call(path, decoder, this.scope(path));
  }
  change(
    path: string,
    body: unknown = {},
    method: "POST" | "PUT" | "PATCH" | "DELETE" = "POST",
  ) {
    return this.write(path, unknownValue, {
      method,
      body,
      ...this.scope(path),
    });
  }
  capabilities() {
    return this.get("/v1/me/capabilities", capabilitiesDecoder);
  }
  /** A subject-access request: everything the hub holds about the user (UK GDPR). */
  userData(id: number): Promise<unknown> {
    return this.get(`/v1/admin/users/${seg(id)}/data`, unknownValue);
  }
  /** Erase a user of this brand (UK GDPR; docs/DATA_RETENTION.md). */
  eraseUser(id: number) {
    return this.change(`/v1/admin/users/${seg(id)}/erase`, { confirm: "ERASE" });
  }
  /** Order-flow use per member for one month (`YYYY-MM`), as the hub's CSV. */
  orderflowUsageCsv(month: string): Promise<string> {
    if (!/^\d{4}-(0[1-9]|1[0-2])$/.test(month)) throw new Problem("Choose a month.");
    return this.hub.text(`/v1/admin/orderflow/usage?month=${seg(month)}`, "text/csv", this.tenant);
  }
  async members(q = "") {
    return (
      await this.get(
        `/v1/admin/members?q=${seg(q)}`,
        object({ members: array(memberDecoder) }),
      )
    ).members;
  }
  createMember(body: MemberInput) {
    return this.write(
      "/v1/admin/members",
      object({ temporary_password: nullable(str) }),
      { method: "POST", body, ...this.scope("/v1/admin/members") },
    );
  }
  updateMember(id: number, body: Omit<MemberInput, "email" | "accounts">) {
    return this.change(`/v1/admin/members/${seg(id)}`, body, "PATCH");
  }
  memberStatus(id: number, removed: boolean) {
    return this.change(
      `/v1/admin/members/${seg(id)}/${removed ? "remove" : "restore"}`,
    );
  }
  async users(q = "") {
    return (
      await this.get(
        `/v1/admin/users?q=${seg(q)}`,
        object({ users: array(adminUserDecoder) }),
      )
    ).users;
  }
  async roles() {
    return (
      await this.get("/v1/admin/roles", object({ roles: array(roleDecoder) }))
    ).roles;
  }
  grants(id: number) {
    return this.get(
      `/v1/admin/users/${seg(id)}/grants`,
      object({
        grants: array(object({ channel_id: num, allow: bool })),
        entitled_channels: array(num),
      }),
    );
  }
  async devices(id: number) {
    return (
      await this.get(
        `/v1/admin/users/${seg(id)}/devices`,
        object({ devices: array(deviceDecoder) }),
      )
    ).devices;
  }
  async accounts() {
    return (
      await this.get(
        "/v1/admin/accounts",
        object({ accounts: array(adminAccountDecoder) }),
      )
    ).accounts;
  }
  async channels() {
    return (
      await this.get(
        "/v1/admin/channels",
        object({ channels: array(offerDecoder) }),
      )
    ).channels;
  }
  async audit(before?: number) {
    return (
      await this.get(
        `/v1/admin/audit?limit=100${before ? `&before=${seg(before)}` : ""}`,
        object({ audit: array(auditDecoder) }),
      )
    ).audit;
  }
  bot() {
    return this.get("/v1/admin/telegram", botDecoder);
  }
  async saveBot(groups: BotGroup[], action: BotTokenAction, expectedVersion: string) {
    const reviewed = reviewBot(groups, action, expectedVersion);
    const path = `/v1/admin/telegram?expected_version=${encodeURIComponent(expectedVersion)}`;
    const result = await this.write(path, botDecoder, {
      method: "PUT",
      body: { groups, ...reviewed },
      ...this.scope("/v1/admin/telegram"),
    });
    if (BigInt(result.version) <= BigInt(expectedVersion)) throw new Problem('The bot settings change could not be confirmed. Refresh and review the settings again.');
    return result;
  }
  logo(file: File) {
    return this.writeUpload(
      "/v1/admin/branding/logo",
      object({ logo_url: str }),
      file,
      "PUT",
      this.tenant,
    );
  }
  async tenants() {
    return (
      await this.get(
        "/v1/platform/tenants",
        object({
          tenants: array(
            object({ tenant: tenantDecoder, channels: array(offerDecoder) }),
          ),
        }),
      )
    ).tenants;
  }
  async partnerApplications() {
    return (
      await this.get("/v1/platform/partners", object({ applications: array(partnerApplicationDecoder) }))
    ).applications;
  }
  affiliates() {
    return this.get("/v1/platform/affiliates", affiliatesDecoder);
  }
  createTenant(body: { id: string; name: string; accent: string }) {
    return this.change("/v1/platform/tenants", body);
  }
  async live(past: boolean) {
    return (
      await this.get(
        `/v1/admin/live-calls?past=${past}`,
        object({ sessions: array(liveAdminDecoder) }),
      )
    ).sessions;
  }
  async venues() {
    return (
      await this.get(
        "/v1/admin/hubs",
        object({ hubs: array(venueAdminDecoder) }),
      )
    ).hubs;
  }
  async events(past: boolean) {
    return (
      await this.get(
        `/v1/admin/events?past=${past}`,
        object({ events: array(eventAdminDecoder) }),
      )
    ).events;
  }
  async rsvps(id: number) {
    return (
      await this.get(
        `/v1/admin/events/${seg(id)}/rsvps`,
        object({ going: array(object({ id: num, name: str })) }),
      )
    ).going;
  }
  /** Booked, waiting and checked-in people, in booking order. Older hubs send only `going`. */
  async attendees(id: number): Promise<Attendees> {
    const a = await this.get(`/v1/admin/events/${seg(id)}/rsvps`, attendeesDecoder);
    if (a.attendees.length || !a.going.length) return a;
    return { ...a, booked: a.going.length, attendees: a.going.map((p) => ({ user_id: p.id, name: p.name, state: "booked", position: null, joined_ms: 0, attended: false })) };
  }
  attendeesCsv(id: number): Promise<string> {
    return this.hub.text(`/v1/admin/events/${seg(id)}/attendees.csv`, "text/csv", this.tenant);
  }
  checkIn(id: number, userId: number, attended: boolean) {
    return this.change(`/v1/admin/events/${seg(id)}/check-in`, { user_id: userId, attended }, "POST");
  }
  messageAttendees(id: number, text: string, to: MessageTo) {
    return this.write(
      `/v1/admin/events/${seg(id)}/message`,
      object({ recipients: withDefault(num, 0), streamed: withDefault(num, 0), pushed: withDefault(num, 0) }),
      { method: "POST", body: { text, to }, ...this.scope(`/v1/admin/events/${seg(id)}/message`) },
    );
  }
  async traders() {
    return (
      await this.get(
        "/v1/admin/traders",
        object({ traders: array(traderAdminDecoder) }),
      )
    ).traders;
  }
  avatar(id: number, file: File) {
    return this.writeUpload(
      `/v1/admin/traders/${seg(id)}/avatar`,
      object({ avatar_url: str }),
      file,
      "PUT",
      this.tenant,
    );
  }
  async platformChannels() {
    return (
      await this.get(
        "/v1/platform/channels",
        object({ channels: array(platformChannelDecoder) }),
      )
    ).channels;
  }
  createBrandUser(
    tenant: string,
    body: { name: string; email: string; role: string },
  ) {
    return this.write(
      `/v1/platform/tenants/${seg(tenant)}/users`,
      object({ temporary_password: nullable(str) }),
      { method: "POST", body },
    );
  }
  /** Remove a channel: listed nowhere and sent to no one, its history kept. */
  removeChannel(id: number) {
    return this.write(
      `/v1/platform/channels/${seg(id)}`,
      object({ removed: num }),
      { method: "DELETE" },
    );
  }
  importChannels(settings: unknown) {
    return this.write(
      "/v1/platform/channels/import",
      object({ imported: num }),
      { method: "POST", body: settings },
    );
  }
  async profiles() {
    return (
      await this.get(
        "/v1/admin/native-profiles",
        object({
          profiles: array(
            object({
              server: str,
              broker: str,
              updated_ms: num,
              updated_by: num,
            }),
          ),
        }),
      )
    ).profiles;
  }
  async platformAudit(before?: number) {
    return (
      await this.get(
        `/v1/platform/audit?limit=100${before ? `&before=${seg(before)}` : ""}`,
        object({ audit: array(auditDecoder) }),
      )
    ).audit;
  }
  status() {
    return this.get(
      "/v1/platform/status",
      object({
        services: array(
          object({
            service: str,
            up: bool,
            detail: str,
            seen_ms: nullable(num),
            down_since_ms: nullable(num),
          }),
        ),
      }),
    );
  }
  telemetryStatus() {
    return this.get(
      "/v1/admin/telemetry/status",
      object({
        enabled: bool,
        endpoint: text,
        service: text,
        sent_batches: num,
        sent_spans: num,
        failed_batches: num,
        last_error: withDefault(nullable(str), null),
      }),
    );
  }
  speed(hours: number) {
    return this.get(
      `/v1/platform/speed?hours=${seg(hours)}`,
      object({
        hours: num,
        summaries: array(
          object({
            kind: str,
            who: str,
            count: num,
            p50_ms: num,
            p95_ms: num,
            max_ms: num,
          }),
        ),
      }),
    );
  }
  platformDiagnostics(hours = 24, limit = 60, q = "", anonymize = true) {
    const qs = `?hours=${seg(hours)}&limit=${seg(limit)}&anonymize=${anonymize ? "true" : "false"}${q.trim() ? `&q=${seg(q.trim())}` : ""}`;
    return this.get(
      `/v1/platform/diagnostics${qs}`,
      object({
        hours: num,
        anonymized: withDefault(bool, false),
        summary: object({
          total_accounts: num,
          active_sessions: num,
          revoked_sessions: num,
          active_leases: num,
          mt5_login_errors: num,
          broker_disconnects: num,
          order_refusals: num,
        }),
        accounts: array(
          object({
            id: num,
            tenant_id: text,
            user_id: num,
            user_name: text,
            user_email: text,
            user_status: text,
            login: num,
            login_masked: withDefault(str, ""),
            server: text,
            broker: text,
            mode: text,
            created_ms: num,
            session_state: text,
            last_device: text,
            last_session_ms: withDefault(nullable(num), null),
            app_version: text,
            lease_live: withDefault(bool, false),
            lease_device: withDefault(nullable(str), null),
            lease_expires_ms: withDefault(nullable(num), null),
            drops_window: withDefault(num, 0),
            login_errors_window: withDefault(num, 0),
            refusals_window: withDefault(num, 0),
            last_event_ms: withDefault(nullable(num), null),
            last_event_kind: withDefault(nullable(str), null),
            last_event_level: withDefault(nullable(str), null),
            last_event_message: withDefault(nullable(str), null),
            last_category: withDefault(nullable(str), null),
            last_trace_id: withDefault(nullable(str), null),
            diagnosis: text,
          }),
        ),
        incidents: array(
          object({
            id: num,
            tenant_id: text,
            user_id: num,
            user_name: text,
            user_email: text,
            account: num,
            account_masked: withDefault(str, ""),
            device_model: text,
            app_version: text,
            at_ms: num,
            level: text,
            kind: text,
            category: text,
            message: text,
            trace_id: withDefault(nullable(str), null),
          }),
        ),
      }),
    );
  }
  platformPerformance(days = 30, source: "trade" | "all" = "trade") {
    const qs = `?days=${seg(days)}&source=${seg(source)}`;
    return this.get(
      `/v1/platform/performance${qs}`,
      object({
        anonymized: withDefault(bool, true),
        days: num,
        broker_only: withDefault(bool, true),
        summary: object({
          trades: num,
          wins: num,
          losses: num,
          breakeven: num,
          win_rate_pct: num,
          total_won_usd: num,
          total_lost_usd: num,
          net_pnl_usd: num,
          profit_factor: num,
          total_lots: num,
          avg_lot_size: num,
          weighted_pnl_per_1_lot_usd: num,
          equal_weight_0_10_lot_won_usd: num,
          equal_weight_0_10_lot_lost_usd: num,
          equal_weight_0_10_lot_net_usd: num,
          equal_weight_1_00_lot_net_usd: num,
          r_tracked_trades: num,
          avg_r: num,
          net_r: num,
        }),
        by_currency: array(
          object({
            currency: str,
            fx_to_usd: num,
            trades: num,
            wins: num,
            losses: num,
            breakeven: num,
            win_rate_pct: num,
            gross_won: num,
            gross_lost: num,
            net_pnl: num,
            net_pnl_usd: num,
            profit_factor: num,
            total_lots: num,
            avg_lot_size: num,
            avg_pnl_per_lot: num,
          }),
        ),
        by_symbol: array(
          object({
            symbol: str,
            trades: num,
            wins: num,
            losses: num,
            win_rate_pct: num,
            total_lots: num,
            gross_won_usd: num,
            gross_lost_usd: num,
            net_pnl_usd: num,
            avg_pnl_per_1_lot_usd: num,
          }),
        ),
        privacy: object({
          anonymized: withDefault(bool, true),
          opted_in_users: num,
          opted_out_users: num,
          contributing_traders: num,
          fx_rates_note: text,
        }),
      }),
    );
  }
  trainingCourses() {
    return this.get(
      "/v1/admin/training/courses",
      object({ tracks: array(trackDecoder) }),
    );
  }
  upsertTrainingCourse(body: {
    id: string;
    title: string;
    summary: string;
    sort_order: number;
    published: boolean;
    lessons: TrainingLesson[];
  }) {
    return this.change("/v1/admin/training/courses", { ...body, lessons: body.lessons.map(lessonForHub) }, "PUT");
  }
  deleteTrainingCourse(id: string) {
    return this.change(`/v1/admin/training/courses/${seg(id)}`, {}, "DELETE");
  }
  trainingRiskReviews() {
    return this.get("/v1/admin/training/risk-reviews", riskReviewsDecoder);
  }
  clearTrainingRiskHold(userId: number) {
    return this.change(`/v1/admin/training/risk-reviews/${seg(userId)}/clear`, {}, "POST");
  }
  tenantDomains(tenantId: string) {
    return this.get(
      `/v1/platform/tenants/${seg(tenantId)}/domains`,
      object({
        tenant_id: str,
        cname_target: withDefault(nullable(str), null),
        config_domains: withDefault(array(str), []),
        domains: array(
          object({
            host: str,
            tenant_id: str,
            verified_ms: withDefault(nullable(num), null),
            created_ms: num,
            created_by: withDefault(nullable(num), null),
          }),
        ),
      }),
    );
  }
  addTenantDomain(tenantId: string, host: string) {
    return this.change(`/v1/platform/tenants/${seg(tenantId)}/domains`, { host }, "POST");
  }
  verifyTenantDomain(tenantId: string, host: string) {
    return this.hub.call(
      `/v1/platform/tenants/${seg(tenantId)}/domains/${seg(host)}/verify`,
      object({
        ok: bool,
        host: str,
        verified_ms: withDefault(nullable(num), null),
        resolved_ips: withDefault(array(str), []),
        error: withDefault(nullable(str), null),
      }),
      { method: "POST" },
    );
  }
  deleteTenantDomain(tenantId: string, host: string) {
    return this.change(
      `/v1/platform/tenants/${seg(tenantId)}/domains/${seg(host)}`,
      {},
      "DELETE",
    );
  }
}
