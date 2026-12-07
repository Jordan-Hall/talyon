// Previous day high and low: yesterday's range as levels, with an alert on
// each. "Yesterday" is the last UTC day before today that has bars, so a
// Monday shows Friday's range.

let alerts = input_bool("Alert on the levels", true);
let high_colour = input_colour("High colour", "#089981");
let low_colour = input_colour("Low colour", "#F23645");

if bar_count == 0 { return; }

let today = day_start(time[-1]);
let found = false;
let day = 0;
let hi = 0.0;
let lo = 0.0;
let i = bar_count - 1;
while i >= 0 {
    let d = day_start(time[i]);
    if d < today {
        if !found {
            found = true;
            day = d;
            hi = high[i];
            lo = low[i];
        }
        if d < day { break; }
        hi = max(hi, high[i]);
        lo = min(lo, low[i]);
    }
    i -= 1;
}

if found {
    if alerts {
        alert_level(hi, "Previous day high", high_colour);
        alert_level(lo, "Previous day low", low_colour);
    } else {
        hline(hi, "Previous day high", high_colour);
        hline(lo, "Previous day low", low_colour);
    }
}
