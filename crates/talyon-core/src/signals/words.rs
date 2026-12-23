//! What a person reads about a signal's trade.
//!
//! A notification is read on a lock screen, cut to one line. So the title
//! leads with what happened and the market ("Pending gold order cancelled"),
//! and the body says it in plain sentences: the price, the size, and whether
//! anything was lost. The app puts the channel's short name after the title
//! when there is room, so no title here names the channel.
use super::Plan;
use crate::model::Side;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Words {
    pub title: String,
    pub body: String,
}

impl Words {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Words {
            title: title.into(),
            body: body.into(),
        }
    }

    /// Several things said by one message: the first one's title, and every
    /// body in order.
    pub fn join(all: &[Words]) -> Words {
        let title = all.first().map(|w| w.title.clone()).unwrap_or_default();
        let body = all
            .iter()
            .map(|w| w.body.as_str())
            .filter(|b| !b.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Words { title, body }
    }
}

/// The market's everyday name, lower case for the middle of a sentence.
pub fn market(symbol: &str) -> String {
    let s = symbol.to_ascii_uppercase();
    if s.starts_with("XAU") || s.starts_with("GOLD") {
        "gold".into()
    } else if s.starts_with("BTC") {
        "bitcoin".into()
    } else if s.starts_with("DXY") || s.starts_with("USDX") {
        "dollar index".into()
    } else {
        symbol.to_string()
    }
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The market at the start of a title: "Gold", "Bitcoin".
fn m(symbol: &str) -> String {
    cap(&market(symbol))
}

pub fn side(s: Side) -> &'static str {
    match s {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

pub fn price(p: f64) -> String {
    format!("{p:.2}")
}

/// "1 lot", "0.02 lots", "2 lots".
pub fn lots(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.strip_suffix(".00").map(str::to_string).unwrap_or(s);
    if s == "1" {
        "1 lot".into()
    } else {
        format!("{s} lots")
    }
}

fn lots_were(v: f64) -> String {
    format!(
        "{} {}",
        lots(v),
        if lots(v) == "1 lot" { "was" } else { "were" }
    )
}

/// "1 order", "2 orders".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn it_was(n: usize) -> &'static str {
    if n == 1 { "it was" } else { "they were" }
}

fn was(n: usize) -> &'static str {
    if n == 1 { "was" } else { "were" }
}

/// "4180.00", "4180.00 and 4175.00", "4180.00, 4175.00 and 4170.00".
pub fn and_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Orders resting at the broker, read just before they are cancelled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resting {
    pub prices: Vec<f64>,
    pub lots: f64,
}

impl Resting {
    /// "your buy at 4185.00 (0.02 lots)", "your 2 unfilled sell orders at 4190.00 and 4195.00 (0.04 lots)".
    /// `n` is how many were cancelled; the prices and size are only given
    /// when they describe exactly those.
    fn describe(&self, s: Side, n: usize, unfilled: bool) -> String {
        let exact = self.prices.len() == n;
        let at = if exact && !self.prices.is_empty() {
            format!(
                " at {}",
                and_list(&self.prices.iter().map(|p| price(*p)).collect::<Vec<_>>())
            )
        } else {
            String::new()
        };
        let size = if exact && self.lots > 0.0 {
            format!(" ({})", lots(self.lots))
        } else {
            String::new()
        };
        let u = if unfilled { "unfilled " } else { "" };
        if n == 1 {
            format!("your {u}{}{at}{size}", side(s))
        } else {
            format!("your {n} {u}{} orders{at}{size}", side(s))
        }
    }
}

/// Why resting orders were cancelled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    /// Price reached the signal's first target or its stop before any entry filled.
    MoveHappened,
    /// The other side of a two-sided post filled; this is the side that did.
    OtherSideFilled(Side),
    /// The channel's entry window ran out.
    Expired {
        minutes: u32,
    },
    /// "Valid till the end of this candle".
    CandleClosed,
    ChannelCancelled,
    EntryMissed,
    ChannelPulledPending,
    Breakeven,
    /// The channel banked part of the trade: de-risking, like breakeven.
    PartialClosed,
    ChannelClosed,
    /// The engine saw price reach this target.
    TargetReached(usize),
    /// The channel said this target was hit.
    TargetHit(usize),
}

