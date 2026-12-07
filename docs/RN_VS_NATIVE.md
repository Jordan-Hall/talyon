# Native app and React Native app, side by side

> **Removed 12 November 2026.** The React Native app (`mobile/rn`, `android/rnapp`) was deleted at the owner's
> request; it is in git history up to commit 03f34d34. Only the native app is built now. This page is kept as the
> record of the comparison.


Two Android apps are built from this repository so the owner can compare
them on one phone (requirement 2.2 in [REQUIREMENTS.md](REQUIREMENTS.md)):

| | Native app | React Native app |
|---|---|---|
| Name on the phone | Talyon (TMT: Partner Brand) | Talyon RN |
| Application id | `com.golddesk.mobile` (TMT: `com.golddesk.mobile.tmt`) | `com.golddesk.mobile.rn` |
| Gradle module | `android/app` | `android/rnapp` |
| Screens | Kotlin and Compose (`android/shared/.../ui`) | React Native, component `GoldDeskRN` (`mobile/rn`) |
| Brands | Talyon and TMT flavours | Talyon only |
| React Native runtime, Hermes, JS bundle | None | Yes |
| Debug build | `:app:assembleGolddeskDebug` | `:rnapp:assembleDebug` |
| Debug APK size, 3 Oct | 52.3 MB | 122.8 MB |
| Native libraries | gd-core, MT5 transports | the same, plus React Native, Hermes, fbjni, libc++ and the safe-area module |

The apps have different ids, so they keep separate settings, sign-ins and
MT5 accounts. Each one has to be set up on its own.

**Never arm the same MT5 account in both apps at once.** Each app hosts its
own engine. If both are armed on one account, both manage the same trades.

## Build structure

```
android/
  build.gradle.kts    root: brands (brands.gradle.kts), version, and React Native's
                      project wiring pointed at :rnapp
  brands.gradle.kts   reads and checks design/tokens.json brands once
  shared/             Android library: gd-core JNI (cargoNdk), engine service, data,
                      hub, Compose screens, brand flavours and BuildConfig
  app/                native app: launcher, application id, signing. Depends on :shared
  rnapp/              React Native app: the React Native plugin, MainApplication,
                      RnMainActivity, DeskHostModule and the rn/ host package.
                      Depends on :shared
```

- `:app` does not apply the `com.facebook.react` plugin and does not depend on
  `react-android` or `hermes-android`. Its APK has no `libreactnative.so`,
  no `libhermes*.so`, no `index.android.bundle` and no `com.facebook.react`
  classes.
- React Native's `com.facebook.react.rootproject` plugin assumes the React
  Native app is `:app`. The root build script does the same work itself,
  pointed at `:rnapp`: it evaluates `:rnapp` before the autolinked libraries,
  and makes `:rnapp:preBuild` wait for theirs. `mobile/rn/react-native.config.js`
  names `rnapp` and its package, so autolinking generates `PackageList` there.
- Gradle still needs `mobile/rn/node_modules` to configure, even for a native-only
  build, because the settings script autolinks from it.
- `:shared` owns the brand flavours, so `BuildConfig` (brand name, accent,
  hub URL, desk URL) is the same in both apps. `:rnapp` takes the Talyon
  flavour (`missingDimensionStrategy`).
- A tapped notification opens the launcher screen of the app it came from.
  In the React Native app that is the React Native screen. A live-call
  reminder carries its call: `RnMainActivity` hands the id to `RnLinks`, and
  React Native opens that call in the member community.
- Each app reads its own update feeds. The React Native app says so with the
  `com.golddesk.mobile.UPDATE_APP` meta-data (`rn`), reads
  `/v1/app/<brand>/rn/<channel>/`, and is never offered the native APK (nor
  the native app the React Native one: each feed names its `app_id`). It
  also takes signed JavaScript bundles between APKs (docs/HANDOVER.md,
  Releases).
- The React Native app has its own sign-in and MT5 account screens. On a fresh
  install it opens on its Account page (connect an MT5 account, with the
  brand sign-in a tap away); the shared `FirstRunActivity` is gone.
  `RnSessionOwner` builds the trading session that `DeskApp` builds in the
  native app, and rebuilds it when the React Native screens switch or add an
  account (`RnSessionOwner.refreshActive`).
