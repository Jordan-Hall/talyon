# Backend, client portal and staff CRM

Status: **identity, entitlement and signal push are built as gd-hub**
(2026-09-26, multi-tenant, see HUB.md). IB reporting and the client portal's
performance views are not. Written 2026-09-21 from the owner's brief. This is
a new subsystem, not a change to the desk, and it carries obligations the
trading code does not.

## What was asked for

- A **backend** so users authenticate outside the app and see their own results.
- A **staff CRM**, later: users with a uid, a Telegram name, and their IB link.
- **Performance reporting per client**, sourced from Vantage's IB reporting, so
  the desk can see how people are trading.
- The ability to **remove someone from the signals** on that basis.
- Explicitly: **never hold a client's MetaTrader login details.**

## The constraint that shapes everything

"We don't want to know their MetaTrader login details" is the right instinct and
it is achievable. An Introducing Broker already receives reporting on the
accounts under its IB code -- volume, lots, deposits, P&L -- without ever
holding a client password. So the architecture is:

    client's MT5 password  ->  never touched, never stored, never asked for
    client performance     ->  from the IB reporting feed, keyed on account id

That single rule removes almost all of the custodial risk from this project. It
also means the portal can never place or manage a trade for a client, which is
a feature: it stays a reporting and entitlement system, not a money-moving one.

## Open question: how the IB data arrives

The brief says "scrape the Vantage IB page". Before building that, ask Vantage
for the **official IB reporting feed** -- most brokers give IBs a CSV export or
an API, and several expose a partner endpoint on request. Reasons to prefer it:

- A scraper breaks every time they touch the page, silently, and the failure
  mode is stale numbers that look current.
- Automated scraping is usually contrary to a broker portal's terms, and this
  is the firm's own commercial relationship to protect.
- The data is other people's financial information, so provenance matters if
  anyone ever asks where it came from.

If no feed exists, a scraper is a legitimate stopgap, but treat it as one:
isolate it behind the same interface the real feed would use, so swapping it
later is a one-file change, and alert loudly when its shape changes rather than
publishing whatever it managed to parse.

## Obligations, because this holds other people's data

The desk today holds only the owner's own data. The moment client records exist
this becomes personal data under UK GDPR, and the firm is the controller:

- A lawful basis for holding it, and a privacy notice telling clients it exists.
- Retention: how long results are kept after someone leaves.
- Access control: staff see what their role needs, not everything.
- Security: encryption at rest, no credentials in the database, audited access.
- Subject access and deletion: a client can ask for their data or its removal.

None of this is exotic, but it is cheaper designed in than retrofitted, and it
is the reason this belongs in its own service rather than bolted to the desk.

## Shape, when it is built

Three pieces, in this order, each useful alone:

1. **Identity.** Sign in with Telegram -- the audience is already there, it ties
   a person to the handle the signals go to, and it means no password to store.
   A user record is: uid, Telegram id and handle, IB account id(s), status.
2. **Client portal.** One person, their own numbers, nothing else. Read-only.
3. **Staff CRM.** The list, the per-client performance, and the entitlement
   switch that adds or removes someone from a signal channel.

Entitlement is the part that actually changes behaviour, so it should be the
thing the CRM is built around: every other view is reporting.

## What this is not

Not part of gd-core. The desk is a single-owner trading engine with a hard rule
that one engine holds one lease on one account; multi-tenant client data has no
business inside it. The portal reads from its own store and talks to the desk,
if at all, over the same HTTP API the app uses.

## Decisions needed before any of it starts

1. Does Vantage offer an IB reporting feed or export? (Ask them; it decides the
   whole ingestion design.)
2. Where does it run -- the always-on machine, or hosting? A client portal is
   internet-facing, which the desk deliberately is not.
3. Who are the staff, and what may each role see?
4. Is "remove them from signals" a change in our distribution, or a request to
   the channel owner? That determines whether we control delivery at all.

## Telegram: decided 2026-09-22 — per client first, central later

The owner's call: **each client signs into their own Telegram** (TDLib on the
phone, reading channels they are themselves a member of), and a **central relay
comes later** as a second path.

Per-client first is also the safer order. It needs no redistribution of a
provider's paid signals, because every client reads the channel they pay for.
The central relay, when it arrives, is the one that needs the commercial
conversation -- check the agreement with the channel owners before the desk
starts forwarding their calls to anybody.

Blocked on the owner for: a Telegram `api_id`/`api_hash` (neither is in
`harness.env`, and the desk currently reports `authorization: stopped`), and a
reviewed TDLib build for arm64 -- the Android build deliberately refuses to
bundle one without `-PtdlibJniDir` pointing at a reviewed binary. Until then no
build can read Telegram on the phone at all; only a desk with TDLib can.

## 2026-09-22, revised: CRM first, central push, and it gates access

The owner changed the shape. Superseding the "per client first" note above:

- **Build the CRM first.** Vantage/IB integration comes later; do not wait on it.
- **Only CRM users may use the app.** Membership is the gate, not just a record.
- **We push Telegram to them.** The desk reads the channels once, centrally, and
  pushes signals to CRM users -- rather than each client signing into their own
  Telegram. Per-client stays possible later.
- **They sit under our IB.**
- **The CRM itself is admin-only** inside the app.

What this changes technically: no TDLib on client phones for the signal path.
A client build needs no Telegram at all -- it authenticates to the backend and
receives pushed signals. That removes the biggest blocker from a client build
(no reviewed arm64 TDLib needed) and moves the Telegram dependency onto the one
machine we control, which already has it.

**The one thing to settle before this ships:** central push means we are
redistributing a signal provider's calls to our users. That is a commercial
question with the signal providers being read, not a technical one. It was
flagged twice and the owner has chosen central; worth having the conversation
before the first client receives a forwarded signal, because the remedy if it
is contested is to turn the feature off after people are relying on it.

Order of work when it starts:
1. Identity and membership -- a user is a record with an id, a Telegram handle,
   an IB account id and a status; no account, no app.
2. Push -- the desk publishes signals to members; the app subscribes.
3. Admin CRM -- the list, and the switch that adds or removes someone.
4. Vantage IB reporting -- later, as originally scoped.
