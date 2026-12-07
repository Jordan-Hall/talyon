# React Native mobile architecture

> **Removed 12 November 2026.** The React Native app (`mobile/rn`, `android/rnapp`) was deleted from the repository; the native app is the only one built now. This file is kept as history. The app was last present at commit 03f34d34.

3 October, later: on Android the React Native app is its own app, "Talyon
RN" (`com.golddesk.mobile.rn`, Gradle module `android/rnapp`), installable
beside the native app, which no longer contains React Native. The host
(`DeskHostModule` and the `rn/` package) moved to `android/rnapp`. See
[RN_VS_NATIVE.md](../RN_VS_NATIVE.md) for the build structure and a
feature-by-feature comparison. Where this document says the native app hosts
the React Native screens, read the React Native app.

Latest checkpoint, 3 October: the RN trading chart now exposes shared Rust
EMA, SMA, Bollinger, RSI and MACD studies, plus reported broker candle volume.
Warm-up gaps remain empty; account, route and foreground changes fence async
results. Live candles require ordered calendar-safe timestamps, consistent OHLC,
bounded finite prices and reported safe nonnegative volume; missing volume is
refused rather than invented. Study overlays extend the chart price range.

TypeScript, 234 RN domain tests and 112 cross-platform host contracts pass.
Both Android brand Kotlin variants and Metro bundles compile; all 435 Android
JVM tests pass. Both brand lint tasks pass with zero errors and 132 warnings per
brand after correcting an API-30 shortcut guard and source/property escaping.
The study validation uses `-PskipRust`; its native adapter tests inject the ABI
calculator and do not prove device execution of the Rust algorithms.

Both fresh study APKs now package the current generated Rust JNI and Metro
bundles (`.audit/mobile-studies-fresh-apks-2026-10-03.json`). Assembly, JNI
exports, generated-to-packaged provenance, debug signatures, and ELF/ZIP
16 KiB alignment passed. Device execution and signed release acceptance remain
open.

The iOS study host reuses the shared Rust ABI but has not compiled on this
Windows host. macOS/Xcode compilation and real iOS/Android device acceptance
remain open, together with the remaining parity work.
The older checkpoints below are historical.

Channel access now has its own searchable channel catalogue and paginated
member workspace, followed by the existing scoped allow/deny/inherit review.
Members without `users.view` can still view their permitted catalogue. RN
TypeScript, 90 domain tests, 49 host contracts and both branded Metro bundles
pass after this route change. The subsequent IB client-list CSV route passes
93 domain tests, 52 host contracts and both Metro bundles. Its native hosts hold
exact file bytes privately, bind the replacement mode and member/session scope,
expire reviews after five minutes and upload once. Unknown outcomes require
reconciliation in the open screen and cannot acknowledge while an attempt runs.
The later report CSV route is now connected to both native hosts. It requires
fresh `ib.sync` and the server's `atomic-v1` contract, binds immutable bytes and
reviewed report dates to the login scope, and uploads once without replay.

Current reconciliation, 2 October: the RN shell now includes reviewed market
orders, position close/partial/protection actions, pending cancellation, alerts,
shared markup editing/copying, trade history and selected CRM operations.
Charts support swipe and pinch navigation over loaded candles, with accessible
button alternatives and candle inspection. The Hub also exposes the service
health and measured speed route, with the web timing-window choices and the
server's `channels.manage` gate. Chart trade overlays now include entry and
protective levels, with compact account-bound rows opening reviewed actions.
The current checks pass 65 RN
domain tests and 35 host contracts, and both branded Android JavaScript bundles
compile. Full CRM integration, iOS saved-action recovery, macOS/Xcode
compilation and device acceptance remain open. The earlier vertical-slice
descriptions below are historical; the current acceptance ledger is
[WEB_PARITY.md](../WEB_PARITY.md). The terminal/Python broker bridge is retired;
native MT5 and WebTerminal are the supported broker connections. Live-copy
refreshes serialize read batches and invalidate replies after sharing events,
backgrounding or selection disposal; slow polling does not supersede an
in-flight read.

