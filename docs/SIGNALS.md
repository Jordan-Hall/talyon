# Trading Telegram signals

Eight channels, each with its own way of writing an order, its own chatter, and
its own settings, plus a reading for channels nobody has configured. This is how
a message becomes a trade, what was measured, and what was decided from it.

## The shape of it

```
Telegram  ──►  tools/telegram_signals.py watch  ──►  POST /signals/inbound
                  (your account, read-only)              │
                                                         ▼
                                            parse ─► channel profile ─► plan
                                                         │
                                       off / notify / auto per channel
                                                         │
                                    notification with Place it · No thanks
                                                         │
                                              one basket, managed as one trade
```

### Why a user account and not a bot

A Telegram bot only receives posts from channels it has been **added to**. These
channels belong to their providers, so there is no bot to add. The only thing
that can read them is a client logged in as the account that subscribes, which
is what `tools/telegram_signals.py` is: Telegram's own client API, read-only,
placing no orders of its own. It pushes each message to the engine, and the
engine decides everything.

```
python tools/telegram_signals.py channels          # what your account can see
python tools/telegram_signals.py export --out data/signals
python tools/telegram_signals.py watch --engine http://…:8791 --token …
```

Credentials live in `tools/.telegram_api.json` and the session in
`tools/.telegram.session`. Both are gitignored, and both stay on the machine
that runs the ingest.

## Reading a message

The parser reads the shapes these channels share. A channel we have read has
a reader of its own (`signals/parse/channels/`) that owns its words, and a
profile (`signals/profiles.rs`) that sets its markets and trade rules. A forum
group is one channel per topic: SIGNAL FORUM has a reader and a profile per
trader's topic, each switched off, two of them watched only
(docs/providers/FORUM.md).

**Which market.** A call is read for the instrument it names, through the
symbol mapping. A reader with its own rules does not assume gold: a call that
names no market is shown as a question ("which market is this?") and nothing is
placed. A call on a market outside the channel's list is refused.

**Shorthand.** Half of them post the last two digits of gold, because the reader
has the chart open:

```
🟢91 BUY            → buy at 4091
relayer 88,85       → layers at 4088 and 4085
SL 83               → stop 4083
Hard stop 81        → hard stop 4081, kept separate
TP1 94 TP2 97 TP3 00 → 4094, 4097, 4100
```

Completed against the price at the moment the message arrived. With no price to
read it against, the number is left as written — which then fails the stop-side
check and is refused. That is the safe direction to be wrong in.

**What is not an order.** Every channel talks about trades as well as giving
them, and the talk quotes prices: a report that a target was hit, a list of
longer-term targets, a call typed too late, a possible buy at a retracement
level. Each of those has
a direction and a price in it. Per-channel reject phrases are what separate
them, and a channel with no profile reads generically and rejects nothing —
which is why a new channel starts **off**.

**A channel nobody has configured.** The house styles are dialects of one
language rather than eight languages, so a new channel is read with all of them
at once and the reading they *agree on* is taken — same side, same entry. One
dialect finding an order is that dialect being loose; several finding the same
one is a fact about the message. Where they disagree, which is what chatter does
to them, nothing is read. Hedging and hindsight are refused first — "potential",
"fib level", "it flew without us" — and only here: a channel
with a written profile was measured against its own history and keeps the
reading it was measured with. A fitted channel appears in the app switched off,
carrying the stop and trail of the channel that writes the same way.

**Follow-ups.** A reply manages the trade it replies to; without a reply it
means that channel's latest trade, which is what a person reading it would
assume. `move SL to BE`, `close half`, `close all`, `TP1 hit` and a stop posted
later all reach the basket. An edited message is read again, because a provider
fixing a typo in a stop is new information.

## A basket is one trade

Layers exist to average an entry. Sizing each leg on its own turns a 0.5% idea
into a 2% one with nobody deciding to, so:

* the **budget belongs to the basket** and every leg takes the same lot;
* **breakeven is the basket's** volume-weighted average entry, plus two pips so
  costs do not turn "breakeven" into a small loss;
* the **+20 trigger is in pips**, so one setting means the same distance on gold
  and on bitcoin — where a pip is 0.1 and 1.0 respectively;
* the basket **only ever asks for stops**, which the engine resolves by taking
  whichever is tightest. Nothing here can loosen a stop another rule has set.

When the broker's minimum lot will not fit inside the budget, the far layers
come off — they are the least likely to fill and the cheapest to give up — and
the count is reported. When even one leg will not fit, it trades the minimum and
says `over budget`. On a £150–£5,000 account that is the common case, and
refusing every signal until the balance grows is not an answer.

## What the history says

Each channel's settings were chosen on the **first 70%** of its history and
reported on the **last 30%**, which the search never saw. Where the fitted
settings did not beat the defaults out of sample, the defaults were kept.

Every channel in that run belonged to a provider that has left (XY signals
included, removed 22 Nov 2026), so no rows remain. Read any figure with its sample size: a handful of trades
means nothing at all.

The replay is deliberately pessimistic: within a minute bar the **stop is
checked before the target**, because a bar that touches both says nothing about
which came first, and anything still open when the history ends is closed at the
last price.

```
cargo run --bin gd-signals -- profile data/signals      # what each channel posts
cargo run --bin gd-fit -- data/signals data/bars/XAUUSD_M1.csv --write config/channels.json
```

## Deciding what trades

Per channel, changeable any time from the app's Signals screen:

* **off** — read and record, trade nothing. Every channel starts here.
* **notify** — a notification with **Place it** and **No thanks** on it. The
  buttons go straight to the engine, so answering takes no app launch.
* **auto** — placed as it arrives, with a notification saying what was placed.

Approving places **every layer**, because the layers are the trade.

Tapping the signal instead opens it, with the entry, stop and targets drawn on
the chart, and each of them changeable before you approve. An edit is not
applied to the plan — it is applied to the *reading of the message*, and the
plan is worked out again from it, against the price now rather than the price
when the message arrived. So widening a stop makes the position smaller rather
than the loss bigger, and an edit that puts the stop past `max_stop_pips` is
refused in the same words the channel's own signal would be. The screen never
sends a lot size: that sum needs the equity and the market, and both live in the
engine.

## What it will not do

* Place anything from a channel it has no configuration for.
* Trade a signal whose stop would be further than `max_stop_pips` (400) or whose
  entry is further than `max_entry_distance_pct` (2%) from the market. Both
  catch the same thing: a price read wrongly out of shorthand.
* Go around `Engine::mutate`. Every order a signal produces takes the same door
  as every other order, with the same lease, the same idempotency ledger and the
  same account risk cap.
* Re-trade a message. Messages are marked handled before placement, so a crash
  mid-placement cannot repeat one.
