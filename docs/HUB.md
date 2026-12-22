# gd-hub

gd-hub is the server every user of the apps signs in to: the platform owner,
each brand's admins and staff, and each brand's customers. It keeps who
people are, which MT5 accounts they trade and which channels each customer
is granted. It reads Telegram once and hands each signal to every phone that
is entitled to it.

It runs on this PC, listens on loopback only, and is reached from the
internet through Cloudflare Tunnel. It is self-hosted end to end and needs
no paid service.

```
 Telegram ──► tools/telegram_signals.py ──► gd-cored /signals/inbound   (the desk, unchanged)
                                   └──────► gd-hub  /v1/ingest/telegram (--hub, independent)
                                                │  gd-core's channel readers
                                                ▼
                               SQLite: tenants, users, MT5 accounts,
                               channels + offers, grants, events, devices,
                               native profiles (encrypted), audit
                                                │  entitlement, per event
                          ┌─────────────────────┼─────────────────────┐
                    WebSocket / SSE        UnifiedPush (ntfy)        APNs
                  (app connected)        (Android, not connected)   (iOS)
```

Code: `transports/rust/gd-hub` (binary `gd-hub`). Parsing is gd-core's own
`signals::parse::read`, used as a library, so a phone sees exactly what the
desk makes of a message.

## Tenants

Talyon runs the platform and gives the product to other client businesses,
such as Partner Brand. Each business, Talyon included, is a **tenant**
(a brand) with:

- its own brand: a name, an accent colour and a logo, served publicly so an
  app can show them on its sign-in screen;
- its own owners, admins, staff, customers and custom roles (sign-in is per
  brand; one email can hold separate logins at two brands);
- its own native connection profiles;
- its own audit trail.

Every user, role, MT5 account, grant, device and audit row
belongs to a tenant, and every query over them is scoped to it. An id from
another brand reads as "not found".

**Talyon is the master tenant.** It is flagged `platform` (the first
migration creates it; exactly one tenant can be). Its users sign in like
any brand's users, with `tenant: "talyon"`. What makes some of them
platform owners is that roles in the platform tenant, and only there, may
hold the **platform capabilities** below. Talyon' owners hold all of them.

**Channels are the platform's.** A Telegram channel is read once. The
platform decides which brands (Talyon included) each channel is
**offered** to. The brand then hands it to its customers by explicit grant
(`access: grant`, the only access mode), and can show it under its own name
(a label). The old `access: ib` mode was removed on 15 Nov 2026: a channel
still stored as `ib` reads and behaves as `grant`.

**Each forum topic is a channel of its own.** A Telegram forum group
(ALPHA FORUM) has a topic per trader; the watcher sends each post's
`topic_id` and, once known, the topic's title as `topic`. The hub and the
engine key a topic as `gd_core::signals::topics::channel_key(group,
topic)`, an id under -10^15 that reads back to both, and name it "ONYX —
ALPHA FORUM". A topic first seen on the wire is added switched off, with
the group's symbol and reading rules; the group's own row becomes its
General entry ("General — ALPHA FORUM"). Offers and grants are per
channel: one on the group does not cover its topics. A reply or edit to a
post held under the group (before topics were channels) stays with the
group, so a trade already taken is still managed. A chat with no topics is
read exactly as before.

