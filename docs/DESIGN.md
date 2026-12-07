# Design system

This is the one design for every gold-desk client: the Android app (both flavours and every future brand), the iOS app and the gd-hub admin page. The values live in two places that must agree:

- `design/tokens.json` is machine-readable, for iOS, the web and any new client.
- `android/shared/src/main/java/com/golddesk/mobile/ui/Theme.kt` is the Android source of truth. `BrandTokensTest` fails the build if Theme.kt, the flavour's BuildConfig and the tokens drift apart, or if a brand fails its contrast checks.

## Who it is for

The first user is one trader. He is colourblind, uses a Pixel 7, and trades gold, bitcoin and the dollar index. Most of his trades come from Telegram signal channels, with some manual ones. He often has one hand on the phone while a trade is moving. Every rule below follows from that:

- He sees what is open and how it is doing at a glance.
- He acts fast without mis-taps.
- He knows immediately when something is wrong.

## Principles

1. **Simple on top, full control one level down.** Each screen shows the few things that matter now, with safe one-tap actions. The detailed controls (per-channel trading rules, take-profit plans, layering, connections, broker switch, risk) sit one level down, grouped. Each group is reached through a settings link that states its current effect in one line ("50% at TP1, stop to breakeven after TP1; rest runs"). Defaults are already applied, so nobody has to open them.
2. **Colour is never the only signal.** Every meaning carried by colour is also carried by a sign, an arrow, a shape or a word.
3. **One accent means "you can act on this".** Saturated colour is reserved for direction, profit and loss, and desk health.
4. **Numbers are the design.** Every text style uses tabular figures. Money always has its sign, and a loss uses a true minus (U+2212), not a hyphen.
5. **Same words, same component, same job.** The glossary and components below are closed lists. Use the listed one; do not invent a synonym.

## Two layers: base and brand

| Layer | What it contains | Can a brand change it? |
|---|---|---|
| Base | Surfaces and text, direction (up/down), status (ok/caution/alarm), glyphs, type scale and both faces (sans and the Fraunces display serif), spacing, radii, elevation, motion, touch size, component rules, wording | **No** |
| Brand | Name, accent and its on-colour (dark and light), optional secondary, launcher icon, splash, optional wordmark, optional font | Yes, within the contrast checks |

Direction, profit, loss and status colours are deliberately not brandable. They must mean the same thing in every client's app, and they are what keeps the app usable for colourblind readers.

### Adding a brand

A brand is data, not code. The Android build generates one product flavour per entry in `design/tokens.json` → `brands`: the application id, the app name, every `BRAND_*` field, the update feed, the markets and the colour-blind default all come from the entry. `brandSchema` in the same file lists what an entry must have. The build refuses to start if a brand is missing a required field or a launcher asset, and it names the brand and the field:

```
design/tokens.json brands are incomplete:
  acme: missing defaults.colourBlind
  acme: missing asset src/acme/res/values/ic_launcher_background.xml
```

To add a client:

1. **Add an entry to `brands`** in `design/tokens.json`:

   | Field | Required | Meaning |
   |---|---|---|
   | `id` | yes | The flavour name: lower camel case, letters and digits (`acme`). Build tasks are named after it (`assembleAcmeRelease`). |
   | `name` | yes | The app name under the launcher icon and in the app (`BRAND_NAME`). |
   | `customerApp` | yes | `true` for a client's customers. The app must be paired explicitly and never inherits the owner's desk address. |
   | `accent.dark` / `accent.onDark` / `accent.light` / `accent.onLight` | yes | `#RRGGBB`. Must pass the contrast checks below. |
   | `defaults.colourBlind` | yes | Whether the app starts on the colour-blind palette. The user can switch it in Settings, and their choice then sticks. |
   | `android.symbols` | yes | The markets the brand shows, by display name (`["XAUUSD", "BTCUSD", "DXY"]`). An empty list means every market the broker lists. |
   | `android.terminalBridge` | yes | Whether the app offers the terminal bridge connection. Customer apps say `false`. |
   | `android.applicationIdSuffix` | no | For example `".acme"`. Leave it out for the one brand that owns the plain `com.golddesk.mobile` id. Every brand needs a different suffix. |
   | `android.default` | no | `true` on exactly one brand: the owner's Talyon, which is the default flavour. |
   | `android.updateFeedUrl` | no | Where the app looks for new builds, for example the brand's own GitHub releases `latest.json`. Without it, updates come from the desk the app talks to. |
   | `android.signing` | no | A properties file under `android/` (`keystore-acme.properties`) with `storeFile`, `storePassword`, `keyAlias` and `keyPassword` for this brand's release key. Without it, release builds use the shared `android/keystore.properties`. Keep both out of git. |
   | `hubTenant` | no | The brand's tenant id on gd-hub (docs/HUB.md), sent with every sign-in. Defaults to `id`. Talyon is `talyon`, because its flavour id `golddesk` predates the hub. |
   | `secondary`, `font` | no | Reserved; no client draws them yet. |
   | `assets` | no | Descriptions of the asset files, for iOS and the hub. `assets.wordmark`, if set, must be a path from the repository root to a file that exists. |

