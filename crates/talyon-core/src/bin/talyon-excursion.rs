//! How far did each call run before its stop? The "+40 pips" count, checked.
//!
//! Channels count a call as a win once it has run some pips their way, and
//! their members take profit on the way. This measures that on broker ticks
//! for every call, including the channels that never write a stop: there the
//! stop is the channel's own rule (100-120 pips). For each call it records the
//! furthest price ran in its favour before the stop was hit, and whether +20
//! and +40 pips came first. It also scores the simplest way to trade that
//! count: bank at +40, or take the stop.
//!
//!     cargo run --release --bin gd-excursion -- data/signals-full data/xauusd_ticks.csv,data/xauusd_ticks_sep18_now.csv [--list NAME] [--weekly]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use talyon_core::model::SymbolSpec;
use talyon_core::signals::parse::{Intent, read};
use talyon_core::signals::replay::{Quote, Series, Ticks, read_messages, read_tick_files};
use talyon_core::signals::{plan, profiles};

const FILL_WITHIN_S: i64 = 4 * 3600;
const FOLLOW_FOR_S: i64 = 3 * 86_400;
const BANK_AT: f64 = 40.0;

/// The whole basket: every layer the call gives, at equal size, each filling
/// when price reaches it. Several channels count a win once the basket as a
/// whole is 40 pips up, which comes sooner once a relayer has filled.
#[derive(Default)]
struct Basket {
    legs: usize,
    /// Furthest the basket's total ran in its favour before the stop, pips.
    best: f64,
    /// The basket's total when its stop was hit, over every leg that filled.
    at_stop: f64,
    stopped: bool,
    last: f64,
}

impl Basket {
    fn bank_at(&self, level: f64) -> f64 {
        if self.best >= level {
            level
        } else if self.stopped {
            self.at_stop
        } else {
            self.last
        }
    }
}

struct Call {
    basket: Basket,
    at: i64,
    stated_stop: bool,
    stop_pips: f64,
    /// Furthest in favour before the stop, in pips.
    best: f64,
    reached_20: bool,
    reached_40: bool,
    stopped: bool,
    /// Where the call stood when the window closed, if it was never stopped.
    last: f64,
}

impl Call {
    /// Bank at +40 if it gets there first, else take the stop, else what it
    /// was worth when we stopped following it.
    fn bank_40(&self) -> f64 {
        self.bank_at(BANK_AT)
    }

    /// The same at any level: `best` is measured before the stop, so reaching
    /// it means it came first.
    fn bank_at(&self, level: f64) -> f64 {
        if self.best >= level {
            level
        } else if self.stopped {
            -self.stop_pips
        } else {
            self.last
        }
    }
}

