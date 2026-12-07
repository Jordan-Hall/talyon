# Mobile Desk — the native app, the engine, and where things run

> Note (3 October 2026): this page describes how the app and the gd-core engine fit together, and that is still right. Where it mentions the MT5 bridge as the way to reach the broker, that is out of date: the bridge is retired and the desk uses the native MT5 transport. Current status is in [REQUIREMENTS.md](REQUIREMENTS.md); how to run and release is in [HANDOVER.md](HANDOVER.md).

The Android app is a full trading front end: a native chart with drawing tools
and automatic markup, MT5-parity manual trading, history and account, and
configurable automation (auto-breakeven, trailing stop, layering). All of that
is driven by **gd-core**, one Rust engine that is the single process allowed to
mutate the broker. The engine can live on the phone or on the desk/VPS; the app
is the same either way.

Design: `docs/superpowers/specs/2026-09-14-mobile-desk-design.md`.

```
Android app ── HTTP/SSE ──► gd-core ──► MT5 bridge (official MetaTrader5 API) ──► MT5 terminal
                                ▲
Python runtime (strategy) ──────┘   BROKER_TRANSPORT=core
```

> Retired 1 Oct 2026: the MT5 bridge in this diagram is no longer used.

There is no terminal-free path to MT5. Whatever hosts the engine, an MT5
terminal with the bridge must be running somewhere: your laptop, or a Windows
VPS (`deploy/vps_bridge_install.ps1`).

> Retired 1 Oct 2026: this paragraph is out of date. The desk reaches MT5 through the native transport; no terminal or bridge is needed.

## Pieces

| Piece | Where | What |
|---|---|---|
| `crates/talyon-core` | Rust crate | Ledger (idempotency, uncertainty, risk reservation, lease), candle store, rules, markup, HTTP/SSE API. `gd-cored` binary for desk/VPS; `libgd_core.so` for the phone. |
| `transports/mt5_bridge` | Python | Official-API bridge on the terminal machine. Now also serves `/bars`, `/deals`, `/symbols/{sym}`. |
| `src/harness/core_client.py`, `src/core_state_shim.py` | Python | Runtime dispatches through the core; shim mirrors core state into the v3 `bridge_state` files. |
| `android/` | Kotlin/Compose | The app. `chart/` is the Canvas chart, `engine/` the foreground service that hosts gd-core. |

## Running the engine on the desk or a VPS

**Next to a running `dual_desk` (the normal case on the laptop):** `dual_desk` owns
the bridge on `127.0.0.1:8701`, which the phone cannot reach, and restarting it stops
the desk. So run a second bridge and the engine on the Tailscale IP instead:

```powershell
cd transports\rust; cargo build --release -p gd-core      # once
powershell -ExecutionPolicy Bypass -File deploy\run_mobile_stack.ps1   # [-AllowTrades] [-Stop]
```

It starts a separate bridge process on `<tailscale-ip>:8702` (same terminal, its own
ledger/alerts files, its own `MOBILE_BRIDGE_TOKEN`) and `gd-cored` on `:8791`, and
prints the URLs and tokens to paste into the app. Validate-only unless `-AllowTrades`.

**By hand** (VPS, or a laptop without `dual_desk`):

```powershell
cd transports\rust
cargo build --release -p gd-core
$env:CORE_TOKEN = "<long random secret>"
$env:CORE_BIND = "0.0.0.0:8790"        # or the Tailscale IP
$env:BRIDGE_URL = "http://127.0.0.1:8701"
$env:BRIDGE_TOKEN = "<the bridge's token>"
& "$env:CARGO_TARGET_DIR\release\gd-cored.exe"   # .\target\release\gd-cored.exe when CARGO_TARGET_DIR is unset
```

Env keys: `CORE_ENGINE_ID` (default `desk`; the lease is held under it), `CORE_BIND`,
`CORE_TOKEN`, `CORE_DATA_DIR`, `CORE_TRANSPORT=bridge|sim`, `BRIDGE_URL`, `BRIDGE_TOKEN`,
`CORE_SYMBOLS`. A TOML file with the same keys can be passed as the first argument.

`CORE_TRANSPORT=sim` runs an in-memory broker with synthetic history — useful to try
the app without a terminal. It never touches a real account.

**The app already knows this desk.** `gradlew assembleDebug` reads `harness.env`
(`MOBILE_DESK_IP`, `MOBILE_CORE_PORT`, `MOBILE_BRIDGE_PORT`, `CORE_TOKEN`,
`MOBILE_BRIDGE_TOKEN`, `MOBILE_DESK_NAME` — all written by `run_mobile_stack.ps1`) and
bakes the endpoints and tokens into the APK. A fresh install opens on **Get started**:
pick *On Laptop* or *All on this phone*, tap Test, done — nothing to type. Anything typed
under *Advanced* overrides the built-in values; *Reset to Laptop* clears it. Rebuild the
APK after rotating a token. The APK therefore carries the tokens: only hand it to phones
that should have them.

In the app afterwards: Engine tab → **Arm the engine**.

## Running the engine on the phone

Engine tab → **This phone** → bridge URL/token (the terminal machine) → Save →
**Start engine**. The app asks for notification permission and a battery-optimisation
exemption; grant both, or Android will eventually kill the service. The engine runs in a
foreground service with a wakelock, restarts after reboot, and a 15-minute watchdog
restarts it if it dies. The lease is held under a stable per-phone id.

