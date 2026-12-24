//! The sums behind the training tools, the recorded candles its drills use and
//! how a drill is marked: the same figures in every app.

use super::markets::Bar;
use super::money::plain;

const fn b(time: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Bar {
    Bar {
        time,
        open,
        high,
        low,
        close,
        volume,
    }
}

/// Real gold candles from recorded bid prices, 24 to 28 July 2026: an uptrend,
/// then a break of its last higher low.
#[rustfmt::skip]
pub const GOLD_H1: [Bar; 45] = [
    b(1784901600, 4067.28, 4069.82, 4055.6, 4063.18, 17701.0),
    b(1784905200, 4062.96, 4081.9, 4061.68, 4077.18, 17077.0),
    b(1784908800, 4077.14, 4078.04, 4063.9, 4066.86, 9601.0),
    b(1784912400, 4066.96, 4069.68, 4062.74, 4063.16, 8825.0),
    b(1784916000, 4063.16, 4064.32, 4050.82, 4054.18, 7916.0),
    b(1784919600, 4054.26, 4057.74, 4049.0, 4053.46, 8410.0),
    b(1784923200, 4053.56, 4055.8, 4049.12, 4049.12, 2766.0),
    b(1785103200, 4088.64, 4097.2, 4082.1, 4084.68, 4848.0),
    b(1785106800, 4084.68, 4096.04, 4080.62, 4093.84, 3038.0),
    b(1785110400, 4094.12, 4116.15, 4090.28, 4100.34, 8745.0),
    b(1785114000, 4100.23, 4112.38, 4096.68, 4109.86, 12798.0),
    b(1785117600, 4110.02, 4110.8, 4093.32, 4093.44, 8620.0),
    b(1785121200, 4093.16, 4095.56, 4084.36, 4090.64, 6485.0),
    b(1785124800, 4090.74, 4092.76, 4086.68, 4089.94, 4824.0),
    b(1785128400, 4090.08, 4094.54, 4084.14, 4092.96, 6849.0),
    b(1785132000, 4093.0, 4099.08, 4091.02, 4095.84, 5920.0),
    b(1785135600, 4095.78, 4105.86, 4088.44, 4088.6, 8643.0),
    b(1785139200, 4088.88, 4096.7, 4086.88, 4095.0, 7932.0),
    b(1785142800, 4094.84, 4100.18, 4090.08, 4095.92, 5509.0),
    b(1785146400, 4095.92, 4102.16, 4086.36, 4099.34, 6063.0),
    b(1785150000, 4099.42, 4103.9, 4093.56, 4093.7, 6586.0),
    b(1785153600, 4093.82, 4097.44, 4081.5, 4083.4, 10441.0),
    b(1785157200, 4083.48, 4089.4, 4070.12, 4074.0, 20165.0),
    b(1785160800, 4074.08, 4078.98, 4065.06, 4075.92, 19938.0),
    b(1785164400, 4075.94, 4079.74, 4071.58, 4078.28, 14897.0),
    b(1785168000, 4078.3, 4093.7, 4077.64, 4082.06, 12596.0),
    b(1785171600, 4082.22, 4082.22, 4070.34, 4076.12, 10548.0),
    b(1785175200, 4076.24, 4079.36, 4072.64, 4077.6, 8869.0),
    b(1785178800, 4077.72, 4089.24, 4075.92, 4083.08, 7920.0),
    b(1785182400, 4083.14, 4083.8, 4075.0, 4076.56, 2526.0),
    b(1785189600, 4077.04, 4081.76, 4069.72, 4073.3, 2071.0),
    b(1785193200, 4073.14, 4074.8, 4069.58, 4073.08, 2541.0),
    b(1785196800, 4072.96, 4073.86, 4057.2, 4057.64, 8409.0),
    b(1785200400, 4057.46, 4060.08, 4042.36, 4044.86, 10874.0),
    b(1785204000, 4045.16, 4048.84, 4040.6, 4041.92, 7542.0),
    b(1785207600, 4041.7, 4051.04, 4040.18, 4049.14, 6536.0),
    b(1785211200, 4049.0, 4049.48, 4041.12, 4042.08, 4580.0),
    b(1785214800, 4041.68, 4046.46, 4034.42, 4044.98, 6553.0),
    b(1785218400, 4044.96, 4052.24, 4042.76, 4048.12, 4491.0),
    b(1785222000, 4047.96, 4052.32, 4045.88, 4047.06, 3978.0),
    b(1785225600, 4046.86, 4055.02, 4041.38, 4045.26, 5220.0),
    b(1785229200, 4045.12, 4045.74, 4018.98, 4023.34, 4197.0),
    b(1785232800, 4023.16, 4028.34, 4016.7, 4026.3, 4605.0),
    b(1785236400, 4026.4, 4032.12, 4022.82, 4027.82, 5086.0),
    b(1785240000, 4027.74, 4037.96, 4022.6, 4028.94, 5402.0),
];

/// Gold on 14 July 2026, 15 minutes each.
#[rustfmt::skip]
pub const GOLD_M15: [Bar; 40] = [
    b(1784005200, 4020.32, 4023.52, 4019.32, 4022.74, 2878.0),
    b(1784006100, 4022.82, 4023.82, 4019.6, 4022.38, 2719.0),
    b(1784007000, 4022.56, 4034.0, 4022.24, 4031.8, 5631.0),
    b(1784007900, 4031.72, 4032.42, 4028.78, 4031.14, 4547.0),
    b(1784008800, 4031.14, 4032.88, 4028.46, 4030.6, 3516.0),
    b(1784009700, 4030.66, 4030.8, 4022.68, 4022.7, 3154.0),
    b(1784010600, 4022.68, 4026.1, 4021.52, 4025.0, 3218.0),
    b(1784011500, 4025.02, 4026.6, 4022.76, 4023.64, 3112.0),
    b(1784012400, 4023.62, 4028.82, 4020.46, 4024.66, 3693.0),
    b(1784013300, 4024.64, 4029.78, 4024.28, 4026.08, 3056.0),
    b(1784014200, 4026.12, 4029.32, 4022.6, 4023.46, 3382.0),
    b(1784015100, 4023.5, 4025.94, 4019.86, 4020.5, 3852.0),
    b(1784016000, 4020.42, 4022.22, 4014.04, 4017.04, 4249.0),
    b(1784016900, 4017.08, 4022.86, 4017.06, 4021.5, 2761.0),
    b(1784017800, 4021.46, 4023.7, 4018.58, 4019.26, 2977.0),
    b(1784018700, 4019.32, 4020.7, 4015.7, 4015.84, 3470.0),
    b(1784019600, 4015.88, 4024.26, 4013.7, 4020.36, 2831.0),
    b(1784020500, 4020.42, 4021.56, 4014.82, 4015.6, 3547.0),
    b(1784021400, 4015.48, 4017.94, 4013.42, 4016.94, 2927.0),
    b(1784022300, 4016.98, 4023.78, 4016.28, 4021.46, 3041.0),
    b(1784023200, 4021.4, 4022.02, 4016.5, 4017.94, 2334.0),
    b(1784024100, 4017.92, 4019.9, 4015.38, 4017.54, 2386.0),
    b(1784025000, 4017.58, 4019.82, 4014.9, 4018.78, 2788.0),
    b(1784025900, 4018.74, 4022.6, 4017.86, 4021.44, 2369.0),
    b(1784026800, 4021.48, 4023.86, 4015.2, 4022.7, 3724.0),
    b(1784027700, 4022.56, 4028.18, 4020.26, 4024.58, 3042.0),
    b(1784028600, 4024.6, 4030.1, 4024.2, 4027.94, 2830.0),
    b(1784029500, 4027.84, 4031.56, 4025.42, 4030.94, 2564.0),
    b(1784030400, 4030.88, 4035.66, 4024.9, 4025.54, 3583.0),
    b(1784031300, 4025.54, 4030.62, 4022.94, 4029.64, 3689.0),
    b(1784032200, 4029.6, 4100.78, 4028.92, 4092.62, 8996.0),
    b(1784033100, 4092.96, 4094.92, 4068.7, 4075.92, 6450.0),
    b(1784034000, 4075.9, 4083.26, 4070.72, 4074.82, 6089.0),
    b(1784034900, 4074.82, 4086.22, 4071.9, 4081.44, 5066.0),
    b(1784035800, 4081.48, 4088.62, 4075.32, 4087.38, 7338.0),
    b(1784036700, 4087.32, 4087.32, 4073.92, 4076.32, 6276.0),
    b(1784037600, 4076.28, 4085.02, 4072.4, 4082.04, 6369.0),
    b(1784038500, 4082.06, 4085.02, 4070.2, 4076.56, 6550.0),
    b(1784039400, 4076.54, 4090.14, 4072.98, 4079.78, 5967.0),
    b(1784040300, 4079.82, 4087.4, 4076.52, 4084.92, 5147.0),
];

pub const HIGHER_LOW: f64 = 4065.06;
pub const HIGHER_HIGH: f64 = 4116.15;
pub const LOWER_HIGH: f64 = 4093.7;

// ---- calculators -----------------------------------------------------------------

pub struct Market {
    pub symbol: &'static str,
    pub name: &'static str,
    pub contract: f64,
    pub entry: f64,
    pub stop: f64,
}

const fn market(
    symbol: &'static str,
    name: &'static str,
    contract: f64,
    entry: f64,
    stop: f64,
) -> Market {
    Market {
        symbol,
        name,
        contract,
        entry,
        stop,
    }
}

pub const MARKETS: [Market; 7] = [
    market("XAUUSD", "Gold", 100.0, 2650.0, 2642.0),
    market("EURUSD", "EUR/USD", 100_000.0, 1.085, 1.0825),
    market("GBPUSD", "GBP/USD", 100_000.0, 1.272, 1.269),
    market("USDJPY", "USD/JPY", 100_000.0, 152.4, 152.0),
    market("US30", "Dow Jones (US30)", 1.0, 43_800.0, 43_680.0),
    market("NAS100", "Nasdaq 100", 1.0, 20_500.0, 20_420.0),
    market("BTCUSD", "Bitcoin", 1.0, 92_000.0, 90_800.0),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Size {
    pub lots: f64,
    pub money: f64,
    pub percent: f64,
    pub distance: f64,
    pub warning: Option<String>,
}

/// The lots that lose no more than `risk` percent if the stop is reached, rounded down.
pub fn position_size(balance: f64, risk: f64, entry: f64, stop: f64, contract: f64) -> Size {
    let balance = if balance.is_finite() {
        balance.max(0.0)
    } else {
        0.0
    };
    let risk = if risk.is_finite() {
        risk.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let (distance, money) = ((entry - stop).abs(), balance * risk / 100.0);
    if !(distance > 0.0) || money <= 0.0 {
        let distance = if distance.is_finite() { distance } else { 0.0 };
        return Size {
            lots: 0.0,
            money: 0.0,
            percent: 0.0,
            distance,
            warning: Some("Enter a balance, a risk, and an entry and stop that differ.".into()),
        };
    }
    let contract = contract.max(0.0001);
    // A yen pair's loss is in yen.
    let per_lot = distance
        * if contract == 100_000.0 && entry > 20.0 {
            contract / entry.max(1.0)
        } else {
            contract
        };
    let mut lots = ((money / per_lot / 0.01 + 1e-9).floor() * 0.01 * 1e4).round() / 1e4;
    if lots < 0.01 {
        lots = 0.0;
    }
    let lost = lots * per_lot;
    let warning = if lots == 0.0 {
        Some(format!("The stop is too wide for {}% of this balance: it needs less than 0.01 lots. Use a closer stop or wait for a clearer trade.", plain((risk * 100.0).round() / 100.0)))
    } else if risk > 2.0 {
        Some("Risking more than 2% on a trade makes a deep loss much more likely. Many disciplined traders stay between 0.25% and 1%.".into())
    } else if risk > 1.0 {
        Some("Above 1% on a trade. Keep daily limits tight, above all on a prop firm test.".into())
    } else {
        None
    };
    Size {
        lots,
        money: lost,
        percent: lost / balance * 100.0,
        distance,
        warning,
    }
}

/// What a trade makes on average, counted in what it risks: (that, the win rate
/// to break even, what it means).
pub fn expectancy(win_rate: f64, reward: f64) -> (f64, f64, &'static str) {
    let (p, reward) = ((win_rate / 100.0).clamp(0.0, 1.0), reward.max(0.05));
    let r = p * reward - (1.0 - p);
    let words = if r > 0.35 {
        "This makes money on average. The work is doing it the same way every time."
    } else if r > 0.05 {
        "This makes money on average. Keep the spread and early exits under control."
    } else if r >= -0.05 {
        "About even. Costs would probably turn it into a loss."
    } else {
        "This loses money on average. Do not trade it with real money."
    };
    (r, 100.0 / (1.0 + reward), words)
}

pub struct Ruin {
    pub percent: f64,
    pub deepest: f64,
    pub streak: u32,
    pub sample: Vec<f64>,
}

/// The same trades played a thousand times over in a different order: how
/// often the account falls by `limit` percent.
pub fn risk_of_ruin(win_rate: f64, reward: f64, risk: f64, trades: f64, limit: f64) -> Ruin {
    const RUNS: usize = 1000;
    let (p, reward) = ((win_rate / 100.0).clamp(0.01, 0.99), reward.max(0.1));
    let (part, count, limit) = (
        (risk / 100.0).clamp(0.0005, 0.25),
        trades.round().clamp(10.0, 500.0) as usize,
        limit.clamp(1.0, 95.0),
    );
    // The same made-up run in every app.
    let mut a: u32 = 20_261_128;
    let mut next = || {
        a = a.wrapping_add(0x6d2b_79f5);
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    };
    let (mut falls, mut streaks, mut ruined, mut sample) = (vec![], vec![], 0, vec![100.0]);
    for run in 0..RUNS {
        let (mut equity, mut peak, mut worst, mut losing, mut longest) =
            (100.0_f64, 100.0_f64, 0.0_f64, 0_u32, 0_u32);
        for _ in 0..count {
            if next() < p {
                equity += equity * part * reward;
                losing = 0;
            } else {
                equity -= equity * part;
                losing += 1;
                longest = longest.max(losing);
            }
            peak = peak.max(equity);
            worst = worst.max((peak - equity) / peak * 100.0);
            if run == 0 {
                sample.push(equity);
            }
        }
        ruined += usize::from(worst >= limit);
        falls.push(worst);
        streaks.push(longest);
    }
    falls.sort_by(f64::total_cmp);
    streaks.sort_unstable();
    let at = RUNS * 95 / 100;
    let one = |v: f64| (v * 10.0).round() / 10.0;
    Ruin {
        percent: one(ruined as f64 * 100.0 / RUNS as f64),
        deepest: one(falls[at]),
        streak: streaks[at],
        sample,
    }
}

/// (name, hours, open now, what to know)
pub fn sessions(utc_hour: i64) -> [(&'static str, &'static str, bool, &'static str); 4] {
    let h = utc_hour;
    [
        ("Sydney", "22:00 to 07:00 UTC", !(7..22).contains(&h), "The widest spreads are around 21:00 to 22:15 UTC, when the day rolls over. Avoid tight stops then."),
        ("Tokyo", "00:00 to 09:00 UTC", h < 9, "Gold often builds a range here. Its high and low are watched later in the day."),
        ("London", "07:00 to 16:00 UTC", (7..16).contains(&h), "The first moves out of the night’s range, most often 07:00 to 10:30 UTC."),
        ("New York", "12:00 to 21:00 UTC", (12..21).contains(&h), "Gold trades most from 12:30 to 16:00 UTC, when US figures come out and London is still open."),
    ]
}

// ---- the drills ------------------------------------------------------------------

pub const MARK_ID: &str = "mark:xau-bos-hl";
pub const REPLAY_ID: &str = "replay:graduation-challenge";
pub const SCRIPT_ID: &str = "pine:strategy-lab";
pub const MARK_SHOWN: usize = 36;
pub const REPLAY_SHOWN: usize = 14;

#[derive(Debug, Clone, PartialEq)]
pub struct Graded {
    pub passed: bool,
    pub score: i64,
    pub words: String,
}

pub fn grade_mark(price: f64) -> Graded {
    const NEAR: f64 = 3.5;
    if !price.is_finite() || price <= 0.0 {
        return Graded {
            passed: false,
            score: 0,
            words: "Mark a price on the chart first.".into(),
        };
    }
    let off = (price - HIGHER_LOW).abs();
    if off <= NEAR {
        return Graded {
            passed: true,
            score: (100.0 - off / NEAR * 20.0).round().clamp(80.0, 100.0) as i64,
            words: format!("Right. Your mark at {price:.2} is within {off:.2} of the higher low that broke, {HIGHER_LOW:.2}."),
        };
    }
    Graded {
        passed: false,
        score: (70.0 - (off - NEAR) * 4.0).round().max(0.0) as i64,
        words: format!("{off:.2} away. Look for the low between the highest high ({HIGHER_HIGH:.2}) and the lower high ({LOWER_HIGH:.2}), around {HIGHER_LOW:.2}: that is where the trend broke."),
    }
}

/// A trade of the replay drill. Pretend: it never leaves its page.
#[derive(Debug, Clone, PartialEq)]
pub struct Drill {
    pub buy: bool,
    pub entry: f64,
    pub stop: f64,
    /// The stop it was opened with: what one R is, wherever the stop is moved to since.
    pub first_stop: f64,
    pub target: f64,
    pub risk: f64,
    /// How it closed and what it made, once it has.
    pub closed: Option<(&'static str, f64)>,
}

impl Drill {
    pub fn new(buy: bool, entry: f64, stop_away: f64, target_away: f64, risk: f64) -> Self {
        let two = |v: f64| (v * 100.0).round() / 100.0;
        let way = if buy { 1.0 } else { -1.0 };
        let stop = two(entry - way * stop_away);
        Self {
            buy,
            entry,
            stop,
            first_stop: stop,
            target: two(entry + way * target_away),
            risk,
            closed: None,
        }
    }

    pub fn close(&mut self, price: f64, how: &'static str) {
        if self.closed.is_none() {
            let made = if self.buy {
                price - self.entry
            } else {
                self.entry - price
            } / (self.entry - self.first_stop).abs().max(0.01);
            self.closed = Some((how, (made * 100.0).round() / 100.0));
        }
    }

    /// The next candle. One that reaches both stops at the stop: which came
    /// first is not known.
    pub fn step(&mut self, bar: &Bar) {
        if self.closed.is_some() {
            return;
        }
        if if self.buy {
            bar.low <= self.stop
        } else {
            bar.high >= self.stop
        } {
            self.close(
                self.stop,
                if self.stop == self.entry {
                    "closed level"
                } else {
                    "stopped"
                },
            );
        } else if if self.buy {
            bar.high >= self.target
        } else {
            bar.low <= self.target
        } {
            self.close(self.target, "reached its target");
        }
    }
}

fn r(v: f64) -> String {
    format!("{}{:.2}R", if v < 0.0 { "−" } else { "+" }, v.abs())
}

/// How the replay drill went, and the most that was risked on one trade.
pub fn grade_replay(all: &[Drill]) -> (Graded, f64) {
    if all.is_empty() {
        return (
            Graded {
                passed: false,
                score: 0,
                words: "Make at least one trade with a stop and a target first.".into(),
            },
            0.0,
        );
    }
    let most = all.iter().map(|t| t.risk).fold(0.0, f64::max);
    let total = (all
        .iter()
        .filter_map(|t| t.closed)
        .map(|c| c.1)
        .sum::<f64>()
        * 100.0)
        .round()
        / 100.0;
    let planned = all.iter().all(|t| {
        let risk = (t.entry - t.first_stop).abs();
        risk > 0.0 && (t.target - t.entry).abs() / risk >= 1.45
    });
    let score = 40
        + if most <= 1.0 { 30 } else { 0 }
        + if planned { 20 } else { 0 }
        + if total > 0.0 {
            10
        } else if total >= -1.0 {
            5
        } else {
            0
        };
    let passed = most <= 1.0 && planned && total >= -1.0;
    let words = if passed {
        format!(
            "Passed, {score} of 100: {} {}, {} in all, at most {}% risked.",
            all.len(),
            if all.len() == 1 { "trade" } else { "trades" },
            r(total),
            plain(most)
        )
    } else {
        format!(
            "Not yet, {score} of 100. For this drill risk at most 1% (you used {}%), aim for at least 1.5 times what you risk, and lose no more than 1R in all (you made {}).",
            plain(most),
            r(total)
        )
    };
    (
        Graded {
            passed,
            score,
            words,
        },
        most,
    )
}

pub fn drill_words(t: &Drill) -> String {
    let how = t
        .closed
        .map_or("open".into(), |(how, made)| format!("{how}, {}", r(made)));
    format!(
        "{} at {:.2}, {}% risked: {how}",
        if t.buy { "▲ Buy" } else { "▼ Sell" },
        t.entry,
        plain(t.risk)
    )
}

/// "2 h 5 min", "1 day 3 h": how long until something, from milliseconds.
pub fn until(ms: i64) -> String {
    let m = (ms / 60_000).max(1);
    match m {
        ..60 => format!("{m} min"),
        60..1440 => format!("{} h {} min", m / 60, m % 60),
        _ => format!(
            "{} {} {} h",
            m / 1440,
            if m / 1440 == 1 { "day" } else { "days" },
            m % 1440 / 60
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_never_risks_more_than_asked() {
        let s = position_size(10_000.0, 1.0, 2650.0, 2642.0, 100.0);
        assert_eq!((s.lots, s.money, s.warning), (0.12, 96.0, None));
        for m in &MARKETS {
            let s = position_size(10_000.0, 1.0, m.entry, m.stop, m.contract);
            assert!(s.money <= 100.0 + 1e-6 && s.lots > 0.0, "{}", m.symbol);
        }
        assert_eq!(position_size(50.0, 0.5, 2650.0, 2600.0, 100.0).lots, 0.0);
        for bad in [f64::NAN, 0.0, -5.0] {
            assert!(position_size(bad, 1.0, 1.0, 2.0, 1.0).warning.is_some());
        }
        assert!(position_size(1000.0, 1.0, f64::NAN, 2.0, 1.0)
            .warning
            .is_some());
    }

    #[test]
    fn a_losing_way_is_ruined_more_often() {
        let (good, bad) = (
            risk_of_ruin(55.0, 2.0, 0.5, 100.0, 10.0),
            risk_of_ruin(35.0, 1.0, 2.0, 100.0, 10.0),
        );
        assert!(good.percent < bad.percent && bad.percent > 90.0);
        assert_eq!(good.sample.len(), 101);
        assert!(expectancy(45.0, 2.0).0 > 0.3 && (expectancy(50.0, 1.0).1 - 50.0).abs() < 1e-9);
    }

    #[test]
    fn marks_and_trades_are_graded() {
        assert!(grade_mark(HIGHER_LOW).passed && grade_mark(HIGHER_LOW).score == 100);
        assert!(!grade_mark(HIGHER_LOW + 10.0).passed);
        assert_eq!(grade_mark(0.0).score, 0);
        let mut t = Drill::new(true, 100.0, 5.0, 10.0, 0.5);
        t.step(&b(0, 100.0, 120.0, 90.0, 110.0, 1.0));
        assert_eq!(
            t.closed,
            Some(("stopped", -1.0)),
            "a candle that reached both"
        );
        let mut w = Drill::new(false, 100.0, 5.0, 10.0, 0.5);
        w.stop = w.entry;
        w.step(&b(0, 99.0, 99.5, 89.0, 90.0, 1.0));
        assert_eq!(w.closed, Some(("reached its target", 2.0)));
        assert!(grade_replay(&[t.clone(), w.clone()]).0.passed);
        assert!(!grade_replay(&[Drill { risk: 2.5, ..w }]).0.passed);
        assert!(!grade_replay(&[]).0.passed);
        assert_eq!(
            drill_words(&t),
            "▲ Buy at 100.00, 0.5% risked: stopped, −1.00R"
        );
    }

    #[test]
    fn times_and_sessions() {
        assert_eq!(
            (until(90 * 60_000), until(0), until(27 * 3_600_000)),
            ("1 h 30 min".into(), "1 min".into(), "1 day 3 h".into())
        );
        assert_eq!(sessions(23).map(|s| s.2), [true, false, false, false]);
        assert_eq!(sessions(13).map(|s| s.2), [false, false, true, true]);
    }

    #[test]
    fn the_recorded_candles_are_whole() {
        for all in [&GOLD_H1[..], &GOLD_M15[..]] {
            assert!(all.windows(2).all(|w| w[0].time < w[1].time));
            assert!(all
                .iter()
                .all(|x| x.high >= x.open.max(x.close) && x.low <= x.open.min(x.close)));
        }
        assert!(GOLD_H1.len() >= MARK_SHOWN && GOLD_M15.len() > REPLAY_SHOWN);
    }
}
