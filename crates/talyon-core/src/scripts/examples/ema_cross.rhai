// EMA cross: a fast and a slow EMA, a label at each recent cross, and alert
// levels at the high and low of the bar where they last crossed.

let fast_len = input_int("Fast length", 9, 1, 500);
let slow_len = input_int("Slow length", 21, 1, 500);
let fast_colour = input_colour("Fast colour", "#2962FF");
let slow_colour = input_colour("Slow colour", "#FF9800");
let labelled = input_int("Crosses labelled", 10, 0, 50);

let fast = ema(close, fast_len);
let slow = ema(close, slow_len);
plot(fast, `EMA ${fast_len}`, fast_colour);
plot(slow, `EMA ${slow_len}`, slow_colour);

let up = crossover(fast, slow);
let down = crossunder(fast, slow);

// Newest first: label the latest crosses and remember the last one.
let shown = 0;
let last = -1;
let i = bar_count - 1;
while i > 0 && (shown < labelled || last < 0) {
    if up[i] || down[i] {
        if last < 0 { last = i; }
        if shown < labelled {
            if up[i] {
                label(time[i], low[i], "Cross up", color.green);
            } else {
                label(time[i], high[i], "Cross down", color.red);
            }
            shown += 1;
        }
    }
    i -= 1;
}

if last >= 0 {
    alert_level(high[last], "Last cross bar high", color.green);
    alert_level(low[last], "Last cross bar low", color.red);
}