`libgd_core.so` is built by Gradle via `cargo ndk` (needs the NDK and
`cargo install cargo-ndk`; targets `aarch64-linux-android` and `x86_64-linux-android`).
`gradlew assembleDebug -PskipRust` builds the app without it — phone mode then reports
the library as missing and you use remote mode.

## Arming, the lease, and what "armed" means

- Nothing trades until you **Arm** the engine from the app. Arming shows a warning
  that must be acknowledged every time. The dialog shows the account and its mode as
  the broker reports it (`demo` / `contest` / `real`); a real or unknown account needs
  a second explicit acknowledgement and the engine refuses to arm without it.
- One lease: exactly one engine (phone, desk or VPS) can be armed for the ledger it
  shares. Arming a second engine is refused with `lease_held_by`. Disarm the first, arm
  the second; the new one reads broker truth back, nothing is lost.
- The bridge has its own switch: unless it was started with `BRIDGE_ALLOW_TRADES=1`,
  every order is validated by `order_check` and **not placed**. The app reports these
  as `validated_only:bridge_not_armed`, never as fills.
- Entries are refused when the state is older than `max_stale_ms` (5 s) or the
  symbol's quote is older than `max_quote_age_ms` (60 s), or when the reserved cash
  risk would exceed `account_risk_cap_pct`.

## Broker clock

MT5 stamps everything in the broker's timezone (Vantage: UTC+2/+3). The bridge
converts at its boundary, so gd-core, the app and the Python shim only ever see UTC —
the quote-age gate, chart axis and history are all real time. The offset is pinned
by `MT5_SERVER_UTC_OFFSET_MINUTES` in `harness.env`, or detected from the freshest
quote (same rule as `mt5_host`; verified live 2026-09-15: +10800 s, UTC+3).

Leave it unpinned while the market is open — detection is right by construction and
follows the broker's DST change (late October → UTC+2), which a pin would not. Pin it
only when starting the bridge over a weekend: with no fresh quote the offset stays
unresolved, stamps pass through unshifted and `/state` reports
`server_utc_offset_seconds: null`; when the market then opens and the offset resolves,
bars loaded before and after would disagree by the offset, which the markup would read
as a gap. Restart the bridge on Sunday evening, or pin `180`/`120` for that weekend and
clear it after. Daily realised P&L in the shim rolls at **server** midnight, as the
runtime's daily-loss gate expects.

## Rules (Rules tab)

Per symbol, with a default:

- **Auto breakeven** — trigger in pips or account cash; optional lock-in pips beyond
  entry. Fires once per position.
- **Trailing stop** — activation in pips or cash, distance, step. Only ever tightens.
  Per-position on/off on the Trades tab.
- **Layering** — N pending orders every *spacing* pips, or at detected S/R levels with a
  minimum gap; same or scaled lots; shared or per-layer stop; optional per-layer TP.
  Layers are tagged `layer:<root>:<n>` and never layered themselves.

Rules are evaluated by the engine on every tick, so they run with the screen off (phone
mode) or with the phone off (remote mode). In phone mode the service also posts
high-priority notifications ("Engine alerts" channel) when the lease is lost, the bridge
goes down or comes back, or an automatic rule's order is rejected — the in-app snackbars
only exist while the app is open.

## Chart

- Pan, pinch-zoom, long-press crosshair with OHLC, double-tap to snap to latest,
  drag the price axis to scale. Older bars load as you scroll left.
- **Draw**: trend line, ray, horizontal line/ray, vertical line, rectangle, fib, text.
  Tap to place points; drag bodies or handles; magnet snaps to OHLC. Drawings are stored
  in the engine, so they follow the account, not the phone.
- **Markup** toggles: swings with HH/HL/LH/LL labels, auto trend lines (scored), S/R
  zones, BOS / CHoCH / MSS. The header shows the market **bias** (bullish / bearish /
  ranging) from the swing sequence and the last structure break.
- Long-press empty chart → order ticket prefilled at that price. Drag SL/TP/pending
  lines to re-price them.
- Keeping ("Mark as good line") or deleting a trend line, and drawing one that matches
  an auto candidate, labels the ranker. Engine tab → **Retrain ranker** refits it
  (self-supervised bootstrap labels fill in until you have enough of your own).

## Python runtime through the core

```
BROKER_TRANSPORT=core
CORE_URL=http://127.0.0.1:8790
CORE_TOKEN=<same as gd-cored>
```

`dual_desk` then starts `src.core_state_shim` instead of `mt5_host` and the workers'
mutations go to `/mutate`. The strategy, risk gates and calendar are unchanged; the
core's lease must be held by that desk engine for the runtime to trade (arm it from the
app, or POST `/arm`).

## Windows VPS

`deploy/vps_bridge_install.ps1 -RepoDir C:\gold-desk -BridgeToken <secret> [-CoreToken <secret>] [-AllowTrades]`
installs Python and Tailscale, the bridge as a logon task bound to the Tailscale IP, and
(with `-CoreToken` and a built `gd-cored.exe`) the engine too. Keep the user logged in
with the MT5 terminal open.

## Release build

`android/keystore.properties` (gitignored: `storeFile`, `storePassword`, `keyAlias`,
`keyPassword`) makes `gradlew assembleRelease` produce a signed APK; without it the
output is `app-release-unsigned.apk`. Minification stays off until the JNI symbol names
have been checked under R8.

## Tests

```
cargo test -p gd-core                              # 58 unit + API/bridge contract tests
python -m pytest                                   # includes core client / shim / bridge tests
cd android && gradlew testDebugUnitTest -PskipRust # chart maths, drawings, sizing, client
```