/// Unfilled orders cancelled. Nothing was lost unless something filled, in
/// which case the body says that part is still open.
pub fn cancelled(
    symbol: &str,
    s: Side,
    n: usize,
    r: &Resting,
    why: Why,
    still_open: bool,
) -> Words {
    let mk = market(symbol);
    let it = it_was(n);
    let body = match why {
        Why::MoveHappened => format!(
            "Price reached the signal's target or stop before {} filled, so {it} cancelled.",
            r.describe(s, n, false)
        ),
        Why::OtherSideFilled(filled) => format!(
            "The {} side of this signal filled, so {} {} cancelled.",
            side(filled),
            r.describe(s, n, false),
            was(n)
        ),
        Why::Expired { minutes } => format!(
            "{} did not fill within {minutes} minutes, so {it} cancelled.",
            cap(&r.describe(s, n, false))
        ),
        Why::CandleClosed => format!(
            "{} did not fill before the candle closed, as the channel asked, so {it} cancelled.",
            cap(&r.describe(s, n, false))
        ),
        Why::ChannelCancelled => format!(
            "The channel cancelled the signal, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::EntryMissed => format!(
            "The channel said the entry was missed, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::ChannelPulledPending => format!(
            "The channel pulled its unfilled entries, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::Breakeven => format!(
            "The channel moved to breakeven before your entry filled, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::PartialClosed => format!(
            "The channel took part of the profit, so {} {} cancelled: no new entries after banking.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::ChannelClosed => format!(
            "The channel closed the trade before your entry filled, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::TargetReached(t) => format!(
            "TP{t} was reached, so {} {} cancelled rather than add to a trade already in profit.",
            r.describe(s, n, true),
            was(n)
        ),
        Why::TargetHit(t) => format!(
            "The channel reported TP{t} hit, so {} {} cancelled.",
            r.describe(s, n, true),
            was(n)
        ),
    };
    let tail = if still_open {
        "Your filled trade is still open."
    } else {
        "Nothing was lost."
    };
    let title = match why {
        Why::ChannelCancelled => format!("{} signal cancelled", m(symbol)),
        Why::TargetReached(t) | Why::TargetHit(t) => {
            format!("{} TP{t} hit, extra entries cancelled", m(symbol))
        }
        _ if n == 1 => format!("Pending {mk} order cancelled"),
        _ => format!("Pending {mk} orders cancelled"),
    };
    Words::new(title, format!("{body} {tail}"))
}

pub fn stop_moved(symbol: &str, p: f64) -> Words {
    Words::new(
        format!("{} stop moved to {}", m(symbol), price(p)),
        format!("The channel moved the stop to {}.", price(p)),
    )
}

pub fn close_at(symbol: &str, hour: u8, minute: u8) -> Words {
    Words::new(
        format!("{} trade closes at {hour:02}:{minute:02}", m(symbol)),
        format!("The channel asked to close the trade at {hour:02}:{minute:02} UK time."),
    )
}

pub fn trailing(symbol: &str, pips: f64) -> Words {
    Words::new(
        format!("{} stop now trailing", m(symbol)),
        format!("The stop now follows price {pips:.0} pips behind."),
    )
}

pub fn stop_distance_unused(symbol: &str) -> Words {
    Words::new(
        format!("{} stop unchanged", m(symbol)),
        "The channel gave a stop distance, but nothing has filled yet, so the stop stays where it is.",
    )
}

pub fn stop_pips(symbol: &str, pips: f64, p: f64) -> Words {
    Words::new(
        format!("{} stop moved to {}", m(symbol), price(p)),
        format!(
            "The channel set the stop {pips:.0} pips from your entry, at {}.",
            price(p)
        ),
    )
}

pub fn no_such_target(symbol: &str, n: usize) -> Words {
    Words::new(
        format!("{} stop unchanged", m(symbol)),
        format!(
            "The channel asked for the stop at TP{n}, but this trade has no TP{n}, so the stop stays where it is."
        ),
    )
}

pub fn stop_to_target(symbol: &str, n: usize, p: f64) -> Words {
    Words::new(
        format!("{} stop moved to TP{n}", m(symbol)),
        format!("The channel moved the stop to TP{n} at {}.", price(p)),
    )
}

pub fn stop_on_close(symbol: &str, minutes: u32, level: f64, backup: f64) -> Words {
    Words::new(
        format!("{} stop set on candle close", m(symbol)),
        format!(
            "The trade closes if a {minutes}-minute candle closes through {}. A backup stop sits at {} at the broker.",
            price(level),
            price(backup)
        ),
    )
}

/// Breakeven on a trade that has filled, with any unfilled layers pulled.
/// The channel said breakeven while the trade was behind its entry.
pub fn out_at_breakeven(symbol: &str, s: Side, be: f64, cancelled: usize, r: &Resting) -> Words {
    let mut body = format!(
        "The channel said out at breakeven while the trade is behind, so the target moved to {}, your entry. The stop stays where it was.",
        price(be)
    );
    if cancelled > 0 {
        body.push_str(&format!(
            " {} {} cancelled too.",
            cap(&r.describe(s, cancelled, true)),
            was(cancelled)
        ));
    }
    Words::new(format!("{} target moved to entry", m(symbol)), body)
}

pub fn breakeven(symbol: &str, s: Side, be: f64, cancelled: usize, r: &Resting) -> Words {
    let mut body = format!(
        "The channel said breakeven, so the stop moved to {}, just past your entry.",
        price(be)
    );
    if cancelled > 0 {
        body.push_str(&format!(
            " {} {} cancelled too.",
            cap(&r.describe(s, cancelled, true)),
            was(cancelled)
        ));
    }
    Words::new(format!("{} stop moved to entry", m(symbol)), body)
}

pub fn breakeven_at_limit(
    symbol: &str,
    s: Side,
    limit: f64,
    cancelled: usize,
    r: &Resting,
) -> Words {
    let mut body = format!(
        "The channel put breakeven at the limit of its range, so the stop moved to {}.",
        price(limit)
    );
    if cancelled > 0 {
        body.push_str(&format!(
            " {} {} cancelled too.",
            cap(&r.describe(s, cancelled, true)),
            was(cancelled)
        ));
    }
    Words::new(format!("{} stop moved to the limit", m(symbol)), body)
}

pub fn targets_changed(symbol: &str, targets: &[f64]) -> Words {
    let list = and_list(&targets.iter().map(|t| price(*t)).collect::<Vec<_>>());
    let body = if list.is_empty() {
        "The channel changed the targets.".to_string()
    } else {
        format!("The channel changed the targets to {list}.")
    };
    Words::new(format!("{} targets changed", m(symbol)), body)
}

