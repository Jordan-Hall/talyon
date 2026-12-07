// Session ranges: the high and low of the Asia, London and New York sessions
// of recent days, each drawn as a zone. Hours are UTC.

let days = input_int("Days", 3, 1, 10);
let show_asia = input_bool("Asia", true);
let show_london = input_bool("London", true);
let show_new_york = input_bool("New York", true);
let asia_colour = input_colour("Asia colour", "#2962FF");
let london_colour = input_colour("London colour", "#FF9800");
let new_york_colour = input_colour("New York colour", "#089981");

// Sessions only mean something below the daily chart.
if bar_count == 0 || tf_seconds >= 86400 { return; }

// name, first hour, hour it ends, shown, colour
let sessions = [
    ["Asia", 0, 8, show_asia, asia_colour],
    ["London", 7, 16, show_london, london_colour],
    ["New York", 12, 21, show_new_york, new_york_colour],
];

// The first bar of the first day shown.
let first_day = day_start(time[-1]) - (days - 1) * 86400;
let start = bar_count - 1;
while start > 0 && time[start - 1] >= first_day { start -= 1; }

let ranges = #{};
for i in start..bar_count {
    let t = time[i];
    let h = hour(t);
    for s in sessions {
        if s[3] && h >= s[1] && h < s[2] {
            let key = `${day_start(t)} ${s[0]}`;
            if key in ranges {
                ranges[key].hi = max(ranges[key].hi, high[i]);
                ranges[key].lo = min(ranges[key].lo, low[i]);
                ranges[key].end = t;
            } else {
                ranges[key] = #{ name: s[0], colour: s[4], begin: t, end: t, hi: high[i], lo: low[i] };
            }
        }
    }
}

for key in ranges.keys() {
    let r = ranges[key];
    zone(r.begin, r.hi, r.end + tf_seconds, r.lo, r.name, r.colour);
}
