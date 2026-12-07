//! Each channel's calls, counted the channel's way, one JSON line per call.
//!
//! Channels post daily results (signals sent, winners, stops, pips gained).
//! To check that we read their calls and
//! management the way they mean them, every call is walked tick by tick from
//! the tick it was posted, from the channel's own entry, and recorded the way a
//! channel counts: did TP1 or the stop come first, how far its targets got
//! before the stop, the pips to the furthest target reached, the peak before
//! the stop, and the pips where the channel said to close. Beside that, what
//! our desk made of the same call with the settings it runs. tools/claims_check.py
//! sets these against the channels' own daily posts.
//!
//!     cargo run --release --bin gd-claims -- data/signals-full data/xauusd_ticks.csv,... data/audit/settings.json > calls.jsonl

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use talyon_core::model::SymbolSpec;
use talyon_core::signals::parse::{Action, Intent, read};
use talyon_core::signals::replay::{
    Quote, Series, Ticks, read_messages, read_tick_files, replay_on,
};
use talyon_core::signals::{ChannelConfig, plan, profiles};

/// How long an entry may rest before the call is counted as never filled.
const FILL_WITHIN_S: i64 = 4 * 3600;
/// How long a filled call is followed, as a channel follows its day's calls.
const FOLLOW_FOR_S: i64 = 24 * 3600;

