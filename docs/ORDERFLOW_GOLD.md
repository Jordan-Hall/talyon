# Gold order flow: bring your own data

Spot gold (XAUUSD) has no central order book, so its order flow comes from
COMEX gold futures (GC, 100 oz; MGC, 10 oz). Talyon holds no CME licence, so
a member who wants gold order flow brings their own real-time CME
subscription. The data then goes from the member's provider straight to the
member's phone, with the member's own key, and the order flow is worked out on
the phone.

This page covers which providers work, how each connects, how the app picks
the contract month, and how the futures are lined up with the spot chart. The
frames, the engine and the hub routes are in `docs/ORDERFLOW.md`.

## The rule

- Gold depth and trades never pass through the hub or any Talyon server.
- The member's key is stored only on the phone, encrypted with a key that
  lives in the Android Keystore. It is never logged, never sent to the hub and
  never copied anywhere else.
- The screen says, in these words: "You need your own real-time CME data
  subscription for non-professional use. Your key stays on this phone,
  encrypted. Talyon never sees it and it is never sent to our servers."

A brand that holds its own CME licence can switch on its own licensed feed
instead (`orderflow_gold_hub`, see `docs/ORDERFLOW.md`). That route runs on
the hub and is the brand's responsibility.

## Providers

| Provider | Browser | Android | Sign-in | Depth | Aggressor side | Cost to the member (as published) | Verdict |
|---|---|---|---|---|---|---|---|
| dxFeed (dxLink) | Yes (WebSocket) | Yes (WebSocket) | Token in an `AUTH` message | Order events: price levels (`glbx`) or every order (`GLBX`) | Yes: TimeAndSale `aggressorSide` | Not published: dxFeed sells retail CME access through its store and partners; contact dxFeed | **Implemented** |
| Databento (Live) | No: plain TCP only | Yes (TCP socket) | Challenge and response: the key is never sent | MBP-10 (top 10 levels each side); MBO available | Yes: `side` on trades (A sell, B buy, N none) | CME non-professional live plan, "starting at $32.65/month" in one announcement and "$36.50/month" in Databento's pricing text; CME fees passed through | **Implemented** (Android). The web would need a desktop gateway |
| Rithmic (R\|Protocol) | Possible (WebSocket and protobuf) | Possible | Rithmic user and password, through an approved app | Price levels | Yes | Through the member's futures broker | **Stub: needs vendor approval** (conformance test) |
| CQG (WebAPI) | Possible (WebSocket and protobuf) | Possible | CQG login, enabled for the app by the member's FCM | Price levels | Yes | Through the member's futures broker | **Stub: needs vendor approval** (conformance test, FCM enablement) |
| Barchart (ddfplus / OnDemand) | Yes (WebSocket JS SDK) | Possible | Username and password issued by Barchart | Level II (price levels) | Not in the trade messages | By agreement with Barchart | **Stub: needs vendor approval**. Trades also lack the aggressor side |
| MT5 broker depth | No | Not yet | The member's MT5 account | The broker's own book | No | Free | **Stub**: the MT5 library can subscribe, but the engine does not pass it to the app yet |

### dxFeed (dxLink): implemented

