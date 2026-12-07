# Talyon platform: requirements and status

The single list of what the owner wants, what is done, and what is left.
Updated 6 December 2026. Open work is in [ROADMAP.md](ROADMAP.md); finished plans are in git history; when this
file and an older one disagree, this one wins. How to run, release and deploy
is in [HANDOVER.md](HANDOVER.md).

Status: **Done** (built, tested, merged), **Built** (merged, not yet released
or not yet proven live), **Doing** (in progress), **To do**, **Blocked**
(waiting on the owner or a third party).

## 1. One product

| # | Requirement | Status |
|---|---|---|
| 1.1 | One system for Talyon, Partner Brand and The Talyon: trading, signals, journal, live calls, events, traders, news, CRM | Doing |
| 1.2 | One login per person across app and website | Built (hub accounts) |
| 1.3 | One database: SurrealDB Cloud for everything (hub, journal, events). Phones keep only a local working copy of their own trades | Doing: the store, dual mode, copy, verify and copy-back are built (docs/HANDOVER.md runbook). Live 16 Nov: steps 1-3 done (live hub on schema 36, pointed at `hub_v2`, preflight all ok, round trip p50 150 ms). Waiting on the owner: the hub deploy with the SurrealDB 4 client and the Cloud upgrade to v4, then the copy with the hub stopped (step 5). The dry run (step 4) cannot run in the live image, which is built without the in-memory engine: run it from a full build on a backup copy |
| 1.4 | Everything hosted only on coolify.beingyou.uk (OVH). Cloudflare is DNS and proxy only | Doing |
| 1.5 | White-label brands with resellers to any depth; fees recorded, no payment taken. Public plans and applications at /partners; a brand is created only when the platform owner approves it. Partners (affiliates, /affiliates) are separate: paid only on recorded white-label payments, approved by the owner, nothing for recruiting; the introducer's share is built and off | Built |
| 1.6 | Every feature is a per-brand switch | Built |
| 1.7 | Premium look, our own design (not a copy of any competitor), colourblind-safe, dark first, one-handed | Built (design system, Home); polish continues |
| 1.8 | Plain English everywhere; never name the MT5 transport, terminal or emulator; never name TradingView in the product | Built; keep checking |

## 2. Apps

