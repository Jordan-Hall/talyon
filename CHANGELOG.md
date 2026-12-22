# Changelog

All notable changes to the `talyon` SDK and applications are documented here.
This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
