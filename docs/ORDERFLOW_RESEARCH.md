# Order flow research: CME gold data and the Bookmap / DeepDOM / ATAS feature set

Prepared 3 October 2026 for Talyon. Web research only, no code changed.
Currency: figures are US dollars as published. GBP figures assume $1 = £0.75, which is my assumption, not a quoted rate.

Confidence key: [P] read on a primary page this session (CME fee list, vendor pages). [S] from a search summary or third-party review, check before relying on it. [?] not found, needs a quote.

---

## (a) Recommended way to get CME gold data, with costs and steps

### The short version

1. XAUUSD (spot gold) has no central order book. It is traded over the counter between banks and brokers, so every broker shows a different book and there is no "real" depth or volume to buy. The standard stand-in for order flow on gold is COMEX gold futures: GC (100 oz) and MGC (10 oz micro). They trade on CME Globex, are tightly tied to spot by arbitrage, and have a real, public, regulated order book with real volume. [S: ATAS and gold order flow guides]
2. To show CME depth to your members inside your own app you are "redistributing" CME data. That needs a licence with CME, either your own or through a vendor that holds one. Nothing about it is free, even for non-professional users, except 10-minute-plus delayed data on the display side (see below, and note the catch).
3. Cheapest legal route that still gives genuine depth: use a licensed data vendor, make Talyon a CME "distributor" under the Information License Agreement (ILA), report your members monthly, and pass the CME per-user fee on to members or absorb it.
4. Recommended provider: **Databento** as the feed (it is a CME-licensed distributor, supplies MBO and MBP-10 from CME Globex MDP 3.0, passes CME fees through with no mark-up) and **Talyon signs its own CME ILA** for redistribution. Get a written quote from Databento for an embedded/redistribution arrangement before building, because their public self-serve terms cover the individual customer, not an app that re-serves the data. Second choice: **dxFeed** (tier-one vendor, already inside Bookmap, ATAS and DeepCharts, so it is a proven source for exactly this feature set, and it publishes cheap depth prices). Barchart and CQG are possible but are quote-only.

