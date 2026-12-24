# Changelog

All notable changes to the `talyon` SDK and applications are documented here.
This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0](https://github.com/Jordan-Hall/talyon/compare/v0.1.1...v0.2.0) - 2026-12-24

### Added

- *(orderflow)* tick footprint for ETH, SOL and XRP from the public exchange feeds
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

- *(core,android)* review follow-ups to the background CPU work

### Other

- *(orderflow)* read exchange messages without building a JSON tree
- cargo fmt
- *(orderflow)* time what one backlog reader costs
- Merge remote-tracking branch 'origin/master' into hub-speed
- *(hub,web)* the order-flow backlog compressed over SSE for clients that ask
- *(hub,web)* gzip large replies and put the site answer in the page
- *(hub)* keep order-flow history packed, and count what it really uses
- *(orderflow)* look at a wall again only when its surroundings change
- *(core,android)* cut background CPU and stop widget job churn (ANR fix)

### Added
- Native MT5 can connect to brokers nobody has uploaded a profile for: servers
  and access points come from MetaQuotes' public directory.
- Broker and server search on the web, Android, iOS and Windows
  (`GET /v1/mt5/servers`), in place of a fixed list of one broker's servers.

### Changed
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
