use crate::Bar;
use serde::{Deserialize, Serialize};

pub struct VwapOut {
    pub mid: Vec<f64>,
    pub upper: Vec<f64>,
    pub lower: Vec<f64>,
}

fn period_key(ts: i64, weekly: bool) -> i64 {
    let day = ts.div_euclid(86_400);
    if weekly { (day + 3).div_euclid(7) } else { day }
}

pub fn session_vwap(bars: &[Bar], weekly: bool, band_mult: f64) -> VwapOut {
    let n = bars.len();
    let mut mid = vec![f64::NAN; n];
    let mut upper = vec![f64::NAN; n];
    let mut lower = vec![f64::NAN; n];
    let mut cur_key = i64::MIN;
    let (mut cum_pv, mut cum_v, mut cum_pv2) = (0.0, 0.0, 0.0);

    for (i, b) in bars.iter().enumerate() {
        let k = period_key(b.time, weekly);
        if k != cur_key {
            cur_key = k;
            cum_pv = 0.0;
            cum_v = 0.0;
            cum_pv2 = 0.0;
        }
        let tp = (b.high + b.low + b.close) / 3.0;
        let vol = if b.volume > 0.0 { b.volume } else { 1.0 };
        cum_pv += tp * vol;
        cum_pv2 += tp * tp * vol;
        cum_v += vol;
        let m = cum_pv / cum_v;
        let var = (cum_pv2 / cum_v - m * m).max(0.0);
        let sd = var.sqrt();
        mid[i] = m;
        upper[i] = m + band_mult * sd;
        lower[i] = m - band_mult * sd;
    }
    VwapOut { mid, upper, lower }
}

pub fn anchored_vwap(bars: &[Bar], anchor_time: i64) -> Vec<f64> {
    let n = bars.len();
    let mut out = vec![f64::NAN; n];
    let (mut cum_pv, mut cum_v) = (0.0, 0.0);
    for (i, b) in bars.iter().enumerate() {
        if b.time < anchor_time {
            continue;
        }
        let tp = (b.high + b.low + b.close) / 3.0;
        let vol = if b.volume > 0.0 { b.volume } else { 1.0 };
        cum_pv += tp * vol;
        cum_v += vol;
        out[i] = cum_pv / cum_v;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PivotMode {
    Classic,
    Fibonacci,
    Camarilla,
}

pub struct PivotOut {
    pub p: Vec<f64>,
    pub r1: Vec<f64>,
    pub r2: Vec<f64>,
    pub s1: Vec<f64>,
    pub s2: Vec<f64>,
}

pub fn pivots(bars: &[Bar], mode: PivotMode, weekly: bool) -> PivotOut {
    let n = bars.len();
    let mut p = vec![f64::NAN; n];
    let mut r1 = vec![f64::NAN; n];
    let mut r2 = vec![f64::NAN; n];
    let mut s1 = vec![f64::NAN; n];
    let mut s2 = vec![f64::NAN; n];
    let mut cur_key = i64::MIN;
    let (mut prev_h, mut prev_l, mut prev_c) = (f64::NAN, f64::NAN, f64::NAN);
    let (mut acc_h, mut acc_l, mut acc_c) = (f64::NEG_INFINITY, f64::INFINITY, f64::NAN);

    for (i, b) in bars.iter().enumerate() {
        let k = period_key(b.time, weekly);
        if k != cur_key {
            if cur_key != i64::MIN {
                prev_h = acc_h;
                prev_l = acc_l;
                prev_c = acc_c;
            }
            cur_key = k;
            acc_h = b.high;
            acc_l = b.low;
            acc_c = b.close;
        } else {
            acc_h = acc_h.max(b.high);
            acc_l = acc_l.min(b.low);
            acc_c = b.close;
        }
        if prev_h.is_finite() {
            let pp = (prev_h + prev_l + prev_c) / 3.0;
            let rng = prev_h - prev_l;
            p[i] = pp;
            match mode {
                PivotMode::Classic => {
                    r1[i] = 2.0 * pp - prev_l;
                    s1[i] = 2.0 * pp - prev_h;
                    r2[i] = pp + rng;
                    s2[i] = pp - rng;
                }
                PivotMode::Fibonacci => {
                    r1[i] = pp + 0.382 * rng;
                    r2[i] = pp + 0.618 * rng;
                    s1[i] = pp - 0.382 * rng;
                    s2[i] = pp - 0.618 * rng;
                }
                PivotMode::Camarilla => {
                    r1[i] = prev_c + rng * 1.1 / 12.0;
                    r2[i] = prev_c + rng * 1.1 / 6.0;
                    s1[i] = prev_c - rng * 1.1 / 12.0;
                    s2[i] = prev_c - rng * 1.1 / 6.0;
                }
            }
        }
    }
    PivotOut { p, r1, r2, s1, s2 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionBox {
    pub name: String,
    pub start_time: i64,
    pub end_time: i64,
    pub high: f64,
    pub low: f64,
    pub open: f64,
}

fn killzone_of_utc_hour(hour: i64) -> Option<&'static str> {
    match hour {
        0..=5 => Some("Asian"),
        7..=10 => Some("London"),
        12..=15 => Some("NY AM"),
        17..=19 => Some("NY PM"),
        _ => None,
    }
}

/// Detect Asian, London, NY AM, and NY PM Killzone high/low/open boxes in UTC.
pub fn killzones(bars: &[Bar]) -> Vec<SessionBox> {
    let mut boxes: Vec<SessionBox> = Vec::new();
    let mut active: Option<(i64, &'static str, SessionBox)> = None;
    for b in bars {
        let day = b.time.div_euclid(86_400);
        let hour = b.time.rem_euclid(86_400) / 3600;
        let kz = killzone_of_utc_hour(hour);
        match (&mut active, kz) {
            (Some((d, name, bx)), Some(cur)) if *d == day && *name == cur => {
                bx.end_time = b.time;
                bx.high = bx.high.max(b.high);
                bx.low = bx.low.min(b.low);
            }
            (slot, Some(cur)) => {
                if let Some((_, _, finished)) = slot.take() {
                    boxes.push(finished);
                }
                *slot = Some((
                    day,
                    cur,
                    SessionBox {
                        name: cur.into(),
                        start_time: b.time,
                        end_time: b.time,
                        high: b.high,
                        low: b.low,
                        open: b.open,
                    },
                ));
            }
            (slot, None) => {
                if let Some((_, _, finished)) = slot.take() {
                    boxes.push(finished);
                }
            }
        }
    }
    if let Some((_, _, finished)) = active {
        boxes.push(finished);
    }
    boxes
}