Evidence: the dxLink AsyncAPI specification, version 1.0.2
(<https://github.com/dxFeed/dxLink>, `dxlink-specification/asyncapi.yml`);
dxFeed's dxLink page (<https://kb.dxfeed.com/en/market-data-api/dxlink.html>);
the QD event model (<https://kb.dxfeed.com/en/data-model/qd-model-of-market-events.html>);
the CME symbology notice (<https://dxfeed.com/changes-in-cme-and-cfe-futures-symbology/>).

- **Address**: the member enters the `wss://` address dxFeed gave them. The
  public demo is `wss://demo.dxfeed.com/dxlink-ws`. Only `wss://` is accepted.
- **Messages** (JSON; channel 0 is the connection itself):
  1. Client `{"type":"SETUP","channel":0,"keepaliveTimeout":60,"acceptKeepaliveTimeout":60,"version":"0.1-talyon/1.0"}`; the server answers with its own `SETUP`.
  2. Client `{"type":"AUTH","channel":0,"token":"…"}`; the server answers `AUTH_STATE` with `AUTHORIZED` or `UNAUTHORIZED`. The server may send `UNAUTHORIZED` first to say a token is needed.
  3. `{"type":"CHANNEL_REQUEST","channel":1,"service":"FEED","parameters":{"contract":"AUTO"}}`, answered by `CHANNEL_OPENED`.
  4. `FEED_SETUP` with `acceptDataFormat` `COMPACT` and the fields this app reads (`acceptEventFields`); the server confirms with `FEED_CONFIG`, whose field lists decide how COMPACT data is read.
  5. `{"type":"FEED_SUBSCRIPTION","channel":1,"add":[{"type":"Quote","symbol":"/GCZ26:XCEC"},{"type":"TimeAndSale","symbol":"/GCZ26:XCEC"},{"type":"Order","symbol":"/GCZ26:XCEC","source":"glbx"}]}`.
  6. `FEED_DATA` follows. COMPACT data alternates an event type and a flat array of values in the `FEED_CONFIG` field order. The schema names the array `events`; its examples use `data`. The app reads both.
  7. Either side sends `{"type":"KEEPALIVE","channel":0}` if it has sent nothing else within the timeout. The app sends one every 20 seconds. OkHttp's WebSocket ping does not count as a dxLink message.
- **Depth**: `Order` events with a `source`. For CME Globex, `GLBX` is full
  order depth and `glbx` is the price-level book. The member picks it; the
  default is `glbx`. dxFeed also offers a separate `DOM` service
  (`DOM_SNAPSHOT` with aggregated price levels). The app does not use it.
- **Order events** carry `index`, `orderSide` (BUY/SELL), `price`, `size` and
  `eventFlags`: TX_PENDING 0x01, REMOVE_EVENT 0x02, SNAPSHOT_BEGIN 0x04,
  SNAPSHOT_END 0x08, SNAPSHOT_SNIP 0x10 (values from dxFeed's EventFlags).
  The app sums orders into price levels (`DxOrderBook`):
  - An order seen again first comes off its old price, then goes on at the new one.
  - A removal flag, or a size of 0 or NaN, removes the order.
  - Events from SNAPSHOT_BEGIN to SNAPSHOT_END or SNIP become one engine `snapshot`.
  - Changes held while TX_PENDING is set become one `diff` when the transaction ends, with size 0 for emptied levels.
  - If the server never marks a snapshot, the first finished change sends the whole book as a snapshot.
- **Trades**: `TimeAndSale`, using `aggressorSide` (BUY, SELL or UNDEFINED).
  The app skips:
  - corrections and cancels (`type` not NEW);
  - spread legs;
  - invalid ticks;
  - removals.

  When the side is UNDEFINED, a print at or above the offer counts as a buy
  and one at or below the bid as a sell. Anything else is dropped, since the
  engine needs a side.
- **Numbers**: prices may arrive as `"NaN"` or `"Infinity"`. Prices become
  tenths of a dollar by rounding (2650.1 × 10 is 26500.999…, so truncating
  would be wrong). Sizes are whole contracts.
- **Symbols**: `/<root><month code><two-digit year>:XCEC`, for example
  `/GCZ26:XCEC` (December 2026) and `/MGCZ26:XCEC`. dxFeed also lists a
  continuous `/GC:XCEC`. The app subscribes to the explicit month from the
  roll rule below, so it knows which contract it is showing.
- **After a gap**: when the engine asks for a snapshot, the app removes and
  re-adds the Order subscription, so the book is sent afresh.

### Databento (Live): implemented for Android

Evidence: Databento's own open-source clients:
- `databento-rs`, `src/live/protocol.rs` (<https://github.com/databento/databento-rs>): the gateway address, sign-in and messages.
- `dbn`, `rust/dbn/src/record.rs` and `enums.rs` (<https://github.com/databento/dbn>): record layouts and types.

Pricing and plans:
- <https://roadmap.databento.com/announcements/live-cme-data-is-now-open-to-all-users-starting-at-3265month>
- <https://databento.com/blog/introducing-new-cme-pricing-plans>

The WebSocket feature request: <https://roadmap.databento.com/b/n0o5prm6/feature-ideas/websocket-api-for-live-data>.

- **Transport**: plain TCP to `glbx-mdp3.lsg.databento.com:13000`. Databento
  offers no WebSocket for live data (it is an open feature request), so a
  browser cannot connect. A phone can.
- **Sign-in**:
  1. The gateway sends a greeting line, then `cram=<challenge>`.
  2. The phone answers `auth=<SHA-256 hex of "challenge|key">-<last 5 characters of key>|dataset=GLBX.MDP3|encoding=dbn|compression=none|ts_out=0|client=…`.
  3. The gateway replies `success=1|session_id=…`, or `success=0|error=…`.

  The key itself never crosses the network.
- **Subscribe**: `schema=mbp-10|stype_in=raw_symbol|symbols=GCZ6|snapshot=0|is_last=1`,
  then `start_session`.
- **Data**: DBN, little-endian:
  - Metadata header: `DBN`, a version byte, a 4-byte length, then the metadata, which is skipped.
  - Each record starts with its length in 4-byte words and its type.
  - MBP-10 records (type 0x0A, 368 bytes) carry the event (price, size, action, side) and the top 10 bid and ask levels after it.
  - Prices are fixed-point with 9 decimals.
  - Error (0x15) and system (0x17) records carry text.
- **Depth**: the app turns successive top-10 books into one snapshot, then
  diffs. A level that drops below the tenth looks like it was pulled. That
  is the limit of MBP-10. MBO (every order) is available from Databento for
  a fuller book later.
- **Trades**: MBP-10 records with action `T`. The side is the aggressor:
  `B` is a buyer, `A` a seller, `N` unknown (dropped).
- **Contract**: Databento's raw CME symbols use one year digit (`GCZ6`), the
  same as the engine's symbol.

### Rithmic: stub, needs vendor approval

R|Protocol is Rithmic's WebSocket and protocol-buffers API, built for
browsers and mobile apps. Production access requires the app to pass Rithmic's
conformance test, and it then connects through the member's broker.
Talyon has not been through it.

Evidence: <https://www.rithmic.com/apis>;
<https://community.optimusfutures.com/t/rithmic-api-features-access/4899>.

### CQG: stub, needs vendor approval

CQG's WebAPI uses WebSocket Secure and protocol buffers. CQG requires a formal
conformance test before an app may reach production. Each end user must also
be enabled for the conformed product by their FCM.

Evidence: <https://partners.cqg.com/api-resources/web-api>;
<https://partners.cqg.com/api-resources/web-api/testing>;
<https://github.com/cqg/WebAPIPythonSamples>.

### Barchart: stub, needs vendor approval

Barchart's `marketdata-api-js` streams over WebSocket with a username and
password that Barchart issues by agreement. ddfplus logins come from
Barchart, too. Level II is aggregated price levels. Its trade messages do not
carry the aggressor side, which order flow needs.

Evidence: <https://github.com/barchart/marketdata-api-js>;
<https://github.com/barchart/ddfplus-java-api/blob/master/ddfplus-examples/README.md>.

### MT5 broker depth: stub until the engine passes it on

The MT5 library in `broker-wire` can ask a broker for its book:
- `mt5-session/src/client.rs`, `subscribe_depth` and `take_depth_updates`: the subscription, and records of command 52.
- `mt5-native/src/depth.rs`: the decoding. Entry types are 0 reset, 1 sell book, 2 buy book, 3 sell market, 4 buy market.

Two things are missing:
- Nothing in gd-core or `EngineNative.kt` passes these records to the app.
- The library's own notes say only empty broker books have been checked; books with orders in them still need checking against a live broker.

A broker's book is only that broker's liquidity and carries no aggressor side.

Until both are done, `BrokerDepth.AVAILABLE` is false and the choice is
hidden. When it is on, it uses the engine's `broker_depth` preset and is
labelled exactly "Broker depth: this broker's own liquidity, not the whole
market".

## Getting your own data (for members)

Prices as published on 15 Nov 2026; check the provider's page. The app walks a
member through this (Order flow settings, "Get or connect your gold data"); the
text lives in `orderflow/sources/GoldDataGuide.kt`.

**Cheapest workable option: Databento, Standard plan, live CME Globex.**
- Buy: the Standard plan, about $199 a month (<https://databento.com/pricing>;
  an older post, <https://databento.com/blog/introducing-new-cme-pricing-plans>,
  said $179). Live CME data is on the Standard plan. CME's fee for personal
  use is "included with Standard plan (up to 2 devices)", and Databento adds
  2.9% card processing (<https://databento.com/docs/portal/live-data>).
  Usage-based live CME pricing ended on 16 Apr 2025, and the "from $32.65 a
  month" announcement
  (<https://roadmap.databento.com/announcements/live-cme-data-is-now-open-to-all-users-starting-at-3265month>)
  is the old pass-through licence fee, not a plan price. Do not quote it to members.
- Data: dataset `GLBX.MDP3` (CME Globex), schemas `mbp-10` (10 levels each
  side) and `trades` (aggressor side). The app uses the live feed over TCP.
- Non-professional declaration: in the portal, Plans and live data, "Activate
  live data", then CME's short licence questions. Choose personal use: data
  "solely for a non-professional individual's own investment decisions,
  research, or educational purposes", not shared, not for profit. CME decides
  the final classification, and a wrong one is billed back at professional
  rates (<https://www.ice.com/publicdocs/CME_Self_Certification_Form.pdf>).
  Fees are paid monthly in advance and can be stopped at any time.
- Key: portal, API keys, create a key. Minimum: one month of the plan.
- Not confirmed: whether CME approval is instant for personal use (Databento
  lists CME as not instant), and whether UK/EU members have any extra form.

**Alternative: dxFeed, real-time CME/COMEX for individuals.**
- dxFeed sells through <https://get.dxfeed.com> and its individuals page
  (<https://dxfeed.com/support-for-individuals/>), and lists CME "Price Level
  Book" and "Full Order Depth" (<https://dxfeed.com/market-data/futures/cme/>).
  It publishes no price. A Bookmap post from Dec 2024 reported $29 a month for
  one exchange and $79 for the CME group, but that is for Bookmap, and whether
  CME's non-professional fee is on top, and whether an individual can get a
  dxLink token at all, was not confirmed. The member must ask dxFeed.
- Fees on top (CME, non-professional, per exchange per month, as quoted by
  third parties for 2026): Level 1 about $1.55, Level 2 (depth) about $12.10.
  These differ between sources; check CME's schedule.
- Verdict: possibly cheaper, but not self-service. Offer it as the second
  choice until a member has a token working.

## Which contract: the roll rule

COMEX gold trades most in the even months: February, April, June, August,
October and December (codes G, J, M, Q, V, Z).
- **First notice day**: the last business day of the month before the contract month.
- **Last trading day**: the third last business day of the contract month.

Traders leave the front month before first notice day, so they are not handed
metal, and trading moves to the next even month.

**Rule** (`GoldRoll.active`): use the nearest even month whose first notice
day is more than 5 business days away. From the 5th business day before it,
use the next even month. MGC follows the same months.

Examples:

| Contract | First notice day | The app moves to the next month on |
|---|---|---|
| October 2026 (GCV6) | Wed 30 Sep 2026 | Wed 23 Sep 2026 |
| December 2026 (GCZ6) | Mon 30 Nov 2026 | Mon 23 Nov 2026 |
| February 2027 (GCG7) | Fri 29 Jan 2027 | Fri 22 Jan 2027 |

On 3 October 2026 the app shows December 2026 (GCZ6, `/GCZ26:XCEC`).

Business days here are Monday to Friday. Exchange holidays are not counted,
so around one the roll can come a day early. Sources: COMEX rulebook chapter
113 (<https://www.cmegroup.com/rulebook/COMEX/1a/113.pdf>) and the gold
futures FAQ (<https://www.cmegroup.com/trading/metals/precious/faq-gold-enhanced-delivery-futures.html>).

## On the spot chart

- **Engine**: one `comex_gold` session per connection. Prices are in tenths
  of a dollar and sizes in contracts; the venue is "COMEX" and the source is
  "COMEX gold futures order flow".
- **Runner**: `GoldOrderFlowRunner` feeds the engine and calls `advance`
  every 250 ms off the main thread. Frames go into the same `OrderFlowStore`
  and drawing the hub's order flow uses.
- **Lost connection**: the runner sends `reset` (the book is stale) and the
  chart says it is reconnecting. The runner connects again after 1, 2, 5, 10,
  then 30 seconds. The new connection's snapshot brings the book back.
- **Refused key**: the runner stops and says why.
- **Basis**: every second, while both prices are live, the app averages spot
  mid − futures mid over the last 120 samples. The same alignment code as
  Bitcoin is used. The label reads "COMEX gold futures order flow, aligned to
  spot by −$X".
- **Ladder**: the ladder shows futures prices. Tapping a row converts the
  price to spot by the same offset and opens the usual order ticket, with its
  stale-price guard, stop and target at the broker, and confirmation.

## Where the code is

`android/shared/src/main/java/com/golddesk/mobile/orderflow/sources/`:

| File | What |
|---|---|
| `GoldSource.kt` | `GoldSource`, normalised `GoldMsg`, providers and what each needs |
| `GoldRoll.kt` | Contracts, symbols, first notice and last trading days, the roll rule |
| `DxLink.kt` | dxLink messages, decoding (FULL and COMPACT), Order aggregation, trade conversion |
| `DxLinkSource.kt` | The dxLink connection (its own OkHttp client, no shared interceptors) |
| `Databento.kt` | Databento sign-in, DBN reading, MBP-10 to snapshot and diffs, the TCP connection |
| `UnsupportedGoldSource.kt` | Rithmic, CQG, Barchart: says why, never connects |
| `GoldOrderFlowRunner.kt` | Engine session, 250 ms ticks, reset and reconnect, frames into the store |
| `CredentialVault.kt` | AES-256-GCM key in the Android Keystore; ciphertext in its own preferences file |
| `GoldOrderFlow.kt` | Saved choices, the phone-wide runner, "Test connection", the brand route check |

The screens are in `orderflow/GoldOrderFlowUi.kt`: the source choice in
order-flow settings on a gold chart, and "Connect your gold data".