- The trading screens' host calls (accounts and arming, signals and channels,
  quick trade, trade review, settings, the brand session; and since host
  contract 6 appearance, the bar and quick-trade sizes, the Strategy lab, the
  news calendar, signal history, performance and Telegram, breakeven,
  small-account execution, diagnostics, order-flow replay and the phone's
  haptics, secure screens and QR codes) are in
  `DeskHostModule` and `RnControls.kt`, built on the same shared code as the
  native screens (`switchToAccount`, `emulatorAccount`, `TradeWords`,
  `ChannelRules`, `quickTradePlan`, `ChartBars`, `EngineNative.marketStructure`,
  `HubSession`). They are Android-only: `scripts/check-host-contracts.mjs`
  lists them, and the iOS host does not have them yet. Passwords, pairing
  tokens and connection profiles never cross to JavaScript; the real-money
  tick and the identity check before arming are decided in Kotlin.

- The React Native app bundles its JavaScript into debug builds too
  (`debuggableVariants` is empty), so a debug APK runs without a Metro server.
- Windows paths: the React Native C++ build writes object files whose names
  repeat the full source path, and ninja refuses paths over 260 characters.
  From a deep folder (a git worktree under `.claude/worktrees`), map it to a
  drive first, for example `subst W: <worktree>`, and build from `W:\android`.