2. **Drop the assets** in `android/shared/src/<id>/res/` (listed in `brandSchema.assets`):
   - `drawable/ic_launcher_foreground.xml`: an adaptive icon foreground with its safe zone respected.
   - `values/ic_launcher_background.xml`: the icon background colour (`<color name="ic_launcher_background">`).

   Android 12 and later build the splash screen from these. A wordmark is optional. Where there is none, the app shows `BRAND_NAME` set in `headline`.

3. **Build and test it:** `gradlew :app:testAcmeDebugUnitTest -PskipRust`. `BrandTokensTest` checks the required fields and assets again, the contrast rules, and that the flavour's `BuildConfig` equals its tokens.

There is no Kotlin, Swift or web code to change, and no flavour block to write by hand.

The two brands shipping today:

| Brand | `id` | Application id | Customer app | Colour-blind by default | Updates |
|---|---|---|---|---|---|
| Talyon | `golddesk` | `com.golddesk.mobile` | no | yes: the owner is colourblind | from the desk |
| Partner Brand | `tmt` | `com.golddesk.mobile.tmt` | yes | no | `Jordan-Hall/tmt-releases` GitHub releases |

### Contrast checks

`BrandTokensTest` runs these on every build, using WCAG relative luminance:

| Check | Minimum |
|---|---|
| `accent.dark` on dark background `#0B0F14` | 3.0 : 1 (non-text UI: accent strokes and fills) |
| `accent.onDark` on `accent.dark` | 4.5 : 1 (button labels) |
| `accent.light` on light background `#FAFBFC` | 4.5 : 1 (text links in the accent) |
| `accent.onLight` on `accent.light` | 4.5 : 1 |

In addition, the dark accent must stay at least **ΔE76 15** from the standard dark profit `#3FBF7F`, loss `#E0524F` and caution `#E0A106` colours. `BrandTokensTest` checks this too. Talyon measures 16.9 from caution; TMT measures 28.3.

**Known limit.** Under deuteranopia, a gold accent cannot be kept apart from the colour-blind loss orange and caution yellow. Talyon gold is ΔE 7 from `#F0902F` after simulation, and TMT is ΔE 16 from `#F4DC5A`. The design copes by rule rather than by hue:
- The accent never carries status or direction.
- Loss always has its sign and arrow.
- Caution is never an accent-coloured line. It is always the filled strip with a triangle and words.
- A destructive button is outlined and says what it does.

Because of these rules, the colour-blind palette is safe to start on for any brand. It changes only the direction and status colours, which are base colours, never the accent. A brand turns it on by default when its users need it.

A brand whose accent is orange or red is refused.

## Colour roles

All values are in `tokens.json → base.color`.

| Role | Dark | Light | Use |
|---|---|---|---|
| background | `#0B0F14` | `#FAFBFC` | Screen |
| surface | `#121820` | `#FFFFFF` | Cards, strips |
| surfaceRaised | `#1A222C` | `#F1F4F7` | Desk line on a card, sheet panels |
| outline | `#22303D` | `#D5DAE1` | 1 dp borders |
| text / textMuted | `#E8ECF1` / `#8A97A8` | `#10151B` / `#5C6673` | Body / explanations |
| accent (brand) | e.g. `#D9A441` | e.g. `#8A6212` | The one "act here" colour: primary buttons, links, the selected tab |