**Removing a channel** (`DELETE /v1/platform/channels/{id}`, or "Remove
channel" in the app and web admin) hides it from every list and offer and
stops reading it; it stays removed if it posts again, and its past signals
are kept. From the server, for several retired channel ids at once (16 Nov 2026); those ids are kept as the record.
Both commands below need migration 37 (`topic`, `removed_ms`): run them only
after the hub carrying it is deployed.

```
ssh ubuntu@203.0.113.10 'sudo docker exec $(sudo docker ps -q --filter name=gd-hub) gd-hub remove-channels --config /hub/gd-hub.toml --ids -1001000000016,-1001000000018,-1001000000011,-1001000000019'
```

Topic titles for topics already on the hub ("Topic 6 — …") are filled in
from a list (`deploy/hub/deskalpha_topics.json`); safe to run again:

```
ssh ubuntu@203.0.113.10 'sudo docker exec -i $(sudo docker ps -q --filter name=gd-hub) gd-hub name-topics --config /hub/gd-hub.toml --channel -1001000000001' < deploy/hub/deskalpha_topics.json
```

## Permissions

What anyone may do is a set of **capabilities**. A user has one **role**,
and a role is a named set of capabilities inside one tenant. Every admin
endpoint declares the one capability it needs. The route's guard checks it
against the caller's role **as it is in the database on that request**, not
against the token. Demoting someone, or taking a capability off their role,
therefore takes effect on their next request. `GET /v1/me/capabilities`
tells an app what the signed-in user may do, so it shows only the admin
screens they can use.

### Capabilities

| Capability | Scope | Lets you |
| --- | --- | --- |
| `users.view` | brand | See the brand's users, their accounts, grants and roles; list roles |
| `users.manage` | brand | Create customer logins; rename, disable or re-enable users no higher than yourself |
| `users.promote` | brand | Give a user a role (only roles no higher than your own); create a login with a role other than customer |
| `sessions.revoke` | brand | Sign a user out everywhere |
| `roles.manage` | brand | Create, edit and delete custom roles (only with capabilities you hold) |
| `accounts.view` | brand | See the brand's registered MT5 accounts |
| `channels.grant` | brand | See the brand's channels; grant or deny one to a customer |
| `channels.label` | brand | Name the brand's channels |
| `channels.trailing` | brand | Allow or forbid trailing stops on a brand channel (see [Trailing stops per channel](#trailing-stops-per-channel)) |
| `profiles.manage` | brand | Upload, list and delete native connection profiles |
| `audit.view` | brand | Read the brand's audit log |
| `branding.manage` | brand | Change the brand's name, colour, logo and whether sign-up is open |
| `push.manage` | brand | See and remove users' registered push devices |
| `signals.view_all` | brand | Receive every channel offered to the brand without a grant |
| `live.manage` | brand | Schedule, edit and cancel the brand's live calls, and see their join links |
| `events.manage` | brand | Create and edit the brand's hubs and events, and see who is going |
| `traders.manage` | brand | Edit trader profiles, avatars and learning paths |
| `app.test_builds` | brand | Receive the brand's test builds of the apps (Settings, Test builds; see [App updates](#app-updates)). Owners hold it; the built-in admin role does not, so it is given one person or role at a time |
| `tenants.manage` | platform | Create and suspend brands, make their first owners, and act inside any brand (with `X-Tenant`) |
| `channels.offer` | platform | Offer a channel to a brand, or withdraw it |
| `channels.manage` | platform | Edit and import the platform's channels, switch them on or off, and receive every channel |
| `audit.view_all` | platform | Read every brand's audit log |

`GET /v1/capabilities` returns this list, with descriptions, for a role editor.

### Built-in roles

Every brand has these four. Owners, and anyone holding `roles.manage`, add
custom roles.

| Role | Capabilities | Notes |
| --- | --- | --- |
| `owner` | every brand capability; in Talyon also every platform capability | Cannot be edited or deleted. The brand's last active owner cannot be demoted or disabled. |
| `admin` | every brand capability except `app.test_builds` | Can be edited. Still below the owner: cannot make, demote or disable an owner. A brand made before `live.manage`, `events.manage`, `traders.manage` and `channels.trailing` existed has an admin role without them: its owner adds them (`PATCH /v1/admin/roles/admin`). |
| `staff` | `users.view`, `users.manage`, `sessions.revoke`, `accounts.view`, `channels.grant`, `profiles.manage` | Can be edited. |
| `customer` | none | Signs up, adds MT5 accounts and devices, receives entitled signals. Always empty: sign-up hands it to anyone, so it cannot be given capabilities (only renamed). Give extra capabilities through a custom role instead. |

On start the hub makes sure every brand has the four roles, gives every
owner role every capability its brand may hold (new capabilities reach
owners automatically), and strips platform capabilities from any role
outside Talyon.

### No privilege escalation

On top of the endpoint's capability:

- You cannot put a capability into a role unless you hold it yourself.
  Platform capabilities can only go into Talyon' roles.
- A role is **above** you if it holds any capability you lack, or it is the
  owner role and you are not an owner. You cannot assign, edit or delete a
  role above you. You cannot rename, disable, sign out or re-role a user
  whose role is above you.
- Only someone holding `users.promote` changes roles, only within their own
  brand. The one exception is a platform owner acting inside a brand.
- The owner role cannot be edited. A brand's last active owner cannot be
  demoted or disabled.
- Every role and permission change goes in the brand's audit log:
  `role.create`, `role.update` (with capabilities before and after),
  `role.delete` and `user.role` (from and to).

### Acting on another brand

A Talyon user whose role holds `tenants.manage` can call any `/v1/admin`
endpoint for another brand by sending `X-Tenant: <brand>`. They still need
that endpoint's capability. Talyon' owners count as owners inside every
brand, so they can manage that brand's owners too (the last-owner rule
still holds). Anyone else who names a brand other than their own gets 403.
The action is recorded in the target brand's audit trail.

### Examples

Let a staff member grant channels but not see the audit log. Either
use the built-in `staff` role (it has `channels.grant` and not
`audit.view`), or make a narrower role and give it to them:

```
POST /v1/admin/roles
{"key": "grant_desk", "name": "Grant desk",
 "capabilities": ["users.view", "channels.grant"]}

PUT /v1/admin/users/42/role
{"role": "grant_desk"}
```

User 42 can now list users and grant them channels. On
their next request `GET /v1/admin/audit` answers 403, and so does
`GET /v1/admin/users`.

Let a Talyon operations person look after other brands' users without
being an owner:

```
POST /v1/admin/roles            (as a Talyon owner)
{"key": "brand_ops", "name": "Brand ops",
 "capabilities": ["tenants.manage", "users.view", "users.manage", "users.promote"]}
```

With `X-Tenant: tmt` they can list and manage TMT's users, but not TMT's
owners (the owner role is above them), and not TMT's accounts
(no `accounts.view`).

Take a capability away from everyone who has it:

```
PATCH /v1/admin/roles/staff
{"capabilities": ["users.view", "accounts.view", "channels.grant"]}
```

## Who sees a signal

One rule in `src/entitle.rs`, evaluated for every event, so a change takes
effect on the next signal even for a phone that is already connected:

- the user and their brand are active, and the platform has the channel
  switched on; and
- the user's role holds `channels.manage` (Talyon' owners), or
- the channel is offered to the user's brand, and
  - the user's role holds `signals.view_all` (owners, admins), or
  - the user is in good standing (not removed by staff) and holds a grant
    for the channel. An MT5 account is not needed and does not grant
    anything; removing a member keeps their grants, so restoring them
    resumes their signals at once.

## Auth flow

1. The app knows its **brand id** (baked into the build flavour, e.g.
   `talyon`) and the **hub URL** (`https://hub.example.com`).
2. `GET /v1/tenants/{brand}` gives the name, accent, logo URL and whether
   sign-up is open.
3. `POST /v1/auth/register` or `POST /v1/auth/login` with
   `{tenant, email, password, device}` returns
   `{access_token, access_expires_in, refresh_token, refresh_expires_in, user, tenant}`.
   `user.role` is the role's key.
4. Every call sends `Authorization: Bearer <access_token>`. Access tokens
   last 15 minutes by default. They name only the user and the session. The
   role and its capabilities are read from the database on every request.
5. Before expiry, `POST /v1/auth/refresh {refresh_token}` returns a new pair.
   Each refresh token works once. Presenting a spent one revokes the whole
   session (both copies must sign in again), because two holders means one
   was copied.
6. `POST /v1/auth/logout {refresh_token}` ends the session, and its access
   token stops working at once.

### One-time passwords

A login staff make (`POST /v1/admin/users`, `/v1/admin/members`,
`/v1/platform/tenants/{id}/users`) gets a one-time password, returned once as
`temporary_password`, and `users.must_change_password = 1`. Signing in with it
returns the tokens plus `must_change_password: true` (also `user.must_change_password`
in `/v1/me`). Until `POST /v1/me/password {current, new}` replaces it, every
signed-in route except `GET /v1/me` and that one answers
`403 {"error": "password_change_required"}`; the apps and the site show
"Choose your own password" first. A password reset by email clears it too.
`gd-hub require-password-change --email E [--tenant ID]` sets it for a login
made before the hub asked (migration 36 leaves existing users alone).

### Two-step sign-in

When the password is right and the user has a second factor, `login`
answers `{mfa_required: true, mfa_token, methods, expires_in}` instead of
tokens. `methods` lists what the account has: `totp` (an authenticator
app), `email` (a code sent to the account's address) and `recovery` (one of
ten single-use codes).

- `POST /v1/auth/mfa/email {mfa_token}` sends a six-digit code.
- `POST /v1/auth/mfa {mfa_token, method, code}` returns the tokens.

A challenge lasts ten minutes and five tries. An authenticator code is
accepted one 30-second step either side of now, and never twice.
Authenticator secrets are encrypted at rest. Emailed codes and recovery
codes are kept only as HMACs.

Turning a factor on or off (`/v1/me/security/...`) needs the password, ends
the user's other sessions, and emails a notice. The first factor turned on
returns ten recovery codes, shown once. Staff holding `users.manage` can turn
off the second factors of a user no higher than themselves, for a lost phone.
A platform owner's are reset with `gd-hub reset-2fa --email E`.

Email codes are only as safe as the email account. The authenticator app is
the stronger factor.

### Forgotten password

`POST /v1/auth/forgot {tenant, email}` answers `{ok: true}` whether or not
the email has a login, and mails an eight-digit code when it does. The code
lasts 20 minutes and five tries, and a new one voids the old.
`POST /v1/auth/reset {tenant, email, code, password}` sets the password and
ends every session. It does not sign in: the next sign-in still asks for the
second factor. Both need `[mail]` in gd-hub.toml. Without it they answer
503, "email is not set up".

Passwords are hashed with argon2. Sign-up only ever makes a customer.
Everyone else is made by someone holding `users.manage` (with
`users.promote` for any role but customer), by a platform owner, or with
the CLI. Those logins come with a one-time password to hand over, changed
with `POST /v1/me/password`.

Sign-up, sign-in and refresh are rate limited: per client address (from the
header named by `client_ip_header`: `CF-Connecting-IP` behind cloudflared,
`X-Forwarded-For` behind `tailscale serve` or Caddy, believed only from
loopback, where the proxy is) and per brand+email.

## How a phone connects

1. Sign in (above).
2. **Add an MT5 account:** `POST /v1/accounts {login, server, broker, mode}`.
   There is no password field, and a body that carries one is refused. The
   account starts `unverified`, and staff verify it by hand.
3. **Native connection:** `GET /v1/accounts/{id}/native-profile` returns
   the bundle the app already imports (`ConnectionConfig.importNative`), with
   the account's own login, server and mode. The MT5 password stays on the
   phone.
4. **Live stream:** open `GET /v1/stream` (WebSocket) with the bearer header,
   or `GET /v1/stream/sse` if WebSockets are blocked. Frames:
   - `{"type":"hello","latest_id":N,"heartbeat_secs":25}` on connect;
   - signal events (below), replayed after `?since=<id>` (or `Last-Event-ID`
     on SSE), then live;
   - `{"type":"signal_image","event_id":N,"channel_id":C,"image_url":"/v1/signals/N/image"}`
     when a signal's TradingView snapshot has been fetched (below). It is not
     a resume point (SSE sends it as event `signal_image` with no id);
   - `{"type":"ping","last_id":N}` every 25 s;
   - `{"type":"reauth"}` when the access token expires. The socket then
     closes; refresh and reconnect with `?since=<last id>`;
   - chart markup frames (`chart`, `markup`, `markup_deleted`, `chart_gone`;
     see [Shared chart markup](#shared-chart-markup)). They are live only:
     they carry no `id`, are never replayed and never move the resume point.
     On SSE they come as `event: chart` with no event id. An app that does
     not know a `type` ignores the frame.
   - order-flow frames (`type: "orderflow"`), only after the app sends
     `orderflow_subscribe` (or opens SSE with `?orderflow=`); see
     [Order flow](#order-flow).

   Keep it open from the app's foreground service. This is the primary and
   fastest path.
5. **Wake-up push (optional):** `GET /v1/push/config` gives the VAPID public
   key and allowed push servers.
   - Android (UnifiedPush): register with the distributor, then
     `POST /v1/devices {"kind":"webpush","endpoint":…,"p256dh":…,"auth":…}`.
   - iOS: `POST /v1/devices {"kind":"apns","token":"<hex>"}`.

   A push carries only the event id, channel, kind and a one-line summary,
   plus `image_url` when the signal's snapshot is already held. When the
   snapshot arrives later, a second push of kind `signal_image` for the same
   `event_id` carries `image_url`; APNs sends both with
   `apns-collapse-id: signal-<event id>` (Web Push: `Topic`), so the second
   replaces the first. On a push, the app calls
   `GET /v1/signals?since=<last id>` or reconnects the stream.

A signal event:

```json
{
  "type": "signal", "id": 812, "kind": "call",
  "channel_id": -1001234567890, "channel": "JT Gold VIP",
  "message_id": 1082, "reply_to": null, "edited": false, "voice": false,
  "at_ms": 1790000000000, "received_ms": 1790000000412,
  "text": "XAUUSD BUY 4390\nSL 4380\nTP 4400",
  "call": {"symbol": "XAUUSD", "side": "buy", "entries": [4390.0], "entry_is_range": false,
           "market": false, "stop": 4380.0, "hard_stop": null, "targets": [4400.0],
           "stop_distance_pips": null, "size_multiple": 1.0},
  "actions": [], "repeat": false, "reference_price": 4389.5
}
```

`kind` is `call`, `management` (with `actions`, e.g.
`{"type":"set_stop","price":4385}`, `{"type":"breakeven"}`,
`{"type":"close_all"}`, `{"type":"partial_close","fraction":0.5}`) or `cancel`.
An edit arrives as a new event with the same `message_id` and
`"edited": true`. Chat that is not a signal is stored but never sent.
`channel` is the brand's name for the channel.

### TradingView snapshots

With the brand switch `tradingview_snapshots` on (`PATCH /v1/admin/branding`,
off by default), a signal whose text links a TradingView snapshot
(`tradingview.com/x/<id>/`, a language subdomain such as `uk.tradingview.com`,
or `s3.tradingview.com/snapshots/<c>/<id>.png`) gets its image:

- The signal goes out at once, without the image. The hub then fetches the
  image once per snapshot id and stores it (success or failure) in its
  database; later posts of the same link get it with the signal.
- Only the id is taken from the text. The hub builds
  `https://s3.tradingview.com/snapshots/<first char, lower>/<id>.png` itself,
  and falls back to the page `https://www.tradingview.com/x/<id>/`, whose
  `og:image` is used only when it is that same snapshot on
  `s3.tradingview.com`. https only; every redirect hop must stay on
  `tradingview.com`, `www.`, `s3.` or a two/three-letter language subdomain
  (three hops at most); 10 s timeout; 5 MB image, 1 MB page, enforced while
  reading; the image must be declared `image/*` and be a PNG, JPEG or WebP
  by its bytes. Two fetches run at most at once.
- When the image lands, the members who got the signal receive a
  `signal_image` frame, or a `signal_image` push if their stream is closed.
- Events then carry `"image_url": "/v1/signals/<id>/image"` in `/v1/signals`,
  on stream replay and in later frames. The key is absent otherwise.
- `GET /v1/signals/<id>/image` (signed in) serves the image to a user of a
  brand with the switch on who receives that signal's channel; otherwise 404.
  `Cache-Control: private`.

An app that resumes after the signal (`since` at or past its id) and missed
the `signal_image` frame learns of the image from `/v1/signals` or the push.

## Shared chart markup

A member's chart (symbol, timeframe, visibility) and its drawings, shared
inside their brand. Only markup is shared: levels, zones, trend lines,
labels and alert levels, never positions, orders or P&L. Every body is a
closed shape: an unknown field is a 400.

**Who may share.** A member shares (makes a chart `brand` or `followers`)
when the brand's `members_can_share` switch is on, or they are a provider
(`provider` on the user, set by staff) and `providers_can_share` is on.
Anyone may keep `private` charts. The switches are read on every request: turning one off
unshares at once, and the owner keeps their charts.

**Who sees a chart**, on every read and every live frame:

- its owner, always;
- `brand`: every active member of the owner's brand;
- `followers` (the default): members of that brand who follow the owner;
- `private`: only the owner.

Nothing crosses brands, a platform owner's included. A member staff have
removed sees nothing shared. A chart the caller may not see is 404; one they
may see but do not own is 403 to write.

**A drawing** (`PUT /v1/charts/{id}/drawings/{drawing}`), in the app's own
drawing words:

```json
{"shape": "hline", "points": [[1790000000, 4390.5]], "text": "Support",
 "colour": "#E0B25C", "width": 2, "alert": true, "timeframe": ""}
```

- `shape`: `hline`, `hray` (1 point), `trend_line`, `ray`, `rect` (2 points)
  or `text` (1 point). Fibs, channels, arrows, ellipses and vertical lines
  are not shared.
- `points`: `[unix seconds, price]`; times 2000-2100, prices above 0 and
  below 1e9.
- `text`: at most 200 characters, no control or text-reordering characters.
  Escaping it for display is the client's job.
- `colour` `#RRGGBB` (the app's ARGB is converted on the phone), `width`
  0.5-10, `alert` on lines only, `timeframe` blank or M1-D1.
- The drawing id is the phone's (1-64 of `A-Z a-z 0-9 - _`), unique per chart.

The hub answers with the drawing as stored, adding `kind` (`level`, `zone`,
`trend`, `label`, or `alert` for an alerting level), `estimated` (always
false until snapshot markup) and the times. At most 50 charts a member,
200 drawings a chart, and 120 chart writes (charts, drawings, follows,
copies) a minute per member.

**Live.** Every change adds one to the chart's `version` and goes out on
`/v1/stream` to: the owner's other devices; the chart's viewers when the
brand has `live_streaming` and the chart is `live`; and members copying it
when the brand has `copy_markup`.

```json
{"type": "chart", "chart_id": 7, "version": 12, "chart": {...}}
{"type": "markup", "chart_id": 7, "version": 13, "drawing": {...}}
{"type": "markup_deleted", "chart_id": 7, "version": 14, "drawing_id": "0b9f..."}
{"type": "chart_gone", "chart_id": 7, "version": 14}
```

`chart_gone` means the chart was deleted or the member may no longer see it
(visibility narrowed, unfollowed). A phone that sees a version other than
last+1, or reconnects, refetches `GET /v1/charts/{id}`. Turning a switch
off sends nothing; the next read shows the change.

**Copy markup.** `PUT /v1/charts/{id}/copy` records that the member mirrors
the chart (brand `copy_markup` on, a chart they may see, not their own) and
answers with the full markup; changes follow on the stream until
`DELETE /v1/charts/{id}/copy`. The phone draws the copy; the hub only
records it and streams.

## Chart scripts

A member's own chart scripts: small programs that read a chart's bars and
draw levels, zones, lines, labels, alert levels and plotted lines. The
language and what a script can call are in [SCRIPTS.md](SCRIPTS.md). A
script only draws: the engine (gd-core, on the phone, desk or later the web)
runs it sandboxed, with no trading functions at all. The hub stores the
source and shares it; it never runs a script.

**Storing.** `POST /v1/scripts {name, description?, source, visibility?}`.
The source is compiled before it is kept: one that does not compile is a 400
naming its line (`"line 2, column 9: ..."`). At most 64 KB of source, a name
of 1-60 characters unique among the member's own scripts, a description of
at most 500 (line breaks allowed; no other control or text-reordering
characters), 100 scripts a member. Every change of source is a new
`version`; the latest 50 are kept and each can be read again.

**Who sees a script**, on every read, as for a chart:

- its owner, always;
- `private` (the default): only the owner;
- `followers`: members of the brand who follow the owner;
- `brand` and `public`: every active member of the owner's brand.

Sharing (anything but `private`) needs the same switch as charts:
`members_can_share`, or `providers_can_share` for a provider. Turning it off
hides every shared script at once, installed ones too; the owner keeps
theirs. A member staff removed sees nothing shared. Nothing crosses brands.
`public` is seen by the whole brand for now; the brand switch
`public_scripts` (owner only, off by default) is kept for publishing public
scripts beyond the brand later, and nothing reads it yet.

**Copy ("fork").** `POST /v1/scripts/{id}/fork {name?}` copies a script the
member may see into their own scripts, private, recording the original and
the version copied. The copy shows `forked_from` as `{id, name, owner,
version, visible: true}` while the member may still see the original, and
only `{version, visible: false}` once they may not or it was deleted.

**Install.** `PUT /v1/scripts/{id}/install {inputs?}` puts a script the
member may see on their charts, with their values for its inputs
(`{"Length": 20, "Show": true, "Colour": "#E0B25C"}`: names and plain
values, at most 32 and 4 KB). At most 50 installed. `GET
/v1/scripts?scope=installed` lists what is installed and still visible; the
phone runs each with `POST /scripts/run` on its engine.

Script writes, copies and installs are limited to 30 a minute per member.

## Journal, live calls, hubs and events, traders

Four parts of the one-app platform (phases 3 and 4 of
`docs/superpowers/specs/2026-09-30-unified-platform-analysis.md`). Each sits
behind its own brand switch, all off by default: `journal`, `live_calls`,
`hubs_and_events`, `trader_profiles` (set by the owner with
`PATCH /v1/admin/branding {switches}`; read by apps from `GET /v1/me` under
`tenant.switches`).

- **Switch off:** every member route of that part answers 404, as if it did
  not exist, and no live-call reminder goes out. Staff routes keep working,
  so a brand can prepare calls, events and profiles before launch.
- **Tenancy:** everything is inside one brand. Another brand's call, hub,
  event, trader or journal is 404, and `X-Tenant` does not change that for
  member routes.
- **Members only.** Some calls, hubs and events are for members. A *member*
  is in good standing (active, not removed by staff) and holds a grant for
  at least one channel offered to the brand, or holds `signals.view_all`, or holds the
  capability that manages that part (`live.manage`, `events.manage`).
- Times are unix milliseconds. Text fields are plain text: no control or
  text-reordering characters (multi-line fields allow line breaks). Links
  are `https://` only, at most 500 characters. Bodies are closed shapes: an
  unknown field is a 400. Images are PNG, JPEG or WebP, checked by their
  bytes; a `Content-Type` that disagrees is a 400.

### Journal

A member's trade journal: their trades from the phone's ledger plus trades
they log by hand, each with setup, result, mindset, emotions, notes, tags and
screenshots, and a starting balance per MT5 account.

**Private.** Every journal route is the member's own and reads by their user
id only. No capability opens another member's journal: not the brand's
admin, not the platform's owner (with or without `X-Tenant`). A member may
share their journal, read only, with one or more members of their own brand
(a coach, say), and take it back. The audit log records `journal.share` and
`journal.unshare` with the other member's id, never journal content. The
journal is not copied to SurrealDB.

**An entry:**

```json
{"id": 41, "source": "trade", "account": 5001, "ticket": 123456,
 "symbol": "XAUUSD", "side": "buy", "lots": 0.1,
 "open_price": 4390.0, "close_price": 4388.0, "stop_loss": 4380.0, "take_profit": null,
 "opened_ms": 1790000060000, "closed_ms": 1790000660000, "profit": -20.0,
 "comment": "gd", "origin": "Source VIP",
 "setup": "Breakout", "result": "loss", "result_set": false, "r": -0.2,
 "mindset_before": 4, "mindset_after": null, "emotions": ["calm"],
 "notes": "Waited for the retest.", "tags": ["London", "A+"],
 "images": [{"id": 7, "content_type": "image/png", "size": 51234,
             "url": "/v1/me/journal/images/7", "created_ms": 1790000700000}],
 "open_comment": "VIP #123",
 "deals": [{"time_ms": 1790000060000, "volume": 0.1, "price": 4390.0, "type": "in", "comment": "VIP #123"},
           {"time_ms": 1790000360000, "volume": 0.05, "price": 4391.0, "type": "partial", "comment": ""},
           {"time_ms": 1790000660000, "volume": 0.05, "price": 4388.0, "type": "out", "comment": "sl"}],
 "created_ms": 1790000100000, "updated_ms": 1790000700000}
```

- `source`: `trade` (synced from an account; one per account and ticket) or
  `manual`.
- `profit`: net, in the account's currency (commission and swap in).
- `result`: the member's word if they set one (`result_set: true`), else
  read from `profit` (`win` > 0, `loss` < 0, `breakeven` = 0); `open` while
  the trade is open; blank for a closed trade with no P/L and no word.
- `r`: the move in units of the stop distance, when there is a stop, an open
  and a close.
- `open_comment`: the comment on the order that opened the trade (a
  channel's tag, say), as the phone sent it; `comment` is the position's
  comment now. Blank when not sent.
- `deals`: the trade's deals, oldest first, for trade replay: `type` is `in`
  (opened), `partial` (closed part) or `out` (closed the rest); `volume` in
  lots. Only on one entry read by id (`GET /v1/me/journal/{id}`); a list and
  a shared journal leave it out. `[]` for a manual entry or a trade synced
  by an app from before.
- Limits: `setup` 60 characters, `notes` 8000, `comment` 200, `origin` 60,
  `tags` 20 of 30 characters, `emotions` 10 of 30 (both trimmed and
  de-duplicated ignoring case), `mindset_before` and `mindset_after` 1-5,
  6 screenshots an entry of at most 2 MB each, 20,000 entries a member.
  120 journal writes a minute per member (a sync counts once).

**Sync** (`POST /v1/me/journal/sync`), from the phone's trade ledger:

```json
{"account": 5001, "trades": [
  {"ticket": 123456, "symbol": "XAUUSD", "side": "buy", "lots": 0.1,
   "open_price": 4390.0, "close_price": 4388.0, "stop_loss": 4380.0, "take_profit": null,
   "opened_ms": 1790000060000, "closed_ms": 1790000660000, "profit": -20.0,
   "comment": "gd", "origin": "Source VIP",
   "open_comment": "VIP #123",
   "deals": [{"time_ms": 1790000060000, "volume": 0.1, "price": 4390.0, "type": "in", "comment": "VIP #123"},
             {"time_ms": 1790000660000, "volume": 0.1, "price": 4388.0, "type": "out"}]}]}
```

Answer: `{"created": 1, "updated": 0, "unchanged": 0, "entries": [{"ticket": 123456, "id": 41}]}`.

- Idempotent: keyed by (member, `account`, `ticket`). Sending a trade again
  changes nothing unless its numbers changed (it closed, its P/L moved);
  then only the numbers are updated. What the member wrote is never touched.
- At most 500 trades a request. `side` is `buy` or `sell` (any case);
  `symbol` is upper-cased. Only `ticket`, `symbol`, `side` and `opened_ms`
  are required. `account` need not be registered in `/v1/accounts`.
- `deals` and `open_comment` are optional and backwards compatible. Left
  out (an app from before), the stored ones stay as they are; sent, they
  replace them (deals are stored oldest first). A trade whose numbers are
  the same but whose deals or open comment changed counts as `updated`.
  At most 200 deals a trade; each needs `time_ms` (2000-2100), `volume`
  (0-10000), `price` (above 0) and `type` (`in`, `out`, `partial`);
  `comment` (200 characters) may be left out. Anything else is a 400.
- A synced trade's numbers change only by sync: a PATCH of them is a 400,
  and DELETE is a 400 (the next sync would bring it back; clear its notes
  instead).

**Log a trade** (`POST /v1/me/journal`): `{symbol, side, opened_ms, account?,
lots?, open_price?, close_price?, stop_loss?, take_profit?, closed_ms?,
profit?, origin?: "manual", setup?, result?, mindset_before?, mindset_after?,
emotions?, notes?, tags?}`; answers `{"entry": {...}}`.

**Change** (`PATCH /v1/me/journal/{id}`): any of `setup, result,
mindset_before, mindset_after, emotions, notes, tags` (`null` clears a
mindset), and on a manual entry also its numbers (`null` clears an
optional one). Answers `{"entry": {...}}`.

**Summary** (`GET /v1/me/journal/summary?account=&from=&to=&tag=&setup=&source=&tz=`),
over closed trades (`from`/`to` bound `opened_ms`; `tz` is minutes east of
UTC for the day buckets, -840 to 840):

```json
{"summary": {
  "account": 5001, "currencies": ["GBP"], "starting_balance": 1000.0, "balance": 1030.0,
  "trades": 2, "open": 0, "wins": 1, "losses": 1, "breakeven": 0, "win_rate": 0.5,
  "net": 30.0, "gross_win": 50.0, "gross_loss": 20.0, "profit_factor": 2.5,
  "average_win": 50.0, "average_loss": -20.0, "best": 50.0, "worst": -20.0,
  "average_r": 0.15, "r_trades": 2,
  "mindset": {"before": 4.0, "after": null},
  "by_setup": [{"setup": "Breakout", "trades": 1, "wins": 0, "losses": 1, "net": -20.0, "win_rate": 0.0}],
  "by_tag":   [{"tag": "London", "trades": 1, "wins": 0, "losses": 1, "net": -20.0, "win_rate": 0.0}],
  "by_day":   [{"day": "2026-09-21", "trades": 2, "wins": 1, "losses": 1, "net": 30.0, "win_rate": 0.5}],
  "equity":   [{"t": 1790000660000, "balance": 980.0, "entry_id": 41},
               {"t": 1790001920000, "balance": 1030.0, "entry_id": 42}]}}
```

- `win_rate` is wins over wins and losses (breakevens left out); null with
  neither. `by_setup` and `by_tag` are busiest first; `by_day` is by date.
- The equity curve starts from the account's starting balance (the sum of
  all the member's starting balances when no `account` is named; `currencies`
  lists theirs) and adds each closed trade's P/L in closing order.
  `starting_balance` and `balance` are null when none is set.

**Sharing:** `PUT /v1/me/journal/shares/{member id}` lets that member of my
brand read my journal; `DELETE` takes it back. They read it at
`GET /v1/journals/{my id}?account=&tz=&before_ms=&before_id=&limit=`:

```json
{"owner": {"id": 12, "name": "Sam"}, "accounts": [...], "entries": [...], "summary": {...}}
```

Screenshots there are at `/v1/journals/{owner}/images/{image}`. It is 404
as soon as the share is taken back, the owner is removed or disabled, or the
brand's switch is off.

### Live calls

A brand's weekly live calls: title, educator, start, duration, join link,
recording link, open or members-only.

**A call, as a member sees it:**

```json
{"id": 3, "title": "Gold weekly", "description": "", "educator": {"id": 7, "name": "Omega"},
 "starts_ms": 1790600000000, "duration_min": 60, "ends_ms": 1790603600000,
 "members_only": false, "status": "scheduled", "entitled": true,
 "join_url": "https://zoom.us/j/111?pwd=...", "recording_url": null, "updated_ms": 1790000000000}
```

- Everyone in good standing in the brand sees the schedule. `join_url` and
  `recording_url` are shown only when `entitled`: an open call to anyone in
  good standing, a members-only call to members (and its educator). Otherwise
  they are null. Holders of `live.manage` see them on the staff routes.
- `GET /v1/live-calls/next` answers `{"session": {...} or null, "alerts":
  bool, "now_ms": N}`: the call on now or the soonest (cancelled calls
  left out), and the hub's clock for a countdown.

**Alerts on.** `PUT /v1/me/live-alerts {"on": true}` (answers `{"on",
"leads_min": [1440, 15]}`). A member with alerts on is reminded 24 hours and
15 minutes before every scheduled call they are entitled to:

- over the stream to a connected phone, as a frame
  `{"type": "live_call", "session_id": 3, "title": "Gold weekly", "starts_ms": N, "lead_min": 15}`
  (on SSE, `event: live_call`, no id: it is not a resume point);
- else by push, kind `live_call`: `event_id` is the call's id (not a signal),
  `channel_id` 0, `title` "Live call in 15 min" (or "in N hours"), `body` the
  call's title. APNs `apns-collapse-id` and Web Push `Topic` are
  `live-call-<id>`, so it never replaces a signal's notification. An app
  that sees kind `live_call` opens `GET /v1/live-calls/{event_id}`.

Only the latest lead whose time has come is sent, once per call, start time
and lead: a hub that was down sends no backlog, and a call moved to a new
time reminds again. The hub checks every 30 s. 30 alert changes a minute per
member.

### Hubs and events

Physical hubs (name, city, address, members-only) and events (title, hub,
start and end, location, description, capacity), with RSVP.

```json
{"id": 2, "name": "London hub", "city": "London", "address": "", "description": "",
 "members_only": true, "locked": true, "upcoming": 1}
```

```json
{"id": 9, "title": "UK tour: Manchester", "description": "", "location": "Room 4",
 "hub": {"id": 3, "name": "Manchester", "city": "Manchester"},
 "starts_ms": N, "ends_ms": N, "capacity": 40, "going": 12, "spots_left": 28,
 "members_only": false, "locked": false, "status": "scheduled", "rsvp": true, "updated_ms": N}
```

- An event at a members-only hub is members-only too. Everyone in good
  standing sees members-only hubs and events exist (for a "members only"
  badge), with `locked: true` and a blank `address` or `location` unless
  they are a member. `GET /v1/hubs` and `GET /v1/events` also answer
  `"member": bool`.
- RSVP: `PUT /v1/events/{id}/rsvp` answers `{"event": {...}}` and is
  idempotent. 403 `this event is for members only` when locked; 403 `this
  event is full` at capacity (checked and taken in one step); 400 when the
  event is cancelled or over. `DELETE` gives the place back. 30 RSVP changes
  a minute per member.
- Lists leave out cancelled events and are soonest first; `?past=true` gives
  those that have ended, latest first.

#### Booking, waiting list and calendars

An event is `kind: "in_person"` (a hub and/or `location`) or `"online"` (a
`join_url`, https, shown only to booked members and staff; never mirrored).
The event view adds:

```json
{"kind": "online", "hub": {"id": 3, "name": "Manchester", "city": "Manchester", "address": "2 Mill Rd"},
 "going": 12, "spots_left": 0, "waiting": 3, "my_booking": "waiting", "waiting_position": 2,
 "attended": false, "join_url": null, "cutoff_min": 120, "booking_closes_ms": N, "booking_open": true,
 "series_id": 9, "repeat_every": "week"}
```

`rsvp` stays (true when booked) for older apps; `hub.address` is blank when
locked.

- **Capacity.** With a `capacity` an event takes that many bookings ("Book
  a place · N left"); with none it counts who is coming ("I'm coming").
  The check and the write share one transaction, and a trigger (SQLite
  migration 32) refuses any row that would book past the capacity.
- **Waiting list.** On a full event `PUT .../rsvp?waitlist=true` joins the
  waiting list (200, `my_booking: "waiting"`); without it the answer is
  still 403 `this event is full`. Arrival order; leaving and rejoining goes
  to the back. When a booked member cancels, or staff raise the capacity
  (or remove it), the first waiting members are booked and told (stream
  frame and push `event_booking`), until the event starts. Lowering the
  capacity never takes a place away.
- **Cut-off.** `cutoff_min` closes bookings that many minutes before the
  start (400 `bookings for this event have closed`); without one, bookings
  close when the event ends. A booking may be cancelled after the cut-off.
- **Series.** `POST /v1/admin/events` with `repeat: {"every": "week" |
  "month", "count": 2..52, "starts_ms": [...]}` makes `count` events with
  their own bookings, sharing `series_id` (the first one's id). `starts_ms`
  are the later starts, worked out on the staff member's device in local
  time so the wall-clock time holds across clock changes; without them the
  hub repeats in UTC (monthly: the same date, skipping months without it).
  Answers `{"event", "series": [ids]}`. `PATCH` with `series: true` applies
  everything but the times to this and later occurrences; `DELETE
  ...?series=true` deletes this and later ones.
- **Reminders.** Booked members are reminded a day and 15 minutes before
  (frame and push `event_reminder`, with `lead_min`), once per event, start
  time and lead, as live calls are. Cancelling an event tells the booked and
  the waiting (`event_cancelled`).
- **Lists for a calendar.** `GET /v1/events?from_ms=&to_ms=[&mine=true]`:
  events overlapping the range (at most 400 days), soonest first, including
  cancelled ones the member had a place at. `GET /v1/me/rsvps` holds waiting
  places too.
- **Calendar files.** `GET /v1/events/{id}/ics` is one event (with its join
  link only for the booked). `POST /v1/me/calendar-feed` makes the
  member's private feed link and answers `{"active": true, "created_ms",
  "path": "/v1/calendar/<token>.ics"}`: shown once (only its SHA-256 is
  kept), a new one ends the old, `DELETE` turns it off, `GET` says whether
  there is one. The feed (no sign-in: the link is the key) lists the
  member's bookings and waiting places from 30 days back, and answers 404
  once the member is no longer in good standing or the brand's events are
  off.
- **Staff.** `GET /v1/admin/events/{id}/rsvps` adds `attendees` (`user_id,
  name, state, position, joined_ms, attended`) and counts `booked, waiting,
  attended`; `GET .../attendees.csv` exports them (cells that would run as
  a spreadsheet formula are made plain); `POST .../check-in {user_id,
  attended}` (booked members only); `POST .../message {text (1-500), to:
  "booked" | "waiting" | "everyone"}` sends frame and push `event_message`
  and answers `{recipients, streamed, pushed}`.
- SurrealDB: apply `surreal/007_event_booking.surql` before deploying a hub
  with booking (event `kind`, `cutoff_min`, `series`, `repeat_every`;
  attends `state`, `seq`, `attended`).

### Traders

"Meet the traders": a provider's profile and learning path. A trader is a
user staff marked `provider` (`PATCH /v1/admin/users/{id} {"provider": true}`),
active and not removed; members of their brand see them. Follow is
`PUT /v1/follows/{id}`.

List card (`GET /v1/traders`):

```json
{"id": 7, "name": "Omega", "headline": "Gold scalper", "specialities": ["XAU", "EMA"],
 "avatar_url": "/v1/traders/7/avatar", "followers": 31, "following": true}
```

`GET /v1/traders/{id}` adds `bio`, `learning_notes`, `path` and `updated_ms`.
A path item is `{"kind": "course" | "lesson" | "link" | "note", "title",
"url": "", "course_id": "", "note": ""}`; a `link` needs `url`; `course_id`
(up to 64 of `A-Z a-z 0-9 - _`) is kept as given; the hub has no courses
to check it against since the Academy was removed.

Edits are `{headline?, bio?, specialities?, learning_notes?, path?}`:
`headline` 120 characters, `bio` 4000, `learning_notes` 8000,
`specialities` 8 of 30, `path` 30 items (replaced whole, in order). A
provider edits their own at `/v1/me/trader-profile` (anyone else gets 403);
staff with `traders.manage` edit anyone's in the brand, and may prepare a
profile before its user is a provider (`listed: false` until then). Avatar:
`PUT .../avatar` with the image as the body, at most 512 KB.

## Order flow

Heatmap, ladder, footprint, delta and the rest; the whole design, the frame
format and the clients are in [ORDERFLOW.md](ORDERFLOW.md). What the hub
adds:

- **Switches** `orderflow` (BTC from public exchange feeds) and
  `orderflow_gold_hub` (gold from the brand's own licensed feed). Both off
  for every brand (SQLite migration 31). A `switches` set from an older app
  that leaves either out keeps it as it is. Members must be in good
  standing.
- **Running it.** `[orderflow] btc = true` starts the three public BTC
  feeds in their own tasks (`orderflow/feeds.rs`); off by default, so tests
  and local runs open no exchange socket. `keep_mb` (default 192) and
  `keep_minutes` (default 240) cap the window kept for history and replay.
  Measured on 3 October 2026 against the live feeds: about 8 KB/s per
  member with every kind subscribed (the ladder is half of it), about
  8 KB/s of window, all three books live with no gap after the first
  snapshot (`cargo run -p gd-hub --example orderflow_live -- 90`).
- **Stream.** Opt-in per connection, lossy, never a resume point: a slow
  member skips frames (and gets a `gap` frame) rather than losing signals,
  which are always served first. Tested with a member who reads nothing
  while 3000 seconds of frames are published.
- **Endpoints.** `GET /v1/orderflow`, `GET /v1/orderflow/history`,
  `GET|PUT /v1/me/orderflow/certification`, and for staff with `users.view`
  `GET /v1/admin/orderflow/usage?month=YYYY-MM` (CSV).
- **Brand-licensed gold.** For a brand that holds its own exchange licence:
  `[[orderflow.gold]] tenant, provider, symbol, key_file, url`. The vendor
  token is a file in the secrets directory, never in the database or the
  SurrealDB mirror. The flow is registered for that brand only; a member
  receives it only after answering the non-professional questions (any
  "yes", or no answer, is professional and refused with reason `certify`).
  Each month a member first receives it is recorded for the brand's
  exchange report. Gold the member pays for themselves never comes through
  the hub at all: their app connects to their own provider.

## Price alerts

A member's price alerts are the member's own on every device: an alert set
in the native app, the React Native app or on the website is the same list
everywhere (requirement 2.14).

- **One rule.** `gd_core::alert_rules` decides when an alert fires: above,
  below, crosses (up, down or either), a % move from the oldest price inside
  a window, and on Bitcoin an order-flow mark (large trade, sweep, iceberg)
  for brands with `orderflow` on. Once or every time with a pause between,
  expiry, pause, note, sound. Every edit (a drag of the line too) is a new
  `version`, which starts the alert afresh. The phone engine, the website
  (through WASM, `evaluate_price_alert`) and the hub all run this rule.
- **Kept here.** `price_alerts` and `price_alert_triggers` (SQLite migration
  34; `surreal/009_price_alerts.surql`, not mirrored: a member's own data).
  Every route is the caller's own by user id; `X-Tenant` changes nothing.
  At most 200 alerts per member.
- **Watched on the phone.** The app copies the member's list to its engine
  (`PUT /alerts` on gd-core, every minute and after each change), which
  checks it against the broker's prices on every tick. Charts and trading
  stay direct from the broker; only alerts touch the hub.
- **Backstop.** The hub runs the same rule on its own prices (the desk's
  quotes every 5 s, matched by market: `XAUUSDm` watches `XAUUSD`; and the
  BTC order-flow marks), so an alert fires while the phone sleeps. Its
  prices can differ slightly from the member's broker; every app says so in
  one line: "If your phone is off, <brand>'s server watches your alerts with
  its own prices; they can differ slightly from your broker's."
- **One notification per move.** Whoever sees a firing first claims it
  (`POST /v1/me/alerts/:id/claim`, `{trigger_id, version, at_ms, price}`).
  A claim for the current version answers `notify: true` unless another
  notified claim lies within the alert's pause (at least 30 s, the hub's
  clock) or a "once" alert already fired; a retry of the same `trigger_id`
  gets the same answer; an old version is `stale`. A phone that cannot reach
  the hub notifies anyway: missing an alert is worse than hearing it twice.
- **Push.** The backstop's firings go out as kind `price_alert` with
  `alert: {id, symbol, trigger_id, sound}`, collapse id `alert-<hash>` (never
  a signal's), APNs thread `price-alerts`. Android shows them on their own
  channels ("Price alerts", "Price alerts (silent)") and id block (400000+);
  a tap opens the chart at the alert's market. Chime and bell play the
  phone's default sound until the apps ship their own sound files.

| Method | Path | |
| --- | --- | --- |
| GET | `/v1/me/alerts` | `{alerts: [rule + status, fired_count, last_fired_ms], orderflow}` |
| POST | `/v1/me/alerts` | a rule; answers `{alert}` (201) |
| PUT | `/v1/me/alerts/:id` | the whole rule; a new version |
| DELETE | `/v1/me/alerts/:id` | |
| POST | `/v1/me/alerts/:id/claim` | `{notify, reason: first, repeat, duplicate or stale}` |

## Account lease

One device trades an MT5 account at a time. Each engine keeps an arm lease
in its own ledger, which cannot see another phone or the web app, so the hub
holds the lease they share: one row per brand, MT5 login and server
(`account_lease.rs`, table `account_leases`). The hub knows the login number
and the server, never the password; a body that carries any other field is
refused.

- A device **takes** the lease before it arms, **renews** it every 60
  seconds while armed (`heartbeat_ms`) and **releases** it when it disarms.
- A lease not renewed for 180 seconds (`ttl_ms`) is free again, so a phone
  that died does not hold an account for ever.
- Taking a lease another live device holds is not an error: the answer is
  `granted: false` with that device's name. The holder taking it again
  renews it. A holder is a user and a device id together.
- The server is compared without case.
- The hub cannot prove whose login it is. Any signed-in member of the brand
  can hold a lease on any login, and read the name of the device that holds
  one. The device that then refuses to arm is the one that asked.

| Method | Path | |
| --- | --- | --- |
| POST | `/v1/me/account-lease/take` | `{login, server, device_id, device_name?}`; `{granted, lease, now_ms, heartbeat_ms, ttl_ms}` |
| POST | `/v1/me/account-lease/renew` | the same body and answer; `granted: false` means another device took it |
| POST | `/v1/me/account-lease/release` | `{login, server, device_id}`; `{released}`, false when this device did not hold it |
| GET | `/v1/me/account-lease?login=&server=&device_id=` | `{lease or null, now_ms}` |
| GET | `/v1/me/account-leases?device_id=` | `{leases: [lease + {disarming}], now_ms}`: what trades for me on any of my devices |
| POST | `/v1/me/account-lease/disarm` | `{login, server}`; `{asked}`. Sends the member's apps an `account_disarm` notice, and the holder's next take or renew answers `disarm: true` until it releases. Only the holder's own member can ask; nothing arms an account remotely |

`lease` is `{login, server, device_name, taken_ms, expires_ms, mine}`; `mine`
is true when the device that asked holds it. 60 calls a minute per member.

Who takes it:

- **The Android app, on its own engine.** The Arm button takes the lease
  first. Held by another device: it does not arm and says "Armed on Pixel 7.
  Disarm it there first." Hub out of reach: it arms and says "Could not
  check whether another device is trading this account." While armed, a
  heartbeat that talks to the hub only (never to the engine) renews it; a
  renew answered `granted: false` disarms the phone and tells the user, a
  renew that merely fails changes nothing and is tried again. An engine
  found armed with no lease (armed again after a restart) takes it the same
  way.
- **A browser trading session.** `POST /v1/trading/core/arm` takes the
  lease first and answers 409 with the same sentence when a phone holds
  it. The session renews while its engine is armed, releases when it
  disarms or ends, and disarms if it is found armed while another device
  holds the lease.
- **The desk (the server engine) does not take it yet.** It has no hub
  sign-in. A phone that only controls a desk reads the lease before arming
  the desk and refuses if a phone holds it, but a desk that is armed holds
  nothing a phone can see.

## Endpoints

All bodies are JSON unless noted. Errors are `{"error": "..."}` with a
fitting status. Unknown fields are refused (422).

### Public

| Method | Path | |
| --- | --- | --- |
| GET | `/health` | liveness |
| GET | `/v1/tenants/{brand}` | name, accent, logo_url, registration |
| GET | `/v1/site` | the same, for the brand whose domain the request was made to (see Brand websites) |
| GET | `/v1/tenants/{brand}/logo` | the logo image |
| POST | `/v1/auth/register` | `{tenant, email, password, name?, device?}` (customers only; brand must allow sign-up) |
| POST | `/v1/auth/login` | `{tenant, email, password, device?}` |
| POST | `/v1/auth/refresh` | `{refresh_token}` |
| POST | `/v1/auth/logout` | `{refresh_token}` |
| POST | `/v1/auth/forgot` | `{tenant, email}`; always `{ok}` |
| POST | `/v1/auth/reset` | `{tenant, email, code, password}` |
| POST | `/v1/auth/mfa` | `{mfa_token, method: totp, email or recovery, code}`; returns tokens |
| POST | `/v1/auth/mfa/email` | `{mfa_token}`; mails a sign-in code |

### Signed in

| Method | Path | |
| --- | --- | --- |
| GET | `/v1/me` | user, brand, accounts, entitled channel ids |
| GET | `/v1/me/capabilities` | the caller's role, capabilities, whether they are an owner, and whether they may act on other brands; read from the database now |
| GET | `/v1/capabilities` | every capability, with its scope and description |
| POST | `/v1/me/password` | `{current, new}`; ends the user's other sessions |
| GET | `/v1/me/access-tokens` | `{tokens: [{id, name, scopes, created_ms, expires_ms, last_used_ms}], scopes, max_days}` |
| POST | `/v1/me/access-tokens` | `{password, name, scopes, days}`; `{token, id}`, the token shown only here. Scopes: `read` (always), `settings`, `views`, `alerts`, `disarm` |
| DELETE | `/v1/me/access-tokens/:id` | delete one at once. A password change, reset, ban or sign-out everywhere deletes them all |
| POST | `/v1/mcp` | Model Context Protocol, opened only by `Authorization: Bearer <access token>`; versions 2026-07-28 and 2025-11-25 down to 2025-03-26. The holder's own data; it never places, closes or arms (`api/mcp.rs`) |
| GET | `/v1/me/security` | `{totp, email_codes, recovery_left, email_ready}` |
| POST | `/v1/me/security/totp/start` | `{password}`; returns `{secret, uri}` (otpauth://) |
| POST | `/v1/me/security/totp/confirm` | `{code}`; returns `{recovery_codes}` the first time a factor goes on |
| POST | `/v1/me/security/email/start` | `{password}`; mails a code to the account's address |
| POST | `/v1/me/security/email/confirm` | `{code}`; as totp/confirm |
| POST | `/v1/me/security/off` | `{password, method: totp or email}` |
| POST | `/v1/me/security/recovery-codes` | `{password}`; ten new codes, the old stop working |
| GET, POST | `/v1/accounts` | list / add `{login, server, broker?, mode?}` |
| DELETE | `/v1/accounts/{id}` | |
| GET | `/v1/accounts/{id}/native-profile` | the bundle for that account (`Cache-Control: no-store`) |
| GET | `/v1/mt5/servers?q=` | MT5 brokers and their servers, by broker or server name |
| GET | `/v1/me/account-lease?login=&server=&device_id=` | which device trades that MT5 account now: `{lease or null, now_ms}` ([Account lease](#account-lease)) |
| POST | `/v1/me/account-lease/take`, `/renew` | `{login, server, device_id, device_name?}`; `{granted, lease, now_ms, heartbeat_ms, ttl_ms}` |
| POST | `/v1/me/account-lease/release` | `{login, server, device_id}`; `{released}` |
| GET | `/v1/channels` | entitled channels, by the brand's names, each with `trailing_allowed` (true unless the brand turned trailing off) |
| GET | `/v1/telegram-traders` | `{generated_by, traders: [...], note}`: every backtested Telegram trader (config/telegram_traders.json, schema in docs/research/2026-11-11-deskalpha-backtest.md) of the channels I may see; a holder of `channels.manage` sees every one. Archived traders come with `archived: true` and the app hides them unless asked |
| GET | `/v1/signals?since=&limit=` | catch-up, entitled events only, oldest first |
| GET | `/v1/signals?before=&limit=&channel=` | history, newest first: events before `before` (`0` for the newest), of one channel if `channel` is given |
| GET | `/v1/signals/{id}/image` | the signal's TradingView snapshot (brand switch on, channel received), else 404 |
| GET | `/v1/stream` | WebSocket; `?since=` |
| GET | `/v1/stream/sse` | SSE; `?since=` or `Last-Event-ID` |
| GET, POST | `/v1/devices` | list / register a push address |
| DELETE | `/v1/devices/{id}` | |
| GET | `/v1/push/config` | VAPID public key, allowed push origins, whether the brand's iOS app is configured |
| GET | `/v1/charts?symbol=` | charts the caller may see, theirs included, each with `mine`, `copying` and a drawing count |
| POST | `/v1/charts` | `{symbol, timeframe?: H1, visibility?: followers, live?: false}` |
| GET | `/v1/charts/{id}` | `{chart, version, drawings, copying}`: the full markup at one version |
| PATCH | `/v1/charts/{id}` | owner only: `{timeframe?, visibility?, live?}` |
| DELETE | `/v1/charts/{id}` | owner only |
| PUT | `/v1/charts/{id}/drawings/{drawing}` | owner only: add or replace one drawing (below) |
| DELETE | `/v1/charts/{id}/drawings/{drawing}` | owner only |
| PUT, DELETE | `/v1/charts/{id}/copy` | mirror the chart onto mine (answers with its full markup) / detach |
| GET | `/v1/follows` | `{following: [{id, name}], followers: N}` |
| PUT, DELETE | `/v1/follows/{user}` | follow / unfollow a member of my own brand |
| GET | `/v1/providers` | members of my brand who share charts now: `{id, name, provider, charts, following}` |
| GET | `/v1/scripts?q=&scope=` | scripts the caller may see (`scope` `all`, `mine` or `installed`), newest change first, matching `q` in the name or description; each with `mine`, `installed` and `forked_from`, no source |
| POST | `/v1/scripts` | `{name, description?, source, visibility?: private}`; answers as GET one |
| GET | `/v1/scripts/examples` | the example scripts every app ships with |
| GET | `/v1/scripts/{id}` | `{script, source, versions, install}`: the latest source, the versions kept, my input values if installed |
| PATCH | `/v1/scripts/{id}` | owner only: `{name?, description?, source?, visibility?}`; a new source is a new version |
| DELETE | `/v1/scripts/{id}` | owner only; copies stay, unlinked |
| GET | `/v1/scripts/{id}/versions/{version}` | an earlier source |
| POST | `/v1/scripts/{id}/fork` | `{name?}`: copy into my own scripts |
| PUT, DELETE | `/v1/scripts/{id}/install` | `{inputs?}`: on my charts, with my input values / off |

The journal, live calls, hubs and events, and traders routes below are 404
while the brand's switch for that part is off; shapes are in
[Journal, live calls, hubs and events, traders](#journal-live-calls-hubs-and-events-traders).

| Method | Path | |
| --- | --- | --- |
| GET | `/v1/me/journal?account=&from=&to=&tag=&setup=&source=&before_ms=&before_id=&limit=` | my entries, newest first (`limit` 1-500, default 100): `{entries, next}`; `next` is `{before_ms, before_id}` for the next page, or null |
| POST | `/v1/me/journal` | log a trade by hand; `{entry}` |
| POST | `/v1/me/journal/sync` | `{account, trades: [...]}` from the phone, idempotent by ticket; each trade may carry `deals` and `open_comment`; `{created, updated, unchanged, entries: [{ticket, id}]}` |
| GET | `/v1/me/journal/summary?account=&from=&to=&tag=&setup=&source=&tz=` | `{summary}` |
| GET | `/v1/me/journal/{id}` | `{entry}`, with its `deals` |
| PATCH | `/v1/me/journal/{id}` | notes on any entry, numbers on a manual one; `{entry}` |
| DELETE | `/v1/me/journal/{id}` | a manual entry only; `{deleted}` |
| POST | `/v1/me/journal/{id}/images` | body: the screenshot (PNG, JPEG, WebP, 2 MB); `{image: {id, content_type, size, url, created_ms}}` |
| GET, DELETE | `/v1/me/journal/images/{image}` | the screenshot's bytes / remove it |
| GET | `/v1/me/journal/accounts` | `{accounts: [{account, starting_balance, currency, updated_ms}]}` |
| PUT, DELETE | `/v1/me/journal/accounts/{account}` | `{starting_balance, currency?: "GBP"}` for that MT5 account number; `{account}` / remove |
| GET | `/v1/me/journal/shares` | `{shared_with: [{id, name}], shared_to_me: [{id, name}]}` |
| PUT, DELETE | `/v1/me/journal/shares/{user}` | let a member of my brand read my journal / stop; `{shared_with: {id, name}}` / `{shared: false}` |
| GET | `/v1/journals/{user}?account=&tz=&before_ms=&before_id=&limit=` | a journal shared with me: `{owner, accounts, entries, summary}` |
| GET | `/v1/journals/{user}/images/{image}` | a screenshot in a journal shared with me |
| GET | `/v1/live-calls?past=&limit=` | `{sessions: [...]}`: calls not ended, soonest first (`past=true`: ended, latest first) |
| GET | `/v1/live-calls/next` | `{session or null, alerts, now_ms}` |
| GET | `/v1/live-calls/{id}` | `{session}` |
| GET, PUT | `/v1/me/live-alerts` | `{on, leads_min}` / `{on: bool}` |
| GET | `/v1/hubs` | `{hubs: [...], member}` |
| GET | `/v1/hubs/{id}` | `{hub, events}`: the hub and its events to come |
| GET | `/v1/events?hub=&past=&limit=&from_ms=&to_ms=&mine=` | `{events: [...], member, now_ms}`; `from_ms`/`to_ms` for a calendar range |
| GET | `/v1/events/next` | `{event or null, now_ms}` |
| GET | `/v1/events/{id}` | `{event}` |
| PUT, DELETE | `/v1/events/{id}/rsvp?waitlist=` | book (or join the waiting list) / cancel or leave it; `{event}` / `{rsvp: false, event}` |
| GET | `/v1/events/{id}/ics` | the event as an iCalendar file |
| GET, POST, DELETE | `/v1/me/calendar-feed` | `{active, created_ms}` / a new private feed link `{active, created_ms, path}` / turn it off |
| GET | `/v1/calendar/{token}.ics` | no sign-in: the member's calendar feed (404 once revoked) |
| GET | `/v1/me/rsvps` | `{events}`: the events I am booked or waiting on that have not ended |
| GET | `/v1/traders` | `{traders: [card...]}` |
| GET | `/v1/traders/{id}` | `{trader}`: the card with `bio`, `learning_notes`, `path` |
| GET | `/v1/traders/{id}/avatar` | the avatar image |
| GET, PATCH | `/v1/me/trader-profile` | a provider's own profile: `{profile}` (as staff see it) / `{headline?, bio?, specialities?, learning_notes?, path?}` |
| PUT, DELETE | `/v1/me/trader-profile/avatar` | body: the image (512 KB) / remove; `{avatar_url}` |
| GET | `/v1/me/data` | UK GDPR: everything the hub holds about me, as a JSON download (no secrets; 5 an hour). See [DATA_RETENTION.md](DATA_RETENTION.md) |
| POST | `/v1/me/delete` | `{password, confirm: "DELETE"}`: erase my account and my data; 409 for a brand's last owner |

### Brand administration (`/v1/admin`)

Each request is scoped to the caller's brand. A holder of `tenants.manage`
in Talyon adds `X-Tenant: <brand>` to act on another brand. The third
column is the capability the route declares.

| Method | Path | Capability | |
| --- | --- | --- | --- |
| GET | `/v1/admin/users?q=` | `users.view` | search |
| POST | `/v1/admin/users` | `users.manage` | `{email, name?, role?, telegram?}`. A role other than customer also needs `users.promote`. Returns a one-time password. |
| GET | `/v1/admin/users/{id}` | `users.view` | detail, with the user's capabilities |
| PATCH | `/v1/admin/users/{id}` | `users.manage` | `{name?, status?: active or disabled, telegram?, provider?: bool}` |
| POST | `/v1/admin/users/{id}/send-reset` | `users.manage` | emails the user a reset code |
| POST | `/v1/admin/users/{id}/reset-2fa` | `users.manage` | turns off the user's second factors and ends their sessions |
| GET | `/v1/admin/users/{id}/data` | `users.manage` | a subject-access request: the user's data, as `/v1/me/data` gives it |
| POST | `/v1/admin/users/{id}/erase` | `users.manage` | `{confirm: "ERASE"}`: erase the user (see [DATA_RETENTION.md](DATA_RETENTION.md)); audit carries ids only |
| PUT | `/v1/admin/users/{id}/role` | `users.promote` | `{role: key}`: promote or demote |
| POST | `/v1/admin/users/{id}/sessions/revoke` | `sessions.revoke` | sign them out everywhere |
| GET | `/v1/admin/users/{id}/grants` | `users.view` | |
| PUT, DELETE | `/v1/admin/users/{id}/grants/{channel}` | `channels.grant` | `{allow: true}` grants, `{allow: false}` denies |
| GET | `/v1/admin/users/{id}/devices` | `push.manage` | |
| DELETE | `/v1/admin/users/{id}/devices/{device}` | `push.manage` | |
| GET | `/v1/admin/roles` | `users.view` | the brand's roles, their capabilities, user counts, and whether you may edit each |
| POST | `/v1/admin/roles` | `roles.manage` | `{key, name, capabilities: [...]}` |
| PATCH | `/v1/admin/roles/{key}` | `roles.manage` | `{name?, capabilities?}` |
| DELETE | `/v1/admin/roles/{key}` | `roles.manage` | custom roles with no users only |
| GET | `/v1/admin/accounts` | `accounts.view` | the brand's MT5 accounts (a `state` query is ignored) |
| GET | `/v1/admin/channels` | `channels.grant` | channels offered to the brand |
| PUT | `/v1/admin/channels/{id}` | `channels.label` | `{access?: grant, label?}`; an old client's `ib` is accepted and stored as `grant` |
| PUT | `/v1/admin/channels/{id}/trailing` | `channels.trailing` | `{trailing_allowed: bool}`; `{channel_id, trailing_allowed}`. Only a channel offered to the caller's brand (404 otherwise) |
| GET, POST | `/v1/admin/native-profiles` | `profiles.manage` | list (metadata only) / upload |
| DELETE | `/v1/admin/native-profiles/{server}` | `profiles.manage` | |
| GET | `/v1/admin/audit?before=&limit=` | `audit.view` | the brand's audit trail |
| PATCH | `/v1/admin/branding` | `branding.manage` | `{name?, accent?, registration?: open or closed, switches?, tradingview_snapshots?: bool}`. `switches` is the whole set, `{providers_can_share, members_can_share, live_streaming, copy_markup, public_scripts, journal, live_calls, hubs_and_events, trader_profiles}` (the last five may be left out; a left-out switch is set off), all off by default, and only an owner sets it. An `academy` key sent by an older app is ignored (the Academy was removed on 11 Nov 2026). `GET /v1/me` shows them under `tenant.switches`, so an app shows only the tabs that are on. `tradingview_snapshots` (off by default) needs only `branding.manage`. |
| PUT | `/v1/admin/branding/logo` | `branding.manage` | body: PNG, JPEG or WebP, 256 KB or less |
| GET | `/v1/admin/live-calls?past=&limit=` | `live.manage` | `{sessions, enabled}`: every call, cancelled too, with `join_url` and `recording_url`; `enabled` is the brand's switch |
| POST | `/v1/admin/live-calls` | `live.manage` | `{title, starts_ms, duration_min?: 60, description?, educator_id?, join_url?, recording_url?, members_only?: false}`; `{session}` |
| PATCH | `/v1/admin/live-calls/{id}` | `live.manage` | any of those, `educator_id: null` to clear, `status?: scheduled or cancelled`; `{session}` |
| DELETE | `/v1/admin/live-calls/{id}` | `live.manage` | `{deleted}` |
| GET, POST | `/v1/admin/hubs` | `events.manage` | `{hubs, enabled}` / `{name, city?, address?, description?, members_only?}`; `{hub}` |
| PATCH, DELETE | `/v1/admin/hubs/{id}` | `events.manage` | any of those / delete (its events stay, with no hub) |
| GET | `/v1/admin/events?hub=&past=&limit=&from_ms=&to_ms=` | `events.manage` | `{events, enabled}`, cancelled too; each with `going`, `waiting`, `kind`, `join_url`, `cutoff_min`, `series_id`, `repeat_every`, its own `members_only` and `effective_members_only` |
| POST | `/v1/admin/events` | `events.manage` | `{title, starts_ms, ends_ms, hub_id?, description?, location?, capacity?, members_only?, kind?, join_url?, cutoff_min?, repeat?}`; `{event, series}` |
| PATCH, DELETE | `/v1/admin/events/{id}` | `events.manage` | any of those but `repeat`, `hub_id`/`capacity`/`cutoff_min: null` to clear, `status?: scheduled or cancelled`, `series?: true` / delete (`?series=true`: and later occurrences) |
| GET | `/v1/admin/events/{id}/rsvps` | `events.manage` | `{going: [{id, name}], attendees, booked, waiting, attended}` |
| GET | `/v1/admin/events/{id}/attendees.csv` | `events.manage` | the attendee list as CSV |
| POST | `/v1/admin/events/{id}/check-in` | `events.manage` | `{user_id, attended}`: booked members only |
| POST | `/v1/admin/events/{id}/message` | `events.manage` | `{text, to?: booked, waiting or everyone}`; `{recipients, streamed, pushed}` |
| GET | `/v1/admin/traders` | `traders.manage` | `{traders, enabled}`: the brand's providers with their profiles |
| GET, PATCH | `/v1/admin/traders/{id}` | `traders.manage` | `{profile: {id, name, provider, listed, headline, bio, specialities, learning_notes, avatar_url, path, updated_ms}}` / `{headline?, bio?, specialities?, learning_notes?, path?}` |
| PUT, DELETE | `/v1/admin/traders/{id}/avatar` | `traders.manage` | body: the image (512 KB) / remove |
| GET | `/admin` | (public page) | a small staff page over these endpoints |

### Platform (`/v1/platform`, platform capabilities, Talyon roles only)

| Method | Path | Capability | |
| --- | --- | --- | --- |
| GET, POST | `/v1/platform/tenants` | `tenants.manage` | list (with offers) / create `{id, name, accent?}` (with its four built-in roles) |
| PATCH | `/v1/platform/tenants/{brand}` | `tenants.manage` | `{status: active or suspended}` (not Talyon itself) |
| POST | `/v1/platform/tenants/{brand}/users` | `tenants.manage` | a brand's first user `{email, name?, role?}`: the owner by default |
| PUT, DELETE | `/v1/platform/tenants/{brand}/channels/{channel}` | `channels.offer` | offer `{access?, label?}` / withdraw (the brand's grants for it go too) |
| GET | `/v1/platform/channels` | `channels.manage` | every channel not removed, including ones first seen on the wire (switched off); a forum topic also carries `parent_id`, `topic_id` and `topic` |
| PUT | `/v1/platform/channels/{id}` | `channels.manage` | `{name?, default_symbol?, dialect?, enabled?}`; 400 for a removed channel |
| DELETE | `/v1/platform/channels/{id}` | `channels.manage` | remove the channel (soft: history kept, never re-added by the wire) |
| POST | `/v1/platform/channels/import` | `channels.manage` | the desk's settings JSON, or its `signal_channels` array |
| PUT | `/v1/admin/telegram-traders` | `channels.manage` | the whole output of `gd-config-fit --traders`, checked (non-zero `channel_id`, a `name`, `verdict` follow/watch/skip, a short `source` tag or null, no channel and source twice); saved as `data_dir/telegram_traders.json` and served from then on. Without one the hub serves the copy built into it, `transports/rust/gd-hub/src/telegram_traders.json`: after regenerating config/telegram_traders.json, copy it there too (a test fails until you do) |
| GET | `/v1/platform/audit` | `audit.view_all` | every brand's audit trail |

### Ingest

| Method | Path | |
| --- | --- | --- |
| POST | `/v1/ingest/telegram` (alias `/signals/inbound`) | the desk's `/signals/inbound` message shape, with the hub's **ingest token** (not a user token). Answers `{outcome: queued or ignored, reason?, event_id?, kind?, delivered, pushed}`. |

## Introducing-broker features (removed)

All introducing-broker features were removed on 15 Nov 2026 (owner: no
longer needed). Access to a channel is by grant alone.

- **Account checks:** the `ib_state` / `ib_note` of an MT5 account, the
  "IB verified" words, the `accounts.verify_ib` capability and its staff
  screens, and `POST /v1/admin/accounts/{id}/ib` (now 404). `/v1/me` no
  longer sends `ib_verified`, and accounts no longer carry `ib_state`.
  The columns `mt5_accounts.ib_state`, `ib_source`, `ib_note` and
  `ib_changed_ms` stay in place, unread and unwritten; erasure and retention
  still cover them. Stale `accounts.verify_ib` entries in roles are ignored.
- **Channel access `ib`:** removed; a stored `ib` reads as `grant` (the most
  restrictive mode left), so a customer needs a grant.
- **Earlier the same day:** the Vantage IB sync
  (portal reports, rebates, Account Report), the CSV IB client list import,
  the members' Vantage User ID, and the `ib.import`, `ib.reports` and `ib.sync`
  capabilities. Roles that still hold those names in the database ignore them.
  The tables `ib_clients`, `ib_captures`, `ib_rebates`, `ib_rebate_days` and
  the column `users.vantage_user_id` stay in place, unread and unwritten; the
  privacy export, erasure and retention still cover them.

## Native connection profiles

Staff upload a profile per broker server for their brand: either a template
`{server, broker?, address, client_build, server_build, environment}` or a
bundle exported on the desk with `tools/export_native_connection.py`
(`{address, profile}`; its account login is dropped). The hub keeps the
template encrypted with AES-256-GCM (key `secrets/hub/profile.key`; the brand
and server names are bound in as associated data). When a customer fetches
it for one of their own accounts, the hub stamps that account's login,
server and mode into it. The profile is never logged, and a listing shows
only server, broker and when it changed.

An upload is **optional**. For a server with none, the hub looks the name up in
MetaQuotes' public MT5 directory and builds the connection from its access
points and the built-in client metadata. The order is: this brand's profile for
the server, this brand's `*`, then the built-in one. Another brand's profile is
never used; `talyon-hub copy-connection --to ID` gives a brand its own copy. The bundle always carries the broker's own spelling
of the server name, because the login compares it character for character.

`GET /v1/mt5/servers?q=` is the search behind the broker pickers (signed in,
60 a minute). It answers

```json
{"servers": [{"name": "ICMarketsSC-Demo", "company": "Raw Trading Ltd",
              "mode": "demo", "addresses": ["203.0.113.3:443"]}],
 "brokers": [{"company": "Raw Trading Ltd", "servers": []}],
 "suggested": [{"name": "IC Markets", "query": "IC Markets"}],
 "truncated": false}
```

`servers` is the flat list and `brokers` the same servers by company, best
match first. A blank `q` asks nobody and returns only `suggested`: show the
`name`, search for the `query`. `mode` is read from the server's name and is
only a hint. An empty `addresses` means the broker publishes no way in.
Answers are kept for six hours, and for up to a week if the directory is down.
The directory gets only the search text, never a login or who is asking.

## Push

FCM is not used: the apps must work on de-Googled Android and in F-Droid
builds. Android gets signals through the app's own WebSocket, and uses
UnifiedPush only to be woken.

### UnifiedPush through a self-hosted ntfy

1. Install ntfy on this PC (https://ntfy.sh, Windows binary) and copy
   `deploy/hub/ntfy.yml.example` to `deploy/hub/ntfy.yml`. Set `base-url` to
   the public host name the tunnel gives it.
2. Start it with `deploy\hub\hub.ps1 -Ntfy`. After the first start, allow
   UnifiedPush topics:
   `ntfy access --auth-file data/ntfy/auth.db everyone "up*" read-write`.
3. Run `gd-hub vapid-keygen --config deploy\hub\gd-hub.toml` once. It writes
   `secrets/hub/vapid-private.pem` and prints only the public key. Never
   replace this key, because every phone is subscribed to it.
4. In `gd-hub.toml`, set `[webpush] allowed_origins = ["https://ntfy.example.com"]`
   and a `contact`. The hub posts only to listed origins, so a registered URL
   cannot aim it at a service on this PC.
5. On the phone, the user installs the ntfy app (or another UnifiedPush
   distributor) and points it at that server. The app registers with it.

Messages are encrypted to the phone (RFC 8291) and signed with VAPID
(RFC 8292), so ntfy never sees their content.

### APNs (iOS)

For each brand's iOS app, add an `[[apns]]` block to `gd-hub.toml` with the
brand id, the `.p8` key file (in `secrets/hub/`), key id, team id, the app's
bundle id as `topic`, and `sandbox = true` for development builds. Without a
block, iOS devices of that brand are simply not pushed.

## Ingestion

Phase 1 (built): the existing watcher posts each message to the hub as well
as the desk:

```
python tools/telegram_signals.py watch --engine http://127.0.0.1:8791 --token … \
    --hub http://127.0.0.1:8795 --hub-token-file secrets/hub/ingest.token
```

The hub post starts beside the desk's post and is never awaited by it. A hub
that is down only logs a line. Without `--hub`, the watcher behaves exactly
as before. The running watcher picks this up only when it is restarted with
the new flags.

The hub reads a message against each channel's dialect and default symbol,
imported from the desk (`POST /v1/platform/channels/import`), and a
reference price for shorthand ("89" near 4390). That price comes from
`[reference.fixed]`, then the last full price a channel called, or live
quotes from the desk's `/state` if `[reference] desk_url` is set. That read
is optional and off by default.

Phase 2 (not built): a Rust TDLib ingester. gd-core's TDLib controller is
wired to the desk's `Engine`, so reusing it means refactoring the desk. The
reusable seam is `gd_core::telegram::message()`, which turns a TDLib update
into the same `Inbound`.

## Running it on this PC

```
cd transports\rust
cargo build --release -p gd-hub        # not while another release build runs
cd ..\..
copy deploy\hub\gd-hub.toml.example deploy\hub\gd-hub.toml   # edit it
<target>\release\gd-hub.exe init --config deploy\hub\gd-hub.toml
<target>\release\gd-hub.exe create-user --config deploy\hub\gd-hub.toml --email you@example.com
<target>\release\gd-hub.exe create-tenant --config deploy\hub\gd-hub.toml --id tmt --name "Partner Brand"
<target>\release\gd-hub.exe create-user --config deploy\hub\gd-hub.toml --tenant tmt --email boss@tmt.example
powershell -ExecutionPolicy Bypass -File deploy\hub\hub.ps1          # -Stop, -Status, -NoTunnel, -Ntfy
```

- `init` makes `secrets/hub/token.key`, `profile.key` and `ingest.token` and
  prints their paths, never their values.
- The Talyon tenant exists from the start. `create-user` makes a Talyon
  owner (a platform owner) by default. `--tenant ID` picks another brand and
  `--role KEY` another role. The password comes from `GD_HUB_USER_PASSWORD`
  or one line on stdin, and is never echoed.
- After that, everything is done over the API: `POST /v1/platform/tenants`,
  then `POST /v1/platform/tenants/{id}/users` for the brand's first owner.
- The hub refuses a non-loopback `bind` unless `allow_public_bind = true`.
- `hub.ps1` starts only the hub, cloudflared and (with `-Ntfy`) ntfy, each
  tracked by a pid file. It touches nothing else and is separate from the
  GoldDesk task.

## Running it on the OVH server

The hub runs at `https://api.talyon.example`, in a container on the
OVH server next to the apps Coolify manages there. Coolify's Traefik
(`coolify-proxy`) owns ports 80 and 443 and gets the certificate. The route
comes from the labels in `deploy/hub/docker-compose.coolify.yml`, which
Coolify runs as the service `gd-hub` in its project Talyon. It uses the image
the server builds, so no source or keys go to GitHub. Cloudflare proxies the name, which
keeps the server's address out of sight. The zone's SSL mode is Full.

```
bash deploy/hub/deploy_ovh.sh              # send the source, build on the server, restart it through Coolify
bash deploy/hub/deploy_ovh.sh --first-time # also copy data/hub and the three keys (once)
```

On the server everything lives in `/opt/gd-hub`: `src/` (the build
context), `data/hub.db`, `secrets/` and `gd-hub.toml` (from
`deploy/hub/gd-hub.ovh.toml`). Coolify's API token is in `secrets/coolify.token` here. The container runs
as uid 10001. `trusted_proxies` lists the Docker networks, so the phone's
address comes from `CF-Connecting-IP` as Traefik passes it on.

The apps are built against `MOBILE_HUB_URL` in harness.env. The watcher
sends to the same address with `secrets/hub/ingest.token`.

## App updates

Each brand's app updates from the hub: `GET /v1/app/<brand>/latest.json`
(version stamp, name, size, download URL, `app_id`) and `GET /v1/app/<brand>/app.apk`,
both public, served from `data/apps/<brand>/`. `deploy/android/build_on_server.sh`
builds the apps on the server and writes both files there, the APK before
the feed. A build without a feed of its own in design/tokens.json uses its
feed on the hub it is built against.

Releases also come per app and channel (docs/HANDOVER.md, Releases). Every
file answers a `Range: bytes=N-` request with the rest (206), for resumed
downloads.

| Method | Path | Access | Serves (from `data/apps/<brand>/`) |
| --- | --- | --- | --- |
| GET | `/v1/app/{brand}/latest.json`, `/v1/app/{brand}/app.apk` | public | the native app, stable channel |
| GET | `/v1/app/{brand}/test/{latest.json, app.apk}` | `app.test_builds` | the native app, test channel (`test/`) |
| GET | `/v1/app/{brand}/rn/stable/{file}` | public | the React Native app, stable (`rn/stable/`) |
| GET | `/v1/app/{brand}/rn/test/{file}` | `app.test_builds` | the React Native app, test (`rn/test/`) |

For the React Native app `{file}` is `latest.json`, `app.apk`, `bundle.json`
(the signed JavaScript bundle manifest) or `index.android.bundle` (the
Hermes bundle it names). Nothing else in those folders is served (404). A
test route also answers 404 when `{brand}` is not the brand the caller acts
in, so one brand's testers never see another's builds.

`GET /v1/models/{file}` (public) serves the model and voice files the apps
download, from `data/models/` (on the server `/opt/gd-hub/data/models`). Only
plain file names (letters, digits, `.`, `_`, `-`) that exist there are served,
else 404. Files are streamed, not read into memory, and answer a single
`Range` (`bytes=N-`, `bytes=N-M`) with 206 and `Content-Range`, or 416 when
it is outside the file. Responses carry `Accept-Ranges: bytes`, an `ETag`
(size and modified time; a matching `If-None-Match` gets 304) and
`Cache-Control: public, max-age=86400`.

## Brand websites

Each brand has a website on its own domain, built from `web/` (Vite,
TypeScript and React, charts by TradingView's open-source Lightweight
Charts). It signs members in with the same accounts as the apps and shows
their signals in plain English, their channels and records, a chart, the
Android download and their linked MT5 account numbers. It does not trade.

One build serves every brand. The hub serves it and picks the brand from
the domain:

```toml
[web]
dir = "web/dist"
[web.domains]
"talyon.example.com" = "talyon"
"tmt.example.com" = "tmt"
```

- Host names are lower case, without a port. The hub reads the request's own
  `Host`, never a forwarded header.
- A request that matches no API route is a site file when its host is listed
  for an active brand and it is a GET or HEAD. Paths under `/v1`, `/admin`,
  `/health` and `/signals/inbound` never are, so an unknown API path still
  answers the JSON "not found". A path without a file extension is a page of
  the site and gets `index.html`.
- Site paths allow only letters, digits, `/`, `.`, `-` and `_`, with no
  `..`, no hidden files and no percent escapes, so nothing outside `dir` is
  reachable.
- Every site file carries a content security policy that allows only the
  site's own files and the hub on the same origin (no inline script or
  style, no frames), plus `nosniff`, `X-Frame-Options: DENY` and a
  same-origin referrer policy. `index.html` is `no-cache`; the hashed files
  under `/assets/` are cached for a year.
- The site learns its brand from `GET /v1/site`. Members only ever see their
  own brand: sign-in sends that brand's id, and tokens for another brand are
  refused.
- The site keeps the access token in memory and the refresh token in the
  browser's local storage, one per brand. Refreshing is single-flight and
  serialised across tabs, so the hub's reuse detection never ends a session
  by mistake.

Build it (Node 20.19+ or 22.12+), then point `[web] dir` at `web/dist`:

```
bash deploy/web/build.sh      # npm ci, typecheck, tests, vite build
```

The built files are not committed. For development, run a hub on
`127.0.0.1:8795` and `npm run dev` in `web/`, then open
`http://localhost:5173/?brand=talyon`. `?brand=` works only in development
builds; `GD_HUB_URL` points the dev server at another local hub.

A brand's domain also needs a route to the hub on the proxy (a Traefik rule
beside `api.talyon.example` on the OVH server) and DNS. Neither is
set up yet.

## Channel setups

With `[reference] desk_url` set, the hub reads the desk's settings every
five minutes and keeps each channel's setup (take-profit plan, layers,
offsets: all of the channel but its id, name and mode). `GET /v1/channels`
lists it as `setup` for each channel the caller may see. A phone adding a
channel to its own engine takes that setup and starts the channel on Notify.

## Trailing stops per channel

A brand decides, per channel it is offered, whether members' phones may
trail stops on trades from that channel. The policy is `trailing_allowed`,
on by default, stored per (brand, channel) on `tenant_channels`
(migration 30) and copied to SurrealDB as `channel_policy` records
(`surreal/006_channel_policy.surql`; apply it before deploying a hub with
this policy, because the table is SCHEMAFULL). Withdrawing a channel from a
brand drops its policy; offering it again starts allowed.

- Capability `channels.trailing` (brand scope). Owners hold it
  automatically; new brands' admin roles start with it, and an existing
  brand's owner adds it to the admin role or any custom role
  (`PATCH /v1/admin/roles/{key}`).
- `PUT /v1/admin/channels/{id}/trailing` with `{"trailing_allowed": false}`
  turns it off for the caller's own brand only. Another brand offered the
  same channel keeps its own setting. Audited as `channel.trailing`.
- `GET /v1/channels` and `GET /v1/admin/channels` show `trailing_allowed`
  on every channel (true when the brand never set it).
- In the web manage pages, Channel access shows an "Allow trailing stops"
  switch to users holding `channels.trailing`.

Phones enforce it. When they sync hub channels into their engine they copy
`trailing_allowed` onto the engine's channel. With it off, the engine never
trails a position from that channel (neither the channel's trailing rule nor
a per-trade trailing setting), and the position's trailing controls are
locked with "&lt;Brand&gt; has turned trailing off for &lt;channel&gt;".

## Reaching it over Tailscale

Until the hub moves to the Vultr VPS it runs on the trading PC and is
reached over Tailscale only, so only phones on the tailnet can use it:

```
deploy\hub\hub.ps1 -NoTunnel
tailscale serve --bg --http=8796 http://127.0.0.1:8795
```

The app's hub address is `http://desktop-c3cgfur.taila78dae.ts.net:8796`.
Tailscale encrypts the traffic between devices. Serve routes by host name,
so the bare 100.x address answers 404. Set
`client_ip_header = "x-forwarded-for"` in gd-hub.toml: serve reports the
phone's address there. The serve rule survives a reboot and the hub does
not, so run the first line again after one.

## Exposing it with Cloudflare Tunnel

The tunnel dials out from this PC, so no inbound port is opened. The owner
does this once:

1. Install cloudflared: `winget install Cloudflare.cloudflared`.
2. `cloudflared tunnel login` (opens the Cloudflare dashboard; needs a
   domain on the Cloudflare account; the free plan is enough).
3. `cloudflared tunnel create gd-hub`.
4. `cloudflared tunnel route dns gd-hub hub.example.com`, and the same for
   `ntfy.example.com` if you use ntfy.
5. Copy `deploy/hub/cloudflared.yml.example` to `deploy/hub/cloudflared.yml`,
   and fill in the tunnel id, credentials file and host names.
6. `deploy\hub\hub.ps1` starts the tunnel with the hub.

WebSocket and SSE pass through the tunnel as they are. The hub's 25-second
heartbeat keeps both under Cloudflare's idle cut-off.

## Security model

- **No MT5 passwords, ever.** There is no column for one, the account API
  refuses a body that carries one, and the refusal does not echo it.
- **Ownership of a login is a claim.** Without the password nothing proves
  an MT5 login belongs to the user who typed it. So a login can be
  registered once per brand, and registering one grants nothing: signals
  follow staff grants alone. Disputes go to staff.
- **Tenant isolation** is enforced in the store layer: every read and write
  of tenant-owned rows filters on the tenant, and a user's role must belong
  to their own tenant (a database trigger). Only a Talyon role holding
  `tenants.manage` may name another brand in `X-Tenant`; anyone else gets 403.
  Integration tests cover reads, writes, grants, profiles, roles,
  devices and audit across two brands.
- **Permissions:** every route declares its access in one table
  (`api::routes`), and that declaration is the guard, so a handler cannot
  forget a check. A test enumerates the table. It fails on any route that
  needs no capability and is not on the explicit open list. For every
  capability route, it checks that a customer gets 403 and no token gets
  401. Capabilities are read from the database on every request. See
  *Permissions* for the escalation rules.
- **Tokens:** access tokens are HMAC-signed with `secrets/hub/token.key` and
  last 15 minutes. They carry no role. The user row and the role's
  capabilities are re-read on every request, so a demotion, a disabled user,
  a suspended brand or a sign-out takes effect on the next request. Refresh
  tokens are random, stored only as SHA-256 hashes, rotated on every use,
  and reuse revokes the session.
- **Ingest** needs its own token (`secrets/hub/ingest.token`), not a user's.
- **Native profiles** are encrypted at rest, bound to brand and server,
  served with `Cache-Control: no-store`, only for the caller's own account,
  and never logged.
- **Push**: Web Push endpoints must be on an allowlist (no requests to
  internal services), redirects are not followed, and payloads are
  end-to-end encrypted to the phone. APNs payloads are not end-to-end
  encrypted, so they carry only a one-line summary.
- **Logos** are PNG, JPEG or WebP only, checked by content. SVG is refused
  because it could carry script on this origin.
- **Audit:** every admin and platform change, sign-in, account add, and
  profile fetch is recorded with who did it, under the brand it concerns. No
  audit row holds a secret.
- **Exposure:** loopback bind; the tunnel is the only way in. Rate limits on
  sign-up, sign-in and refresh use the real client address from cloudflared.
- **Secrets** live in `secrets/` (git-ignored) and the database in `data/hub/`
  (git-ignored). Back both up together: the profile key is needed to read
  stored profiles.
- **Personal data:** this is client data under UK GDPR (see
  BACKEND_AND_CRM.md). Retention and subject-access handling are still to be
  written as procedures, and there is no erase endpoint yet. Disabling a
  user ends their access. Deleting a user's row removes their accounts,
  grants, devices and sessions with it (cascade).

## What the owner provides

- A domain on a (free) Cloudflare account, and the one-time tunnel setup above.
- For each brand: its id, name, accent and logo.
- For each brand's iOS app, when there is one: an Apple Developer APNs key
  (.p8) with its key id and team id, and the app's bundle id.
- ntfy installed on this PC, for the Android wake-up path.
- The desk's channel settings, to import the channels.
- The commercial go-ahead to redistribute each provider's signals to each
  brand (see BACKEND_AND_CRM.md). Channels stay switched off until the
  platform enables them.

## The apps

Both apps always talk to the one hub, https://api.talyon.example,
for every brand and client. Nobody types an address.

- **Brand:** each brand in `design/tokens.json` may name its `hubTenant`
  (Talyon is `talyon`; others default to their id). Android reads it as
  `BuildConfig.HUB_TENANT`, iOS from the generated `Tokens.swift`.
- **Hub address:** built in. Android: `BuildConfig.HUB_URL`, the live hub
  unless `GD_HUB_URL` (or `MOBILE_HUB_URL` in harness.env) names a staging
  one at build time. A debug build may override it in Settings › About ›
  Developer; a release build ignores and clears an address an older version
  stored (that signs the install out of the hub once, if it differed). iOS:
  `GDHubURL` in the target's Info.plist. Web: `VITE_HUB_ORIGIN`, else the
  live hub.
- **Sign-in:** name and logo from `GET /v1/tenants/{brand}`; sign-up only when
  the brand's registration is open. The access token lives in memory; the
  refresh token in Keystore-encrypted preferences (Android) or the Keychain
  (iOS). One holder per process refreshes a minute before expiry, single
  flight, so a one-use refresh token is never presented twice; a refused
  refresh ends the session and says so.
- **Accounts:** login, server, broker and mode only; the MT5 password stays on
  the phone. Each account reads as its broker and kind (demo, contest or
  real money). An account's "Use on this phone" fetches `/v1/accounts/{id}/native-profile` and opens
  the native connection form with it, ready for the password.
- **Stream:** Android keeps `/v1/stream` open in the engine's foreground
  service (a third reason for it to run, beside the phone engine and the
  remote watch); iOS while the app is open. Both resume from the highest
  event id seen (a first connect sends no `since` and starts from the
  hello), drop duplicates, back off 1 s to 60 s, and refresh on `reauth`.
  Signals appear in Signals under "From *Brand*" with the desk's card
  layout and a source line, and as a notification on the Signals channel,
  without Place / No thanks: the hub does not place trades.
- **Push:** Android registers with UnifiedPush (`connector` 3.0.10) using the
  VAPID key from `/v1/push/config`, posts the endpoint to `/v1/devices`, and
  on a push fetches `/v1/signals?since=`. iOS registers for APNs when the
  config says the brand's app is set up; without the entitlement it fails
  quietly.
- **Brand admin:** shown only for the capabilities `/v1/me/capabilities`
  returns: Users (role change, channel grants), MT5 accounts (a read-only
  list), Channel access, Audit log, Branding. A 403 shows the hub's reason.

## Browser trading sessions (local implementation, 30 Sep 2026)

Member bearer authentication and the caller's own brand/account are required. Acting on another brand does not grant access to its broker session.

- `POST /v1/trading/connect`: `{account_id, password, transport?}`; transport is `native` (default) or `webterm`. Returns `{connected, account_id, transport}` after verifying the broker login/server. Native mode uses the trusted broker-profile registry. Credentials remain in memory; restart/revocation requires reconnecting.
- `GET /v1/trading/status`: returns the current refresh-family session status.
- `POST /v1/trading/disconnect`: permanently stops this session and cancels its streams. Logout, account removal, user/family revocation, tenant suspension and idle expiry also stop it.
- `/v1/trading/core/*`: explicit method/path allowlist to this session's loopback gd-core. Caller URLs/headers/tokens are not forwarded. The allowed mobile-compatible surface includes orders, reviewed trade management, risk/policy, signals/strategies, history/calendar, broker charts/drawings and pure script/portfolio execution. Ingest, deployment, transport switching and arbitrary paths are rejected. See `src/trading.rs::allowed` for the complete list.

State polling renews the 15-minute idle timer. Passive streams and status reads do not. Real-account acknowledgement uses observed broker mode; every mutation is guarded by the engine and the session's exact owned broker identity. Proxy transport failures return 502; a cancelled or interrupted response does not prove that a dispatched order failed. Clients retain the exact reviewed intent and request ID for receipt checks.

Trading ledgers/settings are separated by brand, user, registered account and broker identity. One browser writer is allowed per broker login/server across families, and an armed session holds the account's lease so a phone cannot arm on it at the same time ([Account lease](#account-lease)). New entitled Hub signals are queued in order into the same signal engine used by mobile; each delivery rechecks entitlement.

## White-label plans and applications

Plans and prices are `[partners]` in the hub's config (pence); with no plans the page and its links are hidden. They are served on the platform's own site only.

- `GET /v1/partners/plans`, `POST /v1/partners/apply` (emails an 8-digit code), `POST /v1/partners/confirm`: public and rate limited. Confirming emails the platform's owners; it creates nothing else. An application keeps the price it was shown.
- Partners (affiliates) sell white-label brands for commission. Joining is free and needs the owner's approval; nothing is earned for recruiting. `POST /v1/affiliates/join|code|confirm` are public and rate limited; `confirm` returns the partner's own statement. A brand enters the partner's code in `introduced_by`, and the rate is frozen in its terms.
- `GET /v1/platform/affiliates` (`tenants.manage`); owner only: `POST .../affiliates/{id}/decide` `{status}`, `.../affiliates/{id}/paid` `{amount}`, `/v1/platform/partners/{id}/payments` `{reference, amount, paid_ms}` and `/v1/platform/payments/{id}/refund`. Only a recorded payment earns commission; a refund takes it back. `referral_percent` is the whole pool for a sale; `referral_override_percent` (0) is the part of it for whoever introduced the seller, one step up only.
- `GET /v1/platform/partners` (`tenants.manage`); `POST .../{id}/approve` `{tenant}`, `POST .../{id}/reject` and `PUT .../{id}/address` `{address}` are for the platform's owner only. Approval creates the brand and its owner login and emails them. The address opens the brand at that host once its DNS record and server route exist (set outside the hub).
- No payment is taken. Retention: docs/DATA_RETENTION.md.
