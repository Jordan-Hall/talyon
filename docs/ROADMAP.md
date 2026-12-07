# Platform Master Roadmap (Gold Desk / Talyon / Talyon / TMT)

> Living roadmap consolidating our delivered multi-platform architecture, the approved **Master Best-in-Class Platform Upgrade**, the **Unified Training Platform**, **SEO & Multi-Domain Architecture**, **Pine Script v4/v5/v6**, and every open item from the finished plans (removed 6 Dec 2026; see git history before this date).

---

## Completed & Live in Production

### 1. Multi-Platform Live Trading, Charting & Execution Engine
- [x] **Cross-platform ATM Risk Presets** (`Scalp 0.5%`, `Intraday 1%`, `Prop Safe 0.25%`) + live SSE position updates + drag-to-modify SL/TP directly on charts (`65cc6d0c`).
- [x] **Multi-Chart Layouts & Command Palette**: `1x1`, `2h`, `2v`, `1+2`, `2x2` grid layouts, `Cmd/Ctrl+K` Command Palette, brand-scoped shareable chart snapshots (`/chart?view=<slug>`).
- [x] **Order Flow Suite**: Main-chart Footprint Bid×Ask candles, TPO Market Profile, clickable SuperDOM Ladder, Live Confluence Scanner, and Execution Quality UTC Session Heatmap.
- [x] **Full Pine Script v4/v5/v6 Engine & Multi-Script Cloud Sync** (`5c86ec33`, `0a9f9df4`): `Entry::Pine` live strategies in `gd-core`, GPU overlays + automatic lower oscillator panes (`overlay=false`) across Rust Desktop FFI (`gd-chart-gpu` / `gd-desktop-ffi`), Web, Android, and iOS, plus ON/OFF toggles synced via `/v1/me/chart-workspace`.
- [x] **Multi-Broker Connectivity**: MT5 native/webterm, FIX 4.4, and cTrader Open API onboarding and profiles.
- [x] **Anonymised Platform Monitoring & Opt-Out Privacy**: Default-anonymised `/monitor` (`?anonymize=true`), strictly anonymised opt-in `GET /v1/platform/performance` with raw per-currency totals + USD & equal-weight `0.10` / `1.00` lot normalisation, `/terms` disclosure, and 1-click `GET/PUT /v1/me/stats-consent` toggle across Web & Android.

### 2. Multi-Domain Web & Max SEO Architecture
- [x] **Dedicated Brand Subdomains**:
  - `talyon.example` — Public SEO-optimised landing page (`Organization`, `WebSite`, `SoftwareApplication`, `Course`, `FAQPage` JSON-LD `@graph`, 1200×630 `og-cover.png`, dynamic `seo.ts`, host-aware `robots.txt` & `sitemap.xml`).
  - `live.talyon.example` — Live Trading Terminal & Member Workspace (`noindex` for private terminal routes).
  - `training.talyon.example` — Unified Training Platform & Free Public SEO Calculators (`index, follow` with full XML sitemap for all 9 tracks + `/training/tools`).
  - `monitoring.talyon.example` — Super-Admin Platform Monitoring & Anonymised Performance Analytics.