/// The channel closed the trade: what was open closed at market, and what
/// had not filled was cancelled.
pub fn closed_by_channel(
    symbol: &str,
    s: Side,
    closed: usize,
    cancelled: usize,
    r: &Resting,
) -> Words {
    if closed == 0 && cancelled > 0 {
        return self::cancelled(symbol, s, cancelled, r, Why::ChannelClosed, false);
    }
    let mut body = if closed == 0 {
        "The channel closed the trade, but nothing of it was open.".to_string()
    } else {
        format!(
            "The channel closed the trade, so {} closed at market.",
            if closed == 1 {
                "your position".to_string()
            } else {
                format!("your {closed} positions")
            }
        )
    };
    if cancelled > 0 {
        body.push_str(&format!(
            " {} {} cancelled too.",
            cap(&r.describe(s, cancelled, true)),
            was(cancelled)
        ));
    }
    Words::new(format!("{} trade closed", m(symbol)), body)
}

pub fn partial_as_stop(symbol: &str, tighter: f64) -> Words {
    Words::new(
        format!("{} stop tightened to {}", m(symbol), price(tighter)),
        format!(
            "The position is too small to close part of it, so the stop moved to {} to bank the same amount instead.",
            price(tighter)
        ),
    )
}

pub fn partial_skipped(symbol: &str) -> Words {
    Words::new(
        format!("{} partial close skipped", m(symbol)),
        "The position is already the broker's smallest size, so none of it could be closed. It stays open with its stop.",
    )
}

pub fn partial_closed(symbol: &str, volume: f64) -> Words {
    Words::new(
        format!("{} part-closed, {}", m(symbol), lots(volume)),
        format!(
            "The channel asked to close part of the trade: {} closed at market. The rest stays open.",
            lots_were(volume)
        ),
    )
}

pub fn pending_left(symbol: &str) -> Words {
    Words::new(
        format!("{} orders left in place", m(symbol)),
        "The channel said to pull unfilled entries, but price has not reached its level yet, so they stay.",
    )
}

pub fn nothing_pending(symbol: &str) -> Words {
    Words::new(
        format!("{} signal update", m(symbol)),
        "The channel pulled its unfilled entries. None were waiting, so nothing changed.",
    )
}

pub fn expires_at_candle_close(symbol: &str, minutes: u32) -> Words {
    Words::new(
        format!("{} orders expire at candle close", m(symbol)),
        format!("Unfilled orders will be cancelled when this {minutes}-minute candle closes."),
    )
}

pub fn signal_cancelled_nothing_waiting(symbol: &str) -> Words {
    Words::new(
        format!("{} signal cancelled", m(symbol)),
        "The channel cancelled the signal. Nothing was waiting at the broker, so nothing changed.",
    )
}

pub fn target_hit(symbol: &str, n: usize) -> Words {
    Words::new(
        format!("{} TP{n} hit", m(symbol)),
        format!("The channel reported TP{n} hit."),
    )
}

pub fn adopted(symbol: &str, ticket: i64) -> Words {
    Words::new(
        format!("{} order found at the broker", m(symbol)),
        format!(
            "An order whose confirmation never arrived was found at the broker (ticket {ticket}). It is managed again from now on."
        ),
    )
}

pub fn closed_on_time(symbol: &str, closed: usize, cancelled: usize) -> Words {
    let mut body = format!(
        "Closed {} at the time the channel gave",
        count(closed, "position", "positions")
    );
    if cancelled > 0 {
        body.push_str(&format!(
            ", and cancelled {}",
            count(cancelled, "unfilled order", "unfilled orders")
        ));
    }
    body.push('.');
    Words::new(format!("{} trade closed on time", m(symbol)), body)
}

pub fn banked(symbol: &str, pips: f64, closed: usize) -> Words {
    let which = if closed == 1 {
        "its position was".to_string()
    } else {
        format!("all {closed} positions were")
    };
    Words::new(
        format!("{} trade closed at +{pips:.0} pips", m(symbol)),
        format!("The trade was up {pips:.0} pips overall, so {which} closed to bank it."),
    )
}

/// A take-profit step closed part of the position. `carried` is a size owed
/// but under the broker's minimum, and whether it goes to the next step (or
/// stays with the runner).
pub fn take_profit_step(
    symbol: &str,
    target: usize,
    closed: f64,
    carried: Option<(f64, bool)>,
) -> Words {
    let mut body = format!(
        "TP{target} was reached, so {} closed as the take-profit plan says.",
        lots_were(closed)
    );
    if let Some((owed, next)) = carried {
        body.push_str(&format!(
            " A further {}, under the broker's minimum, {}.",
            lots(owed),
            if next {
                "carries to the next step"
            } else {
                "stays with the runner"
            }
        ));
    }
    Words::new(
        format!("{} TP{target} hit, {} closed", m(symbol), lots(closed)),
        body,
    )
}

/// Entries closed when TP1 printed (`AtFirstTarget`). `kept` is whether the
/// first entry runs on.
pub fn first_target_closed(symbol: &str, closed: usize, kept: bool) -> Words {
    let what = if closed == 1 {
        "1 entry".to_string()
    } else {
        format!("{closed} entries")
    };
    let body = if kept {
        format!(
            "TP1 was reached, so the {what} added after the first closed in profit. The first entry runs on to the target, its stop locked."
        )
    } else {
        if closed == 1 {
            "TP1 was reached, so the trade closed in profit.".to_string()
        } else {
            format!("TP1 was reached, so all {what} closed in profit.")
        }
    };
    Words::new(format!("{} TP1 hit, {what} closed", m(symbol)), body)
}

