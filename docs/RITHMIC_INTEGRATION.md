# Rithmic end-to-end integration

Status: design and vendor-approval gate. This document tracks the work required to turn the existing Rithmic provider entry into a supported provider across Talyon's web and Android clients. It is not a claim that the R|Protocol wire implementation is complete.

## Goals

- Let an individual connect their own Rithmic account to Talyon for live CME futures market data.
- Feed one normalized market-data stream to both charting/manual-trading features and the strategy/order-flow engine.
- Keep Rithmic data optional and independent of the execution broker.
- Preserve Vantage MT5 as the existing CFD execution route.
- Provide a separately selectable Rithmic execution route only after the user has a broker/FCM account and the Rithmic application has been approved for order entry.
- Keep user credentials and licensed market data off Talyon Hub and other Talyon servers for the bring-your-own-subscription path.

## Existing implementation

- `GoldProvider.RITHMIC` and the Android provider chooser already exist.
- `GoldSources.create` currently routes Rithmic to `UnsupportedGoldSource`.
- The web provider registry exposes Rithmic as unavailable pending approval.
- `docs/ORDERFLOW_GOLD.md` records that R|Protocol uses WebSockets and Protocol Buffers and requires vendor approval/conformance.
- The normalized Android `GoldSource` contract already represents snapshots, book diffs, trades with aggressor side, quotes, resets, connection status and resnapshot requests.
- Shared cross-client Rithmic event normalizer (`RithmicNormalizer.kt` on Android, `web/src/orderflow/gold/rithmic.ts` on web) and shared conformance fixtures (`fixtures/rithmic_conformance.json`) verify identical normalization across GC/ES/NQ for snapshots, diffs, level deletes, buy/sell/unknown aggressor handling, trade corrections/cancels, sequence-gap resnapshot requests, out-of-order rejection, and malformed-event guards.
- Independent chart-data vs. strategy-signal toggles (`ExternalFeedToggles` in `GoldPrefs`/`GoldSettings`), explicit futures-to-CFD basis (`FuturesBasis` / `computeFuturesBasis`), and fail-closed strategy guards (`StrategyFeedGuard` / `evaluateStrategyFeedGuard`) are implemented and unit-tested.
- The order-flow engine and chart overlay already consume normalized events. Once vendor schemas arrive, the R|Protocol transport will decode directly into `RithmicEvent` rather than creating a Rithmic-only chart or strategy path.

## Vendor prerequisites — blocking

Do not reverse-engineer or guess R|Protocol message definitions.

Before enabling a live connector, obtain from Rithmic:

1. Written approval to develop and distribute the Talyon client, including the intended individual BYO-account model.
2. The current R|Protocol specification, protobuf schemas/generated definitions, supported WebSocket transport details and versioning policy.
3. Test credentials and a certification/conformance environment covering market data and (if requested) order entry.
4. Confirmation of supported environments (browser WebSocket and Android), authentication requirements, session limits, reconnect rules and symbol/contract lookup.
5. Written confirmation of exchange-data entitlements and whether the intended personal chart display, local analytics and automated strategy consumption are permitted under the user's non-professional classification.
6. If order entry is included, broker/FCM enablement requirements, supported order types, account/position/order event semantics, and certification requirements for order routing.

Until these prerequisites are met, Rithmic must remain visibly unavailable with a clear explanation. Never present a stub as a working connection.

## Architecture

### Shared normalized market data

Implement a Rithmic transport/decoder that adapts official R|Protocol messages into the existing normalized event model:

- connection lifecycle and authentication status;
- contract/symbol lookup and subscription;
- initial book snapshot and incremental price-level updates;
- trades with exchange timestamp, price, quantity and aggressor side when supplied;
- best bid/ask quote updates;
- heartbeat, sequence/gap detection, reset and resnapshot;
- explicit handling for corrections, cancels, unknown aggressor side and malformed/out-of-order messages.

The normalized stream must be consumed by both:

1. chart/manual-trading presentation (futures overlay, quote/last, volume, footprint, CVD and optional DOM); and
2. strategy/order-flow evaluation (the same events and timestamps, not a separately reconstructed feed).

Do not synthesize aggressor side when the provider reports it as unknown. Preserve venue timestamps separately from local receive timestamps.

### Android

- Add a dedicated `RithmicSource` implementing `GoldSource` using the official R|Protocol Android-compatible transport/schema.
- Add the provider's required credential fields only after Rithmic confirms the authentication contract.
- Store credentials through the existing `CredentialVault`; never log credentials or include them in exceptions/analytics.
- Implement cancellation-safe socket lifecycle, bounded buffering, heartbeat, reconnect backoff, gap detection and resnapshot.
- Replace the Rithmic branch in `GoldSources.create` only when the connector passes conformance tests.
- Keep CQG and Barchart unsupported.