### 3. Unified Training Platform (Web + `training.*` + Native Android `talyon` & `tmt`)
- [x] **Phase 1 — Hub Engine & UK GDPR**: Migration 45 (`training_states`, `training_cms_courses`), mandatory Step 0 `"Should You Be Trading?"` Risk & Vulnerability safeguarding engine, 9 canonical curriculum tracks, server-graded quizzes, Journal-Driven Personalised Coach (`GET /v1/training/coach`), UK GDPR export/erasure (`privacy.rs` + `DATA_RETENTION.md`), and Staff CMS / Safeguarding Hold review APIs.
- [x] **Phase 2 — Web Training Hub & Public SEO Tools (`/training`, `/training/tools`)**: Step 0 Safeguarding Gate with UK support resources (StepChange, Citizens Advice, National Debtline, Mind), 9-Track learning path with Read + Web Speech API Listen Mode, Position Size Calculator, seeded Monte Carlo Risk-of-Ruin Simulator, R-Multiple & Expectancy Calculator, and Live Gold/Forex Session Clock — zero inline `style={{` (strict CSP compliant).
- [x] **Phase 3 — Interactive Chart Drills, Bar-by-Bar Replay & Pine Lab**: Embedded `UnifiedChart` Mark-the-Chart structure grading, zero-lookahead Bar-by-Bar Replay Simulator ("Play the Trade") with ATM presets & Readiness Certificate graduation, plus guided Pine Script v6 Track 08 lab.
- [x] **Phase 4 — Journal-Driven Personalised Coach**: Real closed-trade analysis surfacing losing UTC hours, early TP exits (`< 48%` target capture), and revenge-loss clusters within 15 minutes with 1-click jump to prescribed tracks/drills.
- [x] **Phase 5 — Native Android Training (`talyon` + `tmt`)**: Native Compose Training screen with Step 0 Safeguarding Gate, 9-track syllabus, lesson reader + Android `TextToSpeech` Listen Mode, server-graded quizzes, native Position Sizer & Risk-of-Ruin calculator, and Personalised Coach card.
- [x] **Phase 6 — Staff Course CMS & Safeguarding Review Queue in `/crm`**: No-code brand course/lesson editor and Safeguarding Hold review/clear panel directly inside Brand Admin (`/crm`).

---

## Ongoing Platform & Trading Engine Roadmap

Carried forward from the platform review and takeover plans:

### Priority A — Money Safety & Execution Resilience
- [x] **S1 Cross-Device Arm Lease (`gd-hub` + `gd-core`)**: Hub lease per `login@server` taken on arm, renewed by heartbeat, shown across devices.
- [x] **S2 Protective Command Lane (`gd-core/src/engine.rs`)**: Dedicated `protective_lock` lane so closes, stop moves, and cancellations never queue behind a slow entry send.
- [x] **S3–S5 Ledger Durability & Auth Token Hardening**: Persisted strategy alerts/layer risk, ledger write warnings, constant-time token compare.
- [x] **S7 Account-Level Correlated Exposure Cap (`gd-core/src/rules/correlated_risk.rs` + `settings.rs` + `engine.rs`)**: Groups correlated markets (`usd_inverse_metals_fx`, `us_equity_indices`, `crypto_majors`, `energy`, `jpy_crosses`) and enforces `correlated_exposure_cap_pct` across open positions & pending orders.
- [x] **Auto-Pause Regime Guard & Strategy Building Blocks (`gd-core/src/rules/strategy.rs` + `regime_guard.rs`)**: Consecutive-loss / rolling-R auto-pause, volatility-regime rolling ATR percentile filter (`min_atr_percentile` / `max_atr_percentile`), drawdown-scaled risk throttle (`drawdown_throttle_r` / `drawdown_throttle_mult`), and per-strategy news-pause flag (`pause_on_news`).
- [ ] **External/Manual — Live Broker Demo Re-Adoption Check**: Place one 0.01 strategy order on a live broker demo terminal, restart the engine, and confirm comment re-adoption (`st:<id>#<hash> <name>`).

### Priority B — Quantitative Backtesting & Strategy Research Integrity
- [x] **B1–B2 Signal Replay Costs & Late-Edit Filtering (`gd-core/src/signals/replay.rs`)**: Configurable execution delay (`delay_secs`), round-trip commission per lot (`commission_per_lot_per_side`), and default late-edit drop (`drop_edited_after_secs`).
- [x] **B4 + B9 + B10 Embargoed Walk-Forward, Block-Bootstrap Drawdown & Shuffled-Null Deflated Sharpe (`gd-core/src/rules/library_walkforward.rs`)**: `split_embargoed`, circular `block_bootstrap_p95_drawdown`, sign-shuffled `shuffled_null_sharpe_sd`, and `judge_with_null`.
- [x] **B5–B8 Spread-Adjusted Sell Exits, Next-Open Fills & Per-Timestamp DST (`gd-core/src/rules/dst.rs` + `strategy.rs`)**: Calendar-exact US & UK/EU DST offsets (`BrokerZone::NewYorkServer`, `London`, `NewYorkLocal`, `EuropeCentral`) applied per candle & swap rollover, bid+spread sell exits, next-bar-open fills, and real-tick `TickSource` support.
- [x] **Multi-Asset Historical Tick Archive (B3)**: Backfilled **702 `GDTK` v1 binary day files** across all **16 core markets** (`XAUUSD`, `XAGUSD`, `EURUSD`, `GBPUSD`, `USDJPY`, `GBPJPY`, `AUDUSD`, `USDCAD`, `EURJPY`, `US30`, `NAS100`, `SPX500`, `GER40`, `USOIL`, `BTCUSD`, `ETHUSD`) directly into live OVH `gd-desk` `/desk/data/ticks` via [import_historical_ticks.py](../tools/import_historical_ticks.py).