### Direction, profit and loss

| | Standard dark | Standard light | Colour-blind dark | Colour-blind light |
|---|---|---|---|---|
| up (buy, profit) | `#3FBF7F` | `#087C59` | `#4C92F2` | `#1D5FC1` |
| down (sell, loss) | `#E0524F` | `#B93838` | `#F0902F` | `#A84B00` |

Colour is always paired with another cue:

- **Money:** `▲ +24.57 GBP` or `▼ −2.13 GBP`. A zero is neutral text: no sign and no colour.
- **Pips:** `+83.0 pips` or `−159.6 pips`.
- **Direction:** a tag with an arrow and a word, `▲ Buy` or `▼ Sell limit`.
- **Close reason in History:** `✓ target`, `✕ stop` or `closed`, next to the coloured edge.

### Desk health

| Tone | Shape | Standard | Colour-blind | Used for |
|---|---|---|---|---|
| ok | dot ● | grey on surface | same | All clear, or disarmed with nothing open |
| caution | triangle ▲ | dark text on `#E0A106` | dark text on `#F4DC5A` | Stale price on a held market, no stop, unconfirmed command, disarmed with trades open, held channel |
| alarm | diamond ◆ | white on `#B3261E` | white on `#9C1F74` | No engine, engine not answering, broker link down |

In the colour-blind palette, caution moves to a light yellow. That separates it from loss orange by brightness, not only by hue. Alarm moves to magenta, so it cannot be mistaken for either.

## Look and feel

The app is a calm, dark instrument. It is not a gold-on-black luxury poster. Three choices make it ours rather than a generic trading skin:

- **Cool ink, not black.** The ground is a blue-black ink (`#0B0F14`), and depth comes from four lighter ink tones (see Elevation). Pure black and warm charcoal belong to other brands.
- **An editorial display serif for places, a plain sans for facts.** Screen titles, the Home hero and section cards are set in Fraunces, a soft, high-contrast serif that reads like a well-set field guide. Every number stays in the platform sans with tabular figures.
- **The accent is rationed.** The brand colour appears on what you can act on (primary buttons, chevrons, the selected tab, the current step on a path) and on the brand's own mark. It never washes a surface. Even a gold brand never produces a gold screen.

## Type

Two families:

- **Text:** the platform sans with tabular figures, for everything that is read or counted.
- **Display:** Fraunces at 500 and 600, for words that name a place. It is licensed under the SIL Open Font License 1.1 (`design/fonts/OFL.txt`) and bundled in the app, never loaded from a font service:
  - Android: `android/shared/src/main/res/font/fraunces_medium.ttf` and `fraunces_semibold.ttf`, with the licence at `assets/licenses/fraunces-OFL.txt`.
  - Web: `web/src/assets/fonts/fraunces-latin.woff2`, the variable Latin subset, served from the site's own origin under its `font-src 'self'` policy.
  - iOS: not bundled yet; use the system serif (New York) until it is.

**The display face is never used for a number.** A money headline at `headline` size uses the sans (`headlineFigures` on Android).

Sizes are sp/pt, before Android's density scale. Android draws at 0.78 density and 0.94 font scale, so the 40 sp hero renders at about 29 real sp. That is still the largest type in the app by a clear margin.

| Token | Face | Size / line | Weight | Use |
|---|---|---|---|---|
| hero | display | 40 / 46 | 600 | The Home hero line. Words only |
| section | display | 20 / 26 | 600 | Top bar titles, Home section card titles |
| display | sans | 34 / 40 | 600 | The one number that matters on a screen (open P&L, period total) |
| headline | display | 24 / 30 | 600 | Armed / Disarmed, screen and sheet titles |
| headlineS | sans | 20 / 26 | 600 | Money on a card |
| titleL | sans | 18 / 24 | 600 | Market name on a card; the sentence of a waiting signal; a stat tile's value |
| titleM | sans | 15 / 22 | 600 | Row titles, level values |
| titleS | sans | 13 / 18 | 600 | Section titles, strip titles |
| bodyL / bodyM / bodyS | sans | 15 / 13 / 12 | 400 | Text; bodyS for reasons and explanations |
| labelL / labelM / labelS | sans | 13 / 12 / 11 | 500 | Buttons, chips, captions |

