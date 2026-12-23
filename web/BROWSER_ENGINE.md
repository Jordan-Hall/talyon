# Browser engine boundary

Both native MT5 and WebTerminal are browser WASM targets. They must share the
browser-owned execution, risk and recovery contract while retaining their
different broker transports. Selecting either engine must keep broker
credentials, trade requests and trade receipts local to that browser account.
Hub remains responsible for CRM and opt-in chart collaboration.

## What the site uses today

This section is current. The sections after it record how the parts were built;
where they differ from this one, this one is right.

One desk serves every page: `trading/desk.ts` (`useDesk`, `useDeskLive`) over
`trading/desk-store.ts`, which holds the login. The Accounts sheet
(`components/AccountsSheet.tsx`) is the only place accounts are added, logged in
to, armed and removed. `/trade/local` is gone and redirects there.

- **Login.** The browser speaks native MT5. It cannot open a TCP socket, so the
  bytes pass through the hub's `/v1/trading/native-tunnel`, already encrypted between
  the browser and the broker. The hub sees neither the password nor the orders.
  WebTerminal is not offered. A refused login is never sent again by itself; a
  dropped line is picked up with the password kept in memory only, unless a
  one-time code was needed. Self-hosters who set `allow_server_trading` let the
  hub keep the login instead (`hosted`).
- **Orders.** `api/browser-desk.ts` answers `/state`, `/watch`, `/bars`,
  `/deals`, `/mutate`, `/one-click`, `/execution/trade-action`, `/arm`,
  `/disarm`, `/settings`, `/trade-groups`, `/rulebook`, `/propguard` and the
  emergency `/orders/batch`. Checks run in Rust (`gd_core`, `wasm_policy/desk.rs`),
  the same code as the apps. An order is written down before it is sent, an
  unanswered one blocks the next until the broker's records settle it, and one
  `client_mutation_id` is never placed twice. No stop or target is required
  unless one of the trader's own rules asks for it.
- **Not in the browser.** Auto signals, strategies, breakeven, trailing, tests
  and the copier run in the apps only. `automates(link)` says which kind of
  login this is, and the pages word themselves by it.
- **Paper accounts** go through the same `BrowserDesk`, with the hub as the
  broker (`api/paper-desk.ts`).

After changing `gd_core` or the codec, rebuild the modules with
`node tools/build-browser-wasm.mjs --release gd_core mt5_native`.

`Trading(hub, runtime)` explicitly selects browser-owned account execution. With a
runtime installed, account lifecycle calls, `/core/*` operations and account
events use that runtime. They never obtain a Hub token, retry through Hub, or
switch engines after failure. Member, channel and markup collaboration calls
still use Hub. The existing trading execution page still constructs `Trading(hub)`; the browser execution provider remains incomplete. The private `/trade/local` page now installs a scoped Native or WebTerminal read owner for direct account and candle reads. It disconnects on member/session replacement or foreground loss, clears form credentials and preserves explicit unknown book completeness and unavailable execution. It never routes broker credentials, read packets or failed connections through Hub.

`WorkerTradingRuntime` owns one dedicated MessagePort and one selected engine:
`mt5-native` or `mt5-webterminal`. The worker must respond using
`protocol: "gd-trading-v1"`, the same `engine` and the caller's integer `id`.

| Direction | Type | Fields |
| --- | --- | --- |
| Client to worker | `request` | `id`, `method`, `path`, optional structured-cloneable `body` |
| Client to worker | `subscribe` | `id` |
| Client to worker | `cancel` | `id` |
| Worker to client | `result` | `id`, `value` |
| Worker to client | `error` | `id`, member-readable `message` |
| Worker to client | `event` | subscription `id`, `event`, `value` |
| Worker to client | `end` | subscription `id` |
| Worker to client | `shutdown` | no request ID required |

