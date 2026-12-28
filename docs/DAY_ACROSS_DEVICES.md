# One trading day across a trader's devices

Design only, for later. Nothing here is built.

## The gap
Each device keeps its own day. From 1.3.9 the start of the day and week, the losses and the losing runs come from the broker's own history, so they agree on every device. Three things still do not:

| | Kept where now | What goes wrong |
|---|---|---|
| "Stop for the day" and pauses set off by a rule | the device that saw it | the phone stops, the laptop still trades |
| Trades taken today | the device that sent them | "at most 3 a day" allows 3 on each device |
| Highest open profit (the peak) and a start seen at midnight | the device that was running | a rule about falling from the peak is looser on the other |

## What is shared
One small record for each account and UTC day, kept by the hub beside the rulebook, which is shared already.

- `stops`: until when, which rule, which device set it. Only ever added to.
- `entries`: the ids of orders placed by hand today and their markets. A set of ids, so the same order from two devices counts once.
- `seen`: a start seen at midnight, and the highest equity, each with its time.

No balance, position or password goes to the hub. `seen` holds two account figures, so it needs a yes from the trader, and the rest works without it.

## How two copies are joined
Every field is joined the strict way, so the order of arrival does not matter and nothing is lost offline:
- stops: the later end wins, and a stop is never lifted by a device that has not heard of it;
- entries: all ids from both;
- the peak: the higher, after both have moved with deposits (`day_worth.rs`);
- a start: one seen at midnight beats one worked out; of two that were seen, the higher.

## When it is read and written
- Written when it changes, and kept on the device until the hub has it.
- Read when the app opens, when another device writes (the live link that carries the rulebook), and at most a second before an order that a shared rule is about.
- **The hub does not answer:** the order is checked on what this device knows, and the ticket says "Your other devices could not be checked". An order by hand goes if it is sent again. An automatic one waits only when the trader has asked for that. The hub being down must not stop anyone trading, and must never stop closing.

## Broker history first
"Trades today" can be counted from the broker's history alone, which also covers orders placed in MetaTrader. That needs no hub and should be done first. The cost is that automatic trades must be told apart by their comment, which some brokers cut short, so the shared ids are still needed for certainty.

## Order of work
1. Count today's trades from the broker's history. Small, and closes most of the gap.
2. Share stops and pauses. The most useful part, and it holds no account figures.
3. Share entry ids.
4. Share the peak and the seen start, with the trader's yes.

## Decide first
- Should a stop set off on one device also stop automatic trades running on another? Suggested: yes.
- May the hub hold the two account figures in `seen`? Suggested: ask each trader, off until they say yes.

## Tests it needs
Two engines on one simulated account: a stop on one refuses on the other; three trades split over two devices are three; a device that was offline joins without losing either side; the hub down never blocks a close; a member cannot read another's record.