/// Where the stop went when a target printed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rung {
    FirstEntry,
    Target(usize),
    Plan,
}

pub fn stops_locked(symbol: &str, reached: usize, want: f64, rung: Rung) -> Words {
    let p = price(want);
    match rung {
        Rung::FirstEntry => Words::new(
            format!("{} stop moved to entry", m(symbol)),
            format!(
                "TP{reached} was reached, so the stop moved to {p}, just past your first entry. The trade can no longer lose."
            ),
        ),
        Rung::Target(t) => Words::new(
            format!("{} stop moved to TP{t}", m(symbol)),
            format!(
                "TP{reached} was reached, so the stop moved to TP{t} at {p}, locking in profit."
            ),
        ),
        Rung::Plan => Words::new(
            format!("{} stop moved to {p}", m(symbol)),
            format!(
                "TP{reached} was reached, so the stop moved to {p} as the take-profit plan says."
            ),
        ),
    }
}

/// A bare call ("Buy gold now") that the channel has since given its stop,
/// targets or layers.
pub fn call_completed(symbol: &str, changes: &Words, layers: usize) -> Words {
    let mut body = "The channel filled in the details of its earlier call.".to_string();
    if !changes.body.is_empty() {
        body.push(' ');
        body.push_str(&changes.body);
    }
    if layers > 0 {
        body.push_str(&format!(" Added {}.", count(layers, "layer", "layers")));
    }
    Words::new(format!("{} signal details added", m(symbol)), body)
}

/// A signal about to be, or just, placed: "Buy gold at 4185.00, 0.02 lots.
/// Stop 4175.00, target 4195.00."
pub fn plan_summary(plan: &Plan) -> String {
    let at = |e: f64| if e > 0.0 { price(e) } else { "market".into() };
    let total: f64 = plan.legs.iter().map(|l| l.volume).sum();
    let head = match plan.legs.as_slice() {
        [] => "at market".to_string(),
        [one] => format!("at {}", at(one.entry)),
        [first, .., last] => {
            let (a, b) = (at(first.entry), at(last.entry));
            if a == b {
                format!("at {a} in {} layers", plan.legs.len())
            } else {
                format!("at {a} to {b} in {} layers", plan.legs.len())
            }
        }
    };
    let size = if total > 0.0 {
        format!(
            ", {}{}",
            lots(total),
            if plan.legs.len() > 1 { " in all" } else { "" }
        )
    } else {
        String::new()
    };
    let mut out = format!(
        "{} {} {head}{size}.",
        cap(side(plan.side)),
        market(&plan.symbol)
    );
    if plan.stop > 0.0 {
        out.push_str(&format!(" Stop {}", price(plan.stop)));
        if plan.stop_assumed {
            out.push_str(" (ours, the channel gave none)");
        }
        if let Some(t) = plan.targets.first() {
            out.push_str(&format!(", target {}", price(*t)));
        }
        out.push('.');
    } else if let Some(t) = plan.targets.first() {
        out.push_str(&format!(" Target {}.", price(*t)));
    }
    if plan.over_budget {
        if plan.risk_pct > 0.0 {
            out.push_str(&format!(
                " This risks {:.2}, {:.1}% of the account: more than your setting, even at the broker's smallest size.",
                plan.risk_cash, plan.risk_pct
            ));
        } else {
            out.push_str(" Over your risk budget.");
        }
    }
    out
}

/// "Gold buy placed".
pub fn placed_title(plan: &Plan) -> String {
    format!("{} {} placed", m(&plan.symbol), side(plan.side))
}

/// "Gold buy signal waiting": the one that asks for an answer.
pub fn queued_title(plan: &Plan) -> String {
    format!("{} {} signal waiting", m(&plan.symbol), side(plan.side))
}

/// "Gold buy sent, awaiting broker": the orders went, and the broker has
/// not yet said it took them. Not a failure: a slow dealer or a phone on
/// mobile data can answer after the send stops waiting.
pub fn sent_title(symbol: &str, s: Side) -> String {
    format!("{} {} sent, awaiting broker", m(symbol), side(s))
}

/// The body under `sent_title`: the wait, then what was sent.
pub fn sent_body(summary: &str) -> String {
    let wait = "Waiting for the broker to confirm it.";
    if summary.is_empty() {
        wait.into()
    } else {
        format!("{wait} {summary}")
    }
}