The consumer decodes every result using the existing Core API decoder. Replies
for cancelled or unknown IDs are ignored. Cancellation stops waiting; it does
not assert that a broker mutation was undone. The runtime must retain uncertain
mutation IDs and reconcile broker state before another submission. No request is
automatically replayed. The worker owner must call `runtime.close()` on worker
error/termination and when the account or sign-in changes. MessagePort itself
does not report every worker termination.

## Rust runtime required

Installed-app collaboration requests now resolve to the exact HTTPS origin set
by `VITE_HUB_ORIGIN`. Ordinary website requests remain on their own origin.
The installed-app boundary refuses missing/ambiguous origins, alternate paths
and Hub trading requests, including normalized or encoded trading paths. Five
boundary tests and the existing request/stream checks pass. No origin has been
configured for deployment. A 37-resource signed development bundle has been
packaged and verified, using an ephemeral in-memory key. Four packaging tests
cover signature validity, changed resources, original signature-key attributes
and identity mismatches. Release packaging requires an exact HTTPS Hub build
configuration. Internal installed-app routes reload through the bundled start
document. Actual installation, Trusted Types compatibility, Hub
the browser execution provider remain open. Exact-origin Hub CORS passed actual HTTP checks; no deployed installed-app origin has been enabled.

Chrome's [Direct Sockets documentation](https://developer.chrome.com/docs/iwa/direct-sockets)
requires an IWA manifest with `direct-sockets` and `cross-origin-isolated`
permissions. [IWA packaging documentation](https://chromeos.dev/en/web/isolated-web-apps)
describes signed web bundles and the separate isolated-app origin. Packaging
must include the application assets and its collaboration-origin configuration;
adding a manifest alone would leave relative Hub API calls inside the bundle.

`BrowserNativeReadRuntime` now owns an authenticated Native read session and
offers `/status`, `/core/read-baseline` and paused execution status locally.
Its baseline retains exact decimal login/ticket strings and explicit unknown
book completeness and unestablished freshness. `/core/state` and trading
mutations refuse because this baseline does not contain a verified complete
live account book. It is not installed as the application's execution provider.

WebTerminal WASM now exports `webterm_account_read_json`. It validates the
observed account layout, finite amounts, UTF-16 identity text and bounded timezone.
The browser decoder preserves configured and observed server names separately,
keeps a reported zero equity unchanged and retains the exact 64-bit login.
This account read alone establishes no execution authority.

The durable browser host must use one broker-account key across both engines,
preserving the exact login and verified server. Reconnection rotates session
authority without hiding unresolved receipts. Writer takeover must fence the old
worker and preserve its reserved risk. A transaction must commit the dispatching
receipt and reservation together before sending anything; an IndexedDB request
success alone is insufficient. WASM evaluation occurs outside the transaction,
then the transaction rechecks its captured receipt revision and writer epoch.
Cancellation, timeout or crash after possible dispatch retains an uncertain
receipt. Recovery requires broker evidence; absence from an incomplete book
cannot establish rejection. Neither a configured demo label nor initial section
presence supplies verified execution authority.

Codec exports alone cannot provide this contract. A real runtime must implement:

1. Initialization with the chosen engine, broker address and explicit local
   credentials. Current `/connect` UI sends only a Hub account ID; it cannot
   supply broker credentials to a browser-owned session. Credentials must not
   enter collaboration requests, worker errors or logging.
2. `/status` response `{connected:boolean, account_id:number|null,
   transport:string|null}` and `/connect` account lifecycle. A browser session
   needs its own account identity and ownership authority rather than assuming a
   Hub account ID is a broker login.
3. `/core/state` shape from `stateDecoder`: broker account identity, balance,
   equity, timestamp, positions, pending orders, specs, quotes and engine safety
   state. `/core/execution` must expose pause/hard-stop authority.
4. The remaining `/core/*` settings, risk, preview, reviewed mutation, history,
   bars, alerts and strategy APIs. Reviewed submissions retain immutable broker
   snapshots and mutation IDs. The runtime must enforce risk and recovery
   independently of React controls.
5. Account event subscriptions with the existing event names/data and explicit
   termination; cancellation and shutdown must release sockets and session
   secrets without permitting old-account results in a new account.

Native MT5 requires TCP. Ordinary browser pages cannot open those sockets; an
installed Chrome Isolated Web App with Direct Sockets is a separate deployment
and permission boundary. Direct WebTerminal WebSocket connections require a
broker endpoint whose TLS certificate the browser trusts and which accepts the
application's actual Origin. Browser JavaScript cannot override Origin or TLS
trust. No connection path is enabled until its actual browser capability and
broker handshake have been verified.

The Hub supports `[web] broker_websocket_origins` for a bounded list of exact
canonical secure origins. The site CSP adds these only to `connect-src`, and
`GET /v1/site` exposes the same list for browser connection selection. The
default stays empty. This policy configuration does not install a trading
runtime or establish that any broker accepts this application's Origin.

## Read-only WebTerminal connection

`BrowserWebTerminalSession` implements the real socket lifecycle using the
exported Rust `WebTermSession` ABI: static-key session authentication, account
login, validated packet decoding and read-command encoding. The codec owns the
session key. The browser wrapper requires a WSS endpoint, clears its retained
password after encoding the login request, and closes/frees the codec on every
failure or shutdown. It does not arm execution, accept trade commands, discover
broker endpoints or provide the Core risk/settings/recovery runtime.

Each instance owns one authentication lifetime. Abort its owner signal and close
it before changing account or sign-in; an instance never reconnects or reuses
credentials. A command may have only one pending read. Cancelling or timing out
an already sent read closes the entire socket because broker replies identify
the command rather than the request; a late reply cannot be reused by another
read. No retry or Hub fallback occurs.

Lifecycle unit tests use a real loopback RFC6455 socket with an injected test codec to verify
transport sequencing and cleanup. They do not prove broker TLS/Origin acceptance
or cryptographic protocol interoperability. Production socket construction uses
the browser's WebSocket implementation and its actual certificate and Origin
policy; test-only injection does not weaken endpoint validation.

## Generated WASM modules

`src/wasm/engines.ts` lazily imports version-matched wasm-bindgen web bindings from
`src/wasm/generated/mt5_webterm/` and `src/wasm/generated/mt5_native/`. Initialization
is shared per module; failed initialization permits a later retry. Each
WebTerminal connection constructs its own `WebTermSession` after module
initialization. Module caching never shares session keys or account authority.

The production build packages a separate browser-engines entry, lazy JavaScript
chunks and WASM assets without installing a UI execution provider. The Vite build
manifest identifies these artifacts. Compilation requires the generated modules;
tests require their actual WASM bytes and do not substitute modules when absent.

The real-binding checks use independently encrypted Node AES fixtures through the
generated WebTerminal class and inspect the maximum-u64 login packet, read packet
and shutdown state. A combined check runs that actual class through the browser
socket wrapper against the encrypted loopback peer. Native checks exercise its
actual exported framing codec.
They do not prove native TCP support, broker interoperability or complete risk
and recovery behavior. Native WASM also exports the offline opaque read-session codec described below.
It does not provide a browser trading runtime.

## Installed-app native byte transport

`InstalledNativeSocket` requires an `isolated-app:` origin, secure context,
cross-origin isolation and the browser's `TCPSocket` constructor. An ordinary tab
is refused before codec or socket construction. The installed app must configure
the required permissions policy, as described in [Chrome's Direct Sockets
documentation](https://developer.chrome.com/docs/iwa/direct-sockets). This project
does not yet package or install an IWA.

The boundary validates the opened readable/writable streams and releases their
locks before closing the socket, following the [Direct Sockets
specification](https://wicg.github.io/direct-sockets/). Native reads use the actual
Rust incremental decoder, feeding at most 1024 bytes between draining queued
packets. Partial headers and payloads survive chunk boundaries; malformed input,
incomplete EOF, cancellation and operation timeouts close the transport. Writes
are not retried. Stream acceptance confirms only byte transport, not broker
authentication or trade execution.

Tests combine browser-API-shaped stream fixtures with the actual generated native
WASM class. They cover fragmentation, a 300-frame burst, queue overflow, negative
length, incomplete EOF, opening/read/write cancellation, and lock/decoder cleanup.
They do not prove installed Chrome permission behavior or real TCP/broker
connectivity. Integrating the native read-session lifecycle with this transport,
risk, recovery and arming remains required work; this transport installs no
trading UI provider and never falls back to Hub.


## Offline opaque native read session

The generated native module exports `NativeReadSession(login, password,
profile_json)`. Login is a canonical positive decimal u64 string. The profile
retains the native `LoginProfile` JSON grammar, including an exact numeric account
login; a JavaScript caller must preserve that JSON integer without rounding.
Client/server build and expected account checks run before hello. This class
performs no I/O and leaves the native live opt-in policy unchanged.

`hello(nonce, random)`, `auth(challenge16, nonce, otp?)` and `sync(unix_seconds)`
produce framed packets in order. `accept(command, sequence, flags, body)` validates numeric packet fields, startup command,
sequence and flags, consumes encrypted synchronization fragments, and enters
`ready` only after verifying the account login and finite ledger values. An empty
PING does not advance the RX cipher. Certificate authentication is unsupported and
closes the session. The complete verified synchronization state stays in Rust for
later catalog/position projections; `account_json()` currently exposes only the
account, with login as a string.

`read(command, body)` permits only commands 10, 51, 52, 101, 102 and 105. It cannot
send password changes or trades. RX and TX cipher positions remain independent;
TX continues from the sync request. Completed read replies return a `NativePacket`
with plaintext body. Up to 16 fragmented messages may interleave under one 64 MiB
plaintext buffer limit, enforced before decompression. Account updates verify
identity and preserve read-only restrictions. Errors close the session;
`close()`/`free()` release its owned authentication and cipher secrets. Password
and OTP allocations owned by the Rust WASM binding are wiped; this does not erase
original JavaScript strings.

Native Rust fixtures cover max-u64 login, compressed sync fragments, PING,
sequence/login/status failures, certificate rejection, nonfinite account values,
TX/RX continuity, interleaved replies and aggregate-buffer overflow. Actual WASM
binding checks independently derive synthetic authentication/session responses in
Node and exercise hello/auth/sync/account/read/close. These offline checks do not
prove broker compatibility, installed browser connectivity, complete account
projections, trading risk/recovery, or a usable local trading provider.


## Browser native read-session orchestration

`BrowserNativeSession.connect` combines the installed Direct Sockets transport
with an explicitly supplied actual Rust codec/decoder factory. `nativeReadCodec`
adapts the generated primitive-packet ABI without reserializing TCP packets. The
IWA capability gate runs before codec construction or dialing; profile validation
runs before dialing. Nonces and challenges use WebCrypto. Raw profile JSON passes
to Rust without parsing/reencoding its u64 login in JavaScript.

One startup deadline spans socket opening, hello, authentication and account
synchronization. Cancellation, protocol failures, timeout or EOF close the socket
and free session/decoder ownership; requests are never retried. Read replies must
match both command and sequence. `read` supports 51, 52, 101, 102 and 105; `ping`
sends command 10 and confirms only acceptance by the byte transport. `account`
returns the current verified account projection and updates from validated
command 55 messages. Observer failures or buffer mutations cannot change another
observer's frame or a pending read result. External parser/transport diagnostics
are replaced by controlled messages.

Actual generated-WASM tests exercise this class against independently encrypted
in-memory TCP stream fixtures, including full-u64 login, shared startup deadline,
account identity/read-only updates, reply correlation, cancellation, sanitized
errors, and observer isolation. Fixtures do not establish real IWA installation,
broker compatibility, or successful network authentication. This class has no Hub
token or fallback, retains no JavaScript password/OTP field, and installs no UI
trading provider. Risk, recovery and mutation execution remain required work.

### Initial native synchronization snapshot

`NativeReadSession.initial_snapshot_json()` returns schema version 1, decoded by
`nativeReadSnapshot` independently of `CoreState`. It preserves unsigned broker
identifiers and raw volume units as canonical decimal strings, with exact decimal
lot values. Signed record identifiers and broker clock values remain decimal
strings too. Catalog price and margin fields must be finite; `broker_tick_value`
retains its original conversion context rather than claiming account currency.

This is an initial synchronization baseline: completeness is unknown and live
freshness is not established. Missing account terms and timezone remain null.
Routing timezone is the existing protocol offset in minutes, bounded to -840..840.
`profile_server` and `profile_mode` are declared login-profile metadata, not broker
verification or permission to trade. Baseline `read_only` is as of synchronization;
subsequent account updates retain their separate sticky restriction in the current
account accessor. Command 55 catalog/order/position updates are not applied to this
baseline. It supplies no quotes, equity, usable margin, execution admission, armed
state, or provider for the trading UI.

## Shared policy WASM checkpoint

The build script generates `gd_core` alongside both protocol modules, using
the wasm-bindgen version each workspace's own lockfile pins. `src/wasm/policy.ts` loads
the module and validates its results. Protected entry risk, budget sizing and
partial-close volume reuse native Rust arithmetic. Supply original JSON when
identifiers exceed JavaScript's safe integer range. Parsing and reserializing
a rounded identifier cannot recover its original value.

This calculator accepts caller-supplied inputs and grants no admission authority.
A local execution provider still needs verified live state, atomic durable
receipts and reservations, admission checks, and broker-evidence recovery before
trade dispatch. The default application still uses `Trading(hub)`.

The developer route `/__wasm_verify` in `tools/web_verification.py` exercises the
production modules under the site CSP without broker connections or mutations.
Its synthetic browser check passed for all three modules on 2 October 2026.

## Production read-runtime bundle

The independent `browser-runtimes` production entry exports both local read
runtimes and their actual WASM dependencies. It does not install an execution
provider in the application. Native quote observations now preserve raw sparse
fields, explicit zeros, exact server seconds, masks and extension integers;
absent fields never supply a zero or carry a previous price. The bounded decoder
passed the complete 121-test native library and two actual-WASM web checks.
Catalog scaling, freshness and execution authority remain separate requirements.

Native M1 history preserves exact server seconds and volume units. Its bounded
decoder passed the 124-test native protocol library and two actual-WASM checks.
The WebTerminal history reader accepts an explicit symbol, timeframe and broker
server interval. It does not infer UTC, candle closure or a broker symbol identity
from the caller's request.

Full WebTerminal specification reads bind command 18 to the immutable command-34
catalog and selected names. Tick value retains its broker-reported context.
Both specification and history decoders passed two actual-WASM checks each.

The WebTerminal read runtime now owns a Rust live-book mirror. It queues observed
command-10 updates until the one-time command-4 login seed arrives, then replays
them in order. A removal observed before the seed cannot resurrect an order.
Exact tickets and volume units remain decimal strings, including market orders.
Malformed or oversized updates discard the mirror and close the owned session.
The mirror starts observing after the account read; it always reports unknown
completeness and unestablished freshness. It grants no execution authority.

This unit passed all 68 WebTerminal protocol tests, two actual-WASM mirror checks,
and 29 focused SDK/runtime checks. TypeScript and the 122-module production build
passed. The full integrated web suite passed 406 tests across 73 files after this unit.


The native read runtime also owns a catalog-bound quote-price view. Bid and ask
observations retain separate raw integers and broker clocks. Explicit zero,
crossed quotes and integers outside exact JavaScript numeric precision have
explicit states; none becomes an executable quote. Catalog identity or precision
changes discard the previous observations. The immutable synchronization
baseline is unchanged, and session closure clears the view.

This checkpoint passed all 135 native protocol tests, 31 focused web checks and
the full 413-test web suite across 75 files. TypeScript and the 126-module
production build passed, with native asset `mt5_native_bg-DDyUV4Dd.wasm`.
The application still requires its complete local execution provider and broker
acceptance; these read projections grant no execution authority.
