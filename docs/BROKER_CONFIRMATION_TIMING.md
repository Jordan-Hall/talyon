# Broker confirmation time (requirement 3.14)

On some runs the broker confirmed an order in 0.35 s. On others it took 11
to 22 s. This page covers two things: what the existing records show, and
what the native transport now measures so the next slow order can be
explained.

## What is measured now

The native MT5 transport (`gd-core/src/transport/mt5_native.rs`) times every
order in stages. Each time counts from the moment the engine handed the order
to the transport (`gd-core/src/transport/timing.rs`):

| Stage | Ends when | A slow stage means |
| --- | --- | --- |
| `queue` | the broker-session thread starts the order | the session thread was busy: another request, a reconnect, or a history read on the trading session |
| `link_check` | a quiet link (3 s without a message) answered its ping | the link had gone quiet; this stage is absent when prices were flowing |
| `send` | the order is written to the socket | building or signing the request took the time (normally a few ms) |
| `broker_ack` | the broker's first answer arrives: its provisional receipt, with the order ticket, or the final result if that comes first | the broker or the network |
| `to_result` | the final result (10009 and so on) arrives, or the transport hands the order back as undecided after 30 s | the broker's own execution time after it took the order |

The latest 50 orders are kept in memory:

- **Engine:** `GET /diagnostics/orders` returns `{transport, orders, summary}`.
  The summary gives the median, 90th percentile and maximum of each stage.
- **Android:** Diagnostics, under Speed, then "Order stages at the broker".
- **Log:** each order also writes one line at info level, for example
  `native order timing <id>: market confirmed in 11400 ms: queue 3, send 9, broker_ack 348, to_result 11040`.

Engine time before the transport is not in these stages. That covers the
wait for the engine's dispatch lock, behind another command, and the
preflight checks. The phone's own order timing (`Timing.kt`, which the hub
stores as `speed_samples`) measures the whole HTTP round trip, so it includes
both.

## What the existing records show (no live orders were placed)

### Desk ledger, 16 to 24 September

Source: the backup of `desk-ledger.db` from 4 October; the PC's
`state/gd-core/ledger.db` holds the same 1,410 mutations. In this ledger,
`created_ms` is set after the dispatch lock is taken, and `updated_ms` when the
result is stored. These records predate the native transport: the desk
traded through the bridge until 28 September.

| Day | Direct broker receipts (n) | Median | p90 | Max | Settled later from the book (n) | Their median |
| --- | --- | --- | --- | --- | --- | --- |
| 09-16 | 22 | 116 ms | 1.1 s | 1.7 s | 0 | |
| 09-17 | 19 | 110 ms | 157 ms | 332 ms | 0 | |
| 09-21 | 312 | 187 ms | 716 ms | 7.4 s | 7 | 41.6 s |
| 09-22 | 184 | 296 ms | 2.6 s | 7.3 s | 8 | 48.1 s |
| 09-23 | 126 | 154 ms | 2.3 s | 8.0 s | 4 | 67.7 s |
| 09-24 | 149 | 260 ms | 3.7 s | 7.5 s | 26 | 52.9 s |

- No order with a direct receipt took longer than 8 s. The slow ones (2 to 8
  s) cluster in busy hours: 09-22 07:00 UTC, 09-23 13:00 and 09-24 12:00,
  each with 6 to 9 slow orders in the hour.
- Every order that took longer came back without a receipt. It was settled
  later from the account book or the deals, a median of 41 to 68 s after
  it was sent.
  An 11 to 22 s figure therefore does not appear in any single stage of
  these records. Seen from the phone, it is one of two things:
  - an order queued behind another one on the dispatch lock;
  - an order the engine reported as uncertain and then settled from the
    book.

### Hub speed samples, 29 and 30 September (native transport)

Source: the hub backup of 4 October. These are phone round trips to
`/mutate`, kept for 7 days.

| Day | Orders | Median | p90 | Max |
| --- | --- | --- | --- | --- |
| 09-29 | 14 | 52 ms | 222 ms | 8.0 s (one order, 16:53 UTC) |
| 09-30 | 5 | 56 ms | 246 ms | 246 ms |

### The transport check of 29 September on the Vantage demo

Run with `gd-core/examples/transport_check.rs`; its output was not kept in
a file. The broker answered the
order request at once, then sent status 10002 (accepted), then 10009 (done).
The final status came 0.2 to 30 s after the order. The "110-130 ms" orders
of 28 September measured only the first answer.

## Conclusion so far

- The variance is in the broker's step from "accepted" to "done". For a
  demo it is 0.2 to 30 s. The transport's own queue and send take
  milliseconds whenever the link is busy.
- Before 28 September, slow results were mostly orders whose receipt never
  came. They were settled from the book about a minute later.
- The new stages separate `broker_ack` from `to_result` on every order. The
  next slow order will show which of the two it was, and whether `queue` or
  `link_check` added to it.
- The engine-side lock wait is still only visible as the gap between the
  phone's round trip and the transport's total. The second half of 3.14, a
  stream snapshot arriving up to 5 s late after a close, is not covered
  here.

## The late snapshot after a close (16 November, code read)

What the code does after a close:

- The engine re-reads the account every 200 ms. It sends a snapshot on the
  stream only when the positions, orders, balance or equity changed.
- The native snapshot is the client's own book, which the broker updates by
  push. If "done" arrives before the push that removes the position, the
  first read after the close still shows the position, so nothing is sent.
  The snapshot follows on the first read after the push.
- The phone re-reads `/state` as soon as it sees the mutation event, and again
  1 s later. Behind that it re-reads every 5 s (`CoreSession.start`).
- The engine's event channel holds 8,192 events, so a dropped event is
  unlikely.

So "up to 5 s late" means the phone's 5 s backstop caught an update that
the stream did not carry within the phone's two re-reads. The code alone
cannot say why. There are two candidates:

1. **The broker's push comes late.** The push that removes the position
   arrives more than about 1 s after "done".
2. **The poll is held up.** `refresh_snapshot` takes `dispatch_lock`, and
   every order holds that lock while it waits for the broker, which can take
   up to 30 s on demo. A follow-up order straight after the close, such as
   cancelling the closed trade's layer orders or a strategy's management
   step, stops the 200 ms poll until the broker answers that order too.

A live measurement decides between them. On demo, log the time from the
close result to the first snapshot without the ticket, and note whether any
order was in flight in between. On 16 Nov it could not run:
`native_order_timing` refuses to start unless the demo account is empty, and
10000001 was holding a strategy's open XAUUSD sell (opened 06:00 UTC,
comment "st:… VWAP") plus that position's layer order. Something armed is
trading that account. Disarm it first.