Use sentence case everywhere. Never all caps.

## Space, shape, depth, touch

- **Spacing:** 4, 8, 12, 16, 24, and 32 for the space between Home's hero and what follows. Nothing in between.
- **Radii, by hierarchy:** chip 6 < control 10 < panel 12 < card 14 < section card 18 < hero 24. A pill (20) is fully round for its height. The bigger the thing, the rounder its corner, and a shape nested inside another uses a smaller radius than its container. Android maps these to Material's shape slots (`AppShapes`), so stock components follow the same ladder.
- **Elevation:** tonal, with no shadows. The ladder is background → surface → surfaceRaised → surfaceHigh (`#212B37` dark, `#E9EDF2` light). A raised thing is one step lighter than what it sits on and has a 1 dp outline. The Home hero is the only gradient in the app, and it runs between two ink tones (`#16202B` → `#0E141B` dark, `#FFFFFF` → `#EEF2F6` light), never through the accent.
- **Motion:** motion explains a change of place, never a change of number.
  - quick (120 ms): press feedback, chips, switches.
  - standard (200 ms): expanding a card, a tab's content changing.
  - emphasis (320 ms): a sheet or screen entering.
  - Easing is standard `(0.2, 0, 0, 1)`, entering `(0.05, 0.7, 0.1, 1)` and leaving `(0.3, 0, 0.8, 0.15)`.
  - Prices, P&L, levels, countdowns, the price rail, the chart and the status strip update in place and are never animated.
  - Reduce-motion makes every transition instant.
- **Touch:** every action is at least 48 real dp or pt. Android draws the whole app at `DENSITY_SCALE = 0.78`, an explicit choice by the owner for density, so it sizes actions with `MinTap = 48 / 0.78`. iOS and the web use 44 pt / 48 px directly.

## Components

The list is closed. A new need gets a new entry here first.

### Status strip (armed / disconnected / stale)

This is the first thing under the title bar on every screen except Setup. On Chart it sits above the chart.

- It shows one line with the worst current issue (from `deskIssues`) and "+N more". Tapping it opens Engine.
- **ok:** a quiet 30 dp strip. When the desk is armed and healthy it reads "Armed · broker link up · 22 ms · prices live" with an accent dot. Otherwise it reads "Disarmed · nothing trades on its own".
- **caution / alarm:** a full-width filled strip at least 48 dp tall, with shape, title and a one-line consequence and action. Example: "Broker link down — Orders cannot reach MT5. The engine keeps retrying; stops already at the broker still hold."
- **Rules**, in severity order:
  - Alarm: no engine; engine not answering; broker link down.
  - Caution: unconfirmed commands; a position with no stop; no price, or a price older than 2 minutes, on a market with a position or pending order; disarmed with trades open.
  - Prices on markets with nothing open are not raised.

### Armed panel (Engine only)

This is the page's one bold statement:

- **Armed:** a filled accent panel with a solid disc. It says what acts on its own.
- **Disarmed:** an outlined panel with a ring. It says that stops at the broker still hold.
- The word is `headline` size.

Under the panel, one health row each for Engine, Broker link and Account, with the status shape. The account reads "demo" or "real money" in words.

### Position card

From top to bottom:

1. **Identity:** a direction tag (`▲ Buy`), the market name ("Gold"), and "0.04 lots · XAUUSD · #4411203".
2. **Result:** money (`headlineS`, sign, arrow, colour) and pips under it. If the price is older than 60 s, it reads "price not live" in caution.
3. **Price rail:** the trade drawn to scale. Stop is a square, entry a bar, price now a dot, and targets are triangles. The segment from entry to now is shaded up or down. A sell is mirrored, so the target is always on the right.
4. **Levels:** Stop / Entry / Target. The stop shows pips and money if hit. "None: nothing limits the loss" is shown in caution, and the card gains a caution border.
5. **Desk line:** where the trade came from and what the desk does next. Example: "From ONYX · 50% at TP1…", then "Next target TP2 2366.00 (+36.0 pips): close 30%, stop to TP1". A manual trade reads "Your trade. Breakeven and trailing follow Trade management."
6. **Actions:** Move stop (Set stop when there is none), Breakeven, Partial, Close…. Each is a full-height button, and each opens the confirming sheet. Close is the destructive style. A disabled action says why in one line under the row.

