# Order flow

Order flow shows what the market's resting orders and trades are doing: a
heatmap of resting size over time behind the price chart, bubbles where
volume traded, delta and cumulative delta, footprint (cluster) bars, volume
profiles, a depth ladder with one-click trading, a smart tape, and marks for
large lots, sweeps, stop runs, icebergs, absorption and pulled size.

Research and the feature checklist it answers: `docs/ORDERFLOW_RESEARCH.md`.

## Where the data comes from

The engine and every view are the same whatever the source; only where the
engine runs changes. Each frame stream starts with a `meta` frame whose
`source` says, in plain words, what the data is. Users never see a data
vendor's name. Venues are "Exchange 1", "Exchange 2", "Exchange 3".

| Route | Instruments | Engine runs | Who pays for data | Label shown |
|---|---|---|---|---|
| Hub public feeds | BTC (three public exchange feeds, merged) | gd-hub | nobody (public data) | "Exchange data" |
| Bring your own data | Gold: COMEX GC / MGC futures | the member's device (WASM / JNI) | the member's own subscription | "COMEX gold futures order flow" |
| Brand-licensed hub | Gold: GC / MGC | gd-hub, per brand | the brand (its own CME licence) | "COMEX gold futures order flow" |
| Broker depth | Whatever the MT5 broker publishes | the device | nobody | "Broker depth: this broker's own liquidity, not the whole market" |

**Broker depth** comes from the desk's native MT5 link (command 52 after a
106 subscription, decoded by mt5-open). It is read on the history session,
never on the session orders go on, and only while someone asks
(`GET /orderflow/broker-depth?symbol=`, which stops a minute after the last
ask). Each answer's `message` goes to a device session on the
`broker_depth` preset. The book is rebuilt from signed volume changes and sent
whole after every record (`gd-core/src/broker_depth.rs`). It is off
(`Settings.broker_depth`) until these are checked against a live broker:
non-empty books, that volumes are changes rather than totals, what entry
types 3 and 4 carry (they are counted, never shown), the volume unit, and the
two record header fields. Only an empty-book reset has been seen live so far.
No phone or web chart asks for it yet.

Bring-your-own data never passes through our servers: the member's key stays
on the device (Android Keystore; in the browser, memory or sessionStorage
only), is never logged and never sent to the hub. That is what keeps it the
member's own personal use rather than redistribution.

## Data flow (BTC)

```
three public WebSockets ─► gd-hub orderflow task
   (book + trades per venue)      │ gd-orderflow readers: text → BookMsg / Trade
                                  │ gd-orderflow Engine (receive time is the clock)
                                  │   per-venue books, gap checks, resync requests
                                  │   heat columns 1 s, trade columns 1 s, bars 1 min,
                                  │   ladder 2/s, tape, marks, status
                                  ▼
                       rolling store (memory, byte-capped; optional disk files)
                                  │ encode per venue choice (cached per mask)
                                  ▼
                 /v1/stream (WebSocket / SSE): opt-in, lossy, never a resume point
                 /v1/orderflow/history: past frames for scrolling back and replay
                                  ▼
                 web / Android / React Native renderers
```

### The engine (`crates/talyon-orderflow`)

Pure Rust, `no_std` + `alloc` logic, no clock, no sockets. Prices are
integers in the instrument's price unit (BTC: cents); sizes are integers in
its size unit (BTC: satoshi). Two runs over the same input give the same
frames byte for byte (tested).

