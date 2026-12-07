# Chart scripts

A chart script is a short program that reads the bars on a chart and draws
on it: plotted lines, levels, zones, trend lines, labels and alert levels.
It is written in [Rhai](https://rhai.rs), a small language that reads like
JavaScript or Rust, with built-ins named after the ones TradingView Pine
users know.

A script only draws. It cannot place, change or close a trade, and it cannot
read the clock, a file or the network. The same engine runs it on the phone,
the desk and (later) the website, so it draws the same everywhere.

## A first script

```rust
let fast = input_int("Fast length", 9, 1, 500);
let slow = input_int("Slow length", 21, 1, 500);

plot(ema(close, fast), "Fast EMA", color.blue);
plot(ema(close, slow), "Slow EMA", color.orange);

if crossover(ema(close, fast), ema(close, slow))[-1] {
    label(time[-1], low[-1], "Cross up", color.green);
}
```

## How a script sees the chart

The script runs **once** over the whole chart, not once per bar as in Pine.

- `open`, `high`, `low`, `close`, `volume` and `time` are arrays with one
  value per bar, **oldest first**. `close[0]` is the oldest close and
  `close[-1]` the newest; `close[-2]` is the bar before it.
- `ago(close, 1)` is Pine's `close[1]`: the value one bar before the newest.
- `time` is each bar's open time in unix seconds (UTC).
- `bar_count` is the number of bars; `symbol` (for example `"XAUUSD"`),
  `timeframe` (`"M15"`) and `tf_seconds` (`900`, or `0` when unknown).
- A built-in such as `sma(close, 20)` returns a whole series, one value per
  bar. For logic on each bar, loop: `for i in 0..bar_count { ... }`.
- Series arithmetic works bar by bar: `close - open`, `(high + low) / 2`,
  `sma(close, 20) + atr(14) * 2`. A number stands for itself on every bar.
  Both sides must have the same length. Write `x = x + y`, not `x += y`:
  on arrays `+=` appends one to the other.
- "No value" is NaN, as Pine's `na`: a study has none until it has enough
  bars. `na(x)` asks, `nz(x)` swaps it for 0 and `nz(x, v)` for `v` (on a
  number or a whole series). Nothing is drawn at a price with no value.

Functions you write (`fn name(a, b) { ... }`) see only their arguments, not
the chart's series: pass what they need, as in `fn mid(h, l) { (h + l) / 2 }`.

## Studies

Each returns a series with one value per bar of its input.

| Built-in | What it is |
| --- | --- |
| `sma(src, len)` | simple moving average |
| `ema(src, len)` | exponential moving average, starting from the simple average (as Pine) |
| `rma(src, len)` | Wilder's moving average (Pine's `ta.rma`) |
| `rsi(src, len)` | Wilder's RSI, 0 to 100; 50 when nothing moved |
| `atr(len)` | average true range of the chart's bars |
| `tr()` | true range of each bar |
| `highest(len)`, `highest(src, len)` | highest value of the last `len` bars (of `high` when no series is given) |
| `lowest(len)`, `lowest(src, len)` | lowest value of the last `len` bars (of `low` when no series is given) |
| `stdev(src, len)` | standard deviation over `len` bars (the population one, as Pine) |
| `vwap()` | volume-weighted average of (high + low + close) / 3, starting afresh each UTC day; an error if the bars carry no volume |
| `change(src)`, `change(src, len)` | this bar's value less the one `len` bars back (1 when left out) |
| `crossover(a, b)` | true on each bar where `a` went from at or below `b` to above it |
| `crossunder(a, b)` | true on each bar where `a` went from at or above `b` to below it |

`src` is any series, for example `close`, `(high + low) / 2` or another
study. `len` is a whole number from 1 to 5000. `b` in a cross may be
a number.

## Bar times

These read a time you give them (usually from `time`). None of them reads
the clock. All are UTC.

| Built-in | Gives |
| --- | --- |
| `hour(t)` | 0 to 23 |
| `minute(t)` | 0 to 59 |
| `weekday(t)` | 1 (Monday) to 7 (Sunday) |
| `day_start(t)` | 00:00 of that day, in unix seconds |
| `week_start(t)` | 00:00 on the Monday of that week |

## Inputs

An input is a setting the user can change on their chart. The script gives
it a name and a default; the app shows a form, and the user's value comes
back on the next run. Declaring the same name twice gives the same value.

| Built-in | Setting |
| --- | --- |
| `input_int(name, default)`, `input_int(name, default, min, max)` | a whole number |
| `input_float(name, default)`, `input_float(name, default, min, max)` | a number |
| `input_bool(name, default)` | on or off |
| `input_colour(name, default)` (or `input_color`) | a colour, `#RRGGBB` |

