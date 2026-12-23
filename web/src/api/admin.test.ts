import { afterEach, describe, expect, it, vi } from "vitest";
import {
  Admin,
  listedChannels,
  topicOf,
  capabilitiesDecoder,
  permissionList,
  allSwitchesDecoder,
  visibleCrmSections,
} from "./admin";
import { Hub } from "./hub";
import { Session } from "./session";
import type { Tokens } from "./types";

const tokens: Tokens = {
  access_token: "access",
  access_expires_in: 900,
  refresh_token: "refresh",
  refresh_expires_in: 1000,
  user: {
    id: 1,
    tenant_id: "tmt",
    email: "staff@example.com",
    name: "Staff",
    role: "staff",
    must_change_password: false,
    provider: false,
  },
};
function client() {
  const session = new Session({
    brand: "tmt",
    store: { get: () => null, set: () => undefined, clear: () => undefined },
    lock: (_name, run) => run(),
    refresh: async () => tokens,
    logout: async () => undefined,
  });
  session.accept(tokens);
  return new Admin(new Hub("tmt", session));
}
afterEach(() => vi.unstubAllGlobals());
describe("CRM capabilities", () => {
  it("gates each section on current server capabilities rather than role names", () => {
    expect(visibleCrmSections([])).toEqual([]);
    expect(visibleCrmSections(["users.view"]).map((s) => s.key)).toEqual([
      "members",
      "users",
    ]);
    expect(
      visibleCrmSections([
        "events.manage",
        "live.manage",
        "traders.manage",
      ]).map((s) => s.key),
    ).toEqual(["live", "events", "traders"]);
  });
  it("retains every brand switch when a staff member edits branding", () => {
    const switches = allSwitchesDecoder(
      { providers_can_share: true, public_scripts: true, journal: true },
      "",
    );
    expect(switches.providers_can_share).toBe(true);
    expect(switches.public_scripts).toBe(true);
    expect(switches.live_streaming).toBe(false);
    expect(switches.orderflow).toBe(false);
    expect(Object.keys(switches)).toHaveLength(11);
    expect(switches).not.toHaveProperty("academy");
  });
  it("rejects malformed permissions before exposing management actions", () => {
    expect(() =>
      capabilitiesDecoder(
        { owner: true, capabilities: "users.manage", tenant: {} },
        "",
      ),
    ).toThrow();
  });
});
describe("CRM requests", () => {
  function reply(url: RequestInfo | URL, _request: RequestInit | undefined, body: unknown): Response {
    return new Response(JSON.stringify(String(url) === '/v1/me/capabilities'
      ? {member_id: '1', owner: false, capabilities: ['users.manage', 'branding.manage'], acts_on_other_brands: true, tenant: {id: 'tmt', name: 'Brand', accent: '#123456', status: 'active', registration: 'closed', switches: {}}} : body), {status: 200});
  }
  it('refuses missing or different canonical member authority without dispatching a write', async () => {
    const admin = client();
    for (const member_id of [undefined, null, '2', '01']) {
      const fetcher = vi.fn(async () => new Response(JSON.stringify({member_id, owner: false, capabilities: ['users.manage'], tenant: {id: 'tmt', name: 'Brand', accent: '', status: 'active', registration: 'closed', switches: {}}})));
      vi.stubGlobal('fetch', fetcher);
      await expect(admin.memberStatus(5, true)).rejects.toThrow('The current member or brand could not be confirmed');
      expect(fetcher).toHaveBeenCalledOnce();
    }
  });
  it('refuses an old reviewed admin after a different or renewed login, even with identical role', async () => {
    const session = new Session({brand: 'tmt', store: {get: () => null, set: () => {}, clear: () => {}}, lock: (_name, run) => run(), refresh: async () => tokens, logout: async () => {}});
    for (const id of [2, 1]) {
      session.accept(tokens); const admin = new Admin(new Hub('tmt', session));
      session.accept({...tokens, user: {...tokens.user, id}});
      const fetcher = vi.fn(); vi.stubGlobal('fetch', fetcher);
      await expect(admin.memberStatus(5, true)).rejects.toThrow('Your sign-in changed');
      expect(fetcher).not.toHaveBeenCalled();
    }
  });
  it('refuses dispatch if the sign-in changes while fresh authority is loading', async () => {
    const session = new Session({brand: 'tmt', store: {get: () => null, set: () => {}, clear: () => {}}, lock: (_name, run) => run(), refresh: async () => tokens, logout: async () => {}});
    session.accept(tokens); const admin = new Admin(new Hub('tmt', session));
    const fetcher = vi.fn(async (url: RequestInfo | URL, options?: RequestInit) => {
      session.accept({...tokens, user: {...tokens.user, id: 2}});
      return reply(url, options, {});
    });
    vi.stubGlobal('fetch', fetcher);
    await expect(admin.memberStatus(5, true)).rejects.toThrow('Your sign-in changed');
    expect(fetcher).toHaveBeenCalledOnce(); expect(fetcher.mock.calls[0]?.[0]).toBe('/v1/me/capabilities');
  });
  it("sends an acting brand header for logo uploads", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _request?: RequestInit) =>
        reply(_url, _request, {logo_url: '/v1/tenants/otherbrand/logo'}),
    );
    vi.stubGlobal("fetch", fetcher);
    const session = new Session({
      brand: "tmt",
      store: { get: () => null, set: () => undefined, clear: () => undefined },
      lock: (_name, run) => run(),
      refresh: async () => tokens,
      logout: async () => undefined,
    });
    session.accept(tokens);
    await new Admin(new Hub("tmt", session), "otherbrand").logo(
      new File(["image"], "logo.png", { type: "image/png" }),
    );
    expect(
      new Headers(fetcher.mock.calls.find(([url]) => String(url).endsWith('/logo'))?.[1]?.headers).get("X-Tenant"),
    ).toBe("otherbrand");
    expect(fetcher.mock.calls.find(([url]) => String(url).endsWith('/logo'))?.[1]?.method).toBe("PUT");
  });
  it("scopes foreign-brand CRM reads and mutations without changing platform requests", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _request?: RequestInit) =>
        reply(_url, _request, {members: [], tenants: []}),
    );
    vi.stubGlobal("fetch", fetcher);
    const session = new Session({
      brand: "tmt",
      store: { get: () => null, set: () => undefined, clear: () => undefined },
      lock: (_name, run) => run(),
      refresh: async () => tokens,
      logout: async () => undefined,
    });
    session.accept(tokens);
    const admin = new Admin(new Hub("tmt", session), "otherbrand");
    await admin.members();
    await admin.memberStatus(5, true);
    await admin.tenants();
    expect(
      new Headers(fetcher.mock.calls[0]?.[1]?.headers).get("X-Tenant"),
    ).toBe("otherbrand");
    expect(
      new Headers(fetcher.mock.calls.find(([url]) => String(url).endsWith('/remove'))?.[1]?.headers).get("X-Tenant"),
    ).toBe("otherbrand");
    expect(
      new Headers(fetcher.mock.calls.find(([url]) => String(url) === '/v1/platform/tenants')?.[1]?.headers).get("X-Tenant"),
    ).toBeNull();
  });
  it("sends member contacts and account IDs using the existing authenticated session", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _request?: RequestInit) =>
        reply(_url, _request, {temporary_password: 'one-time'}),
    );
    vi.stubGlobal("fetch", fetcher);
    expect(
      await client().createMember({
        name: "Alex",
        email: "alex@example.com",
        whatsapp: "+447700900123",
        telegram: "alex_member",
        accounts: [123456],
      }),
    ).toEqual({ temporary_password: "one-time" });
    const [url, request] = fetcher.mock.calls.find(([url]) => String(url) === '/v1/admin/members') ?? [];
    expect(url).toBe("/v1/admin/members");
    expect(request).toMatchObject({ method: "POST" });
    expect(new Headers(request?.headers).get("Authorization")).toBe(
      "Bearer access",
    );
    expect(JSON.parse(String(request?.body))).toMatchObject({
      accounts: [123456],
    });
  });
  it("encodes searches and never changes tenant based on search text", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _request?: RequestInit) =>
        new Response(JSON.stringify({ members: [] }), { status: 200 }),
    );
    vi.stubGlobal("fetch", fetcher);
    await client().members("a&tenant=other");
    expect(fetcher.mock.calls[0]?.[0]).toBe(
      "/v1/admin/members?q=a%26tenant%3Dother",
    );
  });
  it("preserves an existing bot token by omitting it when only groups change", async () => {
    const fetcher = vi.fn(
      async (_url: RequestInfo | URL, _request?: RequestInit) =>
        reply(_url, _request, {username: 'brand_bot', groups: [], version: '1'}),
    );
    vi.stubGlobal("fetch", fetcher);
    await client().saveBot([], { token_action: 'preserve' }, '0');
    expect(JSON.parse(String(fetcher.mock.calls.find(([url]) => String(url) === '/v1/admin/telegram?expected_version=0')?.[1]?.body))).toEqual({
      groups: [],
      token_action: 'preserve',
    });
  });
  it('refuses a non-advancing Telegram acknowledgement after sending the reviewed version', async () => {
    const fetcher = vi.fn(async (url: RequestInfo | URL, options?: RequestInit) => reply(url, options, { username: null, groups: [], version: '9223372036854775806' }));
    vi.stubGlobal('fetch', fetcher);
    await expect(client().saveBot([], { token_action: 'clear' }, '9223372036854775806')).rejects.toThrow('could not be confirmed');
    const mutation = fetcher.mock.calls.find(([url]) => String(url).startsWith('/v1/admin/telegram?'));
    expect(mutation?.[0]).toBe('/v1/admin/telegram?expected_version=9223372036854775806');
    expect(JSON.parse(String(mutation?.[1]?.body))).toEqual({ groups: [], token_action: 'clear' });
  });
  it('validates Telegram settings before any authority or mutation request', async () => {
    const fetcher = vi.fn(); vi.stubGlobal('fetch', fetcher);
    await expect(client().saveBot([{ chat_id: '9007199254740993', title: '', invite_link: 'https://evil.example' }], { token_action: 'preserve' }, '0')).rejects.toThrow('invite link');
    await expect(client().saveBot([], { token_action: 'change', bot_token: ' ' }, '0')).rejects.toThrow('bot token');
    expect(fetcher).not.toHaveBeenCalled();
  });
});
describe("platform channels", () => {
  const channel = (
    id: number,
    name: string,
    parent_id: number | null = null,
    topic_id: number | null = null,
    topic = "",
  ) => ({ id, name, default_symbol: "XAUUSD", enabled: false, parent_id, topic_id, topic });
  it("lists each forum topic as its own channel under its group, and removes a channel", async () => {
    const fetch = vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
      if (String(url) === "/v1/me/capabilities")
        return new Response(
          JSON.stringify({
            member_id: "1",
            owner: false,
            capabilities: ["channels.manage"],
            acts_on_other_brands: true,
            tenant: { id: "tmt", name: "Brand", accent: "#123456", status: "active", registration: "closed", switches: {} },
          }),
        );
      if (init?.method === "DELETE")
        return new Response(JSON.stringify({ ok: true, removed: -77 }), {
          headers: { "content-type": "application/json" },
        });
      return new Response(
        JSON.stringify({
          channels: [
            channel(-1001112223334, "Gold calls"),
            channel(-1000191000000001, "ONYX — SIGNAL FORUM", -1001000000001, 19, "ONYX"),
            channel(-1001000000001, "General — SIGNAL FORUM"),
            channel(-1000171000000001, "MAPLE — SIGNAL FORUM", -1001000000001, 17, "MAPLE"),
            { id: -77, name: "Older hub", default_symbol: "XAUUSD", enabled: true },
          ],
        }),
        { headers: { "content-type": "application/json" } },
      );
    });
    vi.stubGlobal("fetch", fetch);
    const admin = client();
    const rows = await admin.platformChannels();
    expect(listedChannels(rows).map((c) => c.name)).toEqual([
      "Gold calls",
      "Older hub",
      "General — SIGNAL FORUM",
      "MAPLE — SIGNAL FORUM",
      "ONYX — SIGNAL FORUM",
    ]);
    const onyx = rows.find((c) => c.topic_id === 19)!;
    expect(onyx.topic).toBe("ONYX");
    expect(topicOf(onyx, rows)).toBe("Topic in SIGNAL FORUM");
    expect(topicOf(rows.find((c) => c.id === -77)!, rows)).toBe("");
    expect(rows.find((c) => c.id === -77)!.parent_id).toBeNull();
    await expect(admin.removeChannel(-77)).resolves.toMatchObject({ removed: -77 });
    const [url, init] = fetch.mock.calls.at(-1)!;
    expect(String(url)).toContain("/v1/platform/channels/-77");
    expect(init?.method).toBe("DELETE");
  });
});

it("shows permissions in plain words, including one from a newer hub", () => {
  expect(permissionList(["users.view", "desk.open_late"])).toBe("See members and users, Desk open late");
  expect(permissionList([])).toBe("No staff permissions");
});