### Signal card (waiting)

1. A direction tag and the channel.
2. One sentence (`titleL`), for example "Sell Gold at market".
3. One line with the stop, targets and cash risk. When the stop is the desk's own, the line says so: "(the channel gave none; this is the desk's)". Over the risk limit, or an assumed stop, puts the line in caution.
4. The channel's message as a quotation, under "The channel said". The first 5 lines are shown; "Show the whole message" expands it.
5. Decline (secondary) and Place trade (primary), both full height.

**History card:** channel and time, then the outcome as a mark and a word (`✓ Traded`, `○ Not traded`, `↻ Updated a trade`, `✕ Failed`, `– Cancelled`, `! Not confirmed`). Then the reason as a sentence (see `SignalWords.reason`), then the quotation.

### Actions and confirmation

- **Primary:** a filled accent button, one per view. Label it with the verb and the object: "Place trade", "Arm the engine…", "Save rules".
- **Secondary:** outlined or tonal.
- **Destructive:** close a position, cancel an order, remove.
  - On the card it is an outlined button in the loss colour, labelled with an ellipsis ("Close…").
  - The confirming sheet's button is filled in the loss colour and states exactly what happens: "Close 0.04 lots at market", "Cancel this order".
  - The dismiss is "Keep it as it is".
  - Money-moving actions are never one tap.
- **Arming** is always a dialog with one tick: "I have read this", which reads "I have read this, and this is or may be real money" when the account is not demo (owner, 23 Nov: two ticks were one too many). Biometric confirmation is optional.
- **Button wording:** a button never says "OK" or "Submit". The confirmation message repeats the button's verb (Place trade → "Placing…" → "Placed").

### Home

Home is the first tab. It is the one place that brings the app together, and it only reads: it never places, changes or closes anything. From top to bottom:

1. **Hero** (radius hero, the ink gradient, a 1 dp outline):
   - The brand's mark: the hub's logo, or else the brand initial on the brand accent.
   - The brand name, and the desk state as a shape and a word: `● Armed`, `○ Disarmed`, `◆ Not connected` or `○ No account`.
   - The greeting in `hero`, then one line saying what is open ("2 open trades · 1 signal waiting").
   - **Account snapshot:** three stat tiles.
     - Equity.
     - Open P/L, with sign, arrow and colour.
     - Today. Its value is equity against the engine's start-of-day equity, which exists only while the daily target rule is on. Otherwise it reads "—" and "See History". It never shows an estimate.
   - Under the tiles, the account line ("Demo account · #4411203 · Vantage-Demo").
   - Without an account, the snapshot is replaced by one sentence and "Connect an MT5 account".
