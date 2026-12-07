// ATR bands: an EMA with bands a multiple of the average true range above
// and below it, and levels where the bands are now.

let len = input_int("Length", 20, 1, 500);
let atr_len = input_int("ATR length", 14, 1, 500);
let mult = input_float("Multiplier", 2.0, 0.1, 10.0);
let colour = input_colour("Colour", "#9C27B0");
let levels = input_bool("Levels at the latest bands", true);

let mid = ema(close, len);
let width = atr(atr_len) * mult;
let upper = mid + width;
let lower = mid - width;

plot(mid, `EMA ${len}`, colour, 1.5);
plot(upper, "Upper band", colour);
plot(lower, "Lower band", colour);

if levels && bar_count > 0 {
    hline(upper[-1], "Upper band", colour);
    hline(lower[-1], "Lower band", colour);
}
