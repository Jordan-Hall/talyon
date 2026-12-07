# UX guide

This guide covers how a screen behaves and what it says. It works with [DESIGN.md](DESIGN.md), which sets colours, type, spacing, components and the glossary. DESIGN.md wins any disagreement. This guide adds three things:

- one name per action, the same in the native app, the React Native app and the website;
- layout rules;
- wording rules.

The aim is an app that is calm and easy to control. Each screen does one job and leads with one action. The everyday actions are never more than two taps away.

## Who it is for

Read "Who it is for" in DESIGN.md first. In short: one hand on the phone, a trade moving, and a colourblind reader. Every rule here serves that reader.

## Naming list

Use these labels exactly, in every app. A new action gets a row here before it ships. The **Confirm** column is the button on the confirming sheet. Its verb repeats the card button's verb.

### Trades

| Action | Card button | Sheet title | Confirm | Dismiss |
|---|---|---|---|---|
| Change a position's stop and target | **Move stop** (**Set stop** when there is none) | Stop and target | **Save stop and target** | Keep it as it is |
| Stop to entry | **Breakeven** | Move stop to breakeven | **Move stop now** / **Schedule breakeven** | Keep it as it is |
| Close part of a position | **Partial** | Close part of this position | **Confirm partial close** | Keep it as it is |
| Close a position | **Close…** | Close position | **Close 0.04 lots at market** | Keep it as it is |
| Trail one trade | the **Trail this trade** switch inside Move stop | Trailing stop for this trade | **Save trailing** | Use the general setting |
| Change a pending order | **Edit order** | Edit pending order | **Save order** | Keep it as it is |
| Cancel a pending order | **Cancel order** | Cancel pending order | **Cancel this order** | Keep it as it is |
| Close many | **Close all positions…** / **Close profitable positions…** | Close 3 positions? | **Close 3 positions** | Keep positions |
| Start a trade | **New trade** (chart overflow ⋮, or hold a price box) | New trade | **Place trade** | Keep it as it is |
| After the broker accepts | — | — | **Done** | — |
| Outcome not confirmed | — | — | **Check again** | — |
| The review expired or was refused | — | — | **Review again** | Change the values |

The instrumented test `OrderLifecycleTest` taps **Partial**, **Confirm partial close**, **Done**, **Close…**, **Close 0.01 lots at market**, **Cancel order**, **Cancel this order** and **History**. Keep each one as its own text.

### Signals

| Action | Label |
|---|---|
| Take a waiting signal | **Place trade** |
| Take it when it would close an opposite trade | **Close opposite and place** |
| Leave a waiting signal | **Decline** |
| Channel mode | **Off** / **Ask me** / **Auto** (segmented, ticked) |
| A losing Auto channel that now asks first | **Held**. Its buttons are **Ask me first** and **Keep on Auto** |
| A channel's take-profit plan, entries and layers | **Trading rules**. The button is **Save rules** |
| Stop a channel after it loses a set amount (in Trading rules, off by default) | **Stop copying at a loss** (switch), the amount in **Money** / **% of balance**, and the **Also close its trades** switch. It saves with **Save rules** |
| A channel stopped by its loss limit | `Copying stopped: this channel lost 120.00 GBP since 14 Nov`. The button is **Copy again** (outlined; a fresh count starts) |
| Outcome of a message | ✓ Traded, ○ Not traded, ↻ Updated a trade, ✕ Failed, – Cancelled, ! Not confirmed |

### Strategies

The Strategy lab is one list: the Talyon strategies, then your own, each once. A row shows the name, `Bitcoin · H1`, the status (○ **Off** / ● **Waiting for a signal** / ● **Running · 1 open** / ▲ **On, but the account is disarmed** / ▲ **Held by the quality gate**), what is open now (`Open ▼ −78.12 GBP`) apart from what closed today (`Closed today ▲ +12.50 GBP`), and one switch. A strategy testing found no edge in carries a small amber ▲ **No proven edge** badge.