- `mobile/rn/metro.config.js` also watches the real `node_modules` when that
  folder is a link (a worktree borrowing the main checkout's pnpm install).

Unit tests: `:shared:testGolddeskDebugUnitTest` (engine, data, hub, screens'
logic), `:shared:testTmtDebugUnitTest`, and `:rnapp:testDebugUnitTest` (the
React Native host's stores and reviews). React Native: in `mobile/rn`,
`node scripts/check-host-contracts.mjs`, `tsc --noEmit` and the `test` script.

## Removed screens

The Academy was removed from both apps on 11 Nov 2026 (last commit before
removal 7921e8ab): there is no Academy route, Home card or Academy authoring.
The "Trading workspace" menu entry, which opened the React Native screens
inside the native app, is gone too.

## Feature by feature

"Yes" means the screen exists. It does not mean it has been accepted on a
device. The React Native app reads and trades through the same engine as the
native app (`DeskHostModule` in `:rnapp`), so where both say Yes, the broker
behaviour is the same.

### Getting started and accounts

| Feature | Native | React Native |
|---|---|---|
| First run: brand sign-in, then MT5 account | Yes (three-step onboarding) | Yes: opens on Account, with Sign in a tap away; no welcome or "Ready" page |
| Add an MT5 account (MT5 emulator or web terminal) | Yes | Yes: the same two tiles and words ("Places your trades"; "cannot place trades yet"), server list, view only for a live server |
| Several MT5 accounts, switch between them | Yes | Yes (Account: Use this connection, Remove…, switch mode) |
| Remote desk (address and pairing token) | Yes | Yes ("Connect a desk instead", owner builds) |
| Arm and disarm the account | Yes | Yes: the same dialog, "I have read this" and, unless the broker says demo, contest or simulated, "This is, or may be, real money"; the identity check runs when the phone holds broker credentials |
| Run the engine on the phone, start and stop it | Yes | Yes (Account: Running on this phone) |
| Connection health (broker link, account type, waiting on the broker) | Yes | Yes (Account) |
| Brand account: sign in, create, forgot password, sign out | Yes | Yes (Sign in page; Settings: Sign out, which calls the same `HubSession.signOut`) |
| Sign-in and security (password, authenticator app, codes by email, recovery codes) | Yes | Yes: the authenticator is added by link, typed key or a QR code drawn by the host (`getQrImage`), and the key and recovery codes are hidden from screenshots and the app switcher while shown (`setSecureScreen`) |
| Settings: one-click, preset stop and target, fills and closes, signal popup, haptics, news alerts | Yes | Yes. Vibrate on actions buzzes as natively (`playHaptic`: a change that went through, a refused order, a new signal) |
| Settings: theme, colour-blind palette, bottom-bar tabs, quick-trade size presets | Yes | Yes (host contract 6: `setAppChoice`, `getQuickTradeSettings`, `saveQuickTradeSettings`, and the `colourBlind` and `deskBubble` keys of `setAppSetting`): Appearance (System, Light, Dark; Colour-blind palette), Bottom tabs (Home, Chart, Trades, History, Signals; the last one cannot come off), and Risk's quick-trade sizing for every market or one market, saved in this phone's Prefs under the native keys. Deliberate difference: **More** is always the last tab, because it is the React Native app's drawer; a screen taken off the bar is listed in More |
| App updates | Yes | Yes: Settings, Updates reads this app's own feed (`/v1/app/<brand>/rn/<channel>/`, `getAppUpdate`, `installAppUpdate`), installs through Android's installer, takes signed JavaScript bundles between APKs, and shows Test builds to holders of app.test_builds |

### Trading

| Feature | Native | React Native |
|---|---|---|
| Home: balance, equity, markets, open positions | Yes | Yes |
| Chart: candles, timeframes, live price | Yes: `XAUUSD ▾ · M15 ▾ 12:04` (market, timeframe and the candle countdown as one control), a favourites drop-down with More… for MT5's full list (M1 … M30, H1 … H12, D1, W1, MN1) and Add your own (90m, 2D, 3M), favourites reorderable, kept in Prefs. gd-core builds every timeframe it does not store from a smaller one on the broker's server clock | Yes, the same control, drop-down, picker and own timeframes, kept through `getUiPreference`/`setUiPreference` (`chart.toolbar`) |
| Chart studies (moving averages, Bollinger, RSI, MACD, volume) | Yes | Yes (shared policy) |
| Order flow (BTC, where the brand has it): heatmap, best bid and ask, depth ladder, marks, bubbles, delta pane | Yes | Yes, and also footprint bars (sold × bought, delta, volume, imbalance with stacks; 1, 5, 15, 60 min), the volume profile (session or the chart's window; POC and value area), the smart tape and market replay from the hub's history (`getOrderflowHistory`, 1× to 60×), which the web has and the native app does not. Deliberate difference: gold order flow from the member's own data stays native (docs/ORDERFLOW_GOLD.md); the React Native app shows BTC |
| Drawing on the chart, chart layers | Yes | Yes, as a deliberate difference in how: lines and zones are added in the Markup editor (by price and time) and shared charts are drawn on the chart; there is no finger drawing on the React Native chart |
| Custom chart scripts | Yes | Yes |
| Trade lines on the chart: tap to manage | Yes | Yes (trade chart) |
| New order ticket (market and pending) | Yes | Yes, reviewed before sending; needs an armed account, and the ticket links to Account |
| One-click buy and sell on the chart | Yes; the trade bar sits under the toolbar unless Chart settings, One-click trade bar says Bottom; sideways it stays, compact | Yes: sized and protected by this phone's presets in Kotlin; with one-click off a tap opens the ticket filled in; the same Top / Bottom setting (default Top) and compact landscape bar |
| Quick-trade wheel | Yes | Yes: a tap on empty chart space (crosshair off) opens the wheel there: favourite timeframes outside; Crosshair, Studies, Draw, Chart settings, Jump to the latest candle and Fit inside. Deliberate difference: no magnet spoke, because the React Native chart's drawing has no magnet |
| Open positions and pending orders | Yes | Yes |
| Grouped trades (a signal's layers, a strategy's ladder) | Yes | Yes (Trades: Grouped) |
| Close, partial close, change stop and target, cancel order | Yes | Yes |
| Breakeven: Move stop now / Schedule breakeven (this position only, at the rules' trigger) | Yes | Yes: the Breakeven card button and sheet (`getBreakevenPlan` shows the stop it would move to, the trigger and any schedule); reviewed and confirmed through the saved-action path, the price worked out in Kotlin from the live quote and the broker's limits, never sent from JavaScript |
| Close all positions, or the profitable ones (confirm dialog; stops at the first refusal) | Yes | Yes; each close goes through the saved-action path, so a crash mid-batch can be recovered |
| Saved actions recovered after a restart | Yes | Yes (pending trade actions) |
| Trade history | Yes | Yes |
| History by day, market, source (Signals, Auto, Manual, Other) and channel, with the period's figures | Yes | Yes: Today, Week, Month, Year and Pick dates (a month grid on the broker's days; the choice is kept), and Export as CSV (the native columns, shared as a file through `shareEventFile`). The host now reads up to 400 days of deals at once, so a year is one broker read. As natively, the strip says "Result for this period" with the balance beside it, and This period (won, lost, average, profit factor) and Account (equity, margin used and free, margin level, open profit and loss) follow the trades. The daily target line is native only: the React Native snapshot does not carry it |
| Trade review: chart at the trade's time with entry, stop, target and exit, replayed candle by candle with market structure | Yes (from History and Journal) | Yes, from History and from a Journal entry (▶ Review on chart, from the entry's numbers as `TradeReview.fromJournal`), with pinch to show more or fewer candles and a scrub slider (a screen reader steps it a candle at a time) |
| Price alerts (after 3 Oct; requirement 2.14) | Yes: the member's list from the hub, the same on every device; above, below, crosses, % move in a window, BTC order flow where the brand has it; once or every time with a pause, expiry, note, sound; Edit, Pause alert, Remove; Add alert here on the chart and draggable alert lines; own notification channels; tap opens the chart | Yes, the same through the native host (`getPriceAlerts`, `savePriceAlert`, `deletePriceAlert`, `takeAlertChartLink`), including the chart; sound choice uses the same Android channels |
| Price alerts (inventory, 3 Oct, before the alerts parity work) | Yes: Price alerts screen (`AlertsScreen.kt`): add and remove; above, below, cross up, cross down; bid, mid or ask; fire once or on every matching quote; note. Kept in gd-core per broker account (`price_alerts.rs`, `/alerts`), fired by the engine on the phone only. No edit, pause, expiry, sound, % move or order-flow alerts; nothing from the chart; no sync to the hub, so an alert set here is not on the website or the other app; no own notification channel (it posts on "Account alerts") | Yes, the same rules through the native host (`getPriceAlerts`, `createPriceAlert`, `deletePriceAlert`) on the Price alerts page; the same gaps. Website: "Add alert" on the trading page (`web/src/trading/alerts.tsx`) through `/v1/trading/core/alerts` to a hub-run core, not the browser session; no chart entry. Hub: no alert endpoints, no evaluator. iOS: the RN host calls only |
| Calendar and news | Yes | Yes: Calendar & news (More; `getNewsCalendar`): the pause for big news, how old the calendar is, All / High / Medium+, Coming up and Already out (forecast, previous, actual, the surprise with its sign), each release opening to its reading, read every minute; the news release alert settings at the end. It also filters by currency, which the native screen does not |
| Trade management rules (breakeven, trailing, daily target, account limits, one direction per symbol) | Yes | Yes, with the full layering group (evenly spaced or at support and resistance, layers, spacing or smallest gap; under More options same lots or scale ×, shared stop or a stop per layer, target per layer), Automatic markup under More options (the native fields and clamps; `markup` is now one of the keys the host saves), and Small-account execution (`getLowAccountOverrides`, `setLowAccountOverride`, with the native warning before turning one on), also under Settings, Risk, More options as natively |
| Strategies (Auto) | Yes | Yes: Strategy lab (More), with the native LocalStrategiesCard: BTC H1 breakout ("Turn on · real money"), Gold H1 breakout ("No proven edge in testing", "Turn on anyway"), Turn off, each one's status and last skip, risk per trade (0.5, 1, 2, 5% or Custom), the hourly-trend early exit and what it silences, each saved at once; the owner's own strategies with their 30-day results and an on/off switch (`setLocalStrategyOn`, and `getLocalStrategies` now carries results and the armed state). Deliberate difference: building or editing a strategy, the Markets tab and the portfolio Replay stay in the native app's Strategy lab |
| Diagnostics log | Yes | Yes: Diagnostics (More, not in a customer app, as natively; `getDiagnostics`): Speed (price age, orders, signals on this phone), Desk services and the speed across phones for the platform's owners, and the app's reports by level, each opening to its detail |
| Floating bubble | Yes | Yes: Settings, Notifications, More options, Floating bubble (the `deskBubble` key of `setAppSetting`). The engine service floats it on Android 11 and up, and tapping it opens the shared bubble panel (`BubbleActivity` in `:shared`, the same in both apps), whose Open the desk button opens this app |

### Signals

| Feature | Native | React Native |
|---|---|---|
| Signals inbox: what waits for you, with the channel's own words, and the open baskets | Yes | Yes (Signals tab) |
| Place it / No thanks, and "Close opposite & place" / "Skip" against an open trade the other way (hedging off) | Yes | Yes, on the inbox card and the popup; the engine's words for the result |
| Signal popup while the app is open | Yes (on the event) | Yes, read every 5 seconds, so up to 5 seconds later; a discreet banner when the popup is off |
| Channels: Off, Ask me, Auto, held off auto by the quality gate, 30-day record | Yes | Yes |
| Channel trading rules (take-profit steps, entries and layers) | Yes | Yes (same summaries, checks and save) |
| Recommended-setup offers and "Use the brand's setup" | Yes | Yes |
| Message history, Performance and Telegram tabs | Yes | Yes: one row switches Inbox, History, Performance and Telegram (`getSignalHistory`, `getPerformanceReport`). History folds every edit of a post into one card (Traded, Not traded, Cancelled), says why, and for a filtered zone call whether price reached the zone; the host filters hub records to this member's entitled channels before any text reaches JavaScript. Performance is 30 days of broker-fill results |
| Telegram connection on the phone | Yes | Yes (`getTelegramStatus`, `telegramAction`, `addTelegramChannel`, `forgetTelegramApi`): Connect Telegram, Sign in with the Telegram app (link and QR code, drawn by the host), phone, code, two-step password and email steps, API settings (kept in the host's encrypted Prefs, never handed to JavaScript), Add from your Telegram account, Disconnect, Connection details & help |

### Community

| Feature | Native | React Native |
|---|---|---|
| Journal | Yes | Yes |
| Live calls | Yes | Yes |
| Hubs and events | Yes | Yes |
| Trader profiles | Yes | Yes |
| Live-call reminder opens that call | Yes | Yes (Hub, member community, the call first) |

### Brand admin, CRM and IB

| Feature | Native | React Native |
|---|---|---|
| Users and roles | Yes (Brand admin) | Yes |
| Members (CRM records) | Yes (Brand admin) | Yes |
| Accounts to check, channel access | Yes (Brand admin) | Yes |
| Broker profiles | Yes (Brand admin) | Yes |
| IB reports and IB report upload | Yes (Brand admin: Sync from Vantage, and the reviewed one-shot file import) | Yes |
| IB client-list import | Yes (Brand admin) | Yes |
| Branding, Telegram bot | Yes (Brand admin) | Yes |
| Platform brands and channels | Yes (Brand admin, Talyon staff with tenants.manage / channels.manage) | Yes |
| Audit log | Yes (Brand admin) | Yes |
| Service health and speed | Yes (Brand admin, channels.manage) | Yes |

## Known rough edges in the React Native app

- Navigation: the bar holds the screens chosen in Settings (Home, Chart,
  Trades, History, Signals) and More, which is always last; every other screen
  opens over its tab. The "‹" at the top left and Android's back go back a
  page; on a tab with nothing open, back leaves the app.
- The header shows the brand's own mark (this build's launcher mark, drawn by
  the host), not a letter.
- None of the trading screens has been accepted on a device, and the Kotlin
  host was written without a Gradle build. Host contract 6 (the parity work of
  4 Oct) in particular has not been compiled: build `:rnapp:assembleDebug` and
  run `:rnapp:testDebugUnitTest` before shipping it.
- Not in the React Native app: the iOS host for the trading screens, gold
  order flow from the member's own data, building or editing a strategy and
  the portfolio replay (Strategy lab), and finger drawing on the chart.
- A timeframe the engine does not store (M2, H6, W1, MN1, one of your own) is
  built by the account's engine; a member reading the chart through the hub
  alone gets it once the hub's desk runs the same gd-core.
  Shared and private hub charts still take only the seven stored timeframes
  (gd-hub `charts::TIMEFRAMES`): markup drawn on any other is shared
  without a timeframe.
