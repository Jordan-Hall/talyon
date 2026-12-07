//! Deterministic multi-symbol bid/ask replay; never constructs a broker transport.
use crate::candles::Timeframe;
use crate::model::{Bar, BrokerCommand, Side, SymbolSpec, Tick};
use crate::rules::strategy::{self, Guards, Signal, Strategy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contract {
    pub spec: SymbolSpec,
    pub tick_value_profit: f64,
    pub commission_per_lot_per_side: f64,
    pub slippage_ticks: f64,
    pub carry_long_per_day: f64,
    pub carry_short_per_day: f64,
    pub rollover_hour_utc: u32,
    /// Monday = 0; -1 disables triple financing.
    pub triple_weekday: i32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub currency: String,
    pub initial_balance: f64,
    pub risk_cap_pct: f64,
    pub stop_out_pct: f64,
    pub max_quote_age_ms: i64,
    pub execution_delay_ms: i64,
    /// Strategy hours use this fixed broker offset. SessionRetest uses UTC.
    pub server_offset_seconds: i64,
    #[serde(default)]
    pub trade_from_ms: i64,
    /// The house breakeven and trailing, applied to every strategy that does
    /// not own its management, as the engine does live. `None` (the default,
    /// and every older input) applies none.
    #[serde(default)]
    pub house: Option<crate::settings::SymbolRules>,
    /// The account's "Use the account's Trade management for all strategies":
    /// every strategy is replayed under the house rules, as live.
    #[serde(default)]
    pub account_management_for_all: bool,
    pub contracts: Vec<Contract>,
    pub strategies: Vec<Strategy>,
    pub ticks: Vec<Tick>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trade {
    pub strategy: String,
    pub symbol: String,
    pub side: Side,
    pub opened_ms: i64,
    pub closed_ms: i64,
    pub volume: f64,
    pub entry: f64,
    pub exit: f64,
    /// The stop at the close (after any breakeven or trail).
    pub stop: f64,
    pub target: f64,
    /// The stop the trade was placed with: its initial risk.
    #[serde(default)]
    pub initial_stop: f64,
    pub gross: f64,
    pub commission: f64,
    pub financing: f64,
    pub net: f64,
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub time_ms: i64,
    pub balance: f64,
    pub equity: f64,
    pub margin: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultSet {
    pub version: String,
    pub currency: String,
    pub initial_balance: f64,
    pub final_balance: f64,
    pub net: f64,
    pub max_drawdown_cash: f64,
    pub max_drawdown_pct: f64,
    pub trades: Vec<Trade>,
    pub rejected: BTreeMap<String, usize>,
    pub curve: Vec<Point>,
    pub limitations: Vec<String>,
    #[serde(default)]
    pub diagnostics: super::diagnostics::Diagnostics,
}
#[derive(Clone)]
struct Open {
    ticket: i64,
    initial_stop: f64,
    /// ATR the plan was made with (the strategy exit plan trails by it).
    atr: f64,
    /// The hourly-close-against exit, for strategies that have it.
    watch: Option<crate::rules::h1_against::Watch>,
    /// For an add ("add with the trade"): its root's ticket.
    root: Option<i64>,
    /// The lots it opened with (partial shares are of this) and how many of
    /// the plan's partial steps are done.
    base_volume: f64,
    partials_taken: usize,
    st: usize,
    symbol: String,
    side: Side,
    volume: f64,
    entry: f64,
    stop: f64,
    target: f64,
    at: i64,
    commission: f64,
    carry: f64,
    rollover: i64,
}
#[derive(Default)]
struct Stream {
    current: Option<Bar>,
    bars: Vec<Bar>,
    /// The signal, when it was decided, its bar, ATR and the bar's markup
    /// (levels, swings, zones) its stop and target are planned from.
    pending: Option<(Signal, i64, Bar, f64, Box<crate::markup::Markup>)>,
    last_entry: Option<i64>,
}
fn cash(c: &Contract, side: Side, entry: f64, exit: f64, volume: f64) -> f64 {
    let move_ = side.sign() * (exit - entry);
    move_ / c.spec.tick_size
        * if move_ >= 0.0 {
            c.tick_value_profit
        } else {
            c.spec.tick_value
        }
        * volume
}
fn mark(p: &Open, q: &Tick) -> f64 {
    if p.side == Side::Buy { q.bid } else { q.ask }
}
fn equity(
    balance: f64,
    open: &[Open],
    quotes: &BTreeMap<String, Tick>,
    specs: &BTreeMap<String, Contract>,
) -> f64 {
    balance
        + open
            .iter()
            .map(|p| {
                cash(
                    &specs[&p.symbol],
                    p.side,
                    p.entry,
                    mark(p, &quotes[&p.symbol]),
                    p.volume,
                )
            })
            .sum::<f64>()
}
fn margin(open: &[Open], specs: &BTreeMap<String, Contract>) -> f64 {
    open.iter()
        .map(|p| p.volume * specs[&p.symbol].spec.margin_per_lot)
        .sum()
}
fn close(
    p: Open,
    raw: f64,
    now: i64,
    why: &str,
    req: &Request,
    specs: &BTreeMap<String, Contract>,
    balance: &mut f64,
    out: &mut ResultSet,
) {
    let c = &specs[&p.symbol];
    let exit = raw - p.side.sign() * c.slippage_ticks * c.spec.tick_size;
    let gross = cash(c, p.side, p.entry, exit, p.volume);
    let fee = c.commission_per_lot_per_side * p.volume;
    *balance += gross - fee;
    out.trades.push(Trade {
        strategy: req.strategies[p.st].id.clone(),
        symbol: p.symbol,
        side: p.side,
        opened_ms: p.at,
        closed_ms: now,
        volume: p.volume,
        entry: p.entry,
        exit,
        stop: p.stop,
        target: p.target,
        initial_stop: p.initial_stop,
        gross,
        commission: -(p.commission + fee),
        financing: p.carry,
        net: gross - p.commission - fee + p.carry,
        reason: why.into(),
    });
}
fn rejected(out: &mut ResultSet, st: &Strategy, why: &str) {
    *out.rejected.entry(format!("{}:{why}", st.id)).or_default() += 1;
}

pub fn run(req: &Request) -> Result<ResultSet, String> {
    if req.currency.len() != 3
        || !req.currency.bytes().all(|b| b.is_ascii_uppercase())
        || !req.initial_balance.is_finite()
        || req.initial_balance <= 0.0
        || !req.risk_cap_pct.is_finite()
        || !(0.0..=100.0).contains(&req.risk_cap_pct)
        || !req.stop_out_pct.is_finite()
        || req.stop_out_pct < 0.0
        || req.max_quote_age_ms <= 0
        || req.execution_delay_ms < 0
        || req.execution_delay_ms > 3_600_000
        || !(-86_400..=86_400).contains(&req.server_offset_seconds)
        || req.trade_from_ms < 0
        || req.strategies.is_empty()
        || req.strategies.len() > 100
        || req.ticks.len() > 5_000_000
    {
        return Err("invalid portfolio configuration or input limits".into());
    }
    let mut specs = BTreeMap::new();
    for c in &req.contracts {
        crate::execution::validate_spec(&c.spec)?;
        if !c.spec.margin_per_lot.is_finite()
            || c.spec.margin_per_lot <= 0.0
            || !c.tick_value_profit.is_finite()
            || c.tick_value_profit <= 0.0
            || ![
                c.commission_per_lot_per_side,
                c.slippage_ticks,
                c.carry_long_per_day,
                c.carry_short_per_day,
            ]
            .iter()
            .all(|v| v.is_finite())
            || c.commission_per_lot_per_side < 0.0
            || c.slippage_ticks < 0.0
            || c.rollover_hour_utc >= 24
            || !(-1..=6).contains(&c.triple_weekday)
            || specs.insert(c.spec.symbol.clone(), c.clone()).is_some()
        {
            return Err("invalid or duplicate contract".into());
        }
    }
    let mut ids = BTreeSet::new();
    for st in &req.strategies {
        crate::deterministic::validate_strategy(st)?;
        st.validate_plan()?;
        if let strategy::Entry::Research { model } = &st.entry {
            model.validate()?;
        }
        if !ids.insert(st.id.clone())
            || st.id.is_empty()
            || st.symbols.is_empty()
            || st.symbols.iter().any(|s| !specs.contains_key(s))
            || Timeframe::parse(&st.timeframe).is_none()
            || !st.risk_pct.is_finite()
            || !(0.0..=100.0).contains(&st.risk_pct)
            || !st.tp_r.is_finite()
            || st.tp_r < 0.0
            || st.max_positions == 0
            || !st.daily_loss_stop.is_finite()
            || st.daily_loss_stop < 0.0
        {
            return Err(
                "strategies require unique IDs, explicit contracts and valid settings".into(),
            );
        }
    }
    let mut last_time = -1;
    for q in &req.ticks {
        if q.time_ms < last_time
            || q.time_ms < 0
            || q.time_ms > 253_402_300_799_999
            || !specs.contains_key(&q.symbol)
            || !q.bid.is_finite()
            || !q.ask.is_finite()
            || q.bid <= 0.0
            || q.ask < q.bid
        {
            return Err(
                "ticks must be chronological, positive bid/ask quotes for configured contracts"
                    .into(),
            );
        }
        last_time = q.time_ms;
    }
    if req.ticks.is_empty() {
        return Err("no ticks supplied".into());
    }
    let mut out=ResultSet { version:"native-portfolio-v1".into(),currency:req.currency.clone(),initial_balance:req.initial_balance,
        final_balance:0.0,net:0.0,max_drawdown_cash:0.0,max_drawdown_pct:0.0,trades:vec![],rejected:BTreeMap::new(),curve:vec![],
        diagnostics: Default::default(), limitations:vec!["Constant supplied account-currency tick values and margin; no dynamic FX conversion or broker margin tiers.".into(),
            "Market entries, stop/target exits and financing; no partial fills, pending-order queue or news feed.".into(),
            "House Trade management (strategies set to the account's, or all of them when the account says so): breakeven and trailing are replayed; house layering against the move and partials set by hand on a trade are not.".into(),
            "Input gaps are not filled with invented ticks. Terminal liquidation uses each symbol's last observed quote and records stale exits.".into(),
            "Simultaneous candidates are ordered by strategy ID then symbol. Dataset profitability is not a forecast.".into()] };
    let mut balance = req.initial_balance;
    let mut peak = balance;
    let mut open: Vec<Open> = vec![];
    let mut quotes = BTreeMap::new();
    let mut streams: BTreeMap<(usize, String), Stream> = BTreeMap::new();
    // Broker-day candles per symbol, from the bid, for the day/week/month
    // levels; kept apart from the strategy streams' bar cap.
    let mut daily: BTreeMap<String, crate::markup::periods::DailyBuilder> = BTreeMap::new();
    // Recent H1 bars per symbol (from the bid) for the hourly-close-against exit.
    let mut hourly: BTreeMap<String, Vec<Bar>> = BTreeMap::new();
    let mut house_state = crate::rules::RuleState::default();
    let mut next_ticket: i64 = 1;
    let mut order: Vec<usize> = (0..req.strategies.len()).collect();
    order.sort_by_key(|i| &req.strategies[*i].id);
    let mut i = 0;
    while i < req.ticks.len() {
        let now = req.ticks[i].time_ms;
        let start = i;
        let mut batch = BTreeSet::new();
        while i < req.ticks.len()
            && req.ticks[i].time_ms == now
            && batch.insert(req.ticks[i].symbol.clone())
        {
            quotes.insert(req.ticks[i].symbol.clone(), req.ticks[i].clone());
            i += 1;
        }
        let changed: BTreeSet<&str> = req.ticks[start..i]
            .iter()
            .map(|q| q.symbol.as_str())
            .collect();
        for p in &mut open {
            let c = &specs[&p.symbol];
            let day = (now / 1000 - c.rollover_hour_utc as i64 * 3600).div_euclid(86400);
            if day - p.rollover > 3660 {
                return Err("financing gap exceeds ten years".into());
            }
            while p.rollover < day {
                p.rollover += 1;
                let weekday = (p.rollover + 3).rem_euclid(7) as i32;
                let carry = if p.side == Side::Buy {
                    c.carry_long_per_day
                } else {
                    c.carry_short_per_day
                } * p.volume
                    * if weekday == c.triple_weekday {
                        3.0
                    } else {
                        1.0
                    };
                balance += carry;
                p.carry += carry;
            }
        }
        let mut k = 0;
        while k < open.len() {
            let p = &open[k];
            let q = &quotes[&p.symbol];
            let price = mark(p, q);
            let stop = (price - p.stop) * p.side.sign() <= 0.0;
            let target = p.target > 0.0 && (price - p.target) * p.side.sign() >= 0.0;
            if changed.contains(p.symbol.as_str()) && (stop || target) {
                let raw = if stop { price } else { p.target };
                let p = open.remove(k);
                close(
                    p,
                    raw,
                    now,
                    if stop { "stop" } else { "target" },
                    req,
                    &specs,
                    &mut balance,
                    &mut out,
                );
            } else {
                k += 1;
            }
        }
        // Management after the exits, as live: the strategy's own plan in R,
        // else the house breakeven/trailing, and the hourly-close-against exit.
        let mut root_stops: BTreeMap<i64, f64> = BTreeMap::new();
        let mut k = 0;
        while k < open.len() {
            if !changed.contains(open[k].symbol.as_str()) {
                k += 1;
                continue;
            }
            let q = quotes[&open[k].symbol].clone();
            let st = &req.strategies[open[k].st];
            let spec = &specs[&open[k].symbol].spec;
            let p = &mut open[k];
            let px = mark(p, &q);
            let risk = (p.entry - p.initial_stop).abs();
            let sign = p.side.sign();
            let allowed = |sl: f64| (px - sl) * sign >= spec.min_stop_distance();
            let own = st.own_exits(req.account_management_for_all);
            if let Some(plan) = own.filter(|e| e.manages_stop() && p.root.is_none()) {
                if let Some(sl) = crate::rules::exits::managed_stop(
                    plan, spec, p.side, p.entry, risk, p.atr, p.stop, px,
                ) {
                    if allowed(sl) {
                        p.stop = sl;
                    }
                }
            } else if let Some(rules) = req
                .house
                .as_ref()
                .filter(|_| !st.owns_management_under(req.account_management_for_all))
            {
                let position = crate::model::Position {
                    ticket: p.ticket,
                    symbol: p.symbol.clone(),
                    side: p.side,
                    volume: p.volume,
                    price_open: p.entry,
                    sl: p.stop,
                    tp: p.target,
                    ..Default::default()
                };
                let ctx = crate::rules::RuleContext {
                    spec,
                    rules,
                    tick: &q,
                    positions: std::slice::from_ref(&position),
                    orders: &[],
                    levels: &[],
                    state: &house_state,
                    daily: None,
                    daily_rule: Default::default(),
                };
                let mut moves = crate::rules::breakeven(&ctx);
                moves.extend(crate::rules::trailing(&ctx));
                for m in moves {
                    if let BrokerCommand::ModifyPosition { sl, .. } = m {
                        if (sl - p.stop) * sign > 0.0 {
                            p.stop = sl;
                        }
                        house_state.be_done.insert(p.ticket);
                    }
                }
            }
            // An add keeps its root's stop (never loosened).
            if let Some(root) = p.root {
                if let Some(root_stop) = root_stops.get(&root) {
                    if (root_stop - p.stop) * sign > 0.0 && allowed(*root_stop) {
                        p.stop = *root_stop;
                    }
                }
            } else {
                root_stops.insert(p.ticket, p.stop);
            }
            // The strategy's own "take partials", as live: the same function
            // at the same exit price, each step once, shares of the opening lots.
            let mut closed_by: Option<&str> = None;
            if let Some(plan) = own.filter(|e| !e.partials.is_empty() && p.root.is_none()) {
                use crate::rules::exits::{PartialStep, partial_due};
                match partial_due(
                    plan,
                    p.partials_taken,
                    spec,
                    p.side,
                    p.entry,
                    risk,
                    p.base_volume,
                    p.volume,
                    px,
                ) {
                    Some(PartialStep::Skip(step)) => p.partials_taken = step + 1,
                    Some(PartialStep::Close {
                        step, all: true, ..
                    }) => {
                        p.partials_taken = step + 1;
                        closed_by = Some("partial");
                    }
                    Some(PartialStep::Close {
                        step,
                        lots,
                        all: false,
                    }) => {
                        p.partials_taken = step + 1;
                        let share = lots / p.volume;
                        let mut part = p.clone();
                        part.volume = lots;
                        part.commission = p.commission * share;
                        part.carry = p.carry * share;
                        p.volume = spec.round_volume(p.volume - lots);
                        p.commission -= part.commission;
                        p.carry -= part.carry;
                        close(
                            part,
                            px,
                            now,
                            "partial",
                            req,
                            &specs,
                            &mut balance,
                            &mut out,
                        );
                    }
                    None => {}
                }
            }
            if closed_by.is_none() {
                if let Some(w) = p.watch.as_mut() {
                    let last = hourly
                        .get(&p.symbol)
                        .and_then(|h| crate::rules::h1_against::last_closed_h1(h, now / 1000));
                    if crate::rules::h1_against::step(w, q.bid, q.ask, last) {
                        closed_by = Some("h1_against");
                    }
                }
            }
            if let Some(why) = closed_by {
                let p = open.remove(k);
                close(p, px, now, why, req, &specs, &mut balance, &mut out);
            } else {
                k += 1;
            }
        }
        // "Add with the trade" (a strategy's exits.pyramid), as live: one
        // market add when its rule allows, every leg's stop to the basket stop.
        let roots: Vec<usize> = (0..open.len())
            .filter(|&j| {
                open[j].root.is_none()
                    && changed.contains(open[j].symbol.as_str())
                    && req.strategies[open[j].st]
                        .own_exits(req.account_management_for_all)
                        .is_some_and(|e| e.pyramid.is_some())
            })
            .collect();
        for j in roots {
            let (ticket, st_i, symbol, side) = (
                open[j].ticket,
                open[j].st,
                open[j].symbol.clone(),
                open[j].side,
            );
            let Some(pyramid) = req.strategies[st_i]
                .own_exits(req.account_management_for_all)
                .and_then(|e| e.pyramid)
            else {
                continue;
            };
            let c = &specs[&symbol];
            let q = quotes[&symbol].clone();
            let risk = (open[j].entry - open[j].initial_stop).abs();
            let mut legs: Vec<&Open> = open
                .iter()
                .filter(|o| o.ticket == ticket || o.root == Some(ticket))
                .collect();
            legs.sort_by_key(|o| (o.at, o.ticket));
            let basket: Vec<crate::rules::layering::Leg> = legs
                .iter()
                .map(|o| crate::rules::layering::Leg {
                    entry: o.entry,
                    volume: o.volume,
                })
                .collect();
            // The add fills with the replay's slippage, so the basket stop is
            // measured from where it really fills.
            let slip = c.slippage_ticks * c.spec.tick_size;
            let (bid, ask) = if side == Side::Buy {
                (q.bid, q.ask + slip)
            } else {
                (q.bid - slip, q.ask)
            };
            // "Add at the next zone", as live: the stream's closed candles,
            // only when the last is the candle just before the one forming.
            let tf_s = Timeframe::parse(&req.strategies[st_i].timeframe)
                .map(|t| t.seconds())
                .unwrap_or(60);
            let zone_bars: Option<&[Bar]> = streams
                .get(&(st_i, symbol.clone()))
                .filter(|s| {
                    s.bars
                        .last()
                        .is_some_and(|b| b.time + tf_s == now / 1000 / tf_s * tf_s)
                })
                .map(|s| s.bars.as_slice());
            let add = if pyramid.lock().is_some() {
                // Profit-locked: the add carries the stop that locks the
                // basket; with none due the lock is kept and ratcheted.
                use crate::rules::layering::{Basket, LockAction, hold_lock};
                let b = Basket {
                    side,
                    legs: &basket,
                    roots: 1,
                    risk,
                    risk_cash: risk * basket[0].volume,
                };
                match pyramid.plan_add_on(&c.spec, &b, open[j].stop, bid, ask, zone_bars) {
                    Ok(add) => add,
                    Err(_) => {
                        let stops: Vec<f64> = legs.iter().map(|o| o.stop).collect();
                        if let LockAction::Stop(s) =
                            hold_lock(&pyramid, &c.spec, &b, &stops, q.bid, q.ask)
                        {
                            for o in open
                                .iter_mut()
                                .filter(|o| o.ticket == ticket || o.root == Some(ticket))
                            {
                                if (s - o.stop) * side.sign() > 0.0 {
                                    o.stop = s;
                                }
                            }
                        }
                        continue;
                    }
                }
            } else {
                let Some(add) = pyramid.add(&c.spec, side, risk, &basket, open[j].stop, bid, ask)
                else {
                    continue;
                };
                add
            };
            let fill = add.fill;
            for o in open
                .iter_mut()
                .filter(|o| o.ticket == ticket || o.root == Some(ticket))
            {
                if (add.stop - o.stop) * side.sign() > 0.0 {
                    o.stop = add.stop;
                }
            }
            let fee = add.volume * c.commission_per_lot_per_side;
            balance -= fee;
            let id = next_ticket;
            next_ticket += 1;
            let target = open[j].target;
            open.push(Open {
                ticket: id,
                // R of an add is counted on the root's risk, so a basket's
                // trades add up in the root's R.
                initial_stop: fill - side.sign() * risk,
                atr: open[j].atr,
                watch: None,
                root: Some(ticket),
                base_volume: add.volume,
                partials_taken: 0,
                st: st_i,
                symbol: symbol.clone(),
                side,
                volume: add.volume,
                entry: fill,
                stop: add.stop,
                target,
                at: now,
                commission: fee,
                carry: 0.0,
                rollover: (now / 1000 - c.rollover_hour_utc as i64 * 3600).div_euclid(86400),
            });
        }
        while !open.is_empty()
            && equity(balance, &open, &quotes, &specs)
                <= margin(&open, &specs) * req.stop_out_pct / 100.0
        {
            let idx = (0..open.len())
                .min_by(|a, b| {
                    let value = |j: usize| {
                        let p = &open[j];
                        cash(
                            &specs[&p.symbol],
                            p.side,
                            p.entry,
                            mark(p, &quotes[&p.symbol]),
                            p.volume,
                        )
                    };
                    value(*a).total_cmp(&value(*b))
                })
                .unwrap();
            let p = open.remove(idx);
            let q = &quotes[&p.symbol];
            let raw = mark(&p, q);
            close(
                p,
                raw,
                now,
                if now - q.time_ms > req.max_quote_age_ms {
                    "stop_out_stale_quote"
                } else {
                    "stop_out"
                },
                req,
                &specs,
                &mut balance,
                &mut out,
            );
        }
        for &st_i in &order {
            let st = &req.strategies[st_i];
            if !st.enabled {
                continue;
            }
            let tf = Timeframe::parse(&st.timeframe).unwrap();
            let symbols: BTreeSet<&String> = st.symbols.iter().collect();
            for symbol in symbols {
                if !changed.contains(symbol.as_str()) {
                    continue;
                }
                let q = &quotes[symbol];
                let c = &specs[symbol];
                let stream = streams.entry((st_i, symbol.clone())).or_default();
                if stream
                    .pending
                    .as_ref()
                    .is_some_and(|(_, at, _, _, _)| now - *at >= tf.seconds() * 1000)
                {
                    stream.pending = None;
                    rejected(&mut out, st, "signal_expired_before_fill");
                }
                if stream
                    .pending
                    .as_ref()
                    .is_some_and(|(_, at, _, _, _)| *at < req.trade_from_ms)
                {
                    stream.pending = None;
                }
                if now >= req.trade_from_ms
                    && stream.pending.as_ref().is_some_and(|(_, at, _, _, _)| {
                        now > *at && now - *at >= req.execution_delay_ms
                    })
                {
                    let (sig, _, last, atr, markup) = stream.pending.take().unwrap();
                    let eq = equity(balance, &open, &quotes, &specs);
                    let stale = open
                        .iter()
                        .any(|p| now - quotes[&p.symbol].time_ms > req.max_quote_age_ms);
                    let seconds = now / 1000 + req.server_offset_seconds;
                    let midnight = seconds.div_euclid(86400) * 86400 - req.server_offset_seconds;
                    let realised_today = out
                        .trades
                        .iter()
                        .filter(|t| t.strategy == st.id && t.closed_ms / 1000 >= midnight)
                        .map(|t| t.net)
                        .sum();
                    let small = matches!(&st.entry,strategy::Entry::Deterministic{small_account,..} if small_account.enabled && small_account.currency==req.currency && eq>0.0 && eq<small_account.threshold_cash);
                    let g = Guards {
                        server_seconds: seconds,
                        utc_seconds: Some(now / 1000),
                        equity: eq,
                        open_positions: open.iter().filter(|p| p.st == st_i).count() as u32,
                        bars_since_entry: stream
                            .last_entry
                            .map(|at| ((last.time - at) / tf.seconds()).max(0) as u32),
                        realised_today,
                        minimum_overrisk: small,
                        ..Default::default()
                    };
                    let fill = if sig.side == Side::Buy { q.ask } else { q.bid }
                        + sig.side.sign() * c.slippage_ticks * c.spec.tick_size;
                    if stale {
                        rejected(&mut out, st, "stale_portfolio_quote");
                    } else {
                        match strategy::plan_markup(
                            st,
                            &sig,
                            &Bar {
                                close: fill,
                                ..last
                            },
                            &c.spec,
                            atr,
                            &g,
                            &markup,
                        ) {
                            Ok(BrokerCommand::Market {
                                side,
                                volume,
                                sl,
                                tp,
                                ..
                            }) => {
                                let fee = volume * c.commission_per_lot_per_side;
                                let risk = (fill - sl).abs() / c.spec.tick_size
                                    * c.spec.tick_value
                                    * volume;
                                let reserved: f64 = open
                                    .iter()
                                    .map(|p| {
                                        ((p.entry - p.stop) * p.side.sign()).max(0.0)
                                            / specs[&p.symbol].spec.tick_size
                                            * specs[&p.symbol].spec.tick_value
                                            * p.volume
                                    })
                                    .sum();
                                let spread_loss = cash(
                                    c,
                                    side,
                                    fill,
                                    if side == Side::Buy { q.bid } else { q.ask },
                                    volume,
                                );
                                let post_equity = eq - fee + spread_loss;
                                let post_margin =
                                    margin(&open, &specs) + volume * c.spec.margin_per_lot;
                                if post_equity < post_margin
                                    || post_equity <= post_margin * req.stop_out_pct / 100.0
                                {
                                    rejected(&mut out, st, "margin");
                                } else if reserved + risk > eq * req.risk_cap_pct / 100.0 + 1e-9
                                    && !(small && (volume - c.spec.volume_min).abs() < 1e-9)
                                {
                                    rejected(&mut out, st, "risk_cap");
                                } else if (if side == Side::Buy {
                                    q.bid - sl
                                } else {
                                    sl - q.ask
                                }) < c.spec.min_stop_distance()
                                {
                                    rejected(&mut out, st, "stop_distance_at_fill");
                                } else {
                                    balance -= fee;
                                    stream.last_entry = Some(last.time);
                                    let ticket = next_ticket;
                                    next_ticket += 1;
                                    let watch = st.h1_against_exit().then(|| {
                                        crate::rules::h1_against::Watch {
                                            ticket,
                                            symbol: symbol.clone(),
                                            side,
                                            entry: fill,
                                            risk: (fill - sl).abs(),
                                            opened: now / 1000,
                                            peak_r: 0.0,
                                        }
                                    });
                                    open.push(Open {
                                        ticket,
                                        root: None,
                                        base_volume: volume,
                                        partials_taken: 0,
                                        initial_stop: sl,
                                        atr,
                                        watch,
                                        st: st_i,
                                        symbol: symbol.clone(),
                                        side,
                                        volume,
                                        entry: fill,
                                        stop: sl,
                                        target: tp,
                                        at: now,
                                        commission: fee,
                                        carry: 0.0,
                                        rollover: (now / 1000 - c.rollover_hour_utc as i64 * 3600)
                                            .div_euclid(86400),
                                    });
                                }
                            }
                            Err(reason) => rejected(&mut out, st, &format!("{reason:?}")),
                            _ => return Err("unexpected strategy order".into()),
                        }
                    }
                }
                let bucket = now / 1000 / tf.seconds() * tf.seconds();
                if stream.current.is_some_and(|b| b.time < bucket) {
                    let bar = stream.current.take().unwrap();
                    stream.bars.push(bar);
                    if stream.bars.len() > st.bars_needed() {
                        stream.bars.remove(0);
                    }
                    // A gap spanning a whole missing bar discards the old signal.
                    if bucket - bar.time == tf.seconds() {
                        let markup = crate::markup::compute(
                            symbol,
                            tf.name(),
                            &stream.bars,
                            &c.spec,
                            &Default::default(),
                            &crate::markup::Ranker::default_weights(),
                        )
                        .with_periods(crate::markup::periods::daily_until(
                            daily.get(symbol.as_str()).map(|d| d.days()).unwrap_or(&[]),
                            bar.time,
                        ));
                        let days = daily.get(symbol.as_str()).map(|d| d.days()).unwrap_or(&[]);
                        let markup_at = |w: &[Bar]| {
                            crate::markup::compute(
                                symbol,
                                tf.name(),
                                w,
                                &c.spec,
                                &Default::default(),
                                &crate::markup::Ranker::default_weights(),
                            )
                            .with_periods(
                                crate::markup::periods::daily_until(
                                    days,
                                    w.last().map(|b| b.time).unwrap_or(0),
                                ),
                            )
                        };
                        let inputs = strategy::Inputs {
                            bars: &stream.bars,
                            markup: &markup,
                            spec: &c.spec,
                            server_offset: req.server_offset_seconds,
                            markup_at: &markup_at,
                        };
                        if let Some(sig) = strategy::decide(st, &inputs) {
                            if let Some(atr) = super::setups::atr(&stream.bars, 14) {
                                stream.pending =
                                    Some((sig, now, bar, atr, Box::new(markup.clone())));
                            }
                        }
                    } else {
                        stream.pending = None;
                    }
                }
                if let Some(b) = &mut stream.current {
                    b.high = b.high.max(q.bid);
                    b.low = b.low.min(q.bid);
                    b.close = q.bid;
                } else {
                    stream.current = Some(Bar {
                        time: bucket,
                        open: q.bid,
                        high: q.bid,
                        low: q.bid,
                        close: q.bid,
                        volume: 0.0,
                    });
                }
            }
        }
        // After the strategies: a bar's decision never sees a later tick.
        for q in &req.ticks[start..i] {
            let h = hourly.entry(q.symbol.clone()).or_default();
            let hour = q.time_ms / 1000 / 3600 * 3600;
            match h.last_mut() {
                Some(b) if b.time == hour => {
                    b.high = b.high.max(q.bid);
                    b.low = b.low.min(q.bid);
                    b.close = q.bid;
                }
                _ => {
                    h.push(Bar {
                        time: hour,
                        open: q.bid,
                        high: q.bid,
                        low: q.bid,
                        close: q.bid,
                        volume: 0.0,
                    });
                    if h.len() > 4 {
                        h.remove(0);
                    }
                }
            }
            daily
                .entry(q.symbol.clone())
                .or_insert_with(|| {
                    crate::markup::periods::DailyBuilder::new(req.server_offset_seconds, 70)
                })
                .push(&Bar {
                    time: q.time_ms / 1000,
                    open: q.bid,
                    high: q.bid,
                    low: q.bid,
                    close: q.bid,
                    volume: 0.0,
                });
        }
        let eq = equity(balance, &open, &quotes, &specs);
        peak = peak.max(eq);
        if !eq.is_finite() {
            return Err("nonfinite portfolio equity".into());
        }
        out.max_drawdown_cash = out.max_drawdown_cash.max(peak - eq);
        out.max_drawdown_pct = out.max_drawdown_pct.max((peak - eq) / peak * 100.0);
        // Bounded chart output; trade accounting still observes every tick.
        if out.curve.last().is_none_or(|p| now - p.time_ms >= 60_000) {
            out.curve.push(Point {
                time_ms: now,
                balance,
                equity: eq,
                margin: margin(&open, &specs),
            });
        }
    }
    for p in open {
        let q = &quotes[&p.symbol];
        let raw = mark(&p, q);
        close(
            p,
            raw,
            last_time,
            if last_time - q.time_ms > req.max_quote_age_ms {
                "end_stale_quote"
            } else {
                "end_of_data"
            },
            req,
            &specs,
            &mut balance,
            &mut out,
        );
    }
    out.max_drawdown_cash = out.max_drawdown_cash.max(peak - balance);
    out.max_drawdown_pct = out.max_drawdown_pct.max((peak - balance) / peak * 100.0);
    out.curve.push(Point {
        time_ms: last_time,
        balance,
        equity: balance,
        margin: 0.0,
    });
    out.final_balance = balance;
    out.net = balance - req.initial_balance;
    out.diagnostics = super::diagnostics::analyze(&out.trades);
    Ok(out)
}