/// `--symbol NAME` (default XAUUSD): the market the tick file holds. Gold
/// keeps the spec it always had; any other market's comes from its name.
fn research_spec(args: &[String]) -> (String, SymbolSpec) {
    let symbol = args
        .iter()
        .position(|a| a == "--symbol")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "XAUUSD".into());
    if symbol == "XAUUSD" {
        return (
            symbol,
            SymbolSpec {
                reference_price: 4300.0,
                ..SymbolSpec::xauusd()
            },
        );
    }
    let spec = talyon_core::rules::broker_terms::spec_for(&symbol, 0.0).unwrap_or_else(|| {
        eprintln!("{symbol}: no contract terms known for this market");
        std::process::exit(2)
    });
    (symbol, spec)
}
fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| "data/signals-full".into());
    let tick_path = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "data/xauusd_ticks.csv".into());
    let list = args
        .iter()
        .position(|a| a == "--list")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.to_lowercase());
    let weekly = args.iter().any(|a| a == "--weekly");
    let (symbol, spec) = research_spec(&args);
    let pip = spec.pip_size();

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    let channels: Vec<_> = files
        .iter()
        .filter_map(|f| read_messages(f).ok().map(|m| (f.clone(), m)))
        .collect();
    let first_msg = channels
        .iter()
        .filter_map(|(_, (_, m))| m.first().map(|m| m.at))
        .min()
        .unwrap_or(0);
    let raw = read_tick_files(&tick_path, spec.point, (first_msg - 86_400) * 1000)?;
    let ticks = Ticks {
        ticks: &raw,
        point: spec.point,
    };
    let last_tick = raw.last().map(|t| t.ms / 1000).unwrap_or(0);

    println!(
        "{:<30} {:>5} {:>6} {:>7} {:>8} {:>8} {:>9} {:>7} {:>6} {:>10}",
        "channel",
        "calls",
        "filled",
        "own SL",
        "+20 1st",
        "+40 1st",
        "SL 1st",
        "med run",
        "stop",
        "bank+40"
    );
    for (f, (name, msgs)) in &channels {
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let mut cfg = profiles::for_channel(id, name);
        cfg.symbols = vec![symbol.clone()];
        cfg.default_symbol = symbol.clone();
        let listing = list
            .as_ref()
            .is_some_and(|l| name.to_lowercase().contains(l.as_str()));
        let (mut calls, mut unfilled) = (0usize, 0usize);
        let mut done: Vec<Call> = Vec::new();
        for m in msgs.iter().filter(|m| m.at + FOLLOW_FOR_S <= last_tick) {
            let start = ticks.seek(m.at);
            if start >= ticks.count() {
                continue;
            }
            let reference = ticks.at(start).mid();
            let Intent::Open(draft) = read(
                cfg.id,
                &m.text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
            ) else {
                continue;
            };
            let Ok(p) = plan(&draft, &cfg, &spec, 100_000.0, reference, true) else {
                continue;
            };
            calls += 1;
            let side = p.side;
            let sign = side.sign();
            let nearest = p.legs.iter().map(|l| l.entry).filter(|e| *e > 0.0).fold(
                None,
                |acc: Option<f64>, e| {
                    Some(acc.map_or(e, |a| if (e - a) * sign > 0.0 { e } else { a }))
                },
            );
            let at_market = p.legs.iter().any(|l| l.entry <= 0.0);
            let mut i = start;
            let entry = loop {
                if i >= ticks.count() || ticks.at(i).time() - m.at > FILL_WITHIN_S {
                    break None;
                }
                let q = ticks.at(i);
                if at_market {
                    break Some(q.entry_last(side));
                }
                if let Some(e) = nearest {
                    if (e - q.entry_best(side)) * sign >= 0.0 {
                        break Some(e);
                    }
                }
                i += 1;
            };
            let Some(entry) = entry else {
                unfilled += 1;
                continue;
            };
            let basket = {
                let entries: Vec<f64> = p.legs.iter().map(|l| l.entry).collect();
                let mut filled: Vec<f64> = Vec::new();
                let mut waiting: Vec<f64> = entries.iter().copied().filter(|e| *e > 0.0).collect();
                if entries.iter().any(|e| *e <= 0.0) {
                    filled.push(ticks.at(start).entry_last(side));
                }
                let mut b = Basket::default();
                let mut k = start;
                while k < ticks.count() {
                    let q = ticks.at(k);
                    if q.time() - m.at > FOLLOW_FOR_S {
                        break;
                    }
                    if q.time() - m.at <= FILL_WITHIN_S {
                        waiting.retain(|e| {
                            let hit = (*e - q.entry_best(side)) * sign >= 0.0;
                            if hit {
                                filled.push(*e);
                            }
                            !hit
                        });
                    }
                    if !filled.is_empty() {
                        let px = q.exit_last(side);
                        let total: f64 = filled.iter().map(|e| (px - e) * sign / pip).sum();
                        b.last = total;
                        if (px - p.stop) * sign <= 0.0 {
                            b.stopped = true;
                            b.at_stop = filled.iter().map(|e| (p.stop - e) * sign / pip).sum();
                            break;
                        }
                        b.best = b.best.max(total);
                    }
                    k += 1;
                }
                b.legs = filled.len();
                b
            };
            let mut call = Call {
                basket,
                at: m.at,
                stated_stop: !p.stop_assumed,
                stop_pips: (entry - p.stop) * sign / pip,
                best: 0.0,
                reached_20: false,
                reached_40: false,
                stopped: false,
                last: 0.0,
            };
            while i < ticks.count() {
                let q = ticks.at(i);
                if q.time() - m.at > FOLLOW_FOR_S {
                    break;
                }
                let px = q.exit_last(side);
                let run = (px - entry) * sign / pip;
                call.last = run;
                if (px - p.stop) * sign <= 0.0 {
                    call.stopped = true;
                    break;
                }
                call.best = call.best.max(run);
                call.reached_20 |= run >= 20.0;
                call.reached_40 |= run >= BANK_AT;
                i += 1;
            }
            if listing {
                let text = m.text.replace('\n', " / ");
                println!(
                    "  {} UTC  #{:<5} {:?} entry {:.2} stop {:>4.0}p ({})  ran {:>5.0}p before {}  +40 first: {}  | {}",
                    utc(m.at),
                    m.id,
                    side,
                    entry,
                    call.stop_pips,
                    if call.stated_stop { "theirs" } else { "rule" },
                    call.best,
                    if call.stopped {
                        "the STOP"
                    } else {
                        "3 days passed"
                    },
                    if call.reached_40 { "YES" } else { "no" },
                    text.chars().take(80).collect::<String>()
                );
            }
            done.push(call);
        }
        let n = done.len();
        let pct = |k: usize| {
            if n > 0 {
                format!("{:.0}%", k as f64 * 100.0 / n as f64)
            } else {
                "-".into()
            }
        };
        let mut runs: Vec<f64> = done.iter().map(|c| c.best).collect();
        runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = runs.get(n / 2).copied().unwrap_or(0.0);
        let stop = if n > 0 {
            done.iter().map(|c| c.stop_pips).sum::<f64>() / n as f64
        } else {
            0.0
        };
        let bank: f64 = done.iter().map(Call::bank_40).sum();
        let sl_first = done.iter().filter(|c| c.stopped && !c.reached_20).count();
        println!(
            "{:<30} {:>5} {:>6} {:>7} {:>8} {:>8} {:>9} {:>7.0} {:>6.0} {:>10}",
            name.chars().take(30).collect::<String>(),
            calls,
            n,
            pct(done.iter().filter(|c| c.stated_stop).count()),
            pct(done.iter().filter(|c| c.reached_20).count()),
            pct(done.iter().filter(|c| c.reached_40).count()),
            pct(sl_first),
            median,
            stop,
            if n > 0 {
                format!("{bank:.0} ({:+.1}/call)", bank / n as f64)
            } else {
                "-".into()
            }
        );
        let _ = unfilled;
        if n > 0 {
            let at = |l: f64| done.iter().map(|c| c.bank_at(l)).sum::<f64>() / n as f64;
            let filled_baskets: Vec<&Basket> = done
                .iter()
                .map(|c| &c.basket)
                .filter(|b| b.legs > 0)
                .collect();
            let nb = filled_baskets.len().max(1) as f64;
            let reached = filled_baskets.iter().filter(|b| b.best >= 40.0).count();
            let layered = filled_baskets.iter().filter(|b| b.legs > 1).count();
            let bank_b = |l: f64| filled_baskets.iter().map(|b| b.bank_at(l)).sum::<f64>() / nb;
            println!(
                "      basket view: {} of {} baskets reached +40 total before the stop ({:.0}%), {} filled a relayer; bank basket at +40 {:+.1}  +60 {:+.1}  +100 {:+.1} per call",
                reached,
                filled_baskets.len(),
                reached as f64 * 100.0 / nb,
                layered,
                bank_b(40.0),
                bank_b(60.0),
                bank_b(100.0)
            );
            println!(
                "      per call, bank at +20 {:+.1}  +30 {:+.1}  +40 {:+.1}  +60 {:+.1}  +100 {:+.1}  (pips, before spread)",
                at(20.0),
                at(30.0),
                at(40.0),
                at(60.0),
                at(100.0)
            );
            // What the channel said about its results, against what happened.
            let (mut claimed_pips, mut win_posts, mut loss_posts) = (0.0, 0usize, 0usize);
            for m in msgs
                .iter()
                .filter(|m| m.at + FOLLOW_FOR_S <= last_tick && m.at >= done[0].at)
            {
                let lower = m.text.to_lowercase();
                if matches!(
                    read(cfg.id, &m.text, &cfg.dialect, &cfg.default_symbol, 4300.0),
                    Intent::Open(_)
                ) || lower.contains('?')
                {
                    continue;
                }
                let words: Vec<&str> = lower
                    .split(|c: char| c.is_whitespace() || c == '+')
                    .filter(|w| !w.is_empty())
                    .collect();
                for (k, w) in words.iter().enumerate() {
                    let num = w
                        .trim_end_matches(|c: char| !c.is_ascii_digit())
                        .trim_start_matches(|c: char| !c.is_ascii_digit());
                    let glued = w.ends_with("pips") || w.ends_with("pip");
                    let next_is_pips = words.get(k + 1).is_some_and(|n| n.starts_with("pip"));
                    if (glued || next_is_pips) && !num.is_empty() {
                        if let Ok(v) = num.parse::<f64>() {
                            if v > 0.0 && v <= 5000.0 {
                                claimed_pips += v;
                            }
                        }
                    }
                }
                if [
                    "tp1", "tp2", "tp3", "tp4", "tp5", "tp 1", "target", "smashed", "✅",
                ]
                .iter()
                .any(|w| lower.contains(w))
                {
                    win_posts += 1;
                }
                if [
                    "sl hit",
                    "stopped out",
                    "stop hit",
                    "hit sl",
                    "hit our sl",
                    "hit my sl",
                    "took a loss",
                    "small loss",
                    "loss today",
                ]
                .iter()
                .any(|w| lower.contains(w))
                {
                    loss_posts += 1;
                }
            }
            let stops = done.iter().filter(|c| c.stopped).count();
            let verified: f64 = done.iter().map(Call::bank_40).sum();
            println!(
                "      claims: {claimed_pips:.0} pips mentioned in results posts, {win_posts} target/win posts, {loss_posts} loss posts"
            );
            println!(
                "      checked: held with no profit taken, {stops} of {n} calls came back to their stop; banking +40 would have made {verified:.0} pips"
            );
        }
        if weekly && n > 0 {
            let mut weeks: BTreeMap<i64, (usize, usize, f64)> = BTreeMap::new();
            for c in &done {
                let w = weeks.entry(c.at.div_euclid(7 * 86_400)).or_default();
                w.0 += 1;
                w.1 += usize::from(c.reached_40);
                w.2 += c.bank_40();
            }
            for (w, (k, hit, pips)) in weeks {
                println!(
                    "      week of {}  {:>3} calls  +40 first {:>3}  bank+40 {:>6.0} pips",
                    &utc(w * 7 * 86_400)[..10],
                    k,
                    hit,
                    pips
                );
            }
        }
    }
    println!("\nown SL: calls that wrote their own stop; the rest use the channel's rule stop.");
    println!(
        "+20 1st / +40 1st: the call ran that far its way before its stop. SL 1st: stopped before even +20."
    );
    println!(
        "med run: median furthest run before the stop, pips. stop: average stop distance, pips."
    );
    println!(
        "bank+40: pips from banking at +40 when it got there, else taking the stop, before spread."
    );
    Ok(())
}

fn utc(t: i64) -> String {
    let (days, secs) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}