### Web

- Implement the browser connector using the official R|Protocol WebSocket transport and protobuf definitions.
- Keep credentials in memory by default; if tab-session persistence is offered, use session-scoped storage only. Never place secrets in localStorage, URLs, logs, telemetry or hub requests.
- Adapt the provider stream to the existing web order-flow store and chart overlay.
- Ensure browser and Android decoders produce equivalent normalized events from the same recorded fixtures.

### Chart and strategy behaviour

- Make the Rithmic feed an optional data source; Vantage MT5 remains usable with Rithmic disconnected.
- Allow the user to enable Rithmic chart data independently from enabling Rithmic-driven strategy signals.
- Support futures roots relevant to the app: GC/MGC (COMEX), NQ/MNQ and ES/MES (CME), with explicit contract-month selection/roll handling and no assumption that futures prices equal XAUUSD/NAS100/US500 CFD prices.
- Display futures price and the live futures-to-CFD basis as separate values/series; do not silently substitute one instrument's price for the other.
- Strategies must declare which feed/symbol they consume and must fail closed when the feed is stale, disconnected, delayed or missing required fields.
- A Rithmic market-data connection must never implicitly enable order routing.

### Optional futures execution

Treat order entry as a separate milestone from market data:

- Add a Rithmic execution adapter only after the user has a supported broker/FCM account and Rithmic has approved Talyon for order routing.
- Map submit, modify, cancel, reject, fill, partial fill, working order, position and account events into Talyon's existing broker abstractions.
- Preserve Vantage MT5 as a separate broker connection. Never route an MT5 CFD order through Rithmic or a futures order through Vantage by inference.
- Require an explicit account and execution-provider selection per order/strategy, with instrument compatibility checks and a visible confirmation path.
- Do not ship live order entry based solely on market-data conformance.

## Security and licensing

- BYO data credentials remain on the member's device/browser and are not sent through Talyon Hub.
- Do not proxy, cache centrally, redistribute, or expose one member's licensed data to another member.
- Keep market-data display and non-display/automated strategy entitlements explicit. A non-professional label alone is not proof that every use is licensed.
- Record provider, dataset, entitlement state and connection status, but never record secrets or raw licensed payloads in telemetry.
- If Rithmic's agreement requires a different credential or data-handling model, stop and revise this design before implementation.

## Test plan

- Protocol unit tests based only on vendor-approved sample messages and protobuf fixtures.
- Authentication success/failure, invalid credentials, entitlement rejection and expired session.
- Initial snapshot, incremental updates, deletes, empty book, duplicate/out-of-order updates and sequence gaps.
- Trade side mapping (buy/sell/unknown), corrections and cancels.
- Quote conversion, price precision, contract mapping and timestamp preservation.
- Heartbeat timeout, reconnect, cancellation, resnapshot and bounded-buffer/backpressure behaviour.
- Secret redaction and proof that no credential or licensed payload reaches hub/server endpoints.
- Cross-client parity tests: Android and web produce identical normalized events for the same fixtures.
- Strategy stale-feed tests: no new automated order when Rithmic is disconnected, stale or missing required fields.
- Vendor conformance tests must pass before the provider is marked available.
- If execution is implemented later: order lifecycle, partial fills, rejects, cancel/replace races, duplicate prevention, reconnect reconciliation and explicit account routing.

## Acceptance criteria

- [ ] Rithmic has written platform/application approval and a documented conformance path.
- [ ] Official R|Protocol schemas and test credentials are available; no guessed wire format is used.
- [ ] Android Rithmic source passes the vendor live market-data conformance suite.
- [ ] Web Rithmic source passes the same vendor live conformance suite.
- [x] Shared Android and web Rithmic normalizers pass identical cross-client normalized fixture parity tests (`fixtures/rithmic_conformance.json`).
- [x] Rithmic can remain disabled without affecting MT5 quotes, positions or execution.
- [x] Chart data and strategy signal use can be toggled independently (`ExternalFeedToggles`).
- [x] Stale/disconnected/mismatched external futures data fails closed for dependent automated signals (`StrategyFeedGuard`).
- [x] User secrets stay off Talyon Hub and are redacted from logs/telemetry.
- [x] Rithmic order entry remains disabled until its separate broker and vendor approval milestone is complete.