### Priority C — Infrastructure, Multi-Account Paper Desk & Native Desktop Parity
- [x] **Hub-Backed Multi-Account Paper Practice Accounts + Free Anonymous Demo & Live Tick-by-Tick SSE (`gd-hub/src/paper.rs`, `signal.rs`, `hub.rs`, Migration 46, Web `/paper`, Native Android `PaperTradingScreen`)**: Up to 10 practice & Prop-Challenge accounts (`USD`/`GBP`/`EUR`, custom leverage `1:1–1:2000`, editable balance, margin enforcement, daily/max DD & profit targets), **100% Anonymous Built-In Demo Mode** (zero sign-up, zero broker KYC) + 24/7 server-side SL/TP executor for signed-in accounts, powered by free live tick-by-tick SSE (`/v1/public/market/ticks`) across all 15 markets (MT5 broker feed + millisecond Coinbase WS + concurrent public spot).
- [x] **All-Markets Tick Recording & Multi-Market Historical Tick Importer (`gd-core/src/settings.rs`, `tools/import_historical_ticks.py`)**: Default `watch_symbols` expanded to all 15 multi-asset markets and automated `GDTK` v1 binary day-file importer across all 16 core markets (Metals, FX, Indices, Oil, Crypto).
- [x] **Hub SQLite WAL Concurrency Tuning (`gd-hub/src/db.rs`)**: `WAL`, `synchronous = NORMAL`, 16 MB page cache, in-memory temp store, and 10 s busy timeout.
- [x] **Native Desktop (WinUI 3 / SwiftUI / GTK4) Training Parity & Self-Hosted Distribution (`gd-desktop-ffi`, `gd-hub /pkg/*path`, `deploy/linux`, `deploy/desktop`)**: Exported training FFI across Windows/macOS/Linux and published live self-hosted packages at `https://api.talyon.example/pkg/` — GPG-signed **Linux** (`APT`, `RPM/DNF/Zypper`, `Arch Pacman`, `AppImage`, `install.sh`), **Windows** (`install.ps1`, `.zip`, Winget manifest), and **macOS** (`install-macos.sh`, `.app.zip`, Homebrew formula).
- [x] **Public `Talyon` (`tfg`) Brand Across Web, Android & iOS (`design/tokens.json`, `android/shared/src/tfg`, `ios/project.yml`, `deploy/ios/testflight_tfg.sh`)**: Signal-free public brand under `talyon` with live signed Android APK (`/v1/app/tfg/latest.json`), mobile-first dual-system landing page + bottom app tab bar, and XcodeGen `Talyon` (`com.golddesk.mobile.tfg`) iOS target + TestFlight script.
- [x] **Cloudflare DNS Cutover & Edge Rules (`deploy/hub/dns_platform.sh`)**: `talyon.example`, `www` (canonical 301 → apex), `training.talyon.example`, and `monitoring.talyon.example` live on OVH `203.0.113.10` (Proxied) with SSE cache bypass and 30-day immutable `/assets/*` CDN caching.