A value outside its range, or of the wrong kind, stops the script with an
error that names the input. At most 32 inputs.

## Colours

A colour is `"#RRGGBB"`, for example `"#E0B25C"`, or one of the named ones:
`color.red` (also `colour.red`), `green`, `blue`, `orange`, `yellow`,
`purple`, `teal`, `aqua`, `lime`, `maroon`, `navy`, `fuchsia`, `olive`,
`silver`, `gray` (`grey`), `white`, `black` and `gold`. Leave it out for the
app's default.

## Drawing

These are the only things a script can make. Each maps to a drawing the
apps and the hub already know.

| Built-in | Draws | As |
| --- | --- | --- |
| `plot(series, title)`, `plot(series, title, colour)`, `plot(series, title, colour, width)` | a line through the series, one point per bar that has a value | plotted line |
| `hline(price)`, `hline(price, text)`, `hline(price, text, colour)` | a horizontal level across the chart | `hline` |
| `alert_level(price, text)`, `alert_level(price, text, colour)` | a level the app alerts on when price reaches it | `hline` with `alert` |
| `hray(time, price, text)`, `hray(time, price, text, colour)` | a level starting at a bar and running right | `hray` |
| `line(t1, p1, t2, p2)`, `line(t1, p1, t2, p2, colour)` | a line between two points | `trend_line` |
| `ray(t1, p1, t2, p2)`, `ray(t1, p1, t2, p2, colour)` | a line through two points, running on | `ray` |
| `zone(t1, top, t2, bottom)`, `zone(..., text)`, `zone(..., text, colour)` | a box between two times and two prices | `rect` |
| `label(time, price, text)`, `label(time, price, text, colour)` | text at a point | `text` |

- Times are bar times in unix seconds; prices are above 0 and below 1e9.
- Text is at most 200 characters on one line.
- A plot's `series` has one value per bar; its `width` is 0.5 to 10 (2 when
  left out). A plot's title is at most 60 characters.
- At most 200 drawings and 20 plots a run.

`print(x)` writes a line to the script's log (at most 100 lines), shown in
the app's script editor.

## The rest of the language

Everything else is Rhai's own: `let`, `if`/`else`, `while`, `loop`,
`for i in 0..n`, `break`, `continue`, `return`, `fn`, arrays (`[1, 2, 3]`,
`a.push(x)`, `a.len()`), maps (`#{ hi: 1.0 }`, `m.hi`, `"key" in m`),
strings with `` `text ${value}` `` interpolation, and maths: `abs`, `min`,
`max`, `floor`, `ceiling`, `round`, `sqrt`, `exp`, `ln`, `sin`, `cos` and
friends, `to_int`, `to_float`. `eval`, `import`, the clock (`timestamp`) and
`sleep` are not there.

## Limits

A script that goes over a limit stops with a plain-English error and the
line it stopped on; nothing it drew is kept. The limits for one run:

| What | Limit |
| --- | --- |
| Steps of work | 5,000,000 |
| Time | 500 ms (by the clock of the device running it) |
| Functions calling functions | 24 deep |
| Nesting of expressions | 64 deep (32 inside a function) |
| One string | 10,000 characters |
| One array (counting arrays inside it) | 50,000 items |
| One map (counting maps inside it) | 1,000 entries |
| Variables alive at once | 256 |
| Functions defined | 100 |
| Bars | 10,000 |
| Source | 64 KB |
| Drawings / plots / inputs | 200 / 20 / 32 |

## Examples

These ship with every app (`GET /scripts/examples` on the engine,
`GET /v1/scripts/examples` on the hub), and each is tested:

- **Previous day high and low**: yesterday's high and low as alert levels.
- **Session ranges**: the Asia (00-08 UTC), London (07-16) and New York
  (12-21) ranges of recent days, as zones.
- **EMA cross**: a fast and a slow EMA, labels at recent crosses, and alert
  levels at the last cross bar's high and low.
- **ATR bands**: an EMA with bands a multiple of ATR around it.

The sources are in `crates/talyon-core/src/scripts/examples/`.

## Running and storing

- **Running** is the engine's: `POST /scripts/run` on gd-core with
  `{source, inputs, symbol, tf, bars}` (bars oldest first, as `/bars` gives
  them) answers `{plots, drawings, inputs, log, error, operations}`. A
  script's own error is still a 200: `error` is `{line, column, message}`.
  The call reads nothing from the engine's state and is not on any trading
  path; at most two scripts run at once.
- **Storing and sharing** is the hub's: see
  [Chart scripts in HUB.md](HUB.md#chart-scripts).