/// Why the broker, or a check before it, would not take an order, cut to
/// its reason: "market closed", not "invalid:market closed".
///
/// Never empty, and never "no reason given": a broker refusal with no text
/// is named by its MT5 code, and one with neither says so and where to look.
pub fn reason(error: &str) -> String {
    let e = error.trim();
    let e = ["invalid:", "transport:", "rejected:"]
        .iter()
        .fold(e, |e, p| e.strip_prefix(p).map(str::trim).unwrap_or(e));
    // "rejected 10018: " (the transport's refusal) and "broker code 10018".
    let code = |rest: &str| {
        rest.trim()
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse::<i32>().ok())
    };
    if let Some(rest) = e
        .strip_prefix("rejected ")
        .or_else(|| e.strip_prefix("broker code "))
    {
        if let Some(c) = code(rest) {
            let said = rest.split_once(':').map(|(_, m)| m.trim()).unwrap_or("");
            return if said.is_empty() {
                retcode_reason(c)
            } else {
                format!("the broker refused it: {said} ({c})")
            };
        }
    }
    match e {
        "risk_cap_exceeded" => "it would go over your risk limit".into(),
        "" => {
            "the broker refused it without a code or a message (see Diagnostics for the raw answer)"
                .into()
        }
        _ if e.starts_with("stale_quote") => match e
            .trim_start_matches("stale_quote:")
            .trim_end_matches("ms")
            .parse::<i64>()
        {
            Ok(ms) if ms >= 0 => format!("no live price for {} s", (ms + 999) / 1000),
            _ => "there was no live price yet".into(),
        },
        _ if e.starts_with("stale_state") => {
            "the account picture was out of date (the broker link is slow)".into()
        }
        _ if e.starts_with("hedging_not_allowed") => {
            "a trade the other way is open and hedging is off".into()
        }
        _ if e.starts_with("uncertain:") => {
            "an earlier order of the same trade is still waiting for the broker's answer".into()
        }
        _ if e.starts_with("not armed") => "trading is switched off on this phone".into(),
        _ if e.starts_with("lease_held_by") => "another device is trading this account".into(),
        _ if e == "timeout" => "the broker did not answer in time".into(),
        _ => e.to_string(),
    }
}

/// An MT5 trade return code in words, with the code for anyone who looks it up.
pub fn retcode_reason(code: i32) -> String {
    let what = match code {
        10004 => "the price moved (requote)",
        10006 => "the broker rejected the request",
        10007 => "the request was cancelled",
        10013 => "the request was invalid",
        10014 => "the lot size is not allowed by the broker",
        10015 => "the price is not valid",
        10016 => "the stop or target is too close to the price",
        10017 => "trading is disabled for this account or market",
        10018 => "the market is closed",
        10019 => "there is not enough free margin",
        10020 => "prices changed",
        10021 => "there were no quotes to trade on",
        10022 => "the expiry is not valid",
        10024 => "too many requests in a row",
        10026 => "the broker's server has auto-trading disabled",
        10027 => "auto-trading is disabled in the terminal",
        10029 => "the order or position is frozen",
        10030 => "the fill type is not supported",
        10031 => "there is no connection to the trade server",
        10032 => "this is allowed on live accounts only",
        10033 => "the limit of pending orders is reached",
        10034 => "the volume limit for this market is reached",
        10035 => "the order type is not allowed",
        10036 => "the position is already closed",
        10038 => "the close volume is larger than the position",
        10039 => "a close order for this position already exists",
        10040 => "the broker's limit of open positions is reached",
        10041 => "the pending order was refused on activation",
        10042 => "only buys are allowed on this market",
        10043 => "only sells are allowed on this market",
        10044 => "only closing is allowed on this market",
        10045 => "positions must be closed oldest first (FIFO)",
        10046 => "hedging is not allowed on this account",
        _ => return format!("the broker refused it (code {code})"),
    };
    format!("{what} (broker code {code})")
}

fn reasons(refused: &[String]) -> String {
    let mut why: Vec<String> = refused.iter().map(|r| reason(r)).collect();
    why.dedup();
    why.join("; ")
}

/// " 1 of the 3 orders did not go on: market closed." after a placed
/// signal's summary, when some of it was refused; empty otherwise.
pub fn some_refused(refused: &[String], total: usize) -> String {
    if refused.is_empty() {
        return String::new();
    }
    let n = refused.len();
    let of = if total > 0 {
        format!("{n} of the {total} orders")
    } else {
        count(n, "order", "orders")
    };
    format!(" {of} did not go on: {}.", reasons(refused))
}

/// Nothing of a signal went on: the broker, or the desk's own checks,
/// refused every order.
pub fn not_placed(symbol: &str, s: Side, refused: &[String]) -> Words {
    let because = if refused.is_empty() {
        "The broker did not take it.".to_string()
    } else {
        format!("None of it went on: {}.", reasons(refused))
    };
    Words::new(format!("{} {} not placed", m(symbol), side(s)), because)
}

/// Why the rest of a signal was not sent after the broker was slow to
/// confirm an earlier order of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unsendable {
    /// The channel's entry window ran out.
    Expired { minutes: u32 },
    /// "Valid till the end of this candle", and it closed.
    CandleClosed,
    /// The time the channel gave to close the trade came.
    ClosingTime,
    /// Price reached the signal's first target or its stop.
    MoveHappened,
    /// The engine saw price reach this target.
    TargetReached(usize),
    /// The trade was closed or cancelled meanwhile.
    BasketClosed,
    /// The channel was turned off.
    ChannelOff,
    /// The account was disarmed.
    Disarmed,
    /// A trade on the other side (this one) is open, and hedging is off.
    Hedging(Side),
    /// The account's risk cap would be exceeded.
    RiskCap,
    /// The broker's answer had not come after this many minutes.
    NoAnswer { minutes: u32 },
}

