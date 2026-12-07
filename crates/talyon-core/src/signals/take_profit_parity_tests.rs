//! The take-profit plan, run by the live desk against the sim broker and by
//! the replay against the same ticks, must come out the same: the same shares
//! closed at the same prices, the same carried remainders, the same stops.
//! A replay that disagrees with the desk is measuring a strategy nobody runs.

use super::*;
use crate::candles::BarStore;
use crate::engine::{ArmAck, now_ms};
use crate::ledger::Ledger;
use crate::model::DealEntry;
use crate::settings::{Settings, TransportConfig};
use crate::signals::replay::{self, Exit, Message, Tick, Ticks};
use crate::signals::take_profit::{Step, StopAfter};
use crate::signals::{ChannelConfig, Mode};
use crate::transport::{Transport, sim::SimTransport};
use std::sync::Arc;

const SPREAD: f64 = 0.2;

fn channel() -> ChannelConfig {
    let mut c = ChannelConfig::risk_sized(-7, "plan test");
    c.mode = Mode::Auto;
    c.default_symbol = "XAUUSD".into();
    // Breakeven and the trail are off unless a test turns them on.
    c.breakeven_at_pips = 1e9;
    c
}

/// A message posted on the tick at `at`: its id, the message it replies to,
/// and its text. The first opens the trade.
struct Post {
    at: usize,
    id: i64,
    reply_to: Option<i64>,
    text: &'static str,
}

fn call(at: usize, text: &'static str) -> Vec<Post> {
    vec![Post {
        at,
        id: 1,
        reply_to: None,
        text,
    }]
}

/// Every close the desk made, as (price, lots), and the basket's result in
/// pips counted in units of its first leg's lots.
async fn live(
    cfg: &ChannelConfig,
    text: &'static str,
    bids: &[f64],
    at: usize,
) -> (Vec<(f64, f64)>, f64) {
    live_posts(cfg, &call(at, text), bids).await
}

async fn live_posts(cfg: &ChannelConfig, posts: &[Post], bids: &[f64]) -> (Vec<(f64, f64)>, f64) {
    let (closes, pips, _) = live_handled(cfg, posts, bids).await;
    (closes, pips)
}

