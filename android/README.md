# Gold Desk — native Android client

A native Kotlin / Jetpack Compose app that drives the desk's mobile API. It
shows live account and symbol state, places previewed and risk-checked trades,
manages open positions (close, half, breakeven, SL/TP), cancels pending orders,
pauses and locks each symbol, and has an account-wide panic control behind
biometric confirmation.

## Chart, trading, rules and the engine

The app now carries a native chart (drawing tools, auto markup, market bias),
MT5-parity manual trading, history/account, and the auto-breakeven / trailing /
layering rules — all driven by gd-core, which can run on the phone (foreground
service) or on the desk/VPS. `docs/MOBILE_DESK.md` covers all of it. The
sections below describe the original desk-control surface, which still works.

## What it is, and what it is not

The app is the **control surface**. The trading engine — the MT5 host, both
symbol workers, risk gates and the economic calendar — keeps running on the desk
machine, and this app commands it over HTTPS.

That split is deliberate. Placing and managing trades needs a process that never
sleeps: Android suspends apps under Doze and OEM battery management, and phones
lose signal. If the engine lived on the phone, a stop could be reached while
nothing was awake to manage it. Keeping the engine on an always-on machine also
means the phone never holds broker credentials. It holds a bearer token, which
you can rotate. Losing the phone costs a token, not the account.

## Build

Requires JDK 17 and the Android SDK (platform 35). The Gradle wrapper fetches
everything else. Building `libgd_core.so` (the phone-hosted engine) also needs
the NDK, `rustup target add aarch64-linux-android x86_64-linux-android` and
`cargo install cargo-ndk`; add `-PskipRust` to build without it.

```powershell
cd android
$env:JAVA_HOME = "C:\Program Files\Eclipse Adoptium\jdk-17.0.20.101-hotspot"
.\gradlew.bat assembleDebug
```

Output: `app\build\outputs\apk\debug\app-debug.apk`.

`local.properties` points at the SDK and is not committed; create it if you
build on another machine. Use forward slashes — `sdk.dir=C:/Android/sdk` —
because a Java properties file treats a backslash as an escape and `C:\Android`
silently becomes `C:Android`.

## Install on the phone

Enable developer options and USB debugging, then:

```powershell
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

Or copy the APK to the phone and open it (allow installs from that source).

## Connect the app to the desk

The desk's mobile API listens on `127.0.0.1:8787`, so the phone cannot reach it
directly. Pick one route.

### Quickest: USB, for testing

With the phone plugged in and the desk running:

```powershell
adb reverse tcp:8787 tcp:8787
```

In the app enter `http://127.0.0.1:8787` — the phone's own localhost is
forwarded to the desk. The app permits plain HTTP only for localhost.

### Real use: private network with TLS

The app refuses cleartext to anything but localhost, so a remote desk must be
reached over HTTPS. The simplest sound setup is a mesh VPN such as Tailscale on
both the desk machine and the phone:

1. In `harness.env`, bind the API to the machine's VPN address:
   `MOBILE_API_HOST=<tailscale ip>` and set `MOBILE_ALLOWED_HOSTS` to match.
2. Put TLS in front of it. `tailscale serve --https=443 http://127.0.0.1:8787`
   issues a valid certificate for the machine's tailnet name, or run Caddy /
   nginx with your own.
3. In the app enter `https://<machine-name>.<tailnet>.ts.net`.

Never expose port 8787 directly to the internet. See
docs/HUB.md for the full API hardening
notes.

### The token

`state/mobile_api_token.txt` on the desk machine holds the bearer token the
supervisor generated. Paste it into the app once; it is stored in
EncryptedSharedPreferences under the hardware keystore. To revoke it, delete
the file and restart the desk — a new one is generated and the old app session
stops working.

## Trading from the app

Every trade goes through **Preview** first. The desk prices it against its
current snapshot, sizes it from your risk percentage and the stop, runs it
through the same portfolio and account gates the automated strategy uses, and
signs the result. Only that signed preview can be submitted, so you can never
place a trade at a size or price the desk has not already agreed to. Editing
any field discards the preview.

All mutating calls carry an idempotency key, so a retry after a dropped
response cannot open a second position.

Manual trading requires `MOBILE_MANUAL_TRADING_ENABLED=true` on the desk, and is
capped by `MOBILE_MAX_MANUAL_RISK_PCT`.