## Work phases

- [x] Ground existing Android, iOS, web CRM, and design-token ownership.
- [x] Sketch independent React Native architectures and compare their boundaries.
- [x] Synthesize the target interfaces and migration sequence.
- [x] Implement the first reviewable React Native vertical slice.
- [x] Compile and package both Android brand variants against the available SDK.
- [ ] Compile the iOS host on macOS and continue parity reconciliation.

## Grounding

Android is the richest mobile reference: `DeskApp` composes routes, `CoreSession`
owns fresh state and event streams, `CoreClient` applies account-aware request
guards, and `EngineService` owns the phone-hosted Rust engine, foreground
lifecycle, notifications, and Hub stream. iOS uses `AppModel`/`DeskClient` and
`HubModel`; its local Rust engine pauses entries before background shutdown.
Its current chart and CRM routes are narrower than Android's.

The web CRM has the broadest staff surface and already defines the server
contracts in `web/src/api`. Its default session and HTTP layers assume browser
storage, Web Locks, and same-origin requests, so they need a mobile session
owner before they can be shared. The Hub server checks current capabilities,
tenant scope, and member ownership on each request; client-side capability
filters are navigation hints only. Rotating Hub refresh credentials must have a
single owner per app session.

`design/tokens.json` is the shared source for brand colours, type scale,
spacing, radii, touch targets, and motion. The RN target should consume this
source rather than create a mobile-only visual system.

Hard boundaries: keep broker passwords, connection secrets, and rotating Hub
refresh credentials in native secure storage; leave engine lifecycle, Android
UnifiedPush actions, and iOS APNs catch-up with their native owners. Trade
requests must preserve account identity, reviewed trade versions, broker
constraints, stale quote/state refusal, and exact recovery IDs for unknown
outcomes. Server capability checks stay authoritative. Preserve per-brand
symbols, switches, and tenant configuration.

## Synthesis

Use one shared React Native app shell for Android and iOS. React Native owns screen
composition, navigation, local form state, and chart rendering. Each existing native
app remains the platform host during migration and provides a typed `DeskHost` and
`HubHost` capability API backed by its current client/session. On Android that means
`CoreClient` and `CoreSession`; on iOS, `DeskClient`/`AppModel` and `HubClient`/
`HubModel`. The native host—not JavaScript—keeps credentials, refresh-token rotation,
engine lifecycle, push recovery, biometric integration, and write/recovery authority.
The release endpoint is one RN navigation/content shell per brand on both platforms;
native fallback routes are migration-only and do not count as parity.

Caller sketch:

```ts
const desk = await DeskHost.snapshot();
const review = await DeskHost.reviewTradeAction({ ticket, action });
// Render the native-validated review, then require an explicit user confirm.
const result = await DeskHost.confirmTradeAction(review.id);
if (result.kind === 'unknown') await DeskHost.reconcileTradeAction(result.id);
```

The public model is a parsed discriminated union: `DeskSnapshot` contains a branded
account identity, freshness/connection state, quotes, positions, pending orders, and
engine health. `TradeAction` is a closed union of supported operation types.
`TradeReview` carries only an opaque native review ID plus exact display values for
confirmation. `TradeOutcome` distinguishes confirmed, refused, and unknown; the native
host retains the original mutation ID/payload for reconciliation. Hub calls are typed
by capability and operation rather than an arbitrary URL or secret getter. Boundary
data is decoded once, and quote updates subscribe separately from account, navigation,
and CRM state to keep the UI responsive.

The route ledger must cover every Android action and every mobile-accessible CRM and
community operation from the web surface. Its rows name the current source, backend or
native owner, RN route/action, both-platform status, and behavioral verification. The
19 CRM sections are the inventory starting point; listing a screen does not count until
its authorized operations work against the server. `design/tokens.json` remains the
single token source and generates RN theme data, with a drift check in CI.

