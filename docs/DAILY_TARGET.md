# Banking the day

A day that is up 3% and closes flat is worse than a day you never traded: you
took the risk and kept nothing. The daily target exists to stop that, and it is
off until you turn it on.

**Rules ▸ Daily target.**

## When it fires

The target is a percentage of the day's *starting* equity, and the gain counts
open profit — it is what the day is worth if everything closed at the current
price. So a day that is only up because of a position still running counts, and
that is the point: the whole idea is to protect a gain you have not banked yet.

The day starts at the broker's midnight, not yours. The engine works out the
starting equity once per day, from the balance less everything realised since
that midnight, and remembers it.

Once the target is reached it **latches** for the rest of the broker day. Price
can give some of it back and the protection stays on. A restart does not undo
it either — the latch is in the engine's database, not its memory.

Changing the target re-opens the question: a day banked against 1% is not
banked against 5%, so raising the target mid-day un-latches and the day carries
on. The day's starting equity is kept, so the figures stay honest.

## What it does to open trades

Every open position's stop goes to whichever of these locks in more:

- **the trail** — `trail_pct` of the price behind the current price, moved only
  when it improves by at least `step_pct`; or
- **the floor** — the price at which that position's locked profit covers its
  share of the target.

The share is worked out across the positions that are actually in profit, in
proportion to what each is holding, and no position is ever asked for more than
it has. A position that is under water gets the trail and no floor: a stop
placed beyond the current price is not a stop, it is a rejection.

Turn **Lock in the target** off if you only want the trail.

As everywhere else in the engine, stops only ever tighten.

The trail is a **percentage of price, not pips**, and that is deliberate. This
rule is account-wide but a pip is not: on BTC at 76,000 a pip is 1.0, on gold at
4,300 it is 0.1. A shared "10 pips" is a $10 stop on one and a $1 stop on the
other, both well inside the noise — and BTC's broker reports no minimum stop
distance, so nothing would refuse it. A percentage means the same thing
everywhere. The default is 0.25%.

> This protects the day; it does not guarantee it. A gap through your stop, or a
> broker minimum stop distance that will not let the stop go where the floor
> wants it, both still cost you. What the rule guarantees is that the stop never
> moves the wrong way.

## What it does to new trades

Three choices, and all three apply to **automatic entries only**. Orders you
place yourself always go through — a button that silently did nothing would be
worse than no rule at all.

| Setting | Automatic entries for the rest of the day |
|---|---|
| **Stop for today** (default) | none |
| **Trade smaller** | continue, at `reduced_risk_pct` of equity per trade, or the strategy's own risk if that is already lower |
| **Carry on** | unchanged |

A strategy blocked this way reports `DailyTargetReached` on the Strategies
screen, so it is obvious why nothing is firing.

## Where you see it

- **Rules ▸ Daily target** — a bar showing the day against the target, and the
  equity the day started from.
- **History** — the day's progress beside the account figures.
- The event stream carries a warning the moment it latches, which is what
  reaches the phone as a notification.

## The desk harness

The Python harness has the same behaviour, configured by environment variable
rather than by the app: `DAILY_TARGET_PCT`, `DAILY_TARGET_MODE`
(`stop` / `reduce` / `continue`), `DAILY_TARGET_TRAIL_ATR` and
`DAILY_TARGET_REDUCED_RISK_PCT`. The two are independent — the harness manages
its own positions, the engine manages the ones you take from the app.

The one deliberate difference: the harness measures its trail in ATR, the engine
in pips, because the engine applies the rule per position on a tick rather than
per symbol on a bar and does not always have an ATR to hand.