| Action | Label |
|---|---|
| Turn one on | its switch → sheet **Turn on Gold H1 breakout?** → **Turn on · real money** / **Keep it off** |
| Turn one off | its switch (at once, no sheet) |
| Make one | **+ New strategy** (the screen's primary, at the bottom) |
| The builder's steps | **Which market?** (with **Which timeframe?** under it) · **When does it buy or sell?** · **What must agree first?** · **Stop and target** · **How does it manage the trade?** · **How much to risk?** (with **When it may trade**) · **Test it on recent candles**, with **Back** / **Next**, **✕ Cancel** and "Step 2 of 7". |
| More entry triggers | **+ Add a trigger** (at most 4), each with **Remove**; then **How they combine**: **All of these** (within N candles) / **Any of these** |
| Confirmations | **Add a confirmation**: **Trend agrees** · **Momentum agrees** · **Market moving enough** · **Bigger picture agrees** · **Near a level** · **Room to run** · **Candle pattern**; each row reads like "Trend agrees (EMA 20 over 50 on H1)", with **Remove** |
| A strategy's own exits (each off by default) | **Move stop to break-even** · **Trail the stop** · **Stop the target short of a day/week/month level** · **Add with the trade** (with **Only after break-even**), under the line "Exits set here replace the account's break-even and trailing for this strategy." |
| Replay it on recent candles | **Test it** → Testing… → **Test again** |
| Finish the builder | **Save strategy · off** (primary), or **Turn on…** (the same sheet) |
| A strategy's settings | closed sections, each with its value in one line: **Risk per trade**, **Exits** / **Stop and target**, **Silence channel posts**, **When it may act**, **Limits**; each saves with **Save risk**, **Save stop and target**, **Save hours**, **Save limits** |
| Change or copy your own | **Edit** · **Duplicate** |
| Remove your own | **Delete…** → **Delete strategy** / **Keep it as it is** (the Talyon ones are only turned off) |
| A strategy's trade on the chart | **Review on the chart** |
| The lab's two tools | **Watched markets** · **Portfolio replay** (settings links under the list) |

### Chart

| Action | Label |
|---|---|
| Toolbar buttons (icons; these are their spoken names) | **Choose market** · **Timeframe 15 minutes. Change timeframe** · **Crosshair** / **Hide the crosshair** · **Studies** · **Draw** · **Chart settings** (React Native: a ⚙ button; native: the first item of ⋮ **Chart settings and more**, so the market name keeps its full width) |
| The market and its candle | one control, `XAUUSD ▾ · M15 ▾ 12:04`: the market, the timeframe and the forming candle's countdown (**Candle closes in 12:04**) |
| The timeframe drop-down | the favourites (★), then **More…** |
| The timeframe picker | **Timeframe** (sheet title), groups **Favourites**, **Minutes** (M1 M2 M3 M4 M5 M6 M10 M12 M15 M20 M30), **Hours** (H1 H2 H3 H4 H6 H8 H12), **Days** (D1 W1 MN1), **Your own** |
| Pin the timeframe showing | **☆ Add M15 to favourites** / **★ Remove M15 from favourites**; long-press any timeframe does the same; **Reorder favourites** → ▲ / ▼ → **Done reordering** |
| A timeframe of your own | **Add your own** (90m, 2h, 2D, 1W, 3M: m is minutes, M months) → **Add**; **Remove M90 from your own** |
| Where the trade bar sits | **One-click trade bar**: **Top** (under the toolbar, the default) / **Bottom** (above the tabs), in Chart settings |
| The favourites strip | the **Favourites on the chart** switch in the picker (native) or Chart settings (React Native) |
| Back to the forming candle | **Jump to the latest candle** (» at the bottom right, only while scrolled back) |
| The exact candle count | **Candles shown** (a drop-down in Chart settings) |
| Day, week and month levels | **Day / week / month levels** in Chart settings: **Day**, **Week**, **Month**, **Show this period's too** (Day and Week on at first). Lines are labelled PDH, PDL, PDM (previous day high, low, middle), PWH…, PMH…, and CDH… for the period still running; a level price has traded through is dimmer and says "· taken". |
| Change the trade size | tap the size: presets, **Type a size…** → **Save size**, and **Size, stop and target…** |

### Trade review (replay)

Same words in both apps; gd-core `market_review` writes the mark labels and captions.

| Action | Label |
|---|---|
| Header | `▲ Buy BTCUSD · +138.62` over `84,980 → 85,400`; then **Layers**, **?** (**What the marks mean**), ✕ (**Close the review**) |
| The trade | a position tool: green block `TP 85,400 · +2.1R`, red block `SL 84,780 · −1R` (`SL 84,980 · breakeven` once the stop moved there), exit tag `Exit 85,400 · +2.1R · +138.62`. The owner chose TP/SL here, as on the position tool of every chart. |
| Marks (at most five) | **Liquidity** · **Swept** / **Taken** · **Support** · **Resistance** · **Now support** / **Now resistance** · **CHoCH ▲** · **BOS ▼** |
| A new mark's caption | `CHoCH ▲ — buyers took control` · `BOS ▲ — buyers broke the last high` · `Liquidity swept below 84,598` · `Resistance 85,012 broken — now support` · `Equal highs at 85,300 — liquidity above` |
| Controls (one row) | **Back to the start** ⏮ · **One candle back** ◀ · **Play** / **Pause** · **Next candle** ▶▶ · `1x ▾` (**Speed 1 times. Change speed**) · `M15 ▾` (**Timeframe 15 minutes. Change timeframe**) |
| Where it stands | `04 Oct 13:15 UTC · entry in 10 candles` / `in the trade, candle 6` / `closed` / `after the exit` |
| Layers (all off) | **Swing highs and lows (H, L)** · **Order blocks** · **Every BOS and CHoCH** |

### Account and connection

| Action | Label |
|---|---|
| Add a broker account | **Connect an MT5 account** |
| Switch account | **Switch account** |
| Sign in to the brand | **Sign in** (never "Log in" or "Login") |
| Change which MT5 account the app shows | **Switch account** |
| Change how the app reaches the desk | **Switch connection** |
| The engine running on the phone itself | **Start on this phone** / **Stop on this phone** (outlined, so Arm stays the one primary) |
| Let the desk act on its own | **Arm the engine…** (a dialog) / **Disarm**. Until the broker answers, the dialog says "Connecting to your account…" with the saved login and server, and Arm stays off. Never "Account 0" or "Type unknown". |
| Desk state | ● **Armed** / ○ **Disarmed** / ◆ **Not connected** / ◆ **Broker link down** / ○ **No account** |

### Settings

Settings opens on a home of seven rows, in this order, each a settings link with its value now in one line:

| Row | Its line, for example | The page behind it |
|---|---|---|
| **Account** | Signed in as Jordan · 2 MT5 accounts | The brand sign-in (**Sign in**, or the brand account, **Sign-in and security**, **Your data** and **Sign out of …**), then **MT5 accounts** |
| **Trading** | One-click on · 0.01 lots · Risk cap 5% | **One-click trading** and **Attach the preset stop and target** switches, then closed sections **Order size**, **Protections** (**Save protections**) and **Small-account execution**, then links to the Strategy lab and Trade management |
| **Chart** | Trade bar on top · Favourites strip | **One-click trade bar** (**Top** / **Bottom**), **Favourites on the chart**, **News on the chart** |
| **Notifications** | Fills and closes on · News: high impact | **Fills and closes**, **Signals pop up**, **News release alerts**, **Trade sounds** (closed section: **Play trade sounds**, then per event, Trade entered / Take profit hit / Stop loss hit / Trade updates, its sound, **Other** or **None**, with **▶ Play**), **Vibrate on actions**, **Floating bubble**, and how **Wake-up pushes** stand |
| **Appearance** | Dark · Colour-blind palette | Theme (**Phone** / **Light** / **Dark**), **Colour-blind palette**, **Bottom tabs** |
| **App updates** | Update ready · 1.0.34 | This build, **Install 1.0.34**, **Tell me about updates**, **Test builds** (holders only) |
| **About** | Talyon 1.0.33 | Version and build. Debug builds add a closed **Developer** section |

A page opens with **‹ Settings**, its name and at most one short line, and system back returns to the home. A setting's sentence is one short line. Advanced controls sit behind **More options**, and the collapsed group says "N more options changed from the default" when that is true.

No setting asks where the app connects. Every brand and client uses the one hub, built in, and the engine is the one on the phone or the one the hub provides. Only a debug build can point at another hub (About › Developer) or connect a desk by address (**Connect a desk instead**); a release build never shows either, and forgets a hub address an older version stored.

### Community

| Action | Label |
|---|---|
| Join a running call | **Join the call** |
| Call reminders | **Alerts on** / **Alerts off** |
| Event place | **Book a place · N left** / **Join the waiting list · position N** / **I'm coming** (no limit) / **Cancel my booking…** / **Leave the waiting list…** / **Add to my calendar** / **Join online** |
| Follow a trader | **Follow** / ✓ **Following** |
| Add a journal entry | **Log a trade** |
| Add a price alert | **Add alert** → Adding… |
| Add a price alert at a chart price (long-press, or right-click on the website) | **Add alert here** |
| Change a price alert | **Edit**, then **Save alert** → Saving… (**Cancel** leaves it) |
| Stop or restart a price alert without removing it | **Pause alert** / **Resume alert** |
| Remove a price alert | **Remove** |
| Move a price alert | drag its line on the chart |
| Price alert state | ● **Watching** / ○ **Paused** / ✓ **Fired** / – **Expired** |

### Everywhere

| Action | Label |
|---|---|
| Save a form | **Save** + the object: "Save rules", "Save settings", "Save trailing" |
| Repeat a failed read | **Try again** (never "Retry") |
| Show advanced controls | **More options** / **Fewer options** |
| Leave a sheet without acting | **Keep it as it is** (money) or **Cancel** (forms) |
| Open a list of everything | **See all** |

### Screen names

These are bar, drawer and title names. The same place has the same name in every app.

| Place | Name |
|---|---|
| Home | Home |
| Open positions and pending orders | Trades |
| Closed trades | History (a drawer or link may say "Trade history" only when "History" alone is unclear) |
| Your notes on trades | Journal |
| Signal inbox, channels, Telegram | Signals |
| Account-wide breakeven, trailing and layering | Trade management |
| Layering that adds only while the trade is in profit (pyramiding), its stop never risking more than the first trade | **Add with the trade** |
| Layering with limit orders that fill as price goes against the trade | **Add on pullbacks (against the move)**, with "evenly spaced" or "at support and resistance" |
| Arming, broker link, MT5 accounts | Account |
| Price and news alerts | Price alerts |
| Economic releases | Calendar & news |
| Scheduled calls | Live calls |
| In-person and online events | Hubs & events |
| Profiles of traders | Traders |
| Staff tools | Brand admin |
| The member side of the hub (React Native) | Your community |

A customer app may use its plainer names for three places: "Start & stop trading" (Account), "How trades are managed" (Trade management) and "Build a strategy" (Strategy lab).

## Layout rules

1. **One job, one primary action.** Each screen or sheet has at most one filled accent button. Everything else is outlined or a text link.
2. **The primary action sits in the thumb zone.** On phones, put it at the bottom of the sheet or screen, full width and at least 48 dp tall. On a card, the actions are the last row.
3. **Two taps to the common actions.** Place a trade, close, move stop, partial and approve a signal each take one tap to open the confirming sheet and one tap to confirm. A card's action button opens its sheet already in that mode. Do not put a chooser sheet between them.
4. **Most important first.** Order a screen top to bottom by what the reader needs now: state, then the number that matters, then actions, then detail.
5. **One idea per card.** A card answers one question, such as "How is this trade doing?", "What is waiting?" or "What will this channel do?". Split a card that answers two.
6. **Clear headings, or the main thing first.** A settings or staff screen opens with its name (`headline`) and one plain line saying what it is for. The trading screens lead with their content instead. The Chart has no page title: one slim toolbar holds the market and its candle as one control (`XAUUSD ▾ · M15 ▾ 12:04`, the last part the forming candle's countdown), then icons for the crosshair, **Studies**, **Draw** and **Chart settings**, and an overflow (⋮) with **New trade**. The timeframe opens a short drop-down of favourites with **More…** for the full **Timeframe** picker (MT5's Minutes / Hours / Days and **Your own**). There is no row of timeframe chips; favourites are pinned in the picker (long-press, or ☆ **Add M15 to favourites**), can be reordered, and can show as a slim strip under the toolbar if the member switches it on. The chart fills the rest edge to edge: pinch and drag set how many candles show, dragging past the left edge loads earlier candles on its own (a soft pulse at the left edge while they arrive), and one small » button at the bottom right (**Jump to the latest candle**) shows only while scrolled back. The chart's state (market structure, order flow, a failed study) is one small pill at the top left; a price that has stopped is a separate amber ▲ badge. Studies, the exact candle count (**Candles shown**), analysis, lines, shared markup and order flow live in the Chart settings sheet. The trade bar sits directly under the toolbar, MT5-style: ▼ Sell price | − size + | ▲ Buy price (**One-click trade bar: Bottom** in Chart settings puts it above the tabs instead; turned sideways it stays, compact). Tap the size for presets, **Type a size…** or the one-tap settings; hold a price for **New trade**. With no live price the boxes say "No live price" and are disabled. Turned sideways, the chart is full screen. Trades, Signals, History and Journal open on their list, with the summary as a slim strip, filters as compact chips and their settings behind an icon. Section titles use `titleS`. Use sentence case and never all caps, including small labels above numbers.
7. **Progressive disclosure.** Show the controls most people change. Put the rest behind **More options**, a text button at the end of the group. The setting stays as it is when the group is collapsed. Collapsing never resets a value or changes a default. When a hidden value differs from its default, the collapsed group says so in one line ("2 more options changed").
8. **Spacing comes from the tokens.** Use 4, 8, 12, 16, 24 or 32. Screen gutter 16. Space between cards 12. Inside a card 16.
9. **Colour is never the only signal.** Direction is ▲ Buy / ▼ Sell. Money has a sign, an arrow and a colour. A zero has none of these. Status has a shape (● ▲ ◆) and a word. Selected options carry a ✓ as well as a fill. In the React Native app and on the web, direction colours come from the tokens' colour-blind palette when the brand starts on it. Never hard-code green and red.

## Wording rules

1. **Say what the trader sees.** Use "Stop", "Target", "Breakeven", "Partial", "Position", "Pending order". Do not use SL, TP, BE, ticket, transport, lease, payload or request ID in labels. The broker's ticket number appears as `#4411203`.
2. **Explain in one line.** A setting, a section or a disabled button has one sentence saying what it does or why it is unavailable. Start with the effect: "Moves the stop to entry once the trade is 20 pips ahead."
3. **Buttons are verb + object.** Write "Place trade", "Save rules" or "Close 0.04 lots at market". Never "OK", "Submit", "Confirm action" or "Apply".
4. **Progress repeats the verb.** For example: Place trade → Placing… → Placed. Close → Closing… → Closed.
5. **Empty states say what will appear and how.** Example: "A trade shows here the moment the broker fills it, from a signal, the chart or MT5." Add the next action as a button when there is one, such as **Connect an MT5 account** or **New trade**.
6. **Loading names what loads.** Example: "Loading this channel's rules…". Keep showing the last good values. Never put a spinner over blank space.
7. **Errors say what failed and what to do.** Example: "Could not reach the desk. Check the phone is on Tailscale, then Try again." Do not pass raw exceptions through, and do not apologise.
8. **Money is signed.** Use `+` for gains, `−` (U+2212) for losses and no sign for zero. Put the currency after the number: `▲ +24.57 USD`.
9. **Market names in sentences.** Write Gold, Bitcoin and Dollar index. The broker symbol (XAUUSD) is secondary text.
10. **Customer apps use the same words.** Only staff screens may name staff concepts, such as tenant, role or capability.

## Known exceptions

These still break the guide and are listed so nobody copies them:

- The native order ticket and order entry (`TicketSheet.kt`: SL pips, TP price; `TradeScreen.kt`: Stop loss, Take profit) and the web `OrderForm` (Stop loss, Take profit) still use the old names. The RN `TradeTicketModal` no longer does: it says Stop and Target in sentence case (Order ticket, Market, Broker price, Planned fill, ▲ Buy). The chart lines in RN/web `TradeReview` and the web chart's position lines are still labelled SL. They belong to the chart and order-entry workstream.
- Trailing one trade takes three taps: Move stop, then the switch, then **Save trailing**.
- The React Native Home **Today** tile always reads "—" ("See History"), because its snapshot carries no start-of-day equity.

`node scripts/check_ux_words.mjs` counts the remaining breaks per app. Use `--list` to see each one.

## Screen checklist

Before a screen ships, check that:

- It has a title and a one-line purpose.
- It has at most one primary button, and that button is in the thumb zone.
- Each common action takes two taps or fewer.
- Every label is in the naming list or the DESIGN.md glossary.
- Advanced controls are behind **More options**.
- Empty, loading and error states each say what to do next.
- Nothing is all caps, and nothing relies on colour alone.
- The screen matches the same screen in the other apps: same labels, same order, same structure.
