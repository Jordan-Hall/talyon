# iOS app

The iOS app is Talyon and Partner Brand on iPhone. It runs on the same
Rust engine as Android (`crates/talyon-core`), so the Swift side is thin:
it reads the engine's HTTP API and draws it.

## What v1 does

- **Connect.** v1 connects to the owner's desk over Tailscale, using the desk
  URL and its `CORE_TOKEN`. The token is kept in the Keychain. As an option,
  the engine can run inside the app, but only while the app is open (see
  [In-app engine](#in-app-engine)).
- **Trades.** Open positions and pending orders as the design's position
  cards: money with sign and arrow (`▲ +12.34 GBP`, `▼ −3.00 GBP`, a true
  minus), pips (`−3.0 pips`), a direction tag (`▲ Buy`, `▼ Sell limit`), the
  price rail drawn to scale, Stop / Entry / Target, and the desk line (the
  channel, its plan and the next target). Move stop, Breakeven, Partial and
  Close… each open a confirming sheet that sends the Android app's request to
  `POST /execution/trade-action`; see [Changing trades](#changing-trades).
  A colour-blind palette and the light or dark theme are on the Engine page.
- **Status strip.** Under the title bar of every tab: the desk's worst issue
  (`deskIssues`, the Android rules) with its shape (dot, triangle, diamond)
  and "+N more", or a quiet all-clear. Tapping it opens Engine.
- **Live updates.** The app follows the engine's `/events` stream
  (server-sent events) and reconnects with a back-off from 1 to 15 seconds.
  It still reads `/state` every 15 seconds for the engine's health, and polls
  an engine that has no `/events`.
- **Chart.** Candles from `/bars` for XAUUSD, BTCUSD and DXY. The timeframes
  are M5, M15, H1, H4 and D1. The chart uses the broker's name for each market
  (for example, Vantage's `USDX` for DXY), with the same rules as Android.
- **Signals.** Inbox (waiting signals as the design's signal card, with
  Decline and Place trade, which confirms first), History (what the desk did
  with each message: Traded, Not traded or Cancelled, the reason as a
  sentence, and "The channel said") and Channels (each channel's trading
  rules in one line and a segmented Off / Ask me / Auto; Auto confirms
  first). A mode change reads the whole `/settings` document and writes it
  back with only that channel's `mode` changed.
- **History.** Closed trades grouped from broker deals, with net money, pips,
  how each trade closed (`✓ target`, `✕ stop`, `closed`) and its source:
  Signals only when the opening comment names a channel the desk knows,
  Auto (`AUTO …`, `st:…`), Manual, or Other. "Today" is the broker's trading
  day.
- **Engine.** Connection, account, account type, broker link and daily
  target. Arm and disarm use the Android warning text and its two
  acknowledgements, behind Face ID or the device passcode.
- **Brands.** Two targets, `Talyon` (`com.golddesk.mobile`, brand id
  `golddesk`) and `PartnerBrand` (`com.golddesk.mobile.tmt`, brand id
  `tmt`). Each names its brand with `GDBrandId`; the name, accent colours and
  customer-app flag come from `design/tokens.json`. The markets and whether
  the terminal bridge is offered are the other `GD*` keys. Updates come
  through TestFlight or the App Store. The desk's `/app/latest` serves an
  Android APK, so the iOS app only displays it.

## Design tokens and brands

`design/tokens.json` is the source of truth (docs/DESIGN.md).
`ios/scripts/gen_tokens.py` writes `ios/GoldDesk/Theme/Tokens.swift` from it,
with the standard library only. The file sits with the theme but is compiled
into DeskKit, so the tests read the same values. `Theme.swift` builds every
colour, the type roles (which scale with Dynamic Type and use tabular
figures), spacing, radii and the 44 pt touch size from it. The script also
refuses a brand that fails the contrast or ΔE checks, or a `GDBrandId` with
no tokens entry or no asset catalogue. CI runs it with `--check`:

```sh
python3 ios/scripts/gen_tokens.py            # after changing design/tokens.json
python3 ios/scripts/gen_tokens.py --check    # what CI runs
```

### Adding a brand

A brand is configuration and assets only; no Swift changes.

1. Add the brand to `design/tokens.json` → `brands` (docs/DESIGN.md says what
   each field is). Android needs its flavour block too.
2. Run `python3 ios/scripts/gen_tokens.py`. It fails and says why if the
   accent does not pass the contrast checks.
3. Run `python3 ios/scripts/gen_brand_assets.py`. It writes
   `ios/Brands/<id>/Assets.xcassets` with a placeholder icon (the initials in
   the accent) and the launch colour and mark. When the real icon arrives,
   replace `AppIcon.png` (1024 px, no alpha) and `LaunchMark.png`, and pass
   `--skip <id>` from then on.
4. Copy a target block in `ios/project.yml`: a new target name, its
   `sources` (`GoldDesk` without `Theme/Tokens.swift`, plus
   `Brands/<id>`), `CFBundleDisplayName`, `GDBrandId: <id>`,
   `GDBrandSymbols`, `GDSupportsTerminalBridge`, `GDDeskURL`,
   `PRODUCT_BUNDLE_IDENTIFIER` and `PRODUCT_NAME`. Add a scheme like the
   other two.
5. Run `python3 ios/scripts/gen_tokens.py --check`, then `xcodegen generate`.

## Changing trades

The sheet sends `POST /execution/trade-action` with `mutation_id`
(`mobile:` and a UUID), `account` (`login`, `server`, `currency`), `ticket`,
`expected` (the trade as reviewed: `symbol`, `direction`, `volume`, `entry`,
`sl`, `tp`, `stop_limit`, `expiry`) and `operation` (`edit`, `breakeven`,
`partial`, `close` or `cancel`). The engine refuses unknown fields and
refuses the change if the trade or account moved since the review
(`DeskKitTests/TradeActionsTests` pins the shape).

- The confirm button needs the engine armed and answering, and the trade
  unchanged; a changed trade offers "Review the new values".
- Close and cancel confirm in the loss colour with exact words ("Close 0.04
  lots at market", "Cancel this order"); the dismiss is "Keep it as it is".
- A filled position keeps both a stop and a target at the broker (the engine
  refuses a zero on either), so Move stop asks for both.
- If the answer does not arrive, or the engine says `uncertain` or a 5xx, the
  exact request is kept and only ever sent again byte for byte ("Check the
  same request again"). A definite refusal clears it.

## Layout

| Path | What |
| --- | --- |
| `crates/talyon-core/src/ios.rs` | C ABI (feature `ios-ffi`): `gd_start`, `gd_pause_entries`, `gd_stop`, `gd_status`, `gd_last_error`, `gd_string_free`, `gd_chart_study` |
| `crates/talyon-core/include/` | `gd_core.h` and the module map that lets Swift `import GDCore` |
| `crates/talyon-core/src/api_fixtures.rs` | Writes the JSON fixtures for the Swift tests from the engine's own types |
| `ios/project.yml` | XcodeGen spec. The `.xcodeproj` is generated and not committed |
| `ios/DeskKit/` | Wire types, HTTP client, formatting and brand rules. Uses Foundation only |
| `ios/DeskKitTests/` | Unit tests and `Fixtures/` |
| `ios/GoldDesk/` | The SwiftUI app, shared by both brands |
| `ios/GoldDesk/Theme/` | `Theme.swift` and the generated `Tokens.swift` (compiled into DeskKit) |
| `ios/Brands/<id>/` | Each brand's asset catalogue: app icon, launch colour and mark |
| `ios/scripts/gen_tokens.py` | Writes `Tokens.swift` from `design/tokens.json` and checks every brand |
| `ios/scripts/gen_brand_assets.py` | Writes each brand's placeholder icon and launch assets |
| `ios/scripts/build-xcframework.sh` | Builds `ios/build/GDCore.xcframework` |
| `.github/workflows/ios.yml` | CI |

## Building

iOS builds need a Mac, so they run on GitHub Actions `macos-latest`. The
Windows desk cannot build the app. On a Mac with Xcode 16 and Rust:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
brew install xcodegen
ios/scripts/build-xcframework.sh          # PROFILE=debug for a quicker build
cd ios && xcodegen generate && open GoldDesk.xcodeproj
```

Choose the `Talyon` or `PartnerBrand` scheme. Both schemes run the
`DeskKitTests` unit tests.

## CI

`.github/workflows/ios.yml` runs on pushes to `main` or the iOS branch that
touch `ios/`, `transports/rust/` or the workflow. You can also start it by
hand once the workflow is on the default branch. The jobs are:

1. **core** (Linux). Checks that `Tokens.swift` matches `design/tokens.json`
   and that every brand passes its checks (`gen_tokens.py --check`). Runs
   the C ABI lifecycle tests. Then it checks that
   the committed fixtures still match the engine's JSON: if a wire type
   changes, this job fails and shows the diff. To update the fixtures, run
   `GD_WRITE_FIXTURES=1 cargo test -p gd-core --lib api_fixtures` in
   `transports/rust` and commit the result.
2. **app** (macOS). Builds the XCFramework, generates the project, builds
   Talyon for a simulator and runs the unit tests, then builds Partner Brand
   Trades.
3. **archive** (macOS). Signed archive and `.ipa` for each brand. This job
   runs only when the signing secrets exist.

On a private repository, macOS minutes count ten times Linux minutes against
the Actions allowance. A full run of **app** is estimated at 20 to 40 minutes (not yet measured), so
the workflow runs only when relevant paths change, and a newer push cancels a
run that is still going.

## What the owner needs for a signed build

1. **An Apple Developer Program membership** (organisation or individual,
   99 USD a year) and its **Team ID**.
2. **App IDs** for `com.golddesk.mobile` and `com.golddesk.mobile.tmt`, and
   an app record for each in App Store Connect.
3. **An Apple Distribution certificate**, exported from Keychain Access as a
   `.p12` with a password.
4. **An App Store provisioning profile for each App ID.**
5. **App icons.** Each brand has a generated placeholder (its initials in its
   accent) in `ios/Brands/<id>/Assets.xcassets`. Replace it with the real
   1024 px icon, without alpha, before the first upload.

Add these repository secrets (Settings > Secrets and variables > Actions):

| Secret | Value |
| --- | --- |
| `APPLE_TEAM_ID` | The 10-character Team ID |
| `IOS_CERTIFICATE_P12_BASE64` | `base64 -i dist.p12` |
| `IOS_CERTIFICATE_PASSWORD` | The `.p12` password |
| `IOS_PROFILE_TALYON_BASE64` | `base64 -i Talyon_AppStore.mobileprovision` |
| `IOS_PROFILE_TMT_BASE64` | `base64 -i TMT_AppStore.mobileprovision` |

With these set, each run uploads a signed `.ipa` per brand as an artifact.
Uploading to TestFlight is a manual step for now: use Transporter, or add an
App Store Connect API key and an `altool` or `fastlane pilot` step.

## Networking

The desk serves plain HTTP on its Tailscale address (`100.x.y.z` or
`*.ts.net`). The tailnet encrypts that traffic between devices, so the app
allows plain HTTP (`NSAllowsArbitraryLoads`, `NSAllowsLocalNetworking`).
App Review may ask why the app allows plain HTTP; the answer is that the
desk is user-configured and reached over the user's own VPN. If the app
says it cannot reach the desk, the phone is usually not on Tailscale.

## In-app engine

iOS gives an app no foreground service, so the in-app engine is the same
gd-core engine with a shorter life:

- On connect, the app calls `gd_start` with a loopback address, a new token
  for each launch, a data directory under Application Support, and
  `require_fresh_arm: true`. After any restart the engine is disarmed until
  the owner arms it again.
- When the app leaves the foreground, the app first calls
  `gd_pause_entries`. This closes the engine's broker-write gate at once, so
  nothing new is sent. Then `gd_stop` disarms the engine and shuts it down
  inside a background task, before iOS suspends the app.
- When the app comes back, it starts the engine again, disarmed.

Stops and targets are always held at the broker, so open trades keep their
protection while the app is closed. Trailing, breakeven and layering run only
while the app is open. That is why the owner's desk remains the main engine.
For the broker connection, the web terminal (login, server and password) is
available on both brands. The MT5 terminal bridge is Talyon only. Passwords
and tokens are kept in the Keychain as this-device-only items.

## Signing in to gd-hub

gd-hub (docs/HUB.md) is the brand's own server: sign-in, the MT5 accounts a
customer trades, and the brand's signals. The app
uses it only when it has an address: `GDHubURL` in the target's Info.plist
(empty in both targets today), or the address typed under Engine → Brand
account → Server address. With none, nothing about the hub shows and the
app is the desk-only app it was.

What exists:

- **DeskKit** (Foundation only, tested in `DeskKitTests/HubTests.swift`
  against responses captured from a real hub in `Fixtures/hub/`):
  `HubClient`, `HubAuth` (access token in memory only; the refresh token
  through `HubTokenStore`; refreshed a minute before expiry; one refresh at
  a time, because a refresh token works once and reuse ends the session on
  every phone), `HubFrame` and `HubResumePoint` for the stream, `HubWords`
  (the same words as the Android app) and `HubPermissions`.
- **Sign in, create an account, sign out** for the build's brand
  (`Brand.hubTenant`, from design/tokens.json `hubTenant`: Talyon signs in
  as `talyon`). Name and logo come from `GET /v1/tenants/{id}`; the colours
  stay the build's, which pass the design's contrast checks. The refresh
  token is a Keychain item (this device only).
- **MT5 accounts:** add login, server, broker and account type. There is no
  password field: the password never leaves the phone. Each account shows
  its broker and kind (demo, contest or real money). Each account has its own choice of how this
  phone connects to it, "Native MT5" or "MT5 web terminal", with a line on
  what each means; it is stored per hub account. "Use on this phone"
  follows it: Native MT5 fetches the account's profile
  (`/v1/accounts/{id}/native-profile`), checks it is for that login and
  server and sets Connect to Native MT5; the MT5 web terminal fills in
  login and server. A server with no native profile yet is reported as
  such and never turned into a web-terminal login. The password is typed
  on Connect and stays on the phone.
- **Connect** offers "Native MT5" and "MT5 web terminal" (and "MT5 bridge"
  where the brand has one) as separate choices. An unknown or unavailable
  saved choice is an error, not a fallback. Changing it stops the running
  in-app engine before starting the chosen one, and each connection and
  account has its own engine data directory. The in-app engine is built with
  `ios-ffi` and `mt5-native-transport` (`ios/scripts/build-xcframework.sh`).
  The native session crate checks clean for `aarch64-apple-ios`; the full
  library needs Xcode's clang for `ring` and SQLite whatever the features,
  so the app itself has not been compiled on the Windows machine where this
  was written.
- **Signals:** while the app is open, a WebSocket to `/v1/stream` resumes
  from the last event id, reconnects with a back-off of 1 to 60 seconds,
  and refreshes the session on `reauth`. Hub signals appear in the Signals
  inbox under "From <brand>" in the signal card's layout, without Place
  trade: the hub hands signals out, it does not trade them.
- **Push:** when `/v1/push/config` says the brand's iOS app is configured,
  the app asks for notification permission, registers for remote
  notifications and sends the token to `POST /v1/devices` (`kind: apns`).
  A push fetches `/v1/signals?since=`. Without the push entitlement iOS
  refuses the token; the app logs it and carries on with the stream.
- **Brand administration** for staff, shown only for the capabilities
  `/v1/me/capabilities` returns: users (change role, only to roles the hub
  marks `editable_by_you`; grant or take away channels), accounts to check
  (Verify, Reject…), channel access, the audit log and branding. A refusal
  shows the hub's own reason.

What the owner provides:

- The hub's public address from Cloudflare Tunnel, as `GDHubURL` in
  ios/project.yml per target (or typed in the app).
- For push, per brand: an APNs key (.p8) with its key id and team id, the
  `aps-environment` entitlement on the app id (add a `.entitlements` file to
  the target when signing is set up), and an `[[apns]]` block in
  `gd-hub.toml` with the tenant, the target's bundle id as `topic`, and
  `sandbox = true` for development builds.

## Left for later

- Chart drawings, studies (`gd_chart_study` is already exported) and markup;
  the Chart tab has not been moved onto the type roles yet.
- Held channels (`/standings`), per-channel Trading rules editing, Trade
  management and the Performance and Telegram pages.
- History by market and by channel (source is there).
- Push notifications for the desk's own signals (gd-hub's are wired; see
  Signing in to gd-hub).
- Real app icons (the current ones are generated placeholders) and TestFlight
  upload automation.