fn live_config(settings: &Value, id: i64, name: &str, symbol: &str) -> ChannelConfig {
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
    cfg.symbols = vec![symbol.into()];
    cfg.default_symbol = symbol.into();
    cfg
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
    let settings: Value = serde_json::from_str(
        &fs::read_to_string(
            args.get(3)
                .cloned()
                .unwrap_or_else(|| "data/audit/settings.json".into()),
        )
        .unwrap_or_default(),
    )
    .unwrap_or_default();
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
    let (first_tick, last_tick) = (
        raw.first().map(|t| t.ms / 1000).unwrap_or(0),
        raw.last().map(|t| t.ms / 1000).unwrap_or(0),
    );

    for (f, (name, msgs)) in &channels {
        let id: i64 = f
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.split('_').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let cfg = live_config(&settings, id, name, &symbol);
        // What our desk made of each call, with the settings it runs.
        let desk: HashMap<i64, (f64, usize)> = replay_on(msgs, &ticks, &cfg, &spec)
            .into_iter()
            .fold(HashMap::new(), |mut m, t| {
                let e = m.entry(t.message_id).or_insert((0.0, 0));
                e.0 += t.pips;
                e.1 += 1;
                m
            });
        for (k, m) in msgs.iter().enumerate() {
            if m.at < first_tick || m.at > last_tick {
                continue;
            }
            let start = ticks.seek(m.at);
            if start >= ticks.count() {
                continue;
            }
            let reference = if start > 0 {
                ticks.at(start - 1).mid()
            } else {
                ticks.at(start).mid()
            };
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
            let side = p.side;
            let sign = side.sign();
            // The channel counts from the best of its entries that filled.
            let prices: Vec<f64> = p
                .legs
                .iter()
                .map(|l| l.entry)
                .filter(|e| *e > 0.0)
                .collect();
            let at_market = p.legs.iter().any(|l| l.entry <= 0.0) || prices.is_empty();
            let nearest = prices.iter().copied().fold(None, |acc: Option<f64>, e| {
                Some(acc.map_or(e, |a| if (e - a) * sign > 0.0 { e } else { a }))
            });
            let mut i = start;
            let fill = loop {
                if i >= ticks.count() {
                    break None;
                }
                let q = ticks.at(i);
                if q.time() - m.at > FILL_WITHIN_S {
                    break None;
                }
                if at_market {
                    break Some((q.entry_last(side), q.time()));
                }
                if let Some(e) = nearest {
                    if (e - q.entry_best(side)) * sign >= 0.0 {
                        break Some((e, q.time()));
                    }
                }
                i += 1;
            };
            // What the channel said to do with this call, before its next call
            // (a reply names the call it means): stop moves, and the close.
            let mut orders: Vec<(i64, Action)> = Vec::new();
            let mut close_at: Option<i64> = None;
            for later in &msgs[k + 1..] {
                if later.at - m.at > FOLLOW_FOR_S {
                    break;
                }
                let later_ref = ticks.at(ticks.seek(later.at).min(ticks.count() - 1)).mid();
                match read(
                    cfg.id,
                    &later.text,
                    &cfg.dialect,
                    &cfg.default_symbol,
                    later_ref,
                ) {
                    Intent::Open(_) if later.reply_to != Some(m.id) => break,
                    Intent::Manage(a) if later.reply_to.is_none_or(|r| r == m.id) => {
                        // A partial leaves the rest running; only a full close ends the call.
                        let close = a.contains(&Action::CloseAll);
                        orders.extend(
                            a.into_iter()
                                .filter(|x| {
                                    matches!(
                                        x,
                                        Action::Breakeven
                                            | Action::BreakevenAtLimit
                                            | Action::SetStop(_)
                                    )
                                })
                                .map(|x| (later.at, x)),
                        );
                        if close {
                            close_at = Some(later.at);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let mut row = json!({
                "channel": name, "channel_id": id, "id": m.id, "at": m.at, "side": format!("{side:?}").to_lowercase(),
                "entries": prices, "stop": p.stop, "stop_stated": !p.stop_assumed, "targets": p.targets,
                "targets_stated": !draft.targets.is_empty(),
                "desk_pips": desk.get(&m.id).map(|d| d.0), "desk_trades": desk.get(&m.id).map(|d| d.1).unwrap_or(0),
            });
            let Some((entry, filled_at)) = fill else {
                row["filled"] = json!(false);
                println!("{row}");
                continue;
            };
            let sl_pips = (entry - p.stop) * sign / pip;
            let mut stop = p.stop;
            let mut next_order = 0;
            let (mut reached, mut first, mut peak, mut at_close, mut stopped_at) =
                (0usize, "none", 0.0f64, None, None);
            // Every layer of the call, and whether price reached it: channels
            // add up the pips of each layer ("pips on worst entries").
            let layers: Vec<f64> = if prices.is_empty() {
                vec![entry]
            } else {
                prices.clone()
            };
            let mut layer_filled: Vec<bool> = layers
                .iter()
                .map(|e| (*e - entry).abs() < 1e-9 || at_market && layers.len() == 1)
                .collect();
            let mut best_px = entry;
            while i < ticks.count() {
                let q = ticks.at(i);
                if q.time() - filled_at > FOLLOW_FOR_S {
                    break;
                }
                let px = q.exit_last(side);
                let now = (px - entry) * sign / pip;
                while next_order < orders.len() && q.time() >= orders[next_order].0 {
                    match orders[next_order].1 {
                        Action::Breakeven => stop = entry,
                        Action::BreakevenAtLimit => {
                            let limit = talyon_core::signals::store::far_limit(side, p.zone)
                                .unwrap_or(entry);
                            if (limit - stop) * sign > 0.0 && (limit - px) * sign < 0.0 {
                                stop = limit;
                            }
                        }
                        Action::SetStop(s) if (s - px) * sign < 0.0 => stop = s,
                        _ => {}
                    }
                    next_order += 1;
                }
                // Closed as the channel said: the call ends here.
                if close_at.is_some_and(|c| q.time() >= c) {
                    // "Overall profit": the channels close across the layers that filled.
                    let filled: Vec<f64> = layers
                        .iter()
                        .zip(&layer_filled)
                        .filter(|(_, f)| **f)
                        .map(|(e, _)| *e)
                        .collect();
                    let avg = if filled.is_empty() {
                        entry
                    } else {
                        filled.iter().sum::<f64>() / filled.len() as f64
                    };
                    at_close = Some((px - avg) * sign / pip);
                    if reached == 0 {
                        first = "closed";
                    }
                    break;
                }
                if (px - stop) * sign <= 0.0 {
                    if reached == 0 {
                        first = if stop == p.stop { "sl" } else { "moved_stop" };
                    }
                    stopped_at = Some(q.time());
                    at_close =
                        at_close.or(Some((stop - entry) * sign / pip).filter(|_| stop != p.stop));
                    break;
                }
                peak = peak.max(now);
                if (px - best_px) * sign > 0.0 {
                    best_px = px;
                }
                let fill_px = q.entry_best(side);
                for (k, e) in layers.iter().enumerate() {
                    if !layer_filled[k] && (*e - fill_px) * sign >= 0.0 {
                        layer_filled[k] = true;
                    }
                }
                while reached < p.targets.len() && (px - p.targets[reached]) * sign >= 0.0 {
                    if reached == 0 {
                        first = "tp1";
                    }
                    reached += 1;
                }
                i += 1;
            }
            let tp_pips = reached
                .checked_sub(1)
                .map(|r| (p.targets[r] - entry) * sign / pip);
            row["filled"] = json!(true);
            row["entry"] = json!(entry);
            row["filled_at"] = json!(filled_at);
            row["first"] = json!(first);
            row["tps_reached"] = json!(reached);
            row["tp_pips"] = json!(tp_pips);
            row["sl_pips"] = json!(sl_pips);
            row["peak_pips"] = json!(peak);
            row["close_at"] = json!(close_at);
            row["close_pips"] = json!(at_close);
            row["stopped_at"] = json!(stopped_at);
            let filled_layers: Vec<f64> = layers
                .iter()
                .zip(&layer_filled)
                .filter(|(_, f)| **f)
                .map(|(e, _)| *e)
                .collect();
            row["layers"] = json!(layers.len());
            row["layers_filled"] = json!(filled_layers.len());
            row["layer_tp_pips"] = json!(reached.checked_sub(1).map(|r| {
                filled_layers
                    .iter()
                    .map(|e| (p.targets[r] - e) * sign / pip)
                    .sum::<f64>()
            }));
            row["layer_sl_pips"] = json!(
                filled_layers
                    .iter()
                    .map(|e| (e - p.stop) * sign / pip)
                    .sum::<f64>()
            );
            row["layer_peak_pips"] = json!(
                filled_layers
                    .iter()
                    .map(|e| ((best_px - e) * sign / pip).max(0.0))
                    .sum::<f64>()
            );
            println!("{row}");
        }
    }
    Ok(())
}