/// The same, with what the desk made of each post.
async fn live_handled(
    cfg: &ChannelConfig,
    posts: &[Post],
    bids: &[f64],
) -> (Vec<(f64, f64)>, f64, Vec<(i64, Handled)>) {
    let mut outcomes = Vec::new();
    let sim = SimTransport::new(100_000.0);
    sim.push_tick("XAUUSD", bids[0], bids[0] + SPREAD, now_ms());
    let mut settings = Settings::default();
    settings.transport = TransportConfig::Sim;
    settings.signal_channels.push(cfg.clone());
    let engine = Engine::new(
        "plan-parity",
        settings,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    engine.refresh_snapshot().await.unwrap();
    engine
        .arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
    for (i, bid) in bids.iter().enumerate() {
        sim.push_tick("XAUUSD", *bid, bid + SPREAD, now_ms());
        engine.refresh_snapshot().await.unwrap();
        for p in posts.iter().filter(|p| p.at == i) {
            let msg = Inbound {
                channel_id: cfg.id,
                channel: cfg.name.clone(),
                message_id: p.id,
                reply_to: p.reply_to,
                text: p.text.into(),
                ..Default::default()
            };
            let handled = engine.on_signal(msg).await;
            if p.id == 1 {
                assert!(matches!(handled, Handled::Placed { .. }), "{handled:?}");
            }
            outcomes.push((p.id, handled));
            engine.refresh_snapshot().await.unwrap();
        }
        engine.manage_signal_baskets().await;
    }
    let deals = sim.deals(0, i64::MAX).await.unwrap();
    let opened: Vec<_> = deals.iter().filter(|d| d.entry == DealEntry::In).collect();
    let unit = opened.first().map(|d| d.volume).unwrap_or(1.0);
    let pip = SymbolSpec::xauusd().pip_size();
    let mut closes = Vec::new();
    let mut pips = 0.0;
    for d in deals.iter().filter(|d| d.entry == DealEntry::Out) {
        let open = opened
            .iter()
            .find(|o| o.position_id == d.position_id)
            .unwrap();
        pips += (d.price - open.price) * open.side.sign() / pip * d.volume / unit;
        closes.push((d.price, (d.volume * 100.0).round() / 100.0));
    }
    (closes, pips, outcomes)
}

fn replayed(cfg: &ChannelConfig, text: &'static str, bids: &[f64], at: usize) -> replay::Trade {
    replayed_posts(cfg, &call(at, text), bids)
}

fn replayed_posts(cfg: &ChannelConfig, posts: &[Post], bids: &[f64]) -> replay::Trade {
    let trades = replayed_all(cfg, posts, bids);
    assert_eq!(trades.len(), 1, "{trades:?}");
    trades[0].clone()
}

fn replayed_all(cfg: &ChannelConfig, posts: &[Post], bids: &[f64]) -> Vec<replay::Trade> {
    let base = 1_800_000_000_000i64;
    let ticks: Vec<Tick> = bids
        .iter()
        .enumerate()
        .map(|(i, b)| Tick {
            ms: base + i as i64 * 1000,
            bid: (b * 100.0).round() as u32,
            ask: ((b + SPREAD) * 100.0).round() as u32,
        })
        .collect();
    let messages: Vec<Message> = posts
        .iter()
        .map(|p| Message {
            edited: None,
            id: p.id,
            at: base / 1000 + p.at as i64,
            reply_to: p.reply_to,
            topic: None,
            text: p.text.into(),
        })
        .collect();
    replay::replay_on(
        &messages,
        &Ticks {
            ticks: &ticks,
            point: 0.01,
        },
        cfg,
        &SymbolSpec::xauusd(),
    )
}

fn close_to(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// One 0.03 leg, 20% at TP1 and 30% at TP2, the rest to the broker's TP3.
/// 20% of 0.03 is under the minimum lot, so TP1 closes nothing and carries
/// it; at TP2 half is owed, 0.015, and 0.01 closes. The other 0.02 rides the
/// ladder to TP3.
#[tokio::test]
async fn a_carried_share_closes_at_the_next_target_live_and_in_the_replay() {
    let mut cfg = channel();
    cfg.risk_pct = 0.031; // 0.03 lots on a $10 stop at 100k
    cfg.take_profit_plan = vec![
        Step {
            target: 1,
            close_pct: 20.0,
            stop_after: StopAfter::Keep,
        },
        Step {
            target: 2,
            close_pct: 30.0,
            stop_after: StopAfter::Breakeven,
        },
    ];
    let text = "XAUUSD BUY NOW\nSL 1990\nTP 2005\nTP 2010\nTP 2020";
    let bids = [
        2000.0, 2000.0, 2003.0, 2005.0, 2007.0, 2010.0, 2012.0, 2020.0, 2021.0,
    ];
    let (closes, live_pips) = live(&cfg, text, &bids, 1).await;
    assert_eq!(
        closes,
        vec![(2010.0, 0.01), (2020.0, 0.02)],
        "live closed {closes:?}"
    );
    let t = replayed(&cfg, text, &bids, 1);
    assert_eq!(t.reason, Exit::Target);
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
    // 0.01 at +98 pips and 0.02 at +198, in units of 0.03.
    assert!(
        close_to(live_pips, (98.0 + 2.0 * 198.0) / 3.0),
        "{live_pips}"
    );
}

/// Three layers of 0.01, half at TP1 and a fifth at TP2, the stop to
/// breakeven after TP1 and to TP1 after TP2, the ladder off so the plan alone
/// moves it. The deepest layer closes first, then the next; the last is
/// stopped at TP1 on the way back.
#[tokio::test]
async fn shares_come_off_the_deepest_layers_and_the_runner_is_stopped_at_tp1() {
    let mut cfg = channel();
    cfg.risk_pct = 0.03;
    cfg.range_layers = 3;
    cfg.max_layers = 3;
    cfg.exit.ladder = false;
    cfg.exit.lock_at_first_pips = None;
    cfg.exit.broker_target = 0;
    cfg.take_profit_plan = vec![
        Step {
            target: 1,
            close_pct: 50.0,
            stop_after: StopAfter::Breakeven,
        },
        Step {
            target: 2,
            close_pct: 20.0,
            stop_after: StopAfter::PreviousTarget,
        },
    ];
    let text = "BUY GOLD 2000-1996\nSL 1990\nTP 2004\nTP 2008\nTP 2015";
    let bids = [
        2001.0, 2001.0, 1999.8, 1997.8, 1995.8, 2000.0, 2004.0, 2006.0, 2008.0, 2006.0, 2004.0,
        2003.0,
    ];
    let (closes, live_pips) = live(&cfg, text, &bids, 1).await;
    assert_eq!(
        closes,
        vec![(2004.0, 0.01), (2008.0, 0.01), (2004.0, 0.01)],
        "live closed {closes:?}"
    );
    let t = replayed(&cfg, text, &bids, 1);
    assert_eq!((t.legs, t.reason), (3, Exit::Trail));
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
    // 1996 out at +80, 1998 at +100, 2000 stopped at TP1 for +40.
    assert!(close_to(live_pips, 220.0), "{live_pips}");
}

/// A minimum-lot trade cannot be split at all: every share is carried and the
/// whole position stays on as the runner, under the stops the steps set.
#[tokio::test]
async fn a_minimum_lot_trade_keeps_everything_as_the_runner() {
    let mut cfg = channel();
    cfg.risk_pct = 0.011;
    cfg.exit.broker_target = 0;
    cfg.take_profit_plan = vec![
        Step {
            target: 1,
            close_pct: 50.0,
            stop_after: StopAfter::Breakeven,
        },
        Step {
            target: 2,
            close_pct: 20.0,
            stop_after: StopAfter::PreviousTarget,
        },
    ];
    let text = "XAUUSD BUY NOW\nSL 1990\nTP 2005\nTP 2010\nTP 2020";
    let bids = [2000.0, 2000.0, 2005.0, 2010.0, 2007.0, 2005.0, 2004.0];
    let (closes, live_pips) = live(&cfg, text, &bids, 1).await;
    assert_eq!(
        closes,
        vec![(2005.0, 0.01)],
        "one close, at the TP1 stop: {closes:?}"
    );
    let t = replayed(&cfg, text, &bids, 1);
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
}

/// Trailing, the broker's take-profit is pushed a trail step further out
/// only once price is past the call's last target (owner, 22 Nov: pushed on
/// every approach, targets "seemed way too high"). Before that the channel's
/// targets stand, live and in the replay: TP1 at 2005 stays where the channel
/// put it although price comes within a step of it, and the trade leaves there.
#[tokio::test]
async fn trailing_leaves_the_take_profit_alone_short_of_the_last_target_live_and_in_the_replay() {
    let mut cfg = channel();
    cfg.risk_pct = 0.03;
    cfg.breakeven_at_pips = 20.0;
    cfg.trail_pips = 30.0;
    cfg.trail_step_pips = 5.0;
    cfg.exit.broker_target = 1;
    cfg.exit.lock_at_first_pips = None;
    cfg.exit.ladder = false;
    let text = "XAUUSD BUY NOW
SL 1990
TP 2005
TP 2010";
    let bids = [
        2000.0, 2000.0, 2002.5, 2004.0, 2005.5, 2007.0, 2008.5, 2006.0, 2005.5, 2005.0,
    ];
    let (closes, live_pips) = live(&cfg, text, &bids, 1).await;
    assert_eq!(
        closes.iter().map(|c| c.0).collect::<Vec<_>>(),
        vec![2005.0],
        "live closed {closes:?}"
    );
    let t = replayed(&cfg, text, &bids, 1);
    assert_eq!((t.reason, t.exit), (Exit::Target, 2005.0));
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
}

/// "Close half": live closes half of what is open on the broker's volume
/// step, at the market, and the rest runs to its target. The replay closes
/// the same half at the same price instead of the whole basket.
#[tokio::test]
async fn close_half_closes_half_live_and_in_the_replay() {
    let mut cfg = channel();
    cfg.risk_pct = 0.041; // 0.04 lots on a $10 stop at 100k
    let posts = [
        Post {
            at: 1,
            id: 1,
            reply_to: None,
            text: "XAUUSD BUY NOW\nSL 1990\nTP 2005\nTP 2010",
        },
        Post {
            at: 4,
            id: 2,
            reply_to: Some(1),
            text: "Close half",
        },
    ];
    let bids = [
        2000.0, 2000.0, 2002.0, 2004.0, 2004.0, 2006.0, 2008.0, 2010.0,
    ];
    let (closes, live_pips) = live_posts(&cfg, &posts, &bids).await;
    assert_eq!(
        closes,
        vec![(2004.0, 0.02), (2010.0, 0.02)],
        "live closed {closes:?}"
    );
    let t = replayed_posts(&cfg, &posts, &bids);
    assert_eq!((t.reason, t.legs), (Exit::Target, 1));
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
    assert!(close_to(live_pips, 19.0 + 49.0), "{live_pips}");
}

/// A minimum lot has no half to close: live tightens the stop to bank what
/// the half would have, and the replay does the same.
#[tokio::test]
async fn close_half_on_a_minimum_lot_tightens_the_stop_live_and_in_the_replay() {
    let mut cfg = channel();
    cfg.risk_pct = 0.011;
    let posts = [
        Post {
            at: 1,
            id: 1,
            reply_to: None,
            text: "XAUUSD BUY NOW\nSL 1990\nTP 2005\nTP 2010",
        },
        Post {
            at: 4,
            id: 2,
            reply_to: Some(1),
            text: "Close half",
        },
    ];
    let bids = [
        2000.0, 2000.0, 2002.0, 2004.0, 2004.0, 2001.0, 1997.0, 1995.0,
    ];
    let (closes, live_pips) = live_posts(&cfg, &posts, &bids).await;
    assert_eq!(closes, vec![(1997.0, 0.01)], "live closed {closes:?}");
    let t = replayed_posts(&cfg, &posts, &bids);
    assert_eq!((t.reason, t.exit), (Exit::Stop, 1997.0));
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
}

/// A relayer that fills after TP1 joins what the plan's shares are of. 0.19
/// lots, half at TP1 (0.09 closes); the relayer adds 0.07 on the pull-back,
/// sized from what is left of the budget; at TP2 70% of 0.26 is owed less
/// the 0.09 gone, so 0.09 closes -- not the 0.11 a basis of 0.19 would have
/// asked for. The rest goes at the broker's TP3, live and in the replay.
#[tokio::test]
async fn a_relayer_after_tp1_joins_the_plan_live_and_in_the_replay() {
    let mut cfg = channel();
    cfg.risk_pct = 0.2;
    cfg.exit.ladder = false;
    cfg.exit.lock_at_first_pips = None;
    cfg.take_profit_plan = vec![
        Step {
            target: 1,
            close_pct: 50.0,
            stop_after: StopAfter::Keep,
        },
        Step {
            target: 2,
            close_pct: 20.0,
            stop_after: StopAfter::Keep,
        },
    ];
    let posts = [
        Post {
            at: 1,
            id: 1,
            reply_to: None,
            text: "XAUUSD BUY NOW\nSL 1990\nTP 2005\nTP 2010\nTP 2020",
        },
        Post {
            at: 4,
            id: 2,
            reply_to: Some(1),
            text: "Relayer",
        },
    ];
    let bids = [
        2000.0, 2000.0, 2005.0, 2003.0, 2003.0, 2006.0, 2010.0, 2015.0, 2020.0,
    ];
    let (closes, live_pips) = live_posts(&cfg, &posts, &bids).await;
    let at = |price: f64| {
        closes
            .iter()
            .filter(|c| c.0 == price)
            .map(|c| c.1)
            .sum::<f64>()
    };
    assert!(
        close_to(at(2005.0), 0.09) && close_to(at(2010.0), 0.09) && close_to(at(2020.0), 0.08),
        "live closed {closes:?}"
    );
    let t = replayed_posts(&cfg, &posts, &bids);
    assert_eq!((t.reason, t.legs), (Exit::Target, 2));
    assert!(
        close_to(t.pips * t.units, live_pips),
        "replay {} vs live {live_pips}",
        t.pips * t.units
    );
    assert!(
        close_to(
            live_pips,
            (0.09 * 48.0 + 0.09 * 98.0 + 0.01 * 198.0 + 0.07 * 168.0) / 0.19
        ),
        "{live_pips}"
    );
}