2. **Section cards**, two up where they fit:
   - Trades → Trades. Signals → Signals.
   - Chart (the brand's markets, bid now) → Chart. Journal → History.
   - Market news, full width → Calendar & news.
   - Under "Learn and connect": Live calls, full width; Traders, full width; Hubs & events, full width.
3. **Market news** lists the high-impact releases still to come, from the engine's calendar (gd-core `calendar_feed`), nearest first, at most four. It has a filter chip per currency ("All", "GBP", "USD"). A currency whose releases have all printed falls back to All.
4. A section whose feature is not built yet shows **Coming soon**: a small outlined tag and one sentence saying what will appear there. It never shows sample data.

Home polls the engine's signals and calendar only while its page is on screen.

### Section components

These are shared by Home and by the sections the hub is growing into (docs/superpowers/specs/2026-09-30-unified-platform-analysis.md, phases 2–4). Each takes the data shape the hub will send. Android has them in `ui/HomeComponents.kt`, and the web in `web/src/ui/sections.tsx`.

| Component | What it shows | Data |
|---|---|---|
| SectionCard | Icon on a surfaceHigh tile, a `section` title, and content. A card that leads somewhere ends in the accent chevron › | — |
| StatTile | Label, then the value in the sans (`titleL`), then an optional caption. Money comes with its sign and arrow as well as colour | a label and a value |
| CountdownCard | The next live call: title, host and time. The countdown reads "Starts in 2 d 4 h", then "Starts in 03:12:09", then "Live now", ticking in place without animation. It has an **Alerts on / Alerts off** chip with a bell icon, and "Join the call" while the call is live | `LiveSession` |
| ProfileCard | Initials in the display face, name, specialisms ("XAU · EMA"), a three-line bio, and Follow / ✓ Following | `TraderProfile` |
| EventCard | A date block (day and month), the title, "place · Sat 18:30", a lock and "Members only", and a chevron to view | `BrandEvent` |
| ComingSoon | The outlined "Coming soon" tag and one sentence saying what will be here and how it gets there | a sentence |

### Settings link (progressive disclosure)

This is the only way one level down. It has a title and a one-line summary of the current effect, for example "Trading rules — 50% at TP1, 30% at TP2, rest runs to TP3; stop to breakeven after TP1". A chevron shows that it opens something. The screen behind it opens with the same summary on top ("Now", and "After saving" when edited).

### Step builder

A task that needs several answers (making a strategy) asks one question per screen. The top row has **✕ Cancel** on the left and the progress on the right: a dot per step, the current one wider and in the accent, done ones filled, and "Step 2 of 6" under them. The question is the `headline`, with one line under it. Every step starts filled in, so **Next** all the way makes something that works. The bottom of the screen holds **Back** (outlined) and **Next** (the one primary); the last step's primary is the finish (**Save strategy · off**). System back is **Back**. A choice with a picture (an entry template) is a card with the picture on the left and a ✓ and an accent border when chosen; its few settings open inside the chosen card.

### Strategy row

One strategy per card (radius card, 1 dp outline): name (`titleM`), `Bitcoin · H1` (`bodyS`, muted), the status as a shape and a word in its tone, the open and today amounts each with sign, arrow and colour, and one switch at the right. Tapping the card opens the strategy. Switching on opens the real-money sheet; switching off acts at once.

### Choices

A mutually exclusive choice with up to four options is a full-width segmented switch. The selected option is ticked as well as filled. Filter chips are for filters only. Switches are for on/off settings.

### Empty, loading, error

- **Empty:** say what will appear and how it gets there. Example: "A trade shows here the moment the broker fills it, from a signal, the chart or MT5." Never a bare "Nothing here".
- **Loading:** name what is loading ("Loading this channel's rules…"). Show the last good values rather than a spinner over blank space.
- **Stale:** say how old it is ("Gold price 14 min old") and what that means ("The market is closed or the feed has frozen").
- **Error:** say what failed and what to do, in the app's voice: "Broker rejected the change: … Refresh before trying again." Do not pass transport exceptions through raw. Errors do not apologise.

## Wording

- **Plain, active, specific.** Name things by what the trader sees, not by how they are built. The engine's code names are translated for display ("NotASignal" → "No trade in this message: chat, results or commentary").
- **Market names:** say Gold, Bitcoin and Dollar index in sentences and card titles. Keep the broker symbol (XAUUSD, BTCUSD, DXY/USDX) as secondary text and on the chart.
- **Signs:** `+` for gains, `−` (U+2212) for losses, no sign for zero.

### Glossary (use these words, and only these)

| Say | Not | Meaning |
|---|---|---|
| Armed / Disarmed | live, enabled, lease | Whether the desk may place and change orders on its own |
| Engine | core, service, gd-core | The program that watches the account and trades |
| Broker link | transport | The engine's connection to MT5 |
| Position | trade (when filled) | A filled trade at the broker |
| Pending order | working order | An order waiting to fill |
| Stop | SL, stop loss (in labels) | The broker-held exit that limits a loss |
| Target, TP1/TP2… | take profit (in labels) | The channel's price targets, in order |
| Breakeven | BE | Stop moved to entry |
| Partial | partial close | Closing part of a position |
| Off / Ask me / Auto | notify, off/notify/auto | A channel's mode |
| Held | culled, demoted | A channel set to Auto that asks instead because it is losing |
| Traded / Not traded / Cancelled | followed / filtered | What the desk did with a message |
| Trading rules | exit policy, channel config | A channel's take-profit plan, entries and layers |
| Trade management | rules engine | Account-wide breakeven, trailing and layering |

## Navigation map

Redesign of 12 Nov 2026 (artifact "Talyon app redesign"), measured against The Bullion Society, TradingView and Capital.com.

```
Bottom bar: Today · Signals · Chart · Trades · History. Customise tabs ticks what is on it (Strategies can be) and
orders it with the arrows. The Copy tab of 12 Nov was withdrawn on 13 Nov: strategies are Strategies, and the
non-negotiables are trade management because they cover trades placed by hand.
The menu (drawer) is the top-left button on every screen, the chart's toolbar included. There is no More tab.
├─ Today ─ status sentence, equity as the big number with today's change and the day's line, Risk guard meter
│          (opens Trade management), signals waiting, open trades, Markets watchlist, news, community
├─ Signals ─ Inbox (waiting signals on the level rail) | History | Performance; settings gear
├─ Chart ─ one toolbar (menu, market, timeframe, crosshair, studies incl. VWAP, draw, more); Sell and Buy as two
│          pills over the chart; no status strip unless something is wrong; levels as short tags at the axis
│          (the timeframe drop-down always keeps its place: on a narrow phone icons move into more, never it)
│          The market drop-down ends with Add a market (search all the broker's) and Edit your markets (remove,
│          asked first; a market with a trade, an order or a strategy on stays); kept per MT5 account
├─ Trades ─ All | Positions | Pending: what is open, each on its bar with Manage and Close. A strategy's trade
│          says the strategy's own name.
└─ History ─ closed trades; Month shows the calendar (tap a day), the month by source and the best and worst day
Menu: Calendar & news, Strategy lab, Trade management (non-negotiables at the top), Account (engine), Settings, brand sections.
```

### Level rail

`ui/LevelRail.kt`. A trade's or signal's prices on one vertical bar in price order (highest at top), marks beside their
labels (spaced so close prices stay readable), live price as a ring, the move solid in the profit/loss colour and profit a stop
already locks striped. Each level says what it means in money ("locks +14.61", "+21.15"). Used on trade cards, layered
(group) cards and waiting signals.

## Matching work for the other clients

### iOS (`ios/`)

Done on the iOS branch; docs/IOS.md has the details. A real macOS build has not yet confirmed it.

1. **Theme:** `ios/scripts/gen_tokens.py` generates `ios/GoldDesk/Theme/Tokens.swift` from `design/tokens.json`, and CI checks that the two match. `Theme.swift` reads every value from it: the dark and light palettes, direction in both palettes, the status tones with their shapes (dot, triangle, diamond), the colour-blind caution `#F4DC5A` and alarm `#9C1F74`, and the brand's accent and on-colours for each theme. The brand is chosen by `GDBrandId` in each target's Info.plist, so a new brand is configuration and assets only (docs/IOS.md, Adding a brand).
2. **Format:** `Format.signed` uses U+2212 for losses. Money carries ▲/▼ and its sign. Direction reads `▲ Buy` / `▼ Sell limit`.
3. **TradeOrigin** is ported with the Android test cases. History filters by All, Signals, Auto, Manual and Other.
4. **Status strip** is on every tab, with `deskIssues` and its tests ported.
5. **Position card** has the price rail, levels, the desk line, and Move stop, Breakeven, Partial and Close…, each with the confirming sheet. Destructive confirms use the loss colour and exact wording.
6. **Signals:** the signal card, `SignalWords` and the segmented Off / Ask me / Auto are in place.
7. **Wording** follows the glossary.
8. **Touch:** every action is at least 44 pt. Type follows Dynamic Type from the token sizes.

### gd-hub admin page

1. Load `design/tokens.json`. Use the base colours, type scale (including the Fraunces display face, served from the site's own origin), spacing, radii and elevation. Brand the header with the viewing client's `accent` only. The brand websites (`web/`) carry these values as CSS variables in `web/src/styles.css`, and their Home page (`/` when signed in) uses the same hero and section cards as the app.
2. Show desk health with the status strip rules and shapes, not with coloured dots alone.
3. Show P&L with sign, arrow and colour, with a true minus.
4. Use the glossary words (Armed, Broker link, Traded / Not traded, Ask me).
5. Render per-brand previews from the `brands` list, and show the contrast check results for each, so a new client can be checked before a build.