| # | Requirement | Status |
|---|---|---|
| 2.1 | Native Android app (Talyon and TMT flavours) with everything and no React Native inside | Built (no React Native in it since 3 Oct) |
| 2.2 | A separate React Native Talyon app for comparison | Removed 12 Nov 2026 (owner decision; last present at 03f34d34) |
| 2.3 | iOS app with the same features | To do (source only; needs a Mac to compile and test) |
| 2.4 | Website with everything the app does, plus the CRM and staff tools | Built (Codex: web trading, CRM); to verify and release |
| 2.5 | Home screen with sections: Trades, Signals, Chart, Journal, Market news, Live calls, Traders, Hubs & events | Built |
| 2.6 | Updates install reliably: offer stays until the new version is really installed; downloads resume after a drop | Done 6 Dec 2026 (zstd delta patches, resumable downloads, cached-release fallback and aborted-confirm recovery so backing out of Android's install dialog never drops the update) |
| 2.7 | Tap a trade line on the chart or a trade in the open list to manage it, like MT5 | Done |
| 2.8 | Grouped trades view showing layers and which are active | Done |
| 2.9 | Fast, tick-by-tick prices; other symbols only fetched when needed | Done |
| 2.10 | Connection survives mobile data and long idle (keepalive), like the MT5 app | Done; watch |
| 2.11 | Release builds signed with a real keystore kept safely (both apps are signed with the Android debug key today; losing a real key means no client could upgrade) | Blocked (owner: only when ready to release) |
| 2.12 | A client build never carries the owner's desk address or tokens (`MOBILE_DESK_IP` is read from `harness.env` at build time) | Done 3 Oct: no build carries a desk address unless built with `-PownerDeskPreset`, and then only as the starting text of "Connect a desk". A fresh install starts at "Connect an MT5 account" on the phone engine; the server build sends only `MOBILE_HUB_URL`. `NoBakedDeskTest` |
| 2.13 | Notify when a news release lands, not only mark it on the chart | Built (traced end to end 15 Nov: engine event, durable phone dedup, Settings switch and importance filter; body now says actual, expected and previous. Left: only while the phone engine runs, no hub push; tap opens the app, not the market) |
| 2.14 | Price alerts on all: native, website (iOS source). Create, edit, pause and remove; above, below, crosses, % move in a time window, and BTC order-flow events where the brand has order flow; once or every time with a cooldown, expiry, note, sound; add from the chart and drag the line to move it. One member's alerts everywhere (synced through the hub), evaluated on the device with broker prices and on the hub as a backstop, one notification per trigger, on its own notification channel; a tap opens the chart | Done 6 Dec 2026 (gd-core, gd-hub, Android and Web full end-to-end including https:// webhook delivery on both device engine and hub backstop; iOS source awaits Mac build) |
| 2.15 | App updates: a minimum supported version (a persistent "This version is no longer supported. Update to keep trading." strip, never locking the app) and a staged rollout by percent, set when publishing (`--min-version`, `--rollout`); download checked against size and SHA-256 | Built 16 Nov (unit tests; not yet on a phone) |
| 2.16 | Offline voice input in the assistant when the phone has no speech recogniser (Moonshine via sherpa-onnx, model downloaded from the hub on first use, Wi-Fi only) | Built 16 Nov (model on the hub; needs a real phone check) |

## 3. Trading engine and desk

| # | Requirement | Status |
|---|---|---|
| 3.1 | Stop loss and take profit always at the broker | Done |
| 3.2 | One direction per symbol is a protection the owner can turn on; when on, even Auto offers "close opposite and place" or "skip". Off by default since 3 Oct (see 3.15) | Done |
| 3.3 | Several orders in flight at once; a slow broker confirmation never freezes trading | Done |
| 3.4 | A signal's held-back orders are placed once a slow order confirms; "sent, awaiting broker" wording | Built (desk deployed; app 1.0.42) |
| 3.5 | Strategy trades show under Auto / strategy | Done |
| 3.6 | News calendar (red folder events) on the desk and phone, on the chart optionally | Done |
| 3.7 | Trading from the website with "Log in to your MT5 account". The password opens the session and is never stored | Built (Codex); to verify on demo and release |
| 3.7a | The old broker bridge is retired (no rollback). New installs must default to the native transport, because the web terminal cannot place orders | Done (checked 15 Nov: engine default, app prefs and desk daemon fall back to native; only the find-only production desk uses the web terminal, by design) |
| 3.8 | Test orders only on demo 10000001, 0.01 to 0.02 lots; live 10000002 is read-only | Rule |
| 3.9 | Browser-owned trade execution (WASM provider, verified account book, durable dispatch and recovery). Today the browser WASM readers refuse trading | To do |
| 3.10 | Native transport proven under fault: a disconnect with an order in flight, a multi-hour soak across an FX market open, netting and hedged-margin accounts, other broker builds | Part: an order whose reply is cut passed on 28 Sep (`examples/native_fault_order.rs`: every cut send answered "outcome uncertain", the order there once or not at all, never twice); read-only soak through cuts and a blackhole passed (`examples/native_soak.rs`). To do: the multi-hour soak across the Sunday FX open, scheduled on this PC for 22 Nov 21:00 to 01:00 UTC (task GoldDesk-Soak-20261122, demo, read-only, BTCUSD/EURUSD/XAUUSD/USDX, cuts and a blackhole; a 90 s check on 16 Nov streamed all four including USDX and recovered from a cut). Blocked (owner): netting and hedged-margin accounts and other broker builds need such accounts |
| 3.11 | Strategy positions recorded by ticket as well as by comment (a partial close blanks the comment) | Built (at fill on every transport, native by order ticket, pending orders too; replayed for old fills; the phone's breakeven guard and the daily-loss sum go by ticket/position) |
| 3.12 | The app's "uncertain" banner clears only on real broker evidence, never on elapsed time alone | Done (verified: a receipt, the book or a deal clears it; the chase window, pruning and reconciles without fresh history do not. Since 11 Nov an entry also settles as rejected when, 10 minutes after its send, the complete account book and broker history read after that mark both show nothing with its tag: an entry that never reached the broker had paused every new entry on the account for good. The banner's **Check again** asks at once.) |
| 3.13 | Signal lot sizing: 0.01 lots per 100 account units gives 5+ lots on a 50k account; the owner decides the cap | Blocked (owner) |
| 3.14 | Find why the broker's confirmation time varies (0.35 s one run, 11 to 22 s the next); measure with the phone disarmed. Find why a stream snapshot can arrive up to 5 s late after a close | Doing (native orders now timed per stage in Diagnostics; records read in [BROKER_CONFIRMATION_TIMING.md](BROKER_CONFIRMATION_TIMING.md): the time is the broker's accepted-to-done step. The late snapshot is the phone's 5 s backstop catching a missed stream update; the two candidates are a late broker push, or the snapshot poll waiting on the order lock behind a follow-up order. Still to do: the live measurement on 10000001, which needs the armed strategy on it disarmed (it held a position and a layer order on 16 Nov)) |
| 3.15 | As much as possible is configurable on the phone, and no account protection is on by default (owner, 3 Oct). Every protection is a switch or stepper in Settings, Protections, with one sentence each; see [PROTECTIONS.md](PROTECTIONS.md). Defaults: risk cap off (0), daily loss stop off (0), hedging allowed, signal layers kept, daily target off, news blackout off, quality gate off, auto-cull off. A setting still at an old default moved to off once; a value someone chose stays | Built (gd-core, both apps); app build to verify |
| 3.16 | Never removed or switchable: SL and TP at the broker (3.1); the real-money arming acknowledgement; the stale-price check, which stops entries on a frozen feed because the order would be sized and stopped on a wrong price. Only its threshold moves (quote age 5 to 300 s, default 60 s; snapshot age 1 to 60 s, default 5 s) | Done |
| 3.17 | Local strategies on the phone: risk per trade (% of equity, default 1%, presets 0.5/1/2/5 and custom); "close when the hourly trend turns against the trade" (the desk's `h1_against`, on for BTC by default; exit timing matches the live desk on 248 recorded BTC trades, `scripts/h1_against_parity.py`); which strategy-channel posts are silenced while it runs (only posts tagged "(h1_breakout_v1)" by default, or the whole channel) | Built |
| 3.18 | Trailing stop per trade: on or off, start (+pips or R), distance and step for one open position; overrides general and channel trailing for that position only; stored per ticket in gd-core, survives restarts, cleared when the position closes | Built |
| 3.19 | A brand (owner, or staff with `channels.trailing`) can forbid trailing on a channel (`trailing_allowed`, default true). Phones lock the trailing controls with "<Brand> has turned trailing off for <channel>" and the engine never trails those positions | Built |
| 3.20 | Strategy entry "Moving averages cross" (simple or exponential, fast and slow lengths, buys and/or sells, closed candles only), in live, backtest and research through one signal; Pine import of `ta.crossover`/`ta.crossunder` of two averages; Android and web builders | Built 16 Nov |
| 3.21 | Backtest results per session (Asia, London, New York, overlap; hours-grid blocks; day of week) with "trade only these hours", and different settings per session ("split by session") tested together on one account | Done (rules/backtest_sessions.rs, rules/session_split.rs, `/strategies/:id/split`, `/strategies/:id/group_backtest`, Android and web UIs) |
| 3.22 | Backtests at industry standard, better than TradingView's bar tester: real commission, swap and variable spread; the M1 price path inside each bar; real broker ticks where there are ticks; results in money (sizing, compounding, drawdown %, Sharpe/Sortino/Calmar, MAE/MFE, monthly table, trade list); a data-quality badge on every result; a check against the broker's real fills | Done 6 Dec 2026 (B1–B11 complete: M1 & real-tick replay, daily & trade Sharpe/Sortino, ECN commission defaults, async jobs `/strategies/backtest/jobs`, web tap-to-chart preview, tick_store/record_ticks controls, B8 deal reconciliation & B11 cross-path parity tests) |
| 3.23 | Professional FX strategies on the majors: daily trend (moving averages 50/200, 55-day breakout) with ATR stops; carry only if the broker's swap is fair. Ready-made, on Alert, replay-before-live | Done 22 Nov, verdict no proven edge (backtest-v2 findings). Golden cross and Turtle System 2 tested on the eight majors' daily candles (8.9–30.9 years from demo 10000001) with the broker's real swap, then walk-forward plus deflated Sharpe: 0 of 16 cells passed (−15.4 R and −49.4 R in all), so both stay on Alert with "No proven edge". Carry dropped: the broker keeps 35–76% of the carry on the earning side. Harmonics and the Market Maker Method were rejected 16 Nov: no evidence, not definable |
| 3.24 | Ready-made strategies on every timeframe (M5 to D1 where the idea fits), results per market and timeframe, plus named professional systems (Turtle System 2, golden cross with ATR trail, Connors RSI(2), Bollinger squeeze, opening range, inside bar, EMA 9/21) | Done 6 Dec 2026 (all library timeframes, multi-asset matrix, index dip-buying & H4 trend runners, test date spans shown on cards, `GD_LIBRARY_TICK_STORE` real-tick runner) |

## 4. Signals and channels

| # | Requirement | Status |
|---|---|---|
| 4.1 | Each channel's reader follows its entries, management and exits; 100% on its labelled messages | Keep auditing each reader against its labels (`data/labels`) |
| 4.2 | Backtest every channel tick by tick in pounds: lots 0.01 to 1.00, partials, layers (same or doubling), breakeven and trailing, entry offsets 0/15/30/50 with the stop kept or moved | Done (full-month run, 3 Oct) |
| 4.3 | Pick the steadiest setup per channel; prefer more profitable periods when the money is close; only change a channel if its pick also wins out of sample | Done |
| 4.4 | Apply the picks to the channels they were made for | Dropped (Nov 2026): those channels' provider left; pick again from a new run for current channels |
| 4.5 | Rerun the channels whose readers were fixed | Dropped (Nov 2026): those channels' provider left |
| 4.6 | Phones take a channel's recommended rules from the desk, never its lot sizing | Built (1.0.43) |
| 4.7 | Signals reach a phone only when signed in to the app, and only for channels the person has access to; owners see all | Built (1.0.43 and hub) |
| 4.8 | XY signals delivers nothing since 15 Sep | Closed 22 Nov 2026: it belonged to the departed provider; removed |
| 4.9 | Chart snapshots attached to signal notifications | Built (per-brand switch, off) |
| 4.10 | Before the desk forwards a provider's calls to members, check the commercial terms with each channel owner (central push was chosen; the remedy if contested is to switch it off) | Done 15 Nov 2026 (owner: the providers, e.g. Alpha Forum and Partner Brand, are clients and provide the signals themselves; no third-party terms) |
| 4.11 | Per-brand Telegram bot tokens and groups for brand notices | To do: one bot and group each for Talyon and Partner Brand (owner, 15 Nov); bot tokens to be created |
| 4.12 | Stop copying a channel at a loss: per channel, money or % of balance, counted since set (closed plus open); pauses the channel's new signals and, if chosen, closes its trades through the normal close; "Copy again" resets. Off by default | Built 16 Nov (gd-core and Android; not yet on a phone) |

## 5. Journal and learning from trades

| # | Requirement | Status |
|---|---|---|
| 5.1 | Journal: dashboard, trades, mindset, notes, starting balance per MT5 account, log a trade, screenshots, sharing | Built (hub, Android, web) |
| 5.2 | Tap a trade in Journal or History: the chart opens at that time with entry, stop, target, partials and exit marked | Built (Android, web; stops and targets in History only when the broker stamped them) |
| 5.3 | Replay a trade candle by candle (play, pause, speed, step) with market structure drawn as it forms (swing highs and lows, breaks of structure), using only candles that had happened, to learn from mistakes | Built (Android, web; iOS needs the native call) |
| 5.4 | History summary counts every trade (won, lost, broke even) | Done |
| 5.5 | Mobile Journal screenshot upload | Built 15 Nov (photo picker, downscale to 1600 px JPEG, thumbnails, retry on failure; no offline queue; hub routes already existed) |

## 6. Community

| # | Requirement | Status |
|---|---|---|
| 6.1 | Academy: courses, lessons (read, watch, listen), quizzes, chart exercises, learning path, progress | Removed 2026-11-11 (owner decision; restore from git history) |
| 6.2a | Every brand (and reseller) creates its own training courses for its own customers; members see only their brand's courses; brands can share a course for other brands to offer | Removed 2026-11-11 (owner decision; restore from git history) |
| 6.2 | Academy authoring (CMS) for staff, including video | Removed 2026-11-11 (owner decision; restore from git history) |
| 6.3 | The Talyon stays an education-only brand (signals off); its risk and vulnerability gate is a per-brand switch | Removed 2026-11-11 (owner decision; restore from git history) |
| 6.4 | Live calls with countdown, "Alerts on", reminders a day and 15 minutes before | Built |
| 6.5 | Hubs and events with RSVP, members-only places | Built |
| 6.5a | Events calendar (month, week, agenda) on apps and web; "Book a place · N left" when places are limited, waiting list with automatic move-up when someone cancels, "I'm coming" when unlimited; cancel booking; cut-off; add to phone calendar and a calendar feed; reminders; staff attendee list, check-in and export | Built (hub, web, Android: month/week/list, places and waiting list with move-up, cut-off, .ics and a member feed, reminders a day and 15 minutes before, staff check-in and CSV; 16 Nov) |
| 6.6 | Trader profiles with bio, learning notes, learning path, follow | Built |
| 6.7 | Shared chart markup between people (never trades), copying someone's chart, live chart streaming | Built (per-brand switches, off) |
| 6.8 | Custom chart scripts, shareable and publishable, on web and mobile | Built |
| 6.9 | Anonymised learning towards "a good trader", switchable | Done (opt-in `GET/PUT /v1/me/stats-consent` across Web & Android, anonymised `GET /v1/platform/performance` and `/monitor?anonymize=true`) |
| 6.10 | External SurrealDB acceptance checked live (only local checks so far) | Done 16 Nov: `gd-hub surreal-preflight` in the live hub against SurrealDB Cloud `talyon/hub_v2`: tables, indexes, events, functions, unique refusal, event refusal, interactive transactions (commit, cancel, failure leaves nothing) all ok; round trip p50 150 ms. Under dual mode every write waits that long under the hub's database lock: watch request times at step 6 |

## 7. CRM and operations

| # | Requirement | Status |
|---|---|---|
| 7.1 | Track each user by name and every MT5 account number they log in to | Built |
| 7.2 | Never store a client's MT5 password | Rule |
| 7.3 | IB sync: the owner signs in inside the app's "Sync from Vantage" window, or uploads CSV | Removed 15 Nov 2026 (owner: no longer needed) |
| 7.4 | Automatic IB sync | Removed 15 Nov 2026 (owner: no longer needed) |
| 7.4a | IB account verification, IB lists, channel access "every IB-verified customer" | Removed 15 Nov 2026 (owner: no longer needed); channels are grant-only, an old "ib" channel reads as grant-only |
| 7.5 | Password reset and sign-in emails, sent by our own mail server (off AWS): Stalwart send-only on Coolify (`deploy/mail`), DKIM (Ed25519 + RSA), SPF, DMARC, queue with retries, warm-up rate limits, bounces to a postmaster list; hub `[mail] provider = "smtp"` with `gd-hub mail-check` / `mail-test`. Cutover: `deploy_mail.sh --init-secrets` (DKIM keys), `dns.sh --apply` (DMARC `p=none`), owner sets reverse DNS, deploy, mail-check, switch the hub, check Gmail and Outlook headers, after a week `p=quarantine` and drop SES | Done 4 Oct (hub sends through it; test delivered). Left: owner sets reverse DNS in OVH; after a week `dns.sh --apply --dmarc quarantine --remove-ses` |
| 7.6 | Owner status alerts, speed alerts, nightly backups pulled to the PC | Done |
| 7.7 | Move the academy site from AWS to Coolify | Removed 2026-11-11 (owner decision; restore from git history) |
| 7.8 | Accept SurrealDB Cloud's data processing agreement | Done 15 Nov 2026 (owner accepted; upgrade to SurrealDB 4 agreed the same day) |
| 7.9 | Push the mt5-open submodule commits | Done 4 Oct (master at cf9aa5a) |
| 7.10 | Rotate the hub owner password (retire the first-password file) and the AWS, Cloudflare and Coolify credentials | Blocked on the owner (22 Nov): owner password done, Cloudflare and Coolify tokens revoked. AWS tried again with current rights on 22 Nov: both IAM users (ph-bulwark-deployer, and ph-bulwark-ses-setup, whose key the hub uses for SES) are refused iam:ListAccessKeys and iam:CreateAccessKey. To let them rotate their own keys, the owner attaches this policy to both in the IAM console: `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["iam:ListAccessKeys","iam:CreateAccessKey","iam:UpdateAccessKey","iam:DeleteAccessKey"],"Resource":"arn:aws:iam::670441838424:user/${aws:username}"}]}`. Or rotate both in the console and put the new SES key in secrets/hub/aws-ses.key |
| 7.11 | Retention and subject-access procedures and an erase endpoint for personal data (UK GDPR) | Built ([DATA_RETENTION.md](DATA_RETENTION.md); Download my data and Delete my account on web and Android; owners' subject-access and erase; hourly retention timer; SurrealDB mirror deletes) |

## 8. Releases

| # | Requirement | Status |
|---|---|---|
| 8.1 | Done 4 Oct: release 1.0.43 with the hub update together (sign-out cut-off, resume downloads, sizing, Home, community screens) | To do (after Codex's work is landed and emulator rounds pass) |
| 8.2 | Emulator rounds on both brands before every release; restart stale test processes first | Rule |
| 8.3 | Fix the emulator flake: the History details tap fails about 1 run in 8 (details open below the screen edge); recheck on a release build | To do |

## 9. Order flow (as good as Bookmap, our own design)

| # | Requirement | Status |
|---|---|---|
| 9.1 | Order-flow engine shared by phone and web: liquidity heatmap, volume bubbles, cumulative delta, imbalance, footprint, volume profile, price ladder, large lots, icebergs, absorption, sweeps | Done (`gd-orderflow` compiled into Android JNI, web WASM, and hub; Quiet/Normal/Busy sensitivity wired to engine detectors) |
| 9.2 | BTC from Coinbase, Kraken and Binance public data combined, streamed by the hub, per-brand switch | Built, kept OFF for members. Terms checked 16 Nov (docs/research/2026-11-16-exchange-data-terms.md): Coinbase, Kraken and Binance.US all forbid showing their data, derived analytics included, to paying third parties without written permission, and Binance.US does not serve UK entities. Next: ask Kraken (marketdata@kraken.com) and Coinbase (marketdata@coinbase.com), or license from a vendor (Kaiko, Tardis.dev, CoinAPI) |
| 9.3 | Gold order flow from COMEX GC/MGC futures: members bring their own real-time data subscription (dxFeed first, Databento second); data goes straight from provider to the member's device with their own key, never through the hub; shown on the XAUUSD chart with a live futures-to-spot offset | Doing: owner confirmed 15 Nov, the TradingView way: each member buys their own data access; the app guides them to the exact plan, then key, test, done |
| 9.4 | Same order-flow views on native Android and web | Built (web and native full; the React Native app was removed 12 Nov) |
| 9.5 | Broker depth: the MT5 broker's own book (native protocol) on the order-flow ladder | Built, off (engine endpoint and book rebuild; non-empty books unverified live; no chart asks for it yet) |