- **Books** (`book.rs`): one per venue, three continuity rules: update ids
  (diffs held until a REST snapshot, then replayed; a missing id is a gap),
  feed sequence (the reader flags a jump in the connection's sequence), and
  checksum (CRC-32 of the top ten levels after every diff). After a gap the
  book is stale, is left out of every merge, and the host is told to fetch a
  snapshot or resubscribe.
- **Merged book**: each venue keeps its own sizes (fixed arrays of four), so
  any choice of venues is a sum. A venue quoted in USDT follows the USD
  reference venue by a slowly averaged price gap (shown in `status`).
- **Heat columns**: resting size per $1 cell, ±$300 around the mid, sampled
  at each 1 s boundary; colour scale from a decaying histogram (20th and
  98.5th percentiles) per venue choice.
- **Trade columns**: buy and sell volume per $1 per second (the bubbles).
- **Bars**: 1 minute footprint (buy and sell per $1), OHLC, delta, session
  cumulative delta (sessions are UTC days). Clients merge into longer bars.
- **Ladder**: 40 rows each side of the mid at $1, size per row, volume traded
  at the row this session and in the last minute.
- **Tape**: trades of one venue and side within 20 ms joined into one print
  (fills, levels taken, low/high, size-weighted price).
- **Detectors** (`detect.rs`): large lot (≥ 2 BTC print), sweep (≥ 4 levels,
  ≥ 0.5 BTC), stop run (a sweep through the 15-minute high or low), iceberg
  (≥ 3 refills after trades, traded ≥ 2× the most shown, ≥ 1 BTC), absorption
  (≥ 15 BTC one side in 5 s with ≤ $5 of movement), pulled (≥ 10 BTC removed
  with no trade at the price). All infer from aggregated depth: they say what
  they saw, not what someone intended.
- **Studies** (`json_api.rs`): cluster analysis (diagonal imbalance with a
  ratio, stacked imbalances), volume profile (POC, value area, developing
  POC), bar merging. Exposed to clients through WASM and JNI.
- **Device session** (`json_api::Session`): the whole engine on a device, for
  data that must not pass through our servers. It returns the same frames.

### Venue notes (BTC)

| Venue | Symbol | Price tick | Size | Continuity | Trade side |
|---|---|---|---|---|---|
| 1 | BTC-USD | $0.01 | 8 places | connection `sequence_num` across all channels | field is the maker's side |
| 2 | BTC/USD (older APIs XBT/USD) | $0.10 | 8 places | CRC-32 checksum, depth 100 | taker's side |
| 3 | BTCUSDT (USDT, not USD) | $0.01 | 5 used, 8 printed | `U`/`u` update ids + REST snapshot | `m` = buyer is maker, so `true` is a sell |

The maker/taker meanings were checked against the recorded book. Venue 3's
REST snapshot is usually newer than its diff stream; the book stays
"syncing" until a diff reaches past the snapshot, so trades are never drawn
against a book from the future.

## Frames (version 1)

Every frame: `{"type":"orderflow","v":1,"sym":"BTCUSD","k":<kind>,...}`.
Prices are integers: divide by `10^pd`. Sizes are lots: one lot is
`lot / 10^qd` coins (BTC: 0.0001). Any non-zero size is at least one lot.

| `k` | Fields |
|---|---|
| `meta` | `source`, `pd`, `qd`, `lot`, `heat_ms`, `bar_ms`, `venues` [{`id`,`label`}] |
| `heat` | `t` bucket start ms, `d` length, `tick`, `p0` price of `q[0]`, `q` lots per cell upwards, `bb`/`ba` best bid/ask (0 none), `bd`/`ad` lots within $50 of the mid, `lo`/`hi` colour scale |
| `trades` | `t`, `d`, `tick`, `r` [[price, buy lots, sell lots]] |
| `bar` | `t`, `d`, `tick`, `o` `h` `l` `c` (null if no trade), `b`, `s`, `cvd` session delta at close, `n` trades, `f` 1 when final, `r` [[price, buy, sell]] ascending |
| `dom` | `t`, `tick`, `bb`, `ba`, `r` [[price, bid, ask, session buy, session sell, recent buy, recent sell]] descending |
| `tape` | `p` [[ms, venue, side 1/-1, price, lots, fills, levels, low, high]] |
| `mark` | `what` large_lot / sweep / stop_run / iceberg / absorption / pulled, `t`, `x` venue (-1 merged), `p`, `q`, `a` aggressor 1/-1/0, `r` resting "bid"/"ask"/null, `lo`, `hi`, `n` |
| `status` | `venues` [{`id`, `state` live/empty/syncing/stale, `gaps`, `basis`, `age` ms}] |
| `backlog_end` | none: everything before it was history, everything after is live |
| `gap` | `dropped`: frames this client missed because it fell behind |

Colour mapping for a heat cell of `q` lots: 0 at or below `lo`, 1 at or
above `hi`, `ln(q/lo)/ln(hi/lo)` between. Use a colour-blind-safe sequential
ramp (dark blue → teal → yellow, like cividis), never red/green.

## Hub interface

Brand switches (owner, `PATCH /v1/admin/branding {switches}`, read from
`GET /v1/me`): `orderflow` (BTC from public feeds) and `orderflow_gold_hub`
(the brand's own licensed gold feed). Both off by default.

- `GET /v1/orderflow`: `{"enabled":bool,"symbols":[{"sym","source","pd","qd","lot","venues":[...],"res":[1000,5000,15000]}]}`.
- WebSocket `/v1/stream`: send
  `{"type":"orderflow_subscribe","sym":"BTCUSD","venues":[0,1,2],"kinds":["heat","trades","bar","dom","tape","mark","status"],"back_s":900}`.
  The hub answers `meta`, the backlog (`heat`, `trades`, final `bar`s,
  `mark`s from the last `back_s` seconds, at most 3600, plus the bar in
  progress), `backlog_end`, then live frames. `{"type":"orderflow_unsubscribe"}`
  stops it. A brand with the switch off, an unknown symbol or a hub with
  order flow not running answers `{"type":"orderflow_refused","sym":..,"reason":"off"|"unknown_symbol"|"not_running"}`.
- SSE `/v1/stream/sse?orderflow=BTCUSD&venues=0,1,2&kinds=heat,dom&back_s=600`:
  the same frames as event `orderflow`.
  With `&z=1` everything up to `backlog_end` comes as `orderflow_z` events
  instead: base64 of raw deflate of up to 256 frames, one JSON frame per line
  (about a fifth of the size). Live frames stay plain `orderflow` events.
- `GET /v1/orderflow/history?sym=BTCUSD&from=<ms>&to=<ms>&venues=0,1,2&kinds=heat,trades,bar,mark,tape&res=1000|5000|15000`:
  `{"frames":[...],"truncated":bool}`. Market replay plays these at the
  speed the user picks; a coarser `res` joins heat columns (largest size per
  cell) and trade columns.

Order-flow frames ride beside signals without endangering them: they go
through a separate, lossy queue per stream, carry no id, never move the
resume point, and a slow client loses order-flow frames (and gets a `gap`
frame) rather than its signals.

## Clients

Each client draws from frames only, so the same renderer serves every route.

- **Aligning to the chart.** Exchange or futures prices are not the
  broker's chart prices. Each client shifts frame prices by a live offset,
  `chart mid − order-flow mid` (averaged), shown as "Aligned to your chart:
  −$12.40". For gold the label is "COMEX gold futures order flow, aligned to
  spot by −$X". One-click orders from the ladder convert the clicked price
  the same way and go through the app's existing order path (stale-quote
  guard, stop and target at the broker, the confirm sheet).
- **Web** (`web/src/orderflow/`, over SSE: a browser cannot put a bearer
  header on a WebSocket): heatmap canvas behind the price chart (each 1 s
  column coloured once into an offscreen canvas), bubbles, best bid/ask,
  marks, cumulative delta pane with bid/ask imbalance, ladder, footprint
  (sold × bought, delta, volume, imbalance with stacks; 1/5/15/60 min),
  profile (session, visible, fixed; POC, value area, developing POC),
  smart tape with filters, replay from history at 1× to 60×, and the
  non-professional questions for brand-licensed gold. Footprint imbalance,
  profile and bar merging run in the shared Rust engine (WASM).
- **Android** (`android/shared/.../orderflow/`): heatmap drawn into one
  cached bitmap behind the candles, bubbles, bid/ask lines, marks, delta
  pane, ladder (tap a row for the order sheet), settings; gold from the
  member's own data (`orderflow/sources/`, docs/ORDERFLOW_GOLD.md) or the
  brand's.
- **React Native** (`mobile/rn/src/components/OrderFlow.tsx`, `OrderFlowStudies.tsx`): bid/ask lines
  and heat behind the candles on short timeframes, bubbles, the delta pane,
  a standalone heatmap, the ladder (taps open the existing ticket), venue
  chips, marks in words, footprint bars (sold × bought, delta, volume,
  imbalance with stacks; 1/5/15/60 min), the volume profile (session or the
  chart's window; POC, value area), the smart tape, and market replay from
  `/v1/orderflow/history` at 1× to 60× (host `getOrderflowHistory`). The
  footprint and profile rules are TypeScript ports of `footprint.rs` and
  `profile.rs` (`src/domain/orderflow-studies.ts`). Frames come through the
  Android host (`subscribeOrderflow`, `DeskOrderflow` event). Not yet: gold.

Settings (all clients): which venues, heat resolution, colour scale
(automatic, or fixed `lo`/`hi`), bubble minimum size, large-lot size, tape
minimum size, footprint mode (buy × sell, delta, volume, imbalance with
ratio, stacked count), profile range (session, visible, fixed), detector
thresholds.

## Gold

Members bring their own CME data, or a brand with its own licence serves
it; the routes, providers, roll rule and keys are in
[ORDERFLOW_GOLD.md](ORDERFLOW_GOLD.md). The engine presets are
`comex_gold` (prices to $0.10, whole contracts, labelled "COMEX") and
`broker_depth`. The engine reads dxLink itself (`gd-orderflow/src/dxlink.rs`),
so the browser and the hub share it; Android has its own reader in Kotlin.

**On the website**, a member's own provider address must be allowed by the
site's security policy, or the browser refuses to connect. The hub already
has an operator-set list of exact `wss://host` origins for this
(`[web] broker_websocket_origins`; no wildcards, by design). Add each data
provider host members use, for example `"wss://demo.dxfeed.com"` for the
demo, then restart the hub. Until then the web panel says the page could
not open a connection to that address. The installed web app already
allows `wss:`.

## Performance (measured 3 October 2026)

- Engine: about 175,000 normalised events a second, readers about 100,000
  messages a second (release build, `cargo run --release -p gd-orderflow
  --example replay_bench`), against about 100 events a second from the
  three BTC venues.
- Hub to member: about 7.8 KB/s with every kind (ladder 4.3, heat 2.5,
  bars 0.4, tape 0.4, the rest under 0.2), one frame set per second plus
  the ladder twice a second; 90 s live, no gaps
  (`cargo run -p gd-hub --example orderflow_live -- 90`).
- Web drawing (script cost with a no-op canvas, one hour on screen: 3600
  columns × 600 cells and 10,800 bubbles): 5.8 ms a frame, 0.05 ms per new
  column, 81 ms to recolour every column. Real browser frame rates were not
  measured here.

## Tests

- `cargo test -p gd-orderflow`: books (buffering, gaps, resync, checksum),
  every aggregation, detectors, frames, presets, dxLink, the roll rule, and
  replays of ten seconds of recorded data from the three venues (every book
  syncs; a dropped message on each venue is caught; same input, same
  frames).
- `cargo test -p gd-hub`: window caps, history, the switches, the stream
  (backlog, unsubscribe, a flooded member still gets signals), and
  brand-licensed gold (certification, other brands, usage report).
- Web vitest (order flow, real WASM), React Native node tests. Kotlin unit
  tests are written but were not run (no Gradle run on this machine).