/// The rest of a signal was not sent: why, and whether any of it is on.
pub fn unsent_dropped(
    symbol: &str,
    s: Side,
    n: usize,
    why: Unsendable,
    anything_on: bool,
) -> Words {
    let mk = market(symbol);
    let reason = match why {
        Unsendable::Expired { minutes } => {
            format!("the signal's {minutes}-minute entry window had passed")
        }
        Unsendable::CandleClosed => "the candle the channel gave for the entry had closed".into(),
        Unsendable::ClosingTime => "the time the channel gave to close the trade had come".into(),
        Unsendable::MoveHappened => "price had reached the signal's target or stop".into(),
        Unsendable::TargetReached(t) => format!("TP{t} had been reached"),
        Unsendable::BasketClosed => "the trade had been closed or cancelled".into(),
        Unsendable::ChannelOff => "the channel had been turned off".into(),
        Unsendable::Disarmed => "the account had been disarmed".into(),
        Unsendable::Hedging(open) => {
            format!("a {} on {mk} was open and hedging is off", side(open))
        }
        Unsendable::RiskCap => format!(
            "{} would have gone over your risk limit",
            if n == 1 { "it" } else { "they" }
        ),
        Unsendable::NoAnswer { minutes } => format!("no answer had come for {minutes} minutes"),
    };
    let rest = if n == 1 {
        "the other order was".to_string()
    } else {
        format!("the other {n} orders were")
    };
    let tail = if anything_on {
        "What did go on is still managed."
    } else {
        "Nothing else went on."
    };
    let title = format!(
        "{} {} {} not sent",
        m(symbol),
        side(s),
        if n == 1 { "order" } else { "orders" }
    );
    Words::new(
        title,
        format!(
            "The broker was slow to confirm an earlier order of this signal, and by then {reason}, so {rest} not sent. {tail}"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::Leg;

    fn plan(legs: &[(f64, f64)]) -> Plan {
        Plan {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            legs: legs
                .iter()
                .map(|(entry, volume)| Leg {
                    entry: *entry,
                    volume: *volume,
                })
                .collect(),
            stop: 4175.0,
            targets: vec![4195.0, 4205.0],
            stop_assumed: false,
            risk_cash: 20.0,
            dropped_legs: 0,
            over_budget: false,
            risk_pct: 0.0,
            source: None,
            zone: None,
        }
    }

    fn clean(w: &Words) {
        for s in [&w.title, &w.body] {
            assert!(!s.contains("(s)"), "{s}");
            assert!(!s.contains('\u{2014}'), "{s}");
            assert!(
                s.chars().next().is_some_and(|c| !c.is_lowercase()),
                "starts lower case: {s}"
            );
        }
        assert!(
            w.title.chars().count() <= 40,
            "title too long for a lock screen: {}",
            w.title
        );
    }

    #[test]
    fn a_send_awaiting_the_broker_is_not_called_a_failure() {
        let t = sent_title("XAUUSD", Side::Buy);
        assert_eq!(t, "Gold buy sent, awaiting broker");
        assert!(sent_title("DXY", Side::Sell).chars().count() <= 40);
        let body = sent_body("Buy gold at 4185.00, 0.02 lots.");
        assert_eq!(
            body,
            "Waiting for the broker to confirm it. Buy gold at 4185.00, 0.02 lots."
        );
        clean(&Words::new(t, body));
    }

    #[test]
    fn every_refusal_has_a_reason_and_none_says_no_reason_given() {
        let mut inputs: Vec<String> = vec![
            "".into(),
            "  ".into(),
            "invalid:".into(),
            "transport:".into(),
            "rejected 10018: ".into(),
            "stale_quote:40000ms".into(),
            "stale_state:900ms".into(),
            "uncertain:bkt-1-leg0".into(),
            "risk_cap_exceeded".into(),
            "not armed: arm this account".into(),
            "lease_held_by:other".into(),
            "timeout".into(),
            "broker code 10031".into(),
        ];
        for code in (10004..=10046).chain([0, 1, 99999]) {
            inputs.push(format!("rejected {code}: "));
            inputs.push(format!("broker code {code}"));
        }
        for e in &inputs {
            let r = reason(e);
            assert!(!r.trim().is_empty(), "empty reason for {e:?}");
            assert!(!r.contains("no reason given"), "{e:?} -> {r}");
        }
        assert_eq!(
            reason("rejected 10018: "),
            "the market is closed (broker code 10018)"
        );
        assert_eq!(
            reason("rejected 10019: No money"),
            "the broker refused it: No money (10019)"
        );
        assert_eq!(reason("stale_quote:40000ms"), "no live price for 40 s");
        let w = not_placed("XAUUSD", Side::Sell, &["".into()]);
        assert!(!w.body.contains("no reason given"), "{}", w.body);
    }

    #[test]
    fn a_refusal_is_said_in_plain_words() {
        let w = not_placed(
            "XAUUSD",
            Side::Sell,
            &["invalid:market closed".into(), "market closed".into()],
        );
        assert_eq!(w.title, "Gold sell not placed");
        assert_eq!(w.body, "None of it went on: market closed.");
        clean(&w);
        assert_eq!(
            some_refused(&["risk_cap_exceeded".into()], 3),
            " 1 of the 3 orders did not go on: it would go over your risk limit."
        );
        assert_eq!(some_refused(&[], 3), "");
    }

    #[test]
    fn the_rest_of_a_slow_signal_dropped_says_why_and_what_is_on() {
        for why in [
            Unsendable::Expired { minutes: 240 },
            Unsendable::CandleClosed,
            Unsendable::ClosingTime,
            Unsendable::MoveHappened,
            Unsendable::TargetReached(1),
            Unsendable::BasketClosed,
            Unsendable::ChannelOff,
            Unsendable::Disarmed,
            Unsendable::Hedging(Side::Sell),
            Unsendable::RiskCap,
            Unsendable::NoAnswer { minutes: 15 },
        ] {
            for (n, on) in [(1, false), (2, true)] {
                let w = unsent_dropped("XAUUSD", Side::Buy, n, why, on);
                clean(&w);
                assert!(w.body.contains("not sent"), "{}", w.body);
            }
        }
        let w = unsent_dropped(
            "XAUUSD",
            Side::Buy,
            2,
            Unsendable::Expired { minutes: 240 },
            false,
        );
        assert_eq!(w.title, "Gold buy orders not sent");
        assert_eq!(
            w.body,
            "The broker was slow to confirm an earlier order of this signal, and by then the signal's 240-minute entry window had passed, so the other 2 orders were not sent. Nothing else went on."
        );
        let w = unsent_dropped(
            "XAUUSD",
            Side::Buy,
            1,
            Unsendable::Hedging(Side::Sell),
            true,
        );
        assert!(w.body.contains("a sell on gold was open and hedging is off, so the other order was not sent. What did go on is still managed."), "{}", w.body);
    }

    #[test]
    fn the_move_before_the_fill_says_price_size_and_that_nothing_was_lost() {
        let r = Resting {
            prices: vec![4185.0],
            lots: 0.02,
        };
        let w = cancelled("XAUUSD", Side::Buy, 1, &r, Why::MoveHappened, false);
        assert_eq!(w.title, "Pending gold order cancelled");
        assert_eq!(
            w.body,
            "Price reached the signal's target or stop before your buy at 4185.00 (0.02 lots) filled, so it was cancelled. Nothing was lost."
        );
        clean(&w);
    }

    #[test]
    fn several_orders_are_counted_and_listed() {
        let r = Resting {
            prices: vec![4180.0, 4175.0],
            lots: 0.04,
        };
        let w = cancelled(
            "XAUUSD",
            Side::Buy,
            2,
            &r,
            Why::Expired { minutes: 60 },
            false,
        );
        assert_eq!(w.title, "Pending gold orders cancelled");
        assert_eq!(
            w.body,
            "Your 2 buy orders at 4180.00 and 4175.00 (0.04 lots) did not fill within 60 minutes, so they were cancelled. Nothing was lost."
        );
        clean(&w);
    }

    #[test]
    fn a_cancel_beside_a_filled_trade_does_not_claim_nothing_was_lost() {
        let r = Resting {
            prices: vec![4170.0],
            lots: 0.01,
        };
        let w = cancelled("XAUUSD", Side::Buy, 1, &r, Why::TargetReached(1), true);
        assert_eq!(w.title, "Gold TP1 hit, extra entries cancelled");
        assert!(
            w.body.ends_with("Your filled trade is still open."),
            "{}",
            w.body
        );
        assert!(!w.body.contains("Nothing was lost"));
        clean(&w);
    }

    #[test]
    fn prices_that_do_not_match_the_count_are_left_out() {
        let r = Resting {
            prices: vec![4180.0],
            lots: 0.01,
        };
        let w = cancelled("BTCUSD", Side::Sell, 2, &r, Why::ChannelCancelled, false);
        assert_eq!(w.title, "Bitcoin signal cancelled");
        assert_eq!(
            w.body,
            "The channel cancelled the signal, so your 2 unfilled sell orders were cancelled. Nothing was lost."
        );
    }

    #[test]
    fn the_other_side_filling_names_both_sides() {
        let r = Resting {
            prices: vec![4200.0],
            lots: 0.02,
        };
        let w = cancelled(
            "XAUUSD",
            Side::Sell,
            1,
            &r,
            Why::OtherSideFilled(Side::Buy),
            false,
        );
        assert_eq!(
            w.body,
            "The buy side of this signal filled, so your sell at 4200.00 (0.02 lots) was cancelled. Nothing was lost."
        );
    }

    #[test]
    fn lots_and_counts_are_singular_or_plural() {
        assert_eq!(lots(1.0), "1 lot");
        assert_eq!(lots(2.0), "2 lots");
        assert_eq!(lots(0.02), "0.02 lots");
        assert_eq!(lots(0.1), "0.10 lots");
        assert_eq!(count(1, "order", "orders"), "1 order");
        assert_eq!(count(3, "order", "orders"), "3 orders");
        assert_eq!(
            and_list(&["a".into(), "b".into(), "c".into()]),
            "a, b and c"
        );
    }

    #[test]
    fn a_placed_signal_reads_as_a_sentence() {
        let one = plan(&[(4185.0, 0.02)]);
        assert_eq!(
            plan_summary(&one),
            "Buy gold at 4185.00, 0.02 lots. Stop 4175.00, target 4195.00."
        );
        assert_eq!(placed_title(&one), "Gold buy placed");
        assert_eq!(queued_title(&one), "Gold buy signal waiting");
        let layered = plan(&[(4185.0, 0.02), (4180.0, 0.02), (4176.0, 0.02)]);
        assert_eq!(
            plan_summary(&layered),
            "Buy gold at 4185.00 to 4176.00 in 3 layers, 0.06 lots in all. Stop 4175.00, target 4195.00."
        );
        let mut market = plan(&[(0.0, 0.01)]);
        market.stop_assumed = true;
        market.over_budget = true;
        assert_eq!(
            plan_summary(&market),
            "Buy gold at market, 0.01 lots. Stop 4175.00 (ours, the channel gave none), target 4195.00. Over your risk budget."
        );
        market.risk_cash = 8.0;
        market.risk_pct = 22.54;
        assert!(plan_summary(&market).ends_with(
            "This risks 8.00, 22.5% of the account: more than your setting, even at the broker's smallest size."
        ));
    }

    #[test]
    fn stop_moves_lead_with_the_market_and_keep_their_price() {
        let w = stop_moved("XAUUSD", 1993.0);
        assert_eq!(w.title, "Gold stop moved to 1993.00");
        assert_eq!(w.body, "The channel moved the stop to 1993.00.");
        clean(&w);
        let w = stops_locked("XAUUSD", 1, 4187.0, Rung::FirstEntry);
        assert_eq!(w.title, "Gold stop moved to entry");
        clean(&w);
        clean(&stops_locked("XAUUSD", 3, 4195.0, Rung::Target(2)));
        clean(&stops_locked("XAUUSD", 2, 4190.0, Rung::Plan));
    }

    #[test]
    fn several_changes_keep_the_first_title_and_every_sentence() {
        let w = Words::join(&[
            stop_moved("XAUUSD", 4180.0),
            targets_changed("XAUUSD", &[4195.0, 4200.0]),
        ]);
        assert_eq!(w.title, "Gold stop moved to 4180.00");
        assert_eq!(
            w.body,
            "The channel moved the stop to 4180.00. The channel changed the targets to 4195.00 and 4200.00."
        );
    }

    #[test]
    fn events_from_an_older_engine_still_read_without_a_title() {
        use crate::engine::Event;
        let old: Event = serde_json::from_str(
            r#"{"type":"signal_managed","id":"b","channel":"c","what":"stop to 1993.00"}"#,
        )
        .unwrap();
        assert!(
            matches!(old, Event::SignalManaged { ref title, ref symbol, .. } if title.is_empty() && symbol.is_empty())
        );
        let old: Event = serde_json::from_str(
            r#"{"type":"signal_placed","id":"b","channel":"c","summary":"BUY XAUUSD"}"#,
        )
        .unwrap();
        assert!(matches!(old, Event::SignalPlaced { ref title, .. } if title.is_empty()));
        let new = serde_json::to_value(Event::SignalManaged {
            id: "b".into(),
            channel: "c".into(),
            what: "w".into(),
            title: "Gold stop moved to 1993.00".into(),
            symbol: "XAUUSD".into(),
        })
        .unwrap();
        assert_eq!(new["title"], "Gold stop moved to 1993.00");
        assert_eq!(new["symbol"], "XAUUSD");
    }

    #[test]
    fn every_message_is_sentence_case_short_and_free_of_log_marks() {
        let r = Resting {
            prices: vec![4180.0, 4175.0],
            lots: 0.04,
        };
        let all = [
            close_at("XAUUSD", 21, 50),
            trailing("XAUUSD", 30.0),
            stop_distance_unused("XAUUSD"),
            stop_pips("XAUUSD", 30.0, 4170.0),
            no_such_target("XAUUSD", 4),
            stop_to_target("XAUUSD", 1, 4190.0),
            stop_on_close("XAUUSD", 15, 4170.0, 4165.0),
            breakeven("XAUUSD", Side::Buy, 4187.0, 2, &r),
            targets_changed("XAUUSD", &[4195.0]),
            closed_by_channel("XAUUSD", Side::Buy, 2, 1, &Resting::default()),
            closed_by_channel("XAUUSD", Side::Buy, 0, 2, &r),
            partial_as_stop("XAUUSD", 4192.0),
            partial_skipped("XAUUSD"),
            partial_closed("XAUUSD", 0.01),
            pending_left("XAUUSD"),
            nothing_pending("XAUUSD"),
            expires_at_candle_close("XAUUSD", 15),
            signal_cancelled_nothing_waiting("XAUUSD"),
            target_hit("XAUUSD", 2),
            adopted("XAUUSD", 123),
            closed_on_time("XAUUSD", 1, 1),
            banked("XAUUSD", 40.0, 3),
            take_profit_step("XAUUSD", 1, 0.02, Some((0.01, true))),
            call_completed("XAUUSD", &stop_moved("XAUUSD", 4175.0), 2),
            cancelled("XAUUSD", Side::Buy, 2, &r, Why::CandleClosed, true),
            cancelled("XAUUSD", Side::Buy, 2, &r, Why::EntryMissed, false),
            cancelled("XAUUSD", Side::Buy, 2, &r, Why::ChannelPulledPending, false),
            cancelled("XAUUSD", Side::Buy, 2, &r, Why::Breakeven, false),
            cancelled("XAUUSD", Side::Buy, 2, &r, Why::TargetHit(1), true),
        ];
        for w in &all {
            clean(w);
            assert!(w.body.ends_with('.'), "{}", w.body);
        }
        assert_eq!(
            closed_on_time("XAUUSD", 1, 1).body,
            "Closed 1 position at the time the channel gave, and cancelled 1 unfilled order."
        );
        assert_eq!(
            take_profit_step("XAUUSD", 1, 0.02, Some((0.01, true))).body,
            "TP1 was reached, so 0.02 lots were closed as the take-profit plan says. A further 0.01 lots, under the broker's minimum, carries to the next step."
        );
        assert_eq!(
            partial_closed("XAUUSD", 0.01).body,
            "The channel asked to close part of the trade: 0.01 lots were closed at market. The rest stays open."
        );
    }
}
