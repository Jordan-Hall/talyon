//! How well does the desk read each channel? Scored against hand labels.
//!
//! data/labels/<channel>.labels.jsonl says what each message in
//! data/labels/sample/<channel>.jsonl means (see data/labels/SPEC.md). This
//! runs every message through the reader the desk uses (`parse::read`, the
//! channel's own reader first, then the generic one) and scores it per channel:
//!
//! * orders: labelled, caught, side right, market right, stop right, entries right, targets
//!   right; and false orders (read as an order, labelled not one);
//! * layers and management: labelled, caught, actions matching;
//! * the misses, with their text: the worklist for that channel's reader.
//!
//!     cargo run --bin gd-parse-score -- [data/labels] [data/audit/settings.json] [--show 15] [--channel NAME] [--history data/signals-thru-0925]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use talyon_core::signals::parse::{
    Action, Context, InContext, Intent, in_context, read, read_layer,
};
use talyon_core::signals::replay::read_messages;
use talyon_core::signals::{ChannelConfig, profiles};

fn live_config(settings: &Value, id: i64, name: &str) -> ChannelConfig {
    let profile = profiles::for_channel(id, name);
    let mut cfg = settings
        .get("signal_channels")
        .and_then(|c| c.as_array())
        .and_then(|cs| {
            cs.iter()
                .find(|c| c.get("id").and_then(|i| i.as_i64()) == Some(id))
        })
        .and_then(|c| serde_json::from_value::<ChannelConfig>(c.clone()).ok())
        .unwrap_or_else(|| profile.clone());
    if cfg.dialect.aliases.is_empty() {
        cfg.dialect.aliases = profile.dialect.aliases;
    }
    cfg
}

/// The action words the labels use.
fn action_name(a: &Action) -> Option<&'static str> {
    Some(match a {
        Action::CloseAll => "close_all",
        Action::PartialClose { .. } => "close_partial",
        Action::Breakeven | Action::BreakevenAtLimit => "breakeven",
        Action::CloseAt { .. } => "close_all",
        Action::Trail { .. } => "trail",
        Action::SetStop(_) | Action::StopToTarget(_) | Action::StopPips(_) => "set_stop",
        Action::SetTargets(_) => "set_targets",
        Action::CancelPending | Action::Cancel | Action::CancelAtCandleClose { .. } => {
            "cancel_pending"
        }
        Action::StopOnClose { .. } => "stop_on_close",
        Action::TargetHit(_) | Action::EntryMissed => return None,
    })
}