Two architecture sketches were compared and cross-judged. Alpha scored 21/25 and Beta
19/25 on ownership safety, a cohesive shell, parity evidence, design accessibility, and
build supportability. Alpha is the base because its bridge preserves native-owned
credentials and immutable trade reviews. The synthesis adopts Beta's explicit final
full-shell condition and enumerated CRM inventory, while rejecting its raw secret
reader and TypeScript-owned trade-safety authority. Both candidates leave the concrete
host/build compatibility proof open, so the first implementation gate is compiling
the RN workspace within the existing Android host and recording iOS integration for
macOS CI.

Accepted tradeoffs: staged screen migration delays a parity claim in exchange for
preserving release IDs and native background services; the typed native bridge costs
platform code in exchange for keeping financial credentials and mutations under their
existing owners; independent quote subscriptions cost adapter code in exchange for
avoiding whole-app updates on every tick.

Rejected alternatives: a standalone Expo/bare app creates a second broker engine-
session handoff and can diverge on release identity; browser/WebView reuse exposes
browser storage and navigation assumptions to native callers; making TypeScript the
trading authority duplicates account and receipt rules already enforced by native and
Rust.

## Implementation reconciliation

The initial React Native workspace is in `mobile/rn`. It consumes generated values
from `design/tokens.json` and mounts inside the existing Android and iOS apps. The
shared shell currently has Home, Chart, Trades, Activity, and Hub sections. The
native host supplies the live account/quote snapshot, candles and engine chart analysis, and owns market
order review and confirmation, including account, engine, freshness, broker limits,
risk and duplicate-safe recovery checks. Android and iOS retain their existing
session and credential owners.

The chart refreshes every ten seconds while foregrounded and on app resume. Account,
market and timeframe changes invalidate the displayed data; late responses from a
previous selection are discarded. Automatic overlays include support/resistance,
active fair-value gaps, session ranges, unbroken trend lines, Fibonacci levels and
structure breaks. Failed refreshes retain the last successful read with an explicit
notice. The shared decoder rejects mismatched markets/timeframes, malformed OHLC
and duplicate or unordered candle timestamps. TypeScript validation and four domain
tests passed on 1 October; these checks do not replace device visual verification.

The web sharing refresh now updates copied drawings independently of script execution.
Stopping copying or losing chart access clears shared overlays even when the script
service fails. Both failure paths are covered by regression tests. The integrated web
suite passed 135 tests across 21 files, with TypeScript validation passing.

This is a vertical slice, not mobile parity. The trade bridge currently supports
reviewed market orders only; the rest of Android's trade actions are not exposed in
React Native. Hub currently presents the CRM/community section inventory without
its underlying CRUD or server operations. A route label or directory entry does not
count as completed CRM behavior. All CRM actions must be mapped to typed native
capabilities and verified against the authoritative Hub APIs before the shell can
replace the existing mobile routes.

Both Android debug APKs assembled successfully with the React Native bundles,
generated native code, and Rust libraries for ARM64 and x86_64. Their v2 APK
signatures verify. This host does not have the API 37 platform, so verification
used a command-scoped API 35 override; AGP 9.2.1 selected build-tools 36. The
React Native template still emits legacy variant/repository warnings that need
resolution against the release toolchain. No installed emulator app was replaced
for a visual smoke test.

## Open risks

- Reconcile the selected RN 0.87 / AGP 9 toolchain warnings and compile both
  branded variants against the default target SDK when API 37 is available.
- iOS compilation requires macOS/Xcode. Windows can verify TypeScript and Android but
  cannot certify the integrated iOS app.
- The CRM ledger is larger than a first vertical slice. Do not call mobile parity
  complete until every route/action has behavior evidence on both platforms.
- The RN interface needs visual review on real Android and iOS devices, including
  keyboard, safe-area, chart, and accessibility behavior.

## Next implementation step

Compile and smoke-test the iOS host on macOS, then extend the typed host surface
route by route across all native trading actions and the CRM inventory before
claiming mobile parity.
