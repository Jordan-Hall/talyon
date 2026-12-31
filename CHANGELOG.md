# Changelog

All notable changes to the `talyon` SDK and applications are documented here.
This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/Jordan-Hall/talyon/compare/v0.1.1...v0.2.0) - 2026-12-30

### Added

- *(ai,sdk,bench)* restore full AI stack + TradeBench v1.3, add Dory-Learner Dual-Loop, and publish all SDK crates including talyon-ai
- *(ai)* Nexus v6 SIMD, Nexus-MoE Router, TradeLM v5 INT8 BPE, FRED/BYOK providers, TradeBench & verified edge models
- *(orderflow)* tick footprint for ETH, SOL and XRP from the public exchange feeds
- *(orders)* fills of waiting orders, stops and targets are kept on the device
- *(ask-ai)* add causal multi-timeframe Buy & Sell estimates and fix natural voice intent routing
- the hour currency spreads jump, on the ticket and in Ask AI
- one more question before an unusually large order
- *(risk)* the likely range and stop warnings in every app but iOS
- *(risk)* where price is likely to end up, and plain warnings beside a stop
- *(ai)* v9.2 intraday makes no call, and each market model only on its own candles
- *(ai)* ship Talyon v8 (TradeLM v8 + 10-market OOS + Causal MoE), /benchmarks & AI Desk UI/UX redesign
- *(ai)* split talyon-ai crate, distill Nexus-Nano, TradeLM v6, 5 non-decision models, open GGUF/Safetensors export & TradeBench v1/v2
- *(ai,core)* integrate Nexus v6/MoE/TradeLM v5 across Web, Mobile & Core and rename gd_core -> talyon_core
- *(library)* drop 12 more setups that lost on older years
- *(library)* stop offering setups that lost on years they were never picked on
- *(protections)* a most-per-trade risk limit as a share of the account
- *(mt5)* native MT5 for any broker, with broker and server search
- *(market-info)* what a company earns, beside its chart
- *(core)* size volatility-targeted entries from a learned forecast
- *(core)* size and guard entries from the last half hour of ticks
- *(core)* the global model's gate honours year-by-year walk-forward folds
- *(core)* a market model that fails unseen data falls back to the global model
- *(training)* walk-forward retraining and a headless Kaggle pipeline
- *(core)* evidence gate — AI desk models and rules must pass unseen data to call trades
- *(ai,core,hub,web,mobile)* per-market 7-TF AI models, structure exits, deterministic code blueprint & Discipline Desk

### Fixed

- *(ci,apps)* fix cargo-deny, rustfmt, live_research test, gradlew +x, and iOS/macOS Swift checks
- no app and no practice account changes a size by itself
- *(guardian,ai)* limits that match the firm's rules, and an AI that says what it could not read
- *(orders)* an unknown fill price is not recorded as a perfect fill
- *(risk)* loss rules know what was lost before the engine was running
- *(ai)* no made-up risk or account in a size answer
- remove the FRED reader
- *(ai)* withdraw the two models trained on FRED data, and three helpers fed made-up inputs
- *(risk)* no range that a sudden move has overtaken, and the app always carries the files it was built from
- *(ai)* plainer answers about a trade, a size and where to enter
- *(ai)* the AI exit leaves real trades alone without evidence and its own candles
- *(ai)* no rule or model calls a trade until its recorded evidence passes one test
- *(ai)* hub waits on old prices, news and limits, and no model gets another's inputs
- *(desktop)* share limits between devices, and results Linux never showed
- *(replay)* a closing rule exits after its candle, not at its open time
- *(replay)* a stretch too short to trade is not a full trade list; name the two second-market checks
- real app in the Linux packages, plain permission names, one broker warning a minute
- *(signals)* a message heard late never undoes a newer one
- *(signals)* read traders' real wording, survive restarts, and keep Telegram connected
- *(signals)* give each phone channel its trader reader, and show a plan's real risk
- *(core,android)* review follow-ups to the background CPU work

