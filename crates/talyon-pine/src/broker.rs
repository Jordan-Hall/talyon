//! Dual-mode strategy broker emulator:
//!
//! 1. `ExecutionMode::TradingView` — 1:1 TradingView Pine Script Strategy Tester semantics
//!    (bar-by-bar order queue, next-bar open or `process_orders_on_close`, intrabar OHLC path
//!    for limit/stop/trailing exits, reversals, pyramiding, exact `commission_type` & `slippage`).
//! 2. `ExecutionMode::RealTicks` — Talyon Institutional Truth Mode
//!    (real bid/ask ticks or M1 intrabar price path, real spread on buys/sells, execution latency,
//!    overnight swap + triple Wednesday with DST-aware broker clock, leverage/margin/stop-out).

use crate::{Bar, Tick};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    /// 1:1 TradingView Pine Strategy Tester fill semantics.
    TradingView,
    /// Talyon institutional simulation: real ticks / M1 path, real spread, swap, latency, margin.
    #[default]
    RealTicks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QtyType {
    #[default]
    Fixed,
    Cash,
    PercentOfEquity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CommissionType {
    #[default]
    Percent,
    CashPerContract,
    CashPerOrder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StrategyConfig {
    pub title: String,
    pub shorttitle: String,
    pub overlay: bool,
    pub initial_capital: f64,
    pub default_qty_type: QtyType,
    pub default_qty_value: f64,
    pub pyramiding: usize,
    pub commission_type: CommissionType,
    pub commission_value: f64,
    pub slippage_ticks: f64,
    pub tick_size: f64,
    pub point_value: f64,
    pub process_orders_on_close: bool,
    pub calc_on_every_tick: bool,
    pub currency: String,
    // Talyon institutional extensions
    pub mode: ExecutionMode,
    pub spread: f64,
    pub swap_long_per_unit_night: f64,
    pub swap_short_per_unit_night: f64,
    pub triple_swap_weekday: Option<u8>,
    pub leverage: f64,
    pub stop_out_pct: f64,
    pub execution_delay_ms: i64,
    pub max_drawdown_pct_limit: Option<f64>,
    pub max_intraday_loss_pct: Option<f64>,
    pub allow_long: bool,
    pub allow_short: bool,
}

impl Default for StrategyConfig {
    fn default() -> Self {
        Self {
            title: String::new(),
            shorttitle: String::new(),
            overlay: true,
            initial_capital: 10_000.0,
            default_qty_type: QtyType::Fixed,
            default_qty_value: 1.0,
            pyramiding: 0,
            commission_type: CommissionType::Percent,
            commission_value: 0.0,
            slippage_ticks: 0.0,
            tick_size: 0.01,
            point_value: 1.0,
            process_orders_on_close: false,
            calc_on_every_tick: false,
            currency: "USD".into(),
            mode: ExecutionMode::TradingView,
            spread: 0.0,
            swap_long_per_unit_night: 0.0,
            swap_short_per_unit_night: 0.0,
            triple_swap_weekday: Some(2), // Wednesday
            leverage: 100.0,
            stop_out_pct: 50.0,
            execution_delay_ms: 0,
            max_drawdown_pct_limit: None,
            max_intraday_loss_pct: None,
            allow_long: true,
            allow_short: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Long,
    Short,
}

impl Direction {
    pub fn sign(self) -> f64 {
        match self {
            Direction::Long => 1.0,
            Direction::Short => -1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingEntry {
    pub id: String,
    pub dir: Direction,
    pub qty: Option<f64>,
    pub limit: Option<f64>,
    pub stop: Option<f64>,
    pub comment: String,
    pub is_entry: bool, // true = strategy.entry (reverses opposite), false = strategy.order
    pub placed_bar: usize,
}

#[derive(Debug, Clone)]
pub struct PendingExit {
    pub id: String,
    pub from_entry: String,
    pub qty: Option<f64>,
    pub qty_percent: Option<f64>,
    pub limit: Option<f64>,
    pub stop: Option<f64>,
    pub profit_ticks: Option<f64>,
    pub loss_ticks: Option<f64>,
    pub trail_points: Option<f64>,
    pub trail_price: Option<f64>,
    pub trail_offset: Option<f64>,
    pub comment: String,
}

#[derive(Debug, Clone)]
pub struct OpenLot {
    pub entry_id: String,
    pub dir: Direction,
    pub qty: f64,
    pub entry_price: f64,
    pub entry_time: i64,
    pub entry_bar: usize,
    pub comment: String,
    pub commission_in: f64,
    pub swap_accum: f64,
    pub last_swap_time: i64,
    pub mae_price: f64,
    pub mfe_price: f64,
    pub trail_active: bool,
    pub trail_stop: Option<f64>,
    pub best_price: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosedTrade {
    pub entry_id: String,
    pub exit_id: String,
    pub direction: Direction,
    pub qty: f64,
    pub entry_bar: usize,
    pub exit_bar: usize,
    pub entry_time: i64,
    pub exit_time: i64,
    pub entry_price: f64,
    pub exit_price: f64,
    pub gross_profit: f64,
    pub commission: f64,
    pub swap: f64,
    pub net_profit: f64,
    pub return_pct: f64,
    pub mae: f64,
    pub mfe: f64,
    pub entry_comment: String,
    pub exit_comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquityPoint {
    pub bar: usize,
    pub time: i64,
    pub equity: f64,
    pub balance: f64,
    pub drawdown: f64,
    pub drawdown_pct: f64,
}

pub struct BrokerEmulator {
    pub cfg: StrategyConfig,
    pub balance: f64,
    pub peak_equity: f64,
    pub max_drawdown: f64,
    pub max_drawdown_pct: f64,
    pub open_lots: Vec<OpenLot>,
    pub pending_entries: Vec<PendingEntry>,
    pub pending_exits: Vec<PendingExit>,
    pub pending_closes: Vec<(Option<String>, String)>,
    pub closed_trades: Vec<ClosedTrade>,
    pub equity_curve: Vec<EquityPoint>,
    pub margin_calls: usize,
    pub halted_by_risk: bool,
    day_start_equity: f64,
    last_day: i64,
    pub ticks_used_bars: usize,
    pub m1_used_bars: usize,
    pub total_held_bars: usize,
}

impl BrokerEmulator {
    pub fn new(cfg: StrategyConfig) -> Self {
        let cap = cfg.initial_capital.max(1.0);
        Self {
            cfg,
            balance: cap,
            peak_equity: cap,
            max_drawdown: 0.0,
            max_drawdown_pct: 0.0,
            open_lots: Vec::new(),
            pending_entries: Vec::new(),
            pending_exits: Vec::new(),
            pending_closes: Vec::new(),
            closed_trades: Vec::new(),
            equity_curve: Vec::new(),
            margin_calls: 0,
            halted_by_risk: false,
            day_start_equity: cap,
            last_day: i64::MIN,
            ticks_used_bars: 0,
            m1_used_bars: 0,
            total_held_bars: 0,
        }
    }

    pub fn position_size(&self) -> f64 {
        self.open_lots.iter().map(|l| l.dir.sign() * l.qty).sum()
    }

    pub fn position_avg_price(&self) -> f64 {
        let total_qty: f64 = self.open_lots.iter().map(|l| l.qty).sum();
        if total_qty <= 0.0 {
            return f64::NAN;
        }
        let weighted: f64 = self.open_lots.iter().map(|l| l.qty * l.entry_price).sum();
        weighted / total_qty
    }

    pub fn open_profit(&self, mark_price: f64) -> f64 {
        self.open_lots
            .iter()
            .map(|l| {
                (mark_price - l.entry_price) * l.dir.sign() * l.qty * self.cfg.point_value
                    + l.swap_accum
            })
            .sum()
    }

    pub fn equity(&self, mark_price: f64) -> f64 {
        self.balance + self.open_profit(mark_price)
    }

    pub fn net_profit(&self) -> f64 {
        self.closed_trades.iter().map(|t| t.net_profit).sum()
    }

    pub fn gross_profit(&self) -> f64 {
        self.closed_trades
            .iter()
            .filter(|t| t.net_profit > 0.0)
            .map(|t| t.net_profit)
            .sum()
    }

    pub fn gross_loss(&self) -> f64 {
        self.closed_trades
            .iter()
            .filter(|t| t.net_profit < 0.0)
            .map(|t| t.net_profit.abs())
            .sum()
    }

    pub fn win_trades(&self) -> usize {
        self.closed_trades
            .iter()
            .filter(|t| t.net_profit > 0.0)
            .count()
    }

    pub fn loss_trades(&self) -> usize {
        self.closed_trades
            .iter()
            .filter(|t| t.net_profit < 0.0)
            .count()
    }

    // ---- Order submission from Pine VM ----

    pub fn submit_entry(&mut self, order: PendingEntry) {
        if self.halted_by_risk {
            return;
        }
        if order.dir == Direction::Long && !self.cfg.allow_long {
            return;
        }
        if order.dir == Direction::Short && !self.cfg.allow_short {
            return;
        }
        // Replace any existing pending entry with the same id (TradingView semantics).
        self.pending_entries.retain(|e| e.id != order.id);
        self.pending_entries.push(order);
    }

    pub fn submit_exit(&mut self, exit: PendingExit) {
        self.pending_exits.retain(|e| e.id != exit.id);
        self.pending_exits.push(exit);
    }

    pub fn submit_close(&mut self, entry_id: Option<String>, comment: String) {
        self.pending_closes.push((entry_id, comment));
    }

    pub fn cancel(&mut self, id: &str) {
        self.pending_entries.retain(|e| e.id != id);
        self.pending_exits.retain(|e| e.id != id);
    }

    pub fn cancel_all(&mut self) {
        self.pending_entries.clear();
        self.pending_exits.clear();
    }

    // ---- Bar processing ----

    /// Called at the start of bar `bar_idx` BEFORE executing the script on `bar`,
    /// filling market orders queued on the previous bar and evaluating intrabar stops/limits.
    pub fn process_bar(
        &mut self,
        bar_idx: usize,
        bar: &Bar,
        m1_slice: &[Bar],
        tick_slice: &[Tick],
    ) {
        let day = bar.time.div_euclid(86_400);
        if day != self.last_day {
            self.last_day = day;
            self.day_start_equity = self.equity(bar.open);
        }

        // 1. Charge overnight swap in RealTicks mode.
        if self.cfg.mode == ExecutionMode::RealTicks && !self.open_lots.is_empty() {
            self.charge_swap_to(bar.time);
        }

        // 2. Process pending market closes at bar open (or first tick after delay).
        let closes = std::mem::take(&mut self.pending_closes);
        for (target_id, comment) in closes {
            let fill_px = self.market_fill_price_at_open(bar, tick_slice, None);
            self.close_matching(
                target_id.as_deref(),
                fill_px,
                bar.time,
                bar_idx,
                "Close",
                &comment,
            );
        }

        // 3. Process pending entries (market orders fill at open; limit/stop evaluated intrabar).
        let mut remaining_entries = Vec::new();
        let entries = std::mem::take(&mut self.pending_entries);
        for ord in entries {
            if ord.limit.is_none() && ord.stop.is_none() {
                let fill_px = self.market_fill_price_at_open(bar, tick_slice, Some(ord.dir));
                self.execute_entry(&ord, fill_px, bar.time, bar_idx);
            } else {
                remaining_entries.push(ord);
            }
        }
        self.pending_entries = remaining_entries;

        // 4. Walk intrabar path (real ticks -> M1 -> TV OHLC path) for pending limit/stop entries & exits.
        if !self.open_lots.is_empty() {
            self.total_held_bars += 1;
        }
        if self.cfg.mode == ExecutionMode::RealTicks && !tick_slice.is_empty() {
            if !self.open_lots.is_empty() {
                self.ticks_used_bars += 1;
            }
            for tk in tick_slice {
                let t_sec = tk.time_ms.div_euclid(1000);
                self.check_pending_entries_at_tick(tk, t_sec, bar_idx);
                self.check_exits_at_tick(tk, t_sec, bar_idx);
                self.update_excursions_at_price(0.5 * (tk.bid + tk.ask));
                self.check_margin_stop_out(0.5 * (tk.bid + tk.ask), t_sec, bar_idx);
            }
        } else if self.cfg.mode == ExecutionMode::RealTicks && !m1_slice.is_empty() {
            if !self.open_lots.is_empty() {
                self.m1_used_bars += 1;
            }
            for sub in m1_slice {
                self.walk_bar_ohlc(bar_idx, sub, true);
            }
        } else {
            self.walk_bar_ohlc(bar_idx, bar, self.cfg.mode == ExecutionMode::RealTicks);
        }
    }

    /// Called at the END of bar `bar_idx` AFTER running the script on `bar`.
    /// Handles `process_orders_on_close` and records the bar's equity curve point.
    pub fn finish_bar(&mut self, bar_idx: usize, bar: &Bar) {
        if self.cfg.process_orders_on_close {
            let closes = std::mem::take(&mut self.pending_closes);
            for (target_id, comment) in closes {
                self.close_matching(
                    target_id.as_deref(),
                    bar.close,
                    bar.time,
                    bar_idx,
                    "Close",
                    &comment,
                );
            }
            let entries = std::mem::take(&mut self.pending_entries);
            let mut keep = Vec::new();
            for ord in entries {
                if ord.limit.is_none() && ord.stop.is_none() {
                    let fill_px = self.apply_slip_spread(bar.close, ord.dir);
                    self.execute_entry(&ord, fill_px, bar.time, bar_idx);
                } else {
                    keep.push(ord);
                }
            }
            self.pending_entries = keep;
        }

        let eq = self.equity(bar.close);
        if eq > self.peak_equity {
            self.peak_equity = eq;
        }
        let dd = (self.peak_equity - eq).max(0.0);
        let dd_pct = if self.peak_equity > 0.0 {
            dd / self.peak_equity * 100.0
        } else {
            0.0
        };
        if dd > self.max_drawdown {
            self.max_drawdown = dd;
        }
        if dd_pct > self.max_drawdown_pct {
            self.max_drawdown_pct = dd_pct;
        }
        if let Some(lim) = self.cfg.max_drawdown_pct_limit {
            if dd_pct >= lim {
                self.halted_by_risk = true;
            }
        }
        if let Some(day_lim) = self.cfg.max_intraday_loss_pct {
            if self.day_start_equity > 0.0
                && (self.day_start_equity - eq) / self.day_start_equity * 100.0 >= day_lim
            {
                self.halted_by_risk = true;
            }
        }
        self.equity_curve.push(EquityPoint {
            bar: bar_idx,
            time: bar.time,
            equity: eq,
            balance: self.balance,
            drawdown: dd,
            drawdown_pct: dd_pct,
        });
    }

    fn walk_bar_ohlc(&mut self, bar_idx: usize, bar: &Bar, apply_spread_on_short: bool) {
        // TradingView's exact intrabar OHLC path heuristic:
        // If open is closer to high than low -> O, H, L, C; otherwise -> O, L, H, C.
        let path = if (bar.high - bar.open).abs() < (bar.open - bar.low).abs() {
            [bar.open, bar.high, bar.low, bar.close]
        } else {
            [bar.open, bar.low, bar.high, bar.close]
        };
        let half_sp = if apply_spread_on_short {
            self.cfg.spread
        } else {
            0.0
        };
        for &px in &path {
            let tk = Tick {
                time_ms: bar.time * 1000,
                bid: px,
                ask: px + half_sp,
            };
            self.check_pending_entries_at_tick(&tk, bar.time, bar_idx);
            self.check_exits_at_tick(&tk, bar.time, bar_idx);
            self.update_excursions_at_price(px);
            if self.cfg.mode == ExecutionMode::RealTicks {
                self.check_margin_stop_out(px, bar.time, bar_idx);
            }
        }
    }

    fn market_fill_price_at_open(&self, bar: &Bar, ticks: &[Tick], dir: Option<Direction>) -> f64 {
        if self.cfg.mode == ExecutionMode::RealTicks && !ticks.is_empty() {
            let target_ms = bar.time * 1000 + self.cfg.execution_delay_ms.max(0);
            let tk = ticks
                .iter()
                .find(|t| t.time_ms >= target_ms)
                .unwrap_or(&ticks[0]);
            return match dir {
                Some(Direction::Long) => tk.ask + self.cfg.slippage_ticks * self.cfg.tick_size,
                Some(Direction::Short) => tk.bid - self.cfg.slippage_ticks * self.cfg.tick_size,
                None => 0.5 * (tk.bid + tk.ask),
            };
        }
        match dir {
            Some(d) => self.apply_slip_spread(bar.open, d),
            None => bar.open,
        }
    }

    fn apply_slip_spread(&self, price: f64, dir: Direction) -> f64 {
        let slip = self.cfg.slippage_ticks * self.cfg.tick_size;
        let sp = if self.cfg.mode == ExecutionMode::RealTicks {
            self.cfg.spread
        } else {
            0.0
        };
        match dir {
            Direction::Long => price + sp + slip,
            Direction::Short => price - slip,
        }
    }

    fn calc_qty(&self, req_qty: Option<f64>, price: f64) -> f64 {
        if let Some(q) = req_qty {
            if q > 0.0 && q.is_finite() {
                return q;
            }
        }
        let eq = self.equity(price).max(0.0);
        match self.cfg.default_qty_type {
            QtyType::Fixed => self.cfg.default_qty_value.max(0.0001),
            QtyType::Cash => {
                if price > 0.0 {
                    (self.cfg.default_qty_value / (price * self.cfg.point_value)).max(0.0001)
                } else {
                    1.0
                }
            }
            QtyType::PercentOfEquity => {
                if price > 0.0 {
                    ((eq * self.cfg.default_qty_value / 100.0) / (price * self.cfg.point_value))
                        .max(0.0001)
                } else {
                    1.0
                }
            }
        }
    }

    fn calc_commission(&self, qty: f64, price: f64) -> f64 {
        match self.cfg.commission_type {
            CommissionType::Percent => {
                qty * price * self.cfg.point_value * (self.cfg.commission_value / 100.0)
            }
            CommissionType::CashPerContract => qty * self.cfg.commission_value,
            CommissionType::CashPerOrder => self.cfg.commission_value,
        }
    }

    fn execute_entry(&mut self, ord: &PendingEntry, fill_price: f64, time: i64, bar_idx: usize) {
        // TradingView `strategy.entry` reverses an opposite position automatically.
        let cur_pos = self.position_size();
        if ord.is_entry && cur_pos != 0.0 && cur_pos.signum() != ord.dir.sign() {
            self.close_matching(None, fill_price, time, bar_idx, &ord.id, "Reverse");
        }
        // Check pyramiding limit on same-direction entries.
        let same_dir_count = self.open_lots.iter().filter(|l| l.dir == ord.dir).count();
        let max_entries = self.cfg.pyramiding.max(1);
        if ord.is_entry && same_dir_count >= max_entries {
            return;
        }
        let qty = self.calc_qty(ord.qty, fill_price);
        let comm = self.calc_commission(qty, fill_price);
        self.balance -= comm;
        self.open_lots.push(OpenLot {
            entry_id: ord.id.clone(),
            dir: ord.dir,
            qty,
            entry_price: fill_price,
            entry_time: time,
            entry_bar: bar_idx,
            comment: ord.comment.clone(),
            commission_in: comm,
            swap_accum: 0.0,
            last_swap_time: time,
            mae_price: fill_price,
            mfe_price: fill_price,
            trail_active: false,
            trail_stop: None,
            best_price: fill_price,
        });
    }

    fn check_pending_entries_at_tick(&mut self, tk: &Tick, time: i64, bar_idx: usize) {
        if self.pending_entries.is_empty() {
            return;
        }
        let mut kept = Vec::new();
        let mut to_fill = Vec::new();
        for ord in std::mem::take(&mut self.pending_entries) {
            let trigger_px = match ord.dir {
                Direction::Long => tk.ask,
                Direction::Short => tk.bid,
            };
            let hit_limit = ord.limit.is_some_and(|l| match ord.dir {
                Direction::Long => trigger_px <= l,
                Direction::Short => trigger_px >= l,
            });
            let hit_stop = ord.stop.is_some_and(|s| match ord.dir {
                Direction::Long => trigger_px >= s,
                Direction::Short => trigger_px <= s,
            });
            if hit_limit {
                to_fill.push((ord.clone(), ord.limit.unwrap()));
            } else if hit_stop {
                let fill = match ord.dir {
                    Direction::Long => {
                        ord.stop.unwrap().max(trigger_px)
                            + self.cfg.slippage_ticks * self.cfg.tick_size
                    }
                    Direction::Short => {
                        ord.stop.unwrap().min(trigger_px)
                            - self.cfg.slippage_ticks * self.cfg.tick_size
                    }
                };
                to_fill.push((ord.clone(), fill));
            } else {
                kept.push(ord);
            }
        }
        self.pending_entries = kept;
        for (ord, px) in to_fill {
            self.execute_entry(&ord, px, time, bar_idx);
        }
    }

    fn check_exits_at_tick(&mut self, tk: &Tick, time: i64, bar_idx: usize) {
        if self.open_lots.is_empty() || self.pending_exits.is_empty() {
            return;
        }
        let tick = self.cfg.tick_size.max(1e-8);
        let slip = self.cfg.slippage_ticks * tick;
        let exits = self.pending_exits.clone();
        let mut i = 0;
        while i < self.open_lots.len() {
            let mut closed_whole = false;
            for ex in &exits {
                if !ex.from_entry.is_empty() && ex.from_entry != self.open_lots[i].entry_id {
                    continue;
                }
                let lot = &mut self.open_lots[i];
                // Long exits on bid; Short exits on ask (fixes B6!).
                let px = match lot.dir {
                    Direction::Long => tk.bid,
                    Direction::Short => tk.ask,
                };
                let s = lot.dir.sign();
                // Update best price & trailing stop
                if (px - lot.best_price) * s > 0.0 {
                    lot.best_price = px;
                }
                if let Some(t_off) = ex.trail_offset {
                    let dist = t_off * tick;
                    let activated = ex.trail_price.is_some_and(|tp| (px - tp) * s >= 0.0)
                        || ex
                            .trail_points
                            .is_some_and(|pts| (px - lot.entry_price) * s >= pts * tick);
                    if activated {
                        lot.trail_active = true;
                    }
                    if lot.trail_active {
                        let candidate = lot.best_price - s * dist;
                        lot.trail_stop = Some(match lot.trail_stop {
                            Some(prev) => {
                                if (candidate - prev) * s > 0.0 {
                                    candidate
                                } else {
                                    prev
                                }
                            }
                            None => candidate,
                        });
                    }
                }

                let stop_level = ex
                    .stop
                    .or_else(|| ex.loss_ticks.map(|lt| lot.entry_price - s * lt * tick));
                let eff_stop = match (stop_level, lot.trail_stop) {
                    (Some(a), Some(b)) => Some(if (b - a) * s > 0.0 { b } else { a }),
                    (a, b) => a.or(b),
                };
                let limit_level = ex
                    .limit
                    .or_else(|| ex.profit_ticks.map(|pt| lot.entry_price + s * pt * tick));

                let hit_stop = eff_stop.is_some_and(|sl| (px - sl) * s <= 0.0);
                let hit_limit = limit_level.is_some_and(|tp| (px - tp) * s >= 0.0);

                if hit_stop || hit_limit {
                    let exit_px = if hit_stop {
                        let sl = eff_stop.unwrap();
                        if (px - sl) * s < 0.0 {
                            px - s * slip
                        } else {
                            sl - s * slip
                        }
                    } else {
                        limit_level.unwrap()
                    };
                    let close_qty = if let Some(q) = ex.qty {
                        q.min(lot.qty)
                    } else if let Some(pct) = ex.qty_percent {
                        (lot.qty * (pct.clamp(0.0, 100.0) / 100.0)).min(lot.qty)
                    } else {
                        lot.qty
                    };
                    if close_qty >= lot.qty - 1e-9 {
                        let removed = self.open_lots.remove(i);
                        self.record_closed(
                            removed,
                            close_qty,
                            exit_px,
                            time,
                            bar_idx,
                            &ex.id,
                            &ex.comment,
                        );
                        closed_whole = true;
                        break;
                    } else if close_qty > 0.0 {
                        let frac = close_qty / lot.qty;
                        let part = OpenLot {
                            qty: close_qty,
                            commission_in: lot.commission_in * frac,
                            swap_accum: lot.swap_accum * frac,
                            ..lot.clone()
                        };
                        lot.qty -= close_qty;
                        lot.commission_in *= 1.0 - frac;
                        lot.swap_accum *= 1.0 - frac;
                        self.record_closed(
                            part,
                            close_qty,
                            exit_px,
                            time,
                            bar_idx,
                            &ex.id,
                            &ex.comment,
                        );
                    }
                }
            }
            if !closed_whole {
                i += 1;
            }
        }
    }

    fn update_excursions_at_price(&mut self, px: f64) {
        for lot in &mut self.open_lots {
            match lot.dir {
                Direction::Long => {
                    if px < lot.mae_price {
                        lot.mae_price = px;
                    }
                    if px > lot.mfe_price {
                        lot.mfe_price = px;
                    }
                }
                Direction::Short => {
                    if px > lot.mae_price {
                        lot.mae_price = px;
                    }
                    if px < lot.mfe_price {
                        lot.mfe_price = px;
                    }
                }
            }
        }
    }

    fn check_margin_stop_out(&mut self, mark_price: f64, time: i64, bar_idx: usize) {
        if self.open_lots.is_empty() || self.cfg.leverage <= 0.0 {
            return;
        }
        let notional: f64 = self
            .open_lots
            .iter()
            .map(|l| l.qty * mark_price * self.cfg.point_value)
            .sum();
        let req_margin = notional / self.cfg.leverage;
        if req_margin <= 0.0 {
            return;
        }
        let eq = self.equity(mark_price);
        let margin_level = eq / req_margin * 100.0;
        if margin_level <= self.cfg.stop_out_pct {
            self.margin_calls += 1;
            self.close_matching(
                None,
                mark_price,
                time,
                bar_idx,
                "StopOut",
                "Margin stop-out",
            );
        }
    }

    fn charge_swap_to(&mut self, now_utc: i64) {
        if self.cfg.swap_long_per_unit_night == 0.0 && self.cfg.swap_short_per_unit_night == 0.0 {
            return;
        }
        for lot in &mut self.open_lots {
            let offset = dst_broker_offset_utc(now_utc);
            let first = (lot.last_swap_time + offset).div_euclid(86_400);
            let last = (now_utc + offset).div_euclid(86_400);
            if last > first {
                let mut nights = 0.0;
                for d in first..last {
                    let wd = (d + 3).rem_euclid(7) as u8;
                    if wd >= 5 {
                        continue;
                    }
                    nights += if self.cfg.triple_swap_weekday == Some(wd) {
                        3.0
                    } else {
                        1.0
                    };
                }
                let rate = match lot.dir {
                    Direction::Long => self.cfg.swap_long_per_unit_night,
                    Direction::Short => self.cfg.swap_short_per_unit_night,
                };
                lot.swap_accum += nights * rate * lot.qty;
                lot.last_swap_time = now_utc;
            }
        }
    }

    fn close_matching(
        &mut self,
        entry_id: Option<&str>,
        exit_px: f64,
        time: i64,
        bar_idx: usize,
        exit_id: &str,
        comment: &str,
    ) {
        let mut i = 0;
        while i < self.open_lots.len() {
            let matches =
                entry_id.is_none_or(|id| id.is_empty() || self.open_lots[i].entry_id == id);
            if matches {
                let lot = self.open_lots.remove(i);
                let qty = lot.qty;
                self.record_closed(lot, qty, exit_px, time, bar_idx, exit_id, comment);
            } else {
                i += 1;
            }
        }
    }

    fn record_closed(
        &mut self,
        lot: OpenLot,
        qty: f64,
        exit_px: f64,
        exit_time: i64,
        exit_bar: usize,
        exit_id: &str,
        exit_comment: &str,
    ) {
        let gross = (exit_px - lot.entry_price) * lot.dir.sign() * qty * self.cfg.point_value;
        let comm_out = self.calc_commission(qty, exit_px);
        let total_comm = lot.commission_in + comm_out;
        let net = gross - comm_out + lot.swap_accum;
        self.balance += net;
        let trade_net = gross - total_comm + lot.swap_accum;
        let notional = (lot.entry_price * qty * self.cfg.point_value).abs();
        let ret_pct = if notional > 0.0 {
            trade_net / notional * 100.0
        } else {
            0.0
        };
        let mae = (lot.mae_price - lot.entry_price) * lot.dir.sign() * qty * self.cfg.point_value;
        let mfe = (lot.mfe_price - lot.entry_price) * lot.dir.sign() * qty * self.cfg.point_value;
        self.closed_trades.push(ClosedTrade {
            entry_id: lot.entry_id,
            exit_id: exit_id.into(),
            direction: lot.dir,
            qty,
            entry_bar: lot.entry_bar,
            exit_bar,
            entry_time: lot.entry_time,
            exit_time,
            entry_price: lot.entry_price,
            exit_price: exit_px,
            gross_profit: gross,
            commission: total_comm,
            swap: lot.swap_accum,
            net_profit: trade_net,
            return_pct: ret_pct,
            mae: mae.min(0.0),
            mfe: mfe.max(0.0),
            entry_comment: lot.comment,
            exit_comment: exit_comment.into(),
        });
    }
}

/// DST-aware broker server UTC offset (MT5 standard EET UTC+2 winter / EEST UTC+3 US-aligned summer,
/// second Sunday of March to first Sunday of November). Fixes B7.
pub fn dst_broker_offset_utc(utc_seconds: i64) -> i64 {
    let (y, m, d, wd) = civil_from_unix(utc_seconds);
    let _ = y;
    let in_dst = if m > 3 && m < 11 {
        true
    } else if m == 3 {
        // Second Sunday of March: day - ((wd + 1) % 7) gives previous Sunday
        let prev_sun = d as i32 - ((wd as i32 + 1) % 7);
        prev_sun >= 8
    } else if m == 11 {
        let prev_sun = d as i32 - ((wd as i32 + 1) % 7);
        prev_sun < 1
    } else {
        false
    };
    if in_dst { 3 * 3600 } else { 2 * 3600 }
}

/// Returns (year, month 1..12, day 1..31, weekday 0=Mon..6=Sun).
pub fn civil_from_unix(utc: i64) -> (i32, u32, u32, u32) {
    let days = utc.div_euclid(86_400);
    let wd = (days + 3).rem_euclid(7) as u32;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i32 + era as i32 * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d, wd)
}