For BTC, none of this applies. Crypto exchanges publish order books and trades for free over public websockets, so BTC depth costs only engineering (check each exchange's API terms on redistribution before launch).

### CME's own fees (January 2026 fee list, COMEX is the gold exchange) [P]

All CME fees are charged per exchange. COMEX only is needed for GC and MGC.

| Item | Fee |
|---|---|
| Non-professional depth of market, per device per month, COMEX only | $12.10 (about £9) |
| Non-professional depth, bundle of all four CME exchanges | $36.50 |
| Non-professional top of book (level 1), per exchange | $1.55 (bundle $4.65) |
| Professional real-time display, per device per month | $134.50 for all exchanges; the COMEX-only line appears to be $42.25 (CME $73, CBOT $48.75, NYMEX $53.75), confirm |
| Delayed display device | $0 |
| Real-time distribution licence (the redistributor's own fee), per year, per exchange | $29,280 (about $2,440 a month, £1,830) |
| Delayed distribution licence, per year | $21,840 |
| Real-time data feed licence (monthly) | $610 |
| Delayed data feed licence (monthly) | $304 |
| Public website, delayed or historical only | $487 a month |
| Market Profile device | $11.70 a month |

Notes on the table:
- The fee list says fees are assessed per exchange, so for gold only the COMEX line is needed. An older search snippet quoted a $12,000 annual distribution fee; that is from a previous schedule and should not be used. Confirm the exact distribution fee for COMEX only with CME (marketdata@cmegroup.com) because the fee list notes it "does not include all licensing options".
- The "Professional" line matters: if any member is classed as professional (trades for a firm, is registered or licensed to trade, or uses data for business) they pay the professional rate, roughly 11 times higher. You must have each member self-certify.
- Delayed data: CME defines real-time as within 10 minutes and delayed as more than 10 minutes and under 8 hours. A delayed display device is $0 per user. **The catch:** a redistributor still needs a delayed distribution licence ($21,840 a year), so "delayed" is free per user but not free for Talyon, unless the data is shown on a public website under the $487 a month website line or is end-of-day only. CME has also ended its free end-of-day licence, so even end-of-day redistribution is treated as delayed. [S]

### What each provider offers

| Provider | Gold futures depth | Published price | Can Talyon re-serve it in its own app? |
|---|---|---|---|
| **Databento** (CME Globex MDP 3.0) | Yes, full MBO plus MBP-10 and trades, microsecond-class latency; CME, CBOT, NYMEX, COMEX | Standard plan $199 a month since 22 Jun 2026 (was $179, existing users held at $179 for 12 months); Plus $1,750; Unlimited $4,500. CME licence fees are passed through with no upcharge: non-pro from $32.65 a month, professional non-display from $740 a month. $125 free credit for new users. | Self-serve non-pro attestation is for the user's own use. For redistribution Databento "will introduce you to the exchange" to get an ILA. So: Talyon signs its own ILA with CME, then buys the feed. Get a redistribution quote. [P/S] |
| **dxFeed** | Yes, full order book depth for CME, CBOT, NYMEX, COMEX | Retail rates: CME Group full depth bundle $97 a month, single exchange $29 a month each; CME bundle $79; "CME Full Depth" $37. Retail rates include the exchange fee and are for personal use. Business/redistribution pricing is quote-only. | Yes, dxFeed is a tier-one vendor with APIs (Java, REST/JS, Python, FIX) and sells to platforms; this is the same feed used by Bookmap, ATAS and DeepCharts. Needs a vendor agreement. [S] |
| **Rithmic** | Yes, unfiltered depth | API about $100 a month plus $25 per user ID via brokers; CME fees on top | No. Built for an individual trader's own account. CME only allows plug-ins that run on the same machine as the logged-in platform. Not suitable for serving other people. [S] |
| **CQG** | Yes | Per-exchange fee schedule is published but I could not read it this session | Possible through CQG's data/API products on enterprise terms. Quote only. [?] |
| **Barchart (ddfplus / OnDemand)** | Yes, CME is listed with market depth as a separate subscriber fee | Usage-based, quote only | Yes, built for apps and websites, with CME fee waiver programmes mentioned. Quote only. [S] |
| **Massive (formerly Polygon.io)** | Futures API for CME, CBOT, COMEX, NYMEX including GC; I did not confirm that depth (MBP/MBO) is offered | Starter $29 and Developer $79 are 15-minute delayed; Advanced $199 real-time; Business $2,000 real-time with a commercial licence | Only the Business tier carries a commercial licence. Depth coverage unconfirmed, probably top-of-book and trades only. [S] |
| **Interactive Brokers** | Yes, US Futures Value Bundle about $5 a month with book access (via ATAS note) | Very cheap | No. Personal use only, no redistribution. Not an option for the product, only for your own research. [S] |
| **CME Group direct (MDP 3.0 or its Real-Time API)** | Yes, the source | Fees above plus cross-connect and engineering | Possible but heavy; only worth it at large scale. The CME API page timed out when I tried to read it. [?] |

### Concrete per-user and monthly estimates (non-professional members, gold depth)

Assumes every member is certified non-professional and receives COMEX depth only.

Per-user CME fee: $12.10 a month, about £9. If you also add the other three exchanges (a bundle) it is $36.50, about £27, but gold does not need it.

Fixed monthly costs for Talyon as the distributor:
- CME real-time distribution licence: about $2,440 a month (£1,830), if the COMEX-only annual fee is $29,280. Confirm.
- Data vendor: Databento $199 to $1,750 a month depending on plan (Standard may not cover everything a redistributing app needs; ask), or dxFeed business pricing (unknown).
- Engineering to build the monthly CME usage report: small, but it must exist.

| Active members with depth | CME per-user fees | Plus distribution licence | Plus vendor ($199 to $1,750) | Roughly per member per month |
|---|---|---|---|---|
| 50 | $605 | $3,045 | $3,244 to $4,795 | $65 to $96 (£49 to £72) |
| 200 | $2,420 | $4,860 | $5,059 to $6,610 | $25 to $33 (£19 to £25) |
| 500 | $6,050 | $8,490 | $8,689 to $10,240 | $17 to $20 (£13 to £15) |
| 2,000 | $24,200 | $26,640 | $26,839 to $28,390 | $13 to $14 (£10) |

So the fixed fee dominates below about 200 users. At small scale the cheaper option is to **not redistribute**: let each member buy their own feed (for example dxFeed $29 a month for COMEX, or Databento with their own non-pro attestation) and have your app connect with the member's own credentials, with a written "bring your own data" flow. This avoids your distribution licence but needs each user's own account and has a poorer experience. Databento itself recommends buying data from a vendor rather than the bring-your-own model because onboarding is faster, but the licence cost is lower for you.

Because brand customers (resellers) re-serve the data to their own members, each brand tier is either a separate "distributor" or a sub-distributor under your agreement. Ask CME explicitly; this is the biggest uncertainty in the plan.

### Paperwork checklist

1. CME Information License Agreement (ILA) with the relevant schedules (Schedule 5 covers distribution), signed by Talyon as a distributor. CME also has a "Data Licensing Policy" and non-display guidance. Apply via the CME market data team.
2. A vendor agreement with your data provider (Databento, dxFeed, Barchart or CQG) confirming they permit your redistribution.
3. A subscriber agreement for every end user, with CME-required terms, accepted electronically before data flows.
4. Non-professional self-certification per user (status questions), re-confirmed periodically; unclear cases default to professional.
5. Monthly usage report to CME: user counts by status and by product, with audit records kept for the retention period CME states.
6. Entitlement controls: per-user, per-product on/off, so a member who lapses or is flagged professional stops receiving data. Public and unauthenticated pages may only show delayed data.
7. Legends and attribution: CME data must carry the required disclaimers.
8. Do not mix in non-display use (algorithms using the data) without checking: non-display carries a separate fee list (Category A, B, C).

### Steps to take

1. Write to marketdata@cmegroup.com with the use case (mobile and web app, white-label brand customers, members with depth, gold futures only) and ask: the exact COMEX-only distribution fee, whether brand customers need their own licence, and any start-up or waiver for small distributors.
2. Get quotes in parallel from Databento (redistribution use) and dxFeed (platform/business pricing). Ask both for sample usage-report formats.
3. Start building order flow for BTC first (free exchange data) to prove the feature set before spending $2,440+ a month on gold.
4. Build gold as a feature flagged per member entitlement, with non-pro certification at sign-up.
5. Decision gate: if you do not expect 200 or more paying depth users, use bring-your-own-data or show delayed data only.

### Alternatives to a real XAUUSD book

- **CME GC / MGC futures** as the proxy. Best option. Real volume and book.
- **LBMA** gold price is a twice-daily auction benchmark, not a live book, and LBMA data is also licensed. Not useful for order flow.
- **Broker depth** (for example a Vantage or other MT5 feed) shows only that one broker's own liquidity and the broker's own volume; it is not market-wide and many brokers show tick volume only. Fine as a "your broker's flow" view, not as true order flow. Talyon already trades via MT5, so tick volume per candle is free, but it is not depth.
- **Gold ETFs and other venues** (GLD, SGE) have books but different trading hours and relationships to the spot price.

---

## (b) Feature checklist: Bookmap + DeepDOM (DeepCharts) + ATAS

Legend: BM = Bookmap, DC = DeepCharts (DeepChart footprint plus DeepDOM heatmap), AT = ATAS. A tick means the product advertises it. "Add-on" means paid extra.

| Feature | Which products | Plain description |
|---|---|---|
| Liquidity heatmap | BM (core), DC (DeepDOM), AT (volume profile to heatmap) | Colour map of resting limit orders over time, so you see where large orders sit and when they are pulled. |
| Order-by-order (MBO) liquidity | DC, BM (CME and some crypto), AT (with MBO feed) | Shows each individual order in the book, not just the total at each price. |
| Standard DOM (ladder) | BM (current order book), DC, AT | Vertical price ladder with bid and offer sizes. |
| Smart DOM | AT | DOM with extra columns: footprint, volume, trade history by price, high-frequency pattern hints. |
| DOM Pro | BM (add-on) | Depth plus executed-flow data on the ladder. |
| Footprint / cluster charts | DC (DeepChart), AT (400+ cluster variants) | Each candle split into buy and sell volume at every price. |
| Footprint display modes | AT (bid/ask, delta, volume, imbalance and more), DC | Choose what each cell shows: buy x sell, delta, total volume, time-based cluster. |
| Volume bubbles / volume dots | BM, AT (big trades) | Bubbles sized by executed volume at the price traded. |
| Delta and cumulative volume delta (CVD) | BM, DC, AT | Aggressive buys minus aggressive sells per bar and running total. |
| Imbalance detection | BM (Global+ add-on), DC, AT | Highlights price levels where one side dominates. |
| Big trades / large lot tracker | BM (large lot tracker, Market Pulse), AT (Big Trades), DC (Deep Trades) | Flags unusually large prints. |
| Smart tape (time and sales) | AT, BM (Market Pulse) | Filtered trade feed that highlights large, aggressive or swept prints. |
| Iceberg detector | BM (Stops and Icebergs), DC (add-on), AT (Iceberg Tracker, Ultra plan) | Spots hidden large orders that keep refilling at a price. |
| Absorption detection | DC (absorption walls), AT (sharp liquidity absorption via MBO trackers) | Shows large passive orders soaking up aggressive flow without price moving. |
| Stop run detector | BM, DC (add-on), AT (Stop Runs Tracker) | Detects triggered clusters of stop orders. |
| Sweeps tracker | AT, BM (Market Pulse sweeps) | Shows an order that cleared several price levels at once. |
| Spoofing / pulled-order view | DC (order pulls shown in DeepDOM), BM (heatmap shows cancels; Tradermap Pro filters bot activity) | Orders that appear then vanish before trading. None of the three sells an explicit "spoofing detector"; they let you see it. |
| Volume profile and market profile | DC, AT (70+ volume tools), BM (volume profile columns) | Volume traded at each price over a session or range, including POC and value area. |
| Best bid and offer tracker | BM | Shows volume hitting each side of the spread. |
| Market replay / backtesting on recorded data | BM (record and replay), DC (order-by-order replay), AT (Plus tier and above) | Replays recorded live data tick by tick. |
| Nanosecond zoom | BM | Very high frame rate for microstructure review. |
| Alerts | AT (indicator alerts), BM (add-ons and API), DC (pattern builder) | Notifications when a condition occurs. Check each product for detail before copying. |
| Indicators library | AT (240+), DC (80+, including Deep-M Effort, Deep Trades, Deep V-Tracker, Deep Profile), BM (add-on marketplace) | Prebuilt analytics. |
| Pattern builder | DC | Build rules from order flow conditions without code. |
| Trading journal / statistics | AT, DC | Records and analyses your trades. |
| One-click trading from chart | BM, AT | Place orders from the chart or DOM. |
| Options flow / gamma | DC (DeepGamma, SPX), AT (Options X-Ray, Cboe-powered) | Options positioning. Not relevant to gold or BTC. |
| Custom API / add-ons | BM (developer API and marketplace), AT (marketplace and scripting) | Third parties extend the product. |

### Data sources per product

| Product | Futures (including gold) | Crypto (BTC) |
|---|---|---|
| Bookmap | CME futures via its own data service and dxFeed (dxFeed US futures launched for Bookmap) plus Rithmic and others | Major crypto exchanges; free Digital plan with one-click crypto trading |
| DeepCharts | Rithmic, CQG or dxFeed. MBO depth add-on $39 a month on CME. Markets named: CME complex (ES, NQ), Eurex. Gold, MGC and crypto not mentioned on their pages. | Not offered on the pages read |
| ATAS | dxFeed, IQFeed, Tai Pan, Interactive Brokers, Rithmic, CQG, Trading Technologies, CTS/T4; CME, CBOT, NYMEX, COMEX supported. Gold is done through COMEX GC/MGC; ATAS has no special spot gold feed. | Binance, Bybit, OKX, Bitget, Kraken, Bitfinex, Phemex, Whitebit, via exchange API keys; Start (free) plan includes one crypto connection |

### Product prices for scale (not needed if you build in-house)

- Bookmap: Global $49 a month, Global+ $99 a month or $1,990 lifetime, plus exchange data fees. [S]
- DeepCharts: Orderflow $59, Full Advanced $79, Pro $100 a month, plus data feed ($19 dxFeed or $57 Rithmic) and MBO depth $39, about $200 a month in total. Windows only. [S]
- ATAS: Plus €24.95, Pro €69.95, Ultra €89.95 a month (cheaper yearly); free Start plan; MBO bundle sold at €129 a month, shown free on Ultra until 27 Nov 2026. [P]

### Build priority suggestion (my judgement)

Phase 1 (works from raw depth plus trades, BTC now, gold later): heatmap, DOM ladder, volume bubbles, delta and CVD, footprint, volume profile, big trades tape, replay from recorded data.
Phase 2 (needs MBO or careful inference): iceberg and absorption detection, stop runs, sweeps, pulled-order highlighting.
Phase 3: alerts on all of the above, journal, pattern builder.

---

## (c) Sources and dates (all accessed 3 October 2026)

CME and licensing
- CME Group Fee List effective 1 Jan 2026 (via Databento's copy, read in full): https://api.databento.com/static/licensing/cme/cme-market-data-fee-list.pdf
- CME Group January 2026 market data fee list: https://www.cmegroup.com/market-data/files/january-2026-market-data-fee-list.pdf
- CME Schedule 5 to the Information License Agreement (distribution), January 2026: https://www.cmegroup.com/market-data/files/schedule-5-to-the-ila-january-2026.pdf
- CME market data licence agreement: https://www.cmegroup.com/market-data/distributor/files/schedule-5-cme-mlda.pdf
- CME non-display licensing policy and FAQ: https://www.cmegroup.com/market-data/distributor/files/cme-group-data-licensing-policy-guidelines-and-non-display-licensing-faq.pdf
- CME information policies: https://www.cmegroup.com/market-data/license-data/information-policies.html
- CME delayed quotes: https://www.cmegroup.com/market-data/browse-data/delayed-quotes.html
- WatersTechnology on CME ending free end-of-day licences: https://www.waterstechnology.com/data-management/7952957/cme-rankles-market-data-users-with-licensing-changes

Providers
- Databento pricing update, effective 22 Jun 2026: https://databento.com/blog/updates-to-subscription-pricing
- Databento CME Globex MDP 3.0 dataset: https://databento.com/datasets/GLBX.MDP3
- Databento live CME launch and licence pass-through: https://roadmap.databento.com/announcements/real-time-cme-data-is-now-open-to-all-users-starting-at-3265month
- Databento introduction to market data licensing: https://databento.com/blog/introduction-market-data-licensing
- dxFeed CME futures: https://dxfeed.com/market-data/futures/cme/ and https://choose.dxfeed.com/futures-market-data/
- dxFeed for Bookmap: https://bookmap.com/en/partner/dxfeed
- Rithmic API and CME plug-in rules: https://community.optimusfutures.com/t/r-trader-r-manager-and-cme-market-data-subscription-fees/3430 and https://www.ampfutures.com/trading-platform/rithmic-r-api
- CQG market data fees PDF (could not be read): https://www.cqg.com/print/view/pdf/market_data_enablements/fees
- Barchart CME data and exchange fees: https://www.barchart.com/solutions/data/cme and https://barchart.com/solutions/exchange-fees
- Massive (Polygon) futures: https://massive.com/futures and https://massive.com/business-futures; comparison: https://www.edgeful.com/blog/posts/futures-data-api-polygon-databento-edgeful-comparison
- Third-party fee summary 2026: https://tick-stream.xyz/blog/cme-market-data-pricing-affordable-feeds

Products
- DeepDOM: https://www.deepcharts.com/features/deepdom
- DeepCharts review (features, feeds, prices): https://orderflowfutures.com/en/deepcharts-review
- ATAS home: https://atas.net/ ; pricing: https://atas.net/pricing/ ; market data and connections: https://atas.net/blog/market-data-in-atas-how-to-connect/ ; MBO indicators: https://help.atas.net/en/support/solutions/articles/72000660331-mbo-indicators-icebergs-stops-sweeps
- Bookmap home and features: https://bookmap.com/ and https://bookmap.com/en/features ; review with prices: https://www.quantvps.com/blog/bookmap-review

Not verified: exact COMEX-only distribution fee, whether brand customers need separate licences, Databento and dxFeed redistribution pricing, CQG fees, Massive depth coverage, crypto exchange redistribution terms. Treat the cost table above as an estimate until CME and the vendors confirm in writing.