### Other

- say MIT + NO CLAUDE (MITNC-1.0) everywhere LICENSE applies
- Merge the app redesign, master and the signal fixes into the new site
- snapshot
- call Talyon source available, and say why
- Merge branch 't3/integrate-nexus-v6-app' into master (Nexus v6/MoE/TradeLM v5 + talyon_core rename)
- *(orderflow)* read exchange messages without building a JSON tree
- cargo fmt
- *(orderflow)* time what one backlog reader costs
- Merge remote-tracking branch 'origin/master' into hub-speed
- *(hub,web)* the order-flow backlog compressed over SSE for clients that ask
- *(hub,web)* gzip large replies and put the site answer in the page
- *(hub)* keep order-flow history packed, and count what it really uses
- *(orderflow)* look at a wall again only when its surroundings change
- AI track record and limits in money
- percentage rules: a percentage is unchanged by money paid in or out, and counts on the new money from then on
- Merge adviser: a size worked out from the account's own figures, and saved rules checked before a trade
- orders in parts: a refusal is said in plain words, and the buttons come after what is missing
- orders in parts: what is missing after a restart is said, and waits for one press
- day start: deposits and credit are not profit, trades held over midnight count from the broker's price then
- money in the account's own currency; handover for the apps
- app figures and labelled boxes, no language model; a saved rule that could not be checked is never called kept
- a reply that repeats pasted text is refused
- the side is the person's word; every typed answer starts with what was read
- code reads plain messages first, one tap to confirm an unsure reading
- the form leaves out what was not said and uses people's words
- fix the loss-room test, which did not compile in d9a6184; 9 of 9 now pass
- loss room names its limit; tested against the real floor after gains, losses, open trades and a trailing peak
- every typed figure is used once and none is left over; whole-clause check for anything let through
- today's profit counts as loss room; spoken prices end where the next number starts
- code decides with ask, the rulebook, sizing and propguard; a model reads and explains; its words are checked before they show
- Integrate Talyon AI v9.2 (Nexus v9.2 Standalone Edge, Non-Decision AI Suite, TradeLM v9.2) across Core, WASM, Web, Android, and iOS
- Merge branch 'master' into t3/hft-trading-model-research
- Merge commit 'refs/keep/joined' into feat/ai-record-and-prop-limits
- cargo fmt
- master, the strategy library checked on older years
- *(replay)* decide on the latest candles only, as the live engine does
- Join the redesign, master and the signals fixes
- *(core,android)* cut background CPU and stop widget job churn (ANR fix)

### Added
- Native MT5 can connect to brokers nobody has uploaded a profile for: servers
  and access points come from MetaQuotes' public directory.
- Broker and server search on the web, Android, iOS and Windows
  (`GET /v1/mt5/servers`), in place of a fixed list of one broker's servers.

### Changed
- Relicensed from MIT to MIT + NO CLAUDE (MITNC-1.0). Versions already published
  under MIT keep that licence.
- New public pages: home, training, apps, white label, commission and sign-in.
- Native MT5 accepts any supported broker server build, not only the build a
  profile was made for (`vendor/broker-wire-codec`).
- Access points are tried side by side and the fastest is used.
- The account screens on the web, Android, iOS and Windows offer native MT5 only. An
  Android account already saved with the web terminal keeps it until re-added.

### Fixed
- A brand uses only its own native profiles, never another brand's.
- A refused password is no longer repeated on every access point, which could
  lock the account, and login errors say what went wrong.

## [0.1.0] - 2026-12-07

### Added
- Initial public MIT release of the `talyon` multi-asset Rust trading SDK (14
  public crates built on `broker-wire 1.0`) and cross-platform apps (Android,
  iOS, Windows, macOS, Linux, Web, and Hub).
- Brand-pack overlay contract (`brands/brand-pack.schema.json`) and multi-brand
  CI/CD workflow for building neutral Talyon and external white-label brands
  with brand-aware signal channels without storing private data in source
  control.