fn label_actions(l: &Value) -> BTreeSet<String> {
    l["actions"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.split(':').next().unwrap_or(s).to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.6
}

#[derive(Default)]
struct Score {
    msgs: usize,
    opens: usize,
    opens_caught: usize,
    side_ok: usize,
    symbol_ok: usize,
    stop_ok: usize,
    stop_labelled: usize,
    entry_ok: usize,
    targets_ok: usize,
    targets_labelled: usize,
    false_opens: usize,
    layers: usize,
    layers_caught: usize,
    layer_prices_ok: usize,
    false_layers: usize,
    manages: usize,
    manages_caught: usize,
    actions_all: usize,
    false_manages: usize,
    misses: Vec<String>,
}

fn pct(a: usize, b: usize) -> String {
    if b == 0 {
        "-".into()
    } else {
        format!("{:.0}%", a as f64 * 100.0 / b as f64)
    }
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "data/labels".into());
    let settings_path = args
        .get(2)
        .filter(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| "data/audit/settings.json".into());
    let show: usize = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(15);
    let only = args
        .iter()
        .position(|a| a == "--channel")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.to_lowercase());
    // A directory of whole channel exports ("<id>_<name>.jsonl"): the messages
    // between the sampled ones, read only for what they carry over.
    let history_dir = args
        .iter()
        .position(|a| a == "--history")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&settings_path)?).unwrap_or_default();
    // The market when each message was posted, from candles built from ticks:
    // shorthand ("SL 98") is read against it, as live reads it against the quote.
    // Candles from ticks first, then the older M5 history for messages from
    // before the ticks begin; comma-separated, the first file wins a minute.
    let bars_paths = args
        .iter()
        .position(|a| a == "--bars")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "data/xauusd_m1_from_ticks.csv,data/xauusd_m5.csv".into());
    let mut closes: Vec<(i64, f64)> = bars_paths
        .split(',')
        .flat_map(|p| {
            fs::read_to_string(p.trim())
                .unwrap_or_default()
                .lines()
                .skip(1)
                .filter_map(|l| {
                    let f: Vec<&str> = l.split(',').collect();
                    Some((f.get(1)?.parse().ok()?, f.get(5)?.parse().ok()?))
                })
                .collect::<Vec<(i64, f64)>>()
        })
        .collect();
    closes.sort_by_key(|c| c.0);
    closes.dedup_by_key(|c| c.0);
    let market_at = |t: i64| -> Option<f64> {
        // After the last candle there is no market to read against; the last
        // full price the channel wrote stands in for it.
        let i = closes.partition_point(|c| c.0 <= t);
        let covered = closes.last().is_some_and(|l| t <= l.0 + 3 * 3600);
        (covered && i > 0 && t - closes[i - 1].0 < 3 * 86_400).then(|| closes[i - 1].1)
    };

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".labels.jsonl"))
        .collect();
    files.sort();

    println!(
        "{:<34} {:>4} | {:>12} {:>5} {:>6} {:>5} {:>6} {:>7} {:>6} | {:>10} {:>6} {:>6} | {:>12} {:>7} {:>6}",
        "channel",
        "msgs",
        "orders",
        "side",
        "market",
        "stop",
        "entry",
        "targets",
        "false",
        "layers",
        "prices",
        "false",
        "management",
        "actions",
        "false"
    );
    let mut reports = Vec::new();
    for lf in &files {
        let stem = lf
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace(".labels.jsonl", "");
        if only
            .as_ref()
            .is_some_and(|o| !stem.to_lowercase().contains(o.as_str()))
        {
            continue;
        }
        let sample = PathBuf::from(&dir)
            .join("sample")
            .join(format!("{stem}.jsonl"));
        let Ok(raw) = fs::read_to_string(&sample) else {
            continue;
        };
        let msgs: Vec<Value> = raw
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let labels: Vec<Value> = fs::read_to_string(lf)?
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let id: i64 = stem
            .split('_')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let cfg = live_config(&settings, id, &stem);
        let mut s = Score::default();
        // Shorthand prices are read against the market; the last full price the
        // channel wrote stands in for it.
        let posted: std::collections::HashMap<i64, i64> = read_messages(&sample)
            .map(|(_, ms)| ms.into_iter().map(|m| (m.id, m.at)).collect())
            .unwrap_or_default();
        let mut reference = 4300.0;
        // "Same level" is scored as the channel's call before it, as it is traded.
        let mut last_call: Option<Intent> = None;
        // What the channel said before a message changes how it reads ("don't
        // take the next two signals"), as the desk keeps it. The sample skips
        // most messages; the channel's whole export, where given, fills in
        // the ones between.
        let sample_ids: std::collections::HashSet<i64> =
            msgs.iter().filter_map(|m| m["id"].as_i64()).collect();
        let mut history: Vec<talyon_core::signals::replay::Message> = history_dir
            .as_ref()
            .and_then(|d| fs::read_dir(d).ok())
            .and_then(|entries| {
                entries.filter_map(|e| e.ok().map(|e| e.path())).find(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with(&format!("{id}_")))
                })
            })
            .and_then(|p| read_messages(&p).ok())
            .map(|(_, ms)| {
                ms.into_iter()
                    .filter(|m| !sample_ids.contains(&m.id))
                    .collect()
            })
            .unwrap_or_default();
        history.sort_by_key(|m| m.id);
        // Every message's text and reply, for "Re enter" posted under a call:
        // it is that call again, as live finds it.
        let mut by_id: std::collections::HashMap<i64, (String, Option<i64>)> = history
            .iter()
            .map(|h| (h.id, (h.text.clone(), h.reply_to)))
            .collect();
        for m in &msgs {
            if let Some(id) = m["id"].as_i64() {
                by_id.insert(
                    id,
                    (
                        m["text"].as_str().unwrap_or("").to_string(),
                        m["reply_to"].as_i64(),
                    ),
                );
            }
        }
        let mut fed = 0;
        let mut context = Context::default();
        for (m, l) in msgs.iter().zip(labels.iter()) {
            if let Some(p) = m["id"]
                .as_i64()
                .and_then(|id| posted.get(&id))
                .and_then(|t| market_at(*t))
            {
                reference = p;
            }
            let id_here = m["id"].as_i64().unwrap_or(0);
            while fed < history.len() && history[fed].id < id_here {
                let h = &history[fed];
                fed += 1;
                let at_then = market_at(h.at).unwrap_or(reference);
                in_context(
                    cfg.id,
                    &h.text,
                    &cfg.dialect,
                    &cfg.default_symbol,
                    at_then,
                    h.at,
                    &mut context,
                );
            }
            let written = m["text"].as_str().unwrap_or("");
            let at = posted.get(&id_here).copied().unwrap_or(0);
            let (text, skipped) = match in_context(
                cfg.id,
                written,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
                at,
                &mut context,
            ) {
                InContext::Skip => (written.to_string(), true),
                InContext::ReadAs { text, .. } => (text, false),
                InContext::AsWritten => (written.to_string(), false),
            };
            let text = text.as_str();
            s.msgs += 1;
            let kind = l["kind"].as_str().unwrap_or("none");
            let layer = if skipped {
                None
            } else {
                read_layer(cfg.id, text, &cfg.dialect, reference)
            };
            let read_now = if skipped {
                Intent::None
            } else {
                read(cfg.id, text, &cfg.dialect, &cfg.default_symbol, reference)
            };
            let answered = || {
                let mut cursor = m["reply_to"].as_i64();
                for _ in 0..16 {
                    let (text, up) = by_id.get(&cursor?)?;
                    if let Intent::Open(d) =
                        read(cfg.id, text, &cfg.dialect, &cfg.default_symbol, reference)
                    {
                        return Some(Intent::Open(d));
                    }
                    cursor = *up;
                }
                None
            };
            let intent = match read_now {
                Intent::Again => answered()
                    .or_else(|| last_call.clone())
                    .unwrap_or(Intent::None),
                Intent::AgainAt(p) => match &last_call {
                    Some(Intent::Open(d)) => {
                        Intent::Open(talyon_core::signals::parse::at_price(d, p))
                    }
                    _ => Intent::None,
                },
                other => other,
            };
            if matches!(intent, Intent::Open(_)) {
                last_call = Some(intent.clone());
            }
            let got = if layer.is_some() {
                "layer"
            } else {
                match &intent {
                    Intent::Open(_) => "open",
                    Intent::Manage(a) if a.iter().any(|x| action_name(x).is_some()) => "manage",
                    _ => "none",
                }
            };
            // Live, a layer is acted on before anything else in the message, so
            // an order or an instruction read as a layer is lost.
            if got == "layer" && kind != "layer" {
                s.false_layers += 1;
            }
            let mut miss = |why: &str| {
                s.misses.push(format!(
                    "#{} [{kind}->{got}] {why} | {}",
                    m["id"],
                    text.replace('\n', " / ")
                        .chars()
                        .take(110)
                        .collect::<String>()
                ))
            };
            match kind {
                "open" => {
                    s.opens += 1;
                    if let Intent::Open(d) = &intent {
                        s.opens_caught += 1;
                        let side_ok = d.side.map(|x| format!("{x:?}").to_lowercase())
                            == l["side"].as_str().map(|x| x.to_string());
                        s.side_ok += side_ok as usize;
                        let mut wrong = Vec::new();
                        if !side_ok {
                            wrong.push("side");
                        }
                        if let Some(stop) = l["stop"].as_f64() {
                            s.stop_labelled += 1;
                            if d.hard_stop.or(d.stop).is_some_and(|x| close(x, stop))
                                || d.stop.is_some_and(|x| close(x, stop))
                            {
                                s.stop_ok += 1;
                            } else {
                                wrong.push("stop");
                            }
                        }
                        // The market, read from the message: a label without one is the channel's own.
                        let want_symbol =
                            l["symbol"].as_str().unwrap_or(cfg.default_symbol.as_str());
                        let read_symbol = if d.symbol.is_empty() {
                            cfg.default_symbol.as_str()
                        } else {
                            d.symbol.as_str()
                        };
                        if read_symbol.eq_ignore_ascii_case(want_symbol) {
                            s.symbol_ok += 1
                        } else {
                            wrong.push("symbol")
                        }
                        let entries: Vec<f64> = l["entries"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                            .unwrap_or_default();
                        let entry_ok = entries.is_empty() && d.entries.is_empty()
                            || l["entry_kind"].as_str() == Some("market")
                            || entries
                                .iter()
                                .any(|e| d.entries.iter().any(|x| close(*x, *e)));
                        if entry_ok {
                            s.entry_ok += 1
                        } else {
                            wrong.push("entry")
                        }
                        let targets: Vec<f64> = l["targets"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                            .unwrap_or_default();
                        if !targets.is_empty() {
                            s.targets_labelled += 1;
                            if targets
                                .first()
                                .is_some_and(|t| d.targets.first().is_some_and(|x| close(*x, *t)))
                            {
                                s.targets_ok += 1;
                            } else {
                                wrong.push("targets");
                            }
                        }
                        if !wrong.is_empty() {
                            miss(&format!("read wrong: {}", wrong.join(",")));
                        }
                    } else {
                        miss("order missed");
                    }
                }
                "layer" => {
                    s.layers += 1;
                    match &layer {
                        Some((read, _)) => {
                            s.layers_caught += 1;
                            // A layer's prices, where the label gives them; a
                            // bare "relayer" is labelled with none.
                            let want: Vec<f64> = l["entries"]
                                .as_array()
                                .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                                .unwrap_or_default();
                            if want.iter().all(|w| read.iter().any(|r| close(*r, *w))) {
                                s.layer_prices_ok += 1;
                            } else {
                                miss(&format!("layer read wrong: wanted {want:?}, read {read:?}"));
                            }
                        }
                        None => miss("layer missed"),
                    }
                }
                "manage" => {
                    s.manages += 1;
                    let want = label_actions(l);
                    let have: BTreeSet<String> = match &intent {
                        Intent::Manage(a) => {
                            a.iter().filter_map(action_name).map(String::from).collect()
                        }
                        _ => BTreeSet::new(),
                    };
                    if !have.is_empty() {
                        s.manages_caught += 1;
                        if want.is_subset(&have) {
                            s.actions_all += 1
                        } else {
                            miss(&format!("actions: wanted {want:?}, read {have:?}"));
                        }
                    } else {
                        miss(&format!("instruction missed: {want:?}"));
                    }
                }
                _ if got == "layer" => miss("false layer"),
                _ => {
                    // A reported target or stop pulls the trade's unfilled
                    // layers; that is deliberate, not a misread instruction.
                    let only_cleanup = matches!(&intent, Intent::Manage(a)
                        if a.iter().all(|x| matches!(x, Action::CancelPending | Action::TargetHit(_) | Action::EntryMissed)));
                    if got == "open" {
                        s.false_opens += 1;
                        miss("false order");
                    } else if got == "manage" && !only_cleanup {
                        s.false_manages += 1;
                        let read: BTreeSet<&str> = match &intent {
                            Intent::Manage(a) => a.iter().filter_map(action_name).collect(),
                            _ => BTreeSet::new(),
                        };
                        miss(&format!("false instruction: {read:?}"));
                    }
                }
            }
            if let Some(p) = text
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter_map(|w| w.parse::<f64>().ok())
                .find(|p| (1000.0..10000.0).contains(p))
            {
                reference = p;
            }
        }
        println!(
            "{:<34} {:>4} | {:>4}/{:<4} {:>3} {:>5} {:>6} {:>5} {:>6} {:>7} {:>6} | {:>4}/{:<5} {:>6} {:>6} | {:>4}/{:<4} {:>3} {:>7} {:>6}",
            stem.chars().take(34).collect::<String>(),
            s.msgs,
            s.opens_caught,
            s.opens,
            pct(s.opens_caught, s.opens),
            pct(s.side_ok, s.opens_caught),
            pct(s.symbol_ok, s.opens_caught),
            pct(s.stop_ok, s.stop_labelled),
            pct(s.entry_ok, s.opens_caught),
            pct(s.targets_ok, s.targets_labelled),
            s.false_opens,
            s.layers_caught,
            s.layers,
            pct(s.layer_prices_ok, s.layers_caught),
            s.false_layers,
            s.manages_caught,
            s.manages,
            pct(s.manages_caught, s.manages),
            pct(s.actions_all, s.manages_caught),
            s.false_manages,
        );
        reports.push((stem, s.misses));
    }
    println!("\nThe misses, per channel (first {show}):");
    for (stem, misses) in reports {
        println!("\n== {stem} ({} misses)", misses.len());
        for m in misses.iter().take(show) {
            println!("  {m}");
        }
    }
    Ok(())
}
