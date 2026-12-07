# Personal data: what we hold, for how long, and why (UK GDPR)

This is the retention policy for the hub (gd-hub) and the stores that copy it.
The code that carries it out is `crates/talyon-hub/src/privacy.rs`. A
change to either one means a change to the other.

The controller for a member's data is the brand they joined. Talyon runs
the platform for each brand and acts as its processor. Each brand's data is
kept apart in every query, export and erasure (`tenant_id` on every row).

## Where the data lives

| Store | What | Notes |
| --- | --- | --- |
| Hub SQLite (`/opt/gd-hub/data/hub.db` on the OVH server) | everything below | the source of truth |
| SurrealDB Cloud (ns `talyon`, db `hub`) | brands, users (email, name, role), registered MT5 login numbers, live calls, events and bookings, trader profiles, channel policy | a copy (`surreal.rs`). Never copied: passwords or their hashes, second-factor secrets, codes, tokens, native profiles, the journal, call and event join links |
| Nightly backups | `hub.db`, the desk ledger and the supervision databases | `/opt/backups` on the server for 14 days; pulled to the owner's PC (`backups\`) for 30 days |
| Desk and phone | the member's own trading records (ledger, signal journal) | on the member's own device or desk, not in the hub |

## What we hold

| Data | Table(s) | Why (lawful basis) | Kept for |
| --- | --- | --- | --- |
| Account: email, name, Telegram and WhatsApp handles, Telegram id, role, status (`users.vantage_user_id` is no longer used; it is blanked on erasure) | `users` | to provide the service (contract) | while the account exists |
| Password hash, second-factor secret, recovery-code hashes | `users`, `recovery_codes` | security (contract) | while the account exists; never exported |
| MT5 login numbers, server and broker. **Never passwords**: the table has no password column, and the API refuses a password field. Old data: the columns `ib_state`, `ib_source`, `ib_note` and `ib_changed_ms` (the account's introducing-broker check) are no longer read or written since 15 Nov 2026; they stay on the row and go with it when the account is removed or erased | `mt5_accounts` | to link the member's broker account (contract) | while the account exists, or until they remove it |
| Sessions (refresh tokens: device label, created, expiry) | `refresh_tokens` | security (contract) | 7 days after expiry; revoked ones 30 days after creation |
| Access tokens for AI tools: the name the member gave, permissions, dates, last use; only a hash of the token | `access_tokens` | access the member asked for (contract) | until deleted, expired (1 year at most), the password changes or the member signs out everywhere |
| Push devices (Web Push endpoint or APNs token) | `devices` | to send alerts (contract) | while the session that registered them is live |
| One-time codes and second-factor challenges | `auth_codes`, `mfa_challenges`, `telegram_links` | security (contract) | 1 day after expiry |
| Partners (affiliates): name, email, website | `affiliates` | to pay commission they earned (contract) | unconfirmed: 7 days; turned down: 90 days after the decision; approved: until the owner closes the account, which blanks them |
| What brands paid and the commission it earned (no personal details) | `brand_payments`, `commissions` | accounts (legal obligation) | kept |
| White-label applications: brand, contact name, email, website, message, introducer, plan and price shown | `partner_applications` | to decide the application and keep the agreed terms (contract) | unconfirmed: 7 days; turned down: 90 days after the decision; approved: while the brand exists, personal details blanked when its owner is erased |
| Channel grants | `grants` | entitlement (contract) | while the account exists |
| A brand's channel names and access mode (not personal data). Old data: a channel may still be stored with access `ib`, removed on 15 Nov 2026; it reads as `grant` | `tenant_channels` | which brands receive which channels | while the brand has the channel |
| Signals history | `events`, `call_outcomes` | the channels' own messages and how each call turned out. Not personal data: no member is named in them | kept |
| Trade journal: trades, notes, mindset, emotions, screenshots, starting balances, shares | `journal_*` | the member's own record (contract); unless opted out via `users.share_anonymized_stats` (`PUT /v1/me/stats-consent`), strictly anonymised aggregates (currency, lots, net P&L — zero PII) are used for platform monitoring & normalised performance reporting | while the account exists; the member deletes entries or opts out at any time |
| Charts, drawings, saved workspaces, shared view snapshots, scripts, follows, copies | `charts`, `markup`, `chart_workspaces`, `shared_chart_views`, `scripts`, `script_*`, `follows`, `chart_copies` | features the member uses (contract) | while the account exists |
| Academy progress, quiz and chart attempts, risk-assessment status and reviews, saved lessons (the Academy was removed on 11 Nov 2026; these tables are kept, unused, until a later clean-up, and export and erase still cover them) | `academy_identities`, `academy_learners`, `academy_learner_facts`, `academy_progress`, `academy_attempts`, `academy_live_facts`, `academy_chart_attempts`, `academy_risk_reviews`, `academy_saved_lessons` | education and the risk gate (contract; the risk gate is also a safeguarding measure) | while the account exists |
| Event bookings, waiting list, check-in; calendar feed (only a hash of its link) | `meetup_rsvps`, `calendar_feeds` | events (contract) | while the account exists |
| Reminder records (which reminder went out for which start time) | `live_reminders`, `meetup_reminders` | so a reminder goes out once | 30 days after the start |
| Live-call alerts setting | `live_alerts` | reminders (contract) | while the account exists |
| Trader profile and learning path | `trader_profiles`, `trader_path` | "Meet the traders" (contract) | while the account exists |
| Unified Training progress, Step 0 Risk & Vulnerability safeguarding assessment, quizzes, interactive drills, certificates, and brand-authored custom courses (`training_cms_courses` is content, not personal data) | `training_states`, `training_cms_courses` | structured education & safeguarding risk gate (contract; vital safeguarding interest) | while the account exists |
| Hub-backed Paper Practice accounts, simulated open positions, and closed paper trade history | `paper_accounts`, `paper_positions`, `paper_trades` | simulated practice accounts & PropGuard training (contract) | while the account exists, or until deleted/reset by the member |
| Price alerts and their firings | `price_alerts`, `price_alert_triggers` | alerts (contract) | alerts while the account exists; firings 90 days |
| Order-flow licence certification (the member's answers on non-professional status) | `orderflow_certifications` | the exchanges' licence terms (legal obligation, contract) | while the account exists |
| Order-flow usage (which month a member received licensed data) | `orderflow_usage` | the exchanges' monthly usage reports (legal obligation) | 24 months |
| Order-flow market data | in memory only (a rolling window, `[orderflow] keep_minutes`) | market data, not personal | never stored on disk |
| Phone logs (engine warnings, order results and refusals, daily target changes, broker link up/down, an hourly snapshot of balance, equity and open positions; the MT5 login and currency, never a password; the member can turn them off in Settings) | `device_logs` | support: finding why a phone did or did not trade (legitimate interest) | 30 days after they arrive (`device_logs.rs`) |
| Account lease (which device is armed on an MT5 account: the MT5 login and server, the device's id and name; never a password) | `account_leases` | one device trades an account at a time (contract) | until the device disarms; a lapsed row goes a day after it lapsed (`account_lease.rs`) |
| Speed samples (order and price timings from the member's phone) | `speed_samples` | service quality (legitimate interest) | 7 days (`speed.rs`) |
| Telegram group membership (Telegram id, group) | `telegram_members` | to take a member out of the brand's groups when they leave (contract) | 30 days after they were taken out |
| Old IB data: the brand's broker client list (login, server, email, name), rebate reports, raw portal captures. The IB features were removed on 15 Nov 2026; nothing reads or writes these tables now, but the rows stay until their period ends, and export, erasure and retention still cover them | `ib_clients`, `ib_rebates`, `ib_rebate_days`, `ib_captures` | the brand's introducing-broker commission (legitimate interest; financial records: legal obligation) | rebates 6 years (HMRC); raw captures 90 days, except the newest two per brand; the client list until a later clean-up drops the table |
| Audit log (who did what, by user id) | `audit` | security and accountability (legitimate interest) | 2 years |

## Retention timer

`Hub::spawn_retention` runs `privacy::run_retention` a minute after the hub
starts and every hour after that. Each run is one transaction and is
idempotent. It deletes:

- refresh tokens 7 days after they expire, and revoked tokens 30 days after
  they were made;
- push devices whose session has no live token left;
- sign-in codes, second-factor challenges and Telegram link codes 1 day
  after they expire;
- price-alert firings after 90 days;
- live-call and event reminder records 30 days after the start they were
  for;
- Telegram memberships 30 days after the bot took the member out;
- raw IB captures after 90 days, always keeping the newest two per brand;
- IB rebate reports after 6 years;
- order-flow usage months older than 24 months;
- audit rows after 2 years.

`speed.rs` already deletes speed samples after 7 days on every report.

## A member's rights

**Download my data** (web: Your account, then Your data; Android: the
brand account screen, then Your data). `GET /v1/me/data` returns one JSON
document holding every row about the member, table by table, including their
journal screenshots and trader avatar as base64. It leaves out secrets that
are ours to check, not data about the person: the password hash, the
second-factor secret, code and token hashes, push keys and endpoints, and the
calendar link hash. For Academy quizzes, risk checks and chart exercises it
holds the member's result as they were shown it. It leaves out the question
presentation and the answer key stored with each grade: those are not data
about the member, and handing them out would let a risk check be passed by
copying. A user may download it 5 times an hour. Each download is
audited as `account.export`, with ids only.

**Delete my account.** `POST /v1/me/delete` needs the member's password and
the word `DELETE`. It erases the account in one transaction, as below. A
brand's last owner cannot delete their own account until they make someone
else an owner.

**Requests made to staff.** An owner (anyone holding `users.manage`) answers
a subject-access request with `GET /v1/admin/users/{id}/data`. They erase a
user of their own brand with `POST /v1/admin/users/{id}/erase` and
`{confirm: "ERASE"}`. Staff cannot act on another brand's users: they get
404. A user whose role is above the caller's is refused. Respond within one
month of the request.

## What erasure does

`privacy::erase` runs in one transaction:

- **Deleted:** MT5 accounts, sessions, push devices, grants, codes, recovery
  codes, challenges, speed samples, Telegram link codes, follows (both
  ways), charts and their drawings and copies, scripts and their versions
  and installs, the whole journal and its shares (both ways), live-call
  alerts, event bookings, the calendar feed, the trader profile and path,
  all Academy learner records (progress, attempts, risk status, reviews,
  saved lessons), the order-flow certification, and price alerts and their
  firings.
- **Event bookings:** a booked place goes to the first member on the waiting
  list, as a cancellation would.
- **Anonymised in place:** the `users` row keeps only its id, brand, role and
  dates. Its email becomes `erased-<id>@erased.invalid`, the name and
  contacts are blanked, the password can never match, the status is
  disabled, and `erased_ms` is set. The row is kept for two reasons. First,
  staff ids appear in immutable Academy authoring receipts, reviews and
  approvals. Second, a reused id would point a new person at the old one's
  history. An erased user cannot sign in, is not listed, and the same email
  can register again as a new person. The row moves to the built-in customer
  role, so the brand can still delete a custom role the user held.
- **Kept for the law, without the person:**
  - IB rebate rows (old data, see above) lose their link to the user (`user_id` is set to 0) but
    keep the amounts and the account number on the broker's statement:
    financial records, 6 years.
  - The brand's old broker client list keeps the login and server but loses
    the email and name (matched by the user's logins or email).
  - Order-flow usage months stay against the anonymous id for the exchange
    reports (24 months).
  - The audit record of the erasure itself, by user id only (2 years).
- **Audit:** existing rows about the user lose any email, name or contact in
  their detail. The erasure itself is audited as `account.erase` with
  `{by, rows}` only.
- **Hosts and creators:** live calls they hosted, and calls and events they
  created, lose the link to them.
- **Telegram:** after the transaction the bot takes them out of the brand's
  groups, and the memberships are forgotten. If Telegram cannot be reached,
  the row (Telegram id only) stays until the next attempt succeeds, then the
  timer removes it.
- **Live connections:** their streams and browser-trading sessions are closed
  at once.

### The SurrealDB copy

The mirror is told about the user, every event they were booked on, and
every call they hosted. For an erased user it deletes the `user` record
(matched by brand and hub id), and with it:

- `uses`, `follows`, `attends`, `provides` and `journal_share_of` edges;
- charts, markup, copies, scripts, script versions and installs;
- journal records, trader profile, saved lessons, price alerts and firings;
- MT5 account records no other user uses.

Live calls and signals keep no reference to them. The same delete is sent
again on every reconcile (every 15 minutes), so an outage during the erasure
leaves no copy behind.

### Backups

Backups are not edited. Erased data leaves them as they age out: 14 days on
the server and 30 days on the PC. A backup is restored only to recover from
a failure. After a restore, the owner applies again every erasure made since
the backup was taken. The `account.erase` rows in the audit log of the
database being replaced list them, by user id. Use
`POST /v1/admin/users/{id}/erase` for each one.

## Not in the hub

A member's own desk or phone keeps its own trading records (the ledger and
signal journal). Those are on the member's device or their own desk, under
their control. Uninstalling the app, or deleting the desk's data folder,
removes them.