### Priority D — 6 Dec 2026 Full Roadmap & Plan Completion Pass
- [x] **Android Update Confirmation Recovery (`UpdateInstaller.kt`, `EngineAlerts.kt`, `Updater.kt`, `DeskApp.kt`)**: Backing out of Android's install dialog or resuming offline keeps the downloaded APK, posts `"Update not installed yet"`, resets any dismissed banner, and falls back to `cachedOffer()` so an update is never silently dropped.
- [x] **Price-Alert Webhooks End-to-End (`gd-core`, `gd-hub`, Android, Web)**: Validated `https://` `webhook_url` on `AlertRule`, posted off the tick path by both the device engine and hub backstop, editable under "More options" on Android and Web.
- [x] **Pinned Channel Rules Stage 2 (`gd-core/src/signals/mod.rs`, `HubPinned.kt`, `SettingsJson.kt`, `HubRuntime.kt`)**: `pinned_rules` laid under member `source_rules` and over channel defaults in `ChannelConfig::for_source`, synced from hub channels without ever changing `mode`, `risk_pct`, or `lots_per_100`.
- [x] **Auto-Cull −5R Drawdown Trigger (`gd-core/src/signals/standing.rs`, `scorecard.rs`)**: `max_drawdown_r` (default `5.0`) holds a losing channel even before 10 closed trades (off by default).
- [x] **Recommended Safety Set at Setup (`FirstRun.kt`)**: Optional, declinable "Recommended safety" card during onboarding (2% daily loss stop + auto-cull, off unless accepted).
- [x] **Web Arming Lease Check (`web/src/pages/trading.tsx`)**: Pre-arm `GET /v1/me/account-lease` check showing if another device holds the lease and warning-but-allowing if the hub is unreachable.
- [x] **Backtest v2 Completion (`backtest_money.rs`, `backtest_costs.rs`, `backtest_parity.rs`, `api.rs`, `signals/replay.rs`, `gd-config-fit.rs`, `gd-library.rs`, `SettingsScreen.kt`, `backtest-result.tsx`)**: Calendar-day `daily_sharpe` / `daily_sortino`, raw/ECN commission helper, B3 bootstrap 95% CI on signal replays, B4 embargoed R-based channel fit reporting `trials_tried`, B5 `GD_LIBRARY_TICK_STORE` real-tick runner, B8 broker deal reconciliation, B9 async `/strategies/backtest/jobs` with progress + web tap-to-chart trade preview, B11 candle/M1/tick parity tests, verdict test date spans on library cards, and `tick_store` / `record_ticks` controls in Android settings.
- [x] **Multi-Symbol SMT Divergence Replay & Multi-Asset Data (`research/smt.rs`, `import_historical_ticks.py`, `tools/fetch_macro_cot.py`)**: Multi-symbol SMT divergence research engine, `SOLUSD`/`XRPUSD` Binance tick import support, and public-domain FRED rates + CFTC COT positioning fetcher.
- [x] **UX Audit Items 1, 2, 3, 5, 12, 13 & Platform Polish**: Single canonical Account/MT5 connections home (`DeskApp.kt`), direct saved-account switching without re-asking for passwords (`ConnectionsPanel.kt`), unified single Home loss-limit card & consistent Protections wording (`HomeScreen.kt`), mixed-currency guard preventing cross-currency summing in hub journal summary (`gd-hub/src/journal.rs`), shared cross-platform chart axis fixture (`fixtures/chart_axis_cases.json`) verified on Android, Web & Rust, saved-view desktop monitor window positions (`workspace.ts`), bounded SQLite WAL `ReadPool` (`gd-hub/src/db.rs`), unit tests gated inside `deploy/android/build.sh`, retired Python `src/` / tracked APKs removed, and `docs/REQUIREMENTS.md` updated.

## Open items (6 Dec 2026 — external / owner-only or separate-machine work)

### Needs the owner or a third party
- Demo re-adoption check on 10000001 (one 0.01 strategy order, restart, confirm `st:<id>#<hash>` adoption).
- Rotate the Coolify and Cloudflare tokens; AWS rotation.
- Exchange/CME data terms (real order flow needs a paid CME feed); a licensed news calendar with actual figures.
- iOS build and parity on a Mac; SES versus self-hosted mail cutover (reverse DNS); Telegram and app signing (parked).
- On-screen checks on a real phone for the redesign screens.
- SurrealDB Cloud live cutover (steps 4–6 in `docs/HANDOVER.md`, requires stopping the live hub).

### Long-running offline research / multi-platform native desktop backlog
- Run overnight tick replays in `reports/ict-od/run.sh` (SPX500/GER40 opening drive & Silver Bullet, ~1.7 h per symbol) and re-run Dukascopy markets matrix once full multi-year Dukascopy hours finish downloading.
- Full native desktop (WinUI 3 / SwiftUI / GTK4) screen-by-screen UI parity beyond the core chart/order-ticket/training FFI.
- Multi-account background trade alerts / widgets / device reports for non-focused phone engines.
