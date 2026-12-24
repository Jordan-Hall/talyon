use super::*;
use crate::transport::sim::SimTransport;

fn engine(sim: &SimTransport) -> Arc<Engine> {
    let mut s = Settings::default();
    s.transport = crate::settings::TransportConfig::Sim;
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    ledger.activate_account(1, "Sim").unwrap();
    Engine::new(
        "test",
        s,
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    )
}

#[test]
fn news_releases_have_stable_identity_without_cross_currency_or_schedule_collisions() {
    use crate::calendar::{Calendar, Event as CalendarEvent};
    let sim = SimTransport::new(10_000.0);
    let engine = engine(&sim);
    let mut events = engine.subscribe();
    let release = CalendarEvent {
        name: "CPI".into(),
        currency: "USD".into(),
        importance: "high".into(),
        timestamp: 1000.0,
        actual: Some("3.6%".into()),
        forecast: Some("3.2%".into()),
        previous: Some("3.0%".into()),
    };
    let mut calendar = Calendar {
        events: vec![
            release.clone(),
            CalendarEvent {
                currency: "CAD".into(),
                ..release.clone()
            },
            CalendarEvent {
                timestamp: 1001.0,
                ..release.clone()
            },
        ],
        updated_ts: 1100.0,
    };
    engine.announce_calendar_releases(&calendar, 1100);
    let mut ids = std::collections::HashSet::new();
    for _ in 0..3 {
        let event = events.try_recv().unwrap();
        let serialized = serde_json::to_value(&event).unwrap();
        let Event::NewsReleased {
            release_id,
            scheduled_ts,
            actual,
            ..
        } = event
        else {
            panic!("expected a release");
        };
        assert!(release_id.starts_with("news-") && release_id.len() == 69);
        assert!(ids.insert(release_id.clone()));
        assert_eq!(serialized["release_id"], release_id);
        assert_eq!(serialized["scheduled_ts"], scheduled_ts);
        assert_eq!(actual, "3.6");
    }
    assert!(events.try_recv().is_err());
    // A corrected figure is the same scheduled release, not a second alert.
    calendar.events[0].actual = Some("3.7%".into());
    engine.announce_calendar_releases(&calendar, 1101);
    assert!(events.try_recv().is_err());
    let first = news_release_identity(&calendar.readings(1101)[0]);
    assert!(ids.contains(&first));
    assert!(!engine.armed());
}

#[test]
fn a_rolling_news_window_keeps_every_release_without_repeating_alerts() {
    use crate::calendar::{Calendar, Event as CalendarEvent};
    let sim = SimTransport::new(10_000.0);
    let engine = engine(&sim);
    let mut events = engine.subscribe();
    let calendar = Calendar {
        events: (0..513)
            .map(|index| CalendarEvent {
                name: format!("Release {index}"),
                currency: "USD".into(),
                importance: "high".into(),
                timestamp: 1000.0,
                actual: Some("1".into()),
                ..CalendarEvent::default()
            })
            .collect(),
        updated_ts: 1100.0,
    };
    engine.announce_calendar_releases(&calendar, 1100);
    assert_eq!(engine.announced_news.lock().unwrap().len(), 513);
    for _ in 0..513 {
        assert!(matches!(
            events.try_recv().unwrap(),
            Event::NewsReleased { .. }
        ));
    }
    engine.announce_calendar_releases(&calendar, 1101);
    assert!(
        events.try_recv().is_err(),
        "overflow must not turn the entire calendar into repeated notifications"
    );
    let next = Calendar {
        events: vec![CalendarEvent {
            name: "Next release".into(),
            timestamp: 2001.0,
            actual: Some("2".into()),
            importance: "Low".into(),
            ..CalendarEvent::default()
        }],
        updated_ts: 2100.0,
    };
    engine.announce_calendar_releases(&next, 2100);
    assert_eq!(engine.announced_news.lock().unwrap().len(), 1);
    let Event::NewsReleased {
        scheduled_ts,
        importance,
        ..
    } = events.try_recv().unwrap()
    else {
        panic!("expected the next release");
    };
    assert_eq!(scheduled_ts, 2001.0);
    assert_eq!(importance, "low");
    assert!(events.try_recv().is_err());
}
fn market(id: &str, volume: f64) -> MutateRequest {
    MutateRequest {
        client_mutation_id: id.into(),
        command: BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume,
            sl: 1990.0,
            tp: 0.0,
            comment: String::new(),
        },
        risk_cash: Some(100.0),
    }
}
async fn ready(balance: f64) -> (SimTransport, Arc<Engine>) {
    let sim = SimTransport::new(balance);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    (sim, e)
}

/// Protections start off since 3 Oct; the tests about a protection turn it on
/// as an owner would (the 10% open-risk cap, one direction per symbol).
pub(crate) fn protect(e: &Engine) {
    let mut s = e.settings();
    s.account_risk_cap_pct = 10.0;
    s.allow_hedging = false;
    e.update_settings(s).unwrap();
}

#[tokio::test]
async fn protections_start_off_and_a_zero_cap_is_no_cap() {
    let s = Settings::default();
    assert_eq!(
        (
            s.account_risk_cap_pct,
            s.signal_daily_loss_pct,
            s.allow_hedging,
            s.forbid_hedging,
            s.signals_keep_all_layers
        ),
        (0.0, 0.0, false, false, true)
    );
    assert!(
        !s.daily_target.enabled
            && !s.news_blackout.enabled
            && !s.admission.require_walkforward
            && !s.auto_cull.enabled
            && !s.risk_override.enabled
    );
    // The stale-price check stays on: it has a threshold, not a switch.
    assert_eq!((s.max_quote_age_ms, s.max_stale_ms), (60_000, 5_000));
    // A trade far beyond what a 10% cap allows goes through with the cap off...
    let (sim, e) = ready(1_000.0).await;
    assert!(
        e.mutate(market("big", 0.1)).await.unwrap().ok,
        "no cap: the broker's margin is the limit"
    );
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    // ...and is refused once the owner turns the cap on.
    let (_, e) = ready(1_000.0).await;
    protect(&e);
    assert!(matches!(
        e.mutate(market("big", 0.1)).await,
        Err(EngineError::RiskCap)
    ));
}

#[test]
fn old_protection_defaults_retire_once_but_chosen_values_stay() {
    let mut old: Settings = serde_json::from_str(
        r#"{"account_risk_cap_pct":10.0,"signal_daily_loss_pct":10.0,
        "allow_hedging":false,"forbid_hedging":false,"signals_keep_all_layers":false}"#,
    )
    .unwrap();
    let moved = old.retire_old_protection_defaults();
    assert_eq!(
        moved,
        vec![
            "account_risk_cap_pct",
            "signal_daily_loss_pct",
            "signals_keep_all_layers"
        ]
    );
    assert_eq!(
        (
            old.account_risk_cap_pct,
            old.signal_daily_loss_pct,
            old.allow_hedging,
            old.signals_keep_all_layers
        ),
        (0.0, 0.0, false, true),
        "hedging stays off: the owner's 30 Sep rule"
    );
    let mut chosen: Settings = serde_json::from_str(
        r#"{"account_risk_cap_pct":4.0,"signal_daily_loss_pct":6.0,
        "allow_hedging":false,"forbid_hedging":true}"#,
    )
    .unwrap();
    assert_eq!(
        chosen.retire_old_protection_defaults(),
        vec!["signals_keep_all_layers"],
        "a no-hedging account keeps its choice"
    );
    assert_eq!(
        (
            chosen.account_risk_cap_pct,
            chosen.signal_daily_loss_pct,
            chosen.allow_hedging,
            chosen.forbid_hedging
        ),
        (4.0, 6.0, false, true)
    );
    // Out of range thresholds are refused, not silently clamped.
    let mut s = Settings::default();
    s.max_quote_age_ms = 0;
    assert!(
        s.validate()
            .unwrap_err()
            .contains("stale-price check stays on")
    );
    s.max_quote_age_ms = 300_001;
    assert!(s.validate().is_err());
    s.max_quote_age_ms = 5_000;
    assert!(s.validate().is_ok());
}

#[test]
fn broker_day_counts_the_brokers_midnight_not_utc() {
    let t = 1_789_515_000;
    assert_eq!(broker_day(t, 0), "2026-09-15");
    assert_eq!(broker_day(t, 3 * 3600), "2026-09-16");
    assert_eq!(broker_day(t, -3 * 3600), "2026-09-15");
}
#[test]
fn civil_dates_survive_leap_years_and_epochs() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(-1), (1969, 12, 31));
    assert_eq!(civil_from_days(59), (1970, 3, 1));
    assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    assert_eq!(civil_from_days(20_000), (2024, 10, 4));
}
#[tokio::test]
async fn the_news_pause_stops_automatic_entries_and_leaves_hand_trades_alone() {
    let (_sim, e) = ready(10_000.0).await;
    // A high-impact US release five minutes away, as the engine's saved calendar.
    let dir = std::env::temp_dir().join(format!("gd-news-pause-{}", now_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    let now = now_ms() / 1000;
    std::fs::write(dir.join("news_calendar.json"), format!(
        r#"{{"events":[{{"name":"US CPI","currency":"USD","importance":"high","timestamp":{}}}],"updated_ts":{}}}"#, now + 300, now)).unwrap();
    e.news.attach_dir(&dir);
    // Off by default: an automatic entry goes through.
    assert!(
        e.mutate(market("st:s1:XAUUSD:M15:1", 0.01))
            .await
            .unwrap()
            .ok
    );
    let mut s = e.settings();
    s.news_blackout.enabled = true;
    e.update_settings(s).unwrap();
    let refused = e
        .mutate(market("st:s1:XAUUSD:M15:2", 0.01))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("news pause") && refused.contains("US CPI"),
        "{refused}"
    );
    assert!(
        e.mutate(market("by-hand-1", 0.01)).await.unwrap().ok,
        "a trade placed by hand is the trader's call"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn a_strategys_order_carries_its_name_after_the_tag_and_hash() {
    let order = |comment: &str| BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        sl: 0.0,
        tp: 0.0,
        comment: comment.into(),
    };
    let comment = |c: &BrokerCommand| match c {
        BrokerCommand::Market { comment, .. } => comment.clone(),
        _ => String::new(),
    };
    let mut cmd = order("st:s1f0c9");
    tag_comment(&mut cmd, "st:s1f0c9:XAUUSD:M15:900");
    let tagged = comment(&cmd);
    name_comment(&mut cmd, "London  gold: breakout (v2)");
    let named = comment(&cmd);
    assert_eq!(
        named,
        format!("{tagged} London gold"),
        "cut to the 31 characters MT5 keeps, with no trailing space"
    );
    assert!(named.len() <= 31);
    assert_eq!(
        named.split('#').next(),
        Some("st:s1f0c9"),
        "the tag everything matches on is untouched"
    );
    // No room for three characters: nothing is added. A trade that is not a strategy's is never named.
    let mut long = order("st:s1f0c9a7be32xx");
    tag_comment(&mut long, "st:s1f0c9a7be32xx:XAUUSD:M15:900");
    let before = comment(&long);
    name_comment(&mut long, "London gold");
    assert!(comment(&long).len() <= 31 && comment(&long).starts_with(&before));
    let mut own = order("mobile");
    tag_comment(&mut own, "mobile-1");
    let before = comment(&own);
    name_comment(&mut own, "London gold");
    assert_eq!(comment(&own), before);
}
#[tokio::test]
async fn today_keeps_the_days_start_its_equity_line_and_the_tightest_loss_limit() {
    let (_sim, e) = ready(10_000.0).await;
    e.refresh_snapshot().await.unwrap();
    let today = e.state().today.expect("an account has been read");
    assert!((today.start_equity - 10_000.0).abs() < 1e-9);
    assert_eq!(
        today.equity.len(),
        2,
        "the first sample of the day, then equity now"
    );
    assert_eq!(today.loss_limit_pct, 0.0, "no limit is on by default");
    e.settings.write().unwrap().signal_daily_loss_pct = 5.0;
    let copies = e.today_state().unwrap();
    assert_eq!((copies.loss_limit_pct, copies.loss_limit_all), (5.0, false));
    // A second read inside five minutes adds no sample.
    e.refresh_snapshot().await.unwrap();
    let t = e.today_state().unwrap();
    assert_eq!(t.equity.len(), 2);
    assert_eq!(t.equity_ms.len(), 2, "every sample carries its time");
    assert!(t.equity_ms.windows(2).all(|w| w[0] <= w[1]));
    assert!(
        e.today_state().unwrap().days.is_empty(),
        "no earlier day kept yet"
    );
}
#[tokio::test]
async fn today_carries_each_earlier_days_close_oldest_first() {
    let (_sim, e) = ready(10_000.0).await;
    e.refresh_snapshot().await.unwrap();
    let day = now_ms() / 86_400_000;
    // Two earlier days kept, one with two samples (its last counts), and one long gone.
    e.ledger
        .kv_set(
            &format!("day_equity:{}", day - 3),
            "[[1,9800.0],[2,9900.0]]",
        )
        .unwrap();
    e.ledger
        .kv_set(&format!("day_equity:{}", day - 1), "[[1,9950.0]]")
        .unwrap();
    e.ledger
        .kv_set(&format!("day_equity:{}", day - 400), "[[1,5000.0]]")
        .unwrap();
    let days = e.today_state().unwrap().days;
    assert_eq!(
        days.iter().map(|d| d.equity).collect::<Vec<_>>(),
        vec![9900.0, 9950.0]
    );
    assert_eq!(days[0].day_ms, (day - 3) * 86_400_000);
}
#[tokio::test]
async fn daily_target_establishes_the_day_then_latches_on_the_gain() {
    let (sim, e) = ready(10_000.0).await;
    {
        let mut s = e.settings.write().unwrap();
        s.daily_target.enabled = true;
        s.daily_target.target_pct = 1.0;
    }
    e.refresh_snapshot().await.unwrap();
    let day = e.daily_target_state().unwrap();
    assert!((day.start_equity - 10_000.0).abs() < 1e-9);
    assert!(!day.hit);
    // 0.1 lot is $102 initial risk; the old test understated a 1-lot order.
    e.mutate(market("m1", 0.1)).await.unwrap();
    sim.push_tick("XAUUSD", 2015.0, 2015.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    assert!(e.daily_target_state().unwrap().hit);
    sim.push_tick("XAUUSD", 2001.0, 2001.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    assert!(e.daily_target_state().unwrap().hit);
}
/// 22 Nov: "daily take profit when I've not even hit". The day's start was
/// the midnight balance alone, so a trade carried over midnight already in
/// profit counted as today's gain and banked the day on the first read.
#[tokio::test]
async fn a_trade_carried_over_midnight_in_profit_does_not_bank_the_day() {
    let (sim, e) = ready(10_000.0).await;
    e.mutate(market("m1", 0.1)).await.unwrap();
    let ticket = sim.snapshot_sync().positions[0].ticket;
    sim.backdate_position(ticket, now_ms() / 1000 - 2 * 86_400);
    sim.push_tick("XAUUSD", 2015.0, 2015.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    {
        let mut s = e.settings.write().unwrap();
        s.daily_target.enabled = true;
        s.daily_target.target_pct = 1.0;
    }
    e.refresh_snapshot().await.unwrap();
    let day = e.daily_target_state().unwrap();
    assert!(
        !day.hit,
        "yesterday's open profit banked today: start {}",
        day.start_equity
    );
    assert!(
        day.gain_pct.abs() < 0.01,
        "the carried trade's profit so far is not today's gain: {}",
        day.gain_pct
    );
    // What the carried trade makes from here on is today's.
    sim.push_tick("XAUUSD", 2030.0, 2030.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    assert!(e.daily_target_state().unwrap().hit);
}

/// The same trade closed today: its whole profit lands in today's deals, but
/// the part it made before midnight is not today's.
#[tokio::test]
async fn a_carried_trade_closed_today_does_not_bank_the_day() {
    let (sim, e) = ready(10_000.0).await;
    e.mutate(market("m1", 0.1)).await.unwrap();
    let ticket = sim.snapshot_sync().positions[0].ticket;
    sim.backdate_position(ticket, now_ms() / 1000 - 2 * 86_400);
    sim.push_tick("XAUUSD", 2015.0, 2015.2, now_ms());
    sim.send(
        &BrokerCommand::ClosePosition {
            ticket,
            volume: None,
        },
        "carried-close",
    )
    .await
    .unwrap();
    e.refresh_snapshot().await.unwrap();
    assert!(
        sim.snapshot_sync().balance > 10_100.0,
        "the close banked the profit"
    );
    {
        let mut s = e.settings.write().unwrap();
        s.daily_target.enabled = true;
        s.daily_target.target_pct = 1.0;
    }
    e.refresh_snapshot().await.unwrap();
    assert!(!e.daily_target_state().unwrap().hit);
}
#[tokio::test]
async fn a_lease_that_lapsed_while_the_phone_slept_is_renewed_without_a_disarm() {
    let (_, e) = ready(10_000.0).await;
    assert!(e.armed());
    let mut rx = e.subscribe();
    // The heartbeat last ran over a minute ago: the lease lapsed, nobody took it.
    let past = now_ms() - 90_000;
    assert!(e.ledger.heartbeat(&e.engine_id, past, LEASE_TTL_S).unwrap());
    assert!(e.ledger.lease(now_ms()).unwrap().is_none());
    e.heartbeat();
    assert!(e.armed());
    assert!(
        e.ledger
            .lease(now_ms())
            .unwrap()
            .is_some_and(|l| l.engine_id == e.engine_id)
    );
    assert!(e.ledger.heartbeat(&e.engine_id, past, LEASE_TTL_S).unwrap());
    assert!(e.require_writable().is_ok());
    assert!(e.armed());
    while let Ok(ev) = rx.try_recv() {
        assert!(
            !matches!(ev, Event::Lease { armed: false, .. }),
            "no disarm event on a self lapse"
        );
    }
    // Taken by another engine: that is a real loss.
    e.ledger.release_lease(&e.engine_id).unwrap();
    e.ledger
        .acquire_lease("other", now_ms(), LEASE_TTL_S)
        .unwrap();
    e.heartbeat();
    assert!(!e.armed());
}
#[tokio::test]
async fn arming_is_remembered_and_recovered_but_a_user_disarm_sticks() {
    let (_, e) = ready(10_000.0).await;
    assert!(e.armed());
    assert!(
        e.ledger
            .kv_get("arm_intent")
            .unwrap()
            .is_some_and(|s| !s.is_empty())
    );
    e.disarm("lease_lost");
    assert!(!e.armed());
    e.rearm_if_intended();
    assert!(e.armed());
    e.disarm("user");
    assert!(
        e.ledger
            .kv_get("arm_intent")
            .unwrap()
            .unwrap_or_default()
            .is_empty()
    );
    e.rearm_if_intended();
    assert!(!e.armed());
}
/// "Close everything" used to be undone by the next heartbeat, seconds later.
#[tokio::test]
async fn closing_everything_stays_off_until_the_owner_arms_again() {
    let (_, e) = ready(10_000.0).await;
    assert!(e.armed());
    e.execute_order_actions(vec![talyon_orders::OrderAction::DisarmEngine {
        reason: "Emergency flatten kill-switch".into(),
    }])
    .await;
    assert!(!e.armed());
    e.rearm_if_intended();
    e.heartbeat();
    assert!(!e.armed(), "trading came back on by itself");
}
#[tokio::test]
async fn an_account_change_disarms_but_keeps_the_owners_intent() {
    // The supervision refuses sends until the account is re-confirmed, but
    // the owner's "armed" must survive a bridge blip and a restart.
    let (_, e) = ready(10_000.0).await;
    e.disarm("account_changed");
    assert!(!e.armed());
    assert!(
        e.ledger
            .kv_get("arm_intent")
            .unwrap()
            .is_some_and(|s| !s.is_empty())
    );
    e.rearm_if_intended();
    assert!(e.armed());
}
/// 25 Sep: a test switched the shared terminal to another account; the desk
/// dropped the owner's arm as if they had disarmed and stayed off all day.
#[tokio::test]
async fn a_switched_account_disarms_and_re_arms_only_when_it_is_back() {
    let (_, e) = ready(10_000.0).await;
    assert!(e.armed());
    let home = e
        .ledger
        .kv_get("arm_account")
        .unwrap()
        .expect("armed account recorded");
    e.ledger.kv_set("account_login", "99999999").unwrap();
    e.refresh_snapshot().await.unwrap();
    assert!(!e.armed(), "still armed after the account changed");
    assert!(
        e.ledger
            .kv_get("arm_intent")
            .unwrap()
            .is_some_and(|s| !s.is_empty()),
        "the owner's arm was dropped"
    );
    // Another account: no re-arm.
    e.ledger.kv_set("arm_account", "12345@Elsewhere").unwrap();
    e.rearm_if_intended();
    assert!(!e.armed(), "re-armed on an account it was not armed on");
    // The account it was armed on: re-armed.
    e.ledger.kv_set("arm_account", &home).unwrap();
    e.rearm_if_intended();
    assert!(e.armed());
}
#[tokio::test]
async fn an_empty_account_never_becomes_the_days_start() {
    let sim = SimTransport::new(0.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    {
        let mut s = e.settings.write().unwrap();
        s.daily_target.enabled = true;
        s.daily_target.target_pct = 1.0;
    }
    e.refresh_snapshot().await.unwrap();
    let day = e.daily_target_state().unwrap();
    assert_eq!(day.start_equity, 0.0);
    assert!(!day.hit);
    assert!(day.day.is_empty());
}
#[tokio::test]
async fn mutate_requires_arm_and_is_idempotent() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    assert!(matches!(
        e.mutate(market("m1", 0.1)).await,
        Err(EngineError::NotArmed)
    ));
    assert!(matches!(
        e.arm(&ArmAck::default()),
        Err(EngineError::Invalid(_))
    ));
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    let r1 = e.mutate(market("m1", 0.1)).await.unwrap();
    assert!(r1.ok);
    assert_eq!(r1, e.mutate(market("m1", 0.1)).await.unwrap());
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    assert_eq!(
        sim.snapshot().await.unwrap().positions[0].comment,
        short_id("m1")
    );
    assert!((e.ledger.reserved_total().unwrap() - 102.0).abs() < 1e-7);
    e.refresh_snapshot().await.unwrap();
    sim.push_tick("XAUUSD", 1980.0, 1980.2, now_ms());
    e.refresh_snapshot().await.unwrap();
    assert!(e.ledger.reserved_total().unwrap().abs() < 1e-9);
}
#[tokio::test]
async fn arming_a_real_or_unknown_account_needs_its_own_ack() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    assert!(
        matches!(e.arm(&ArmAck { warning_read: true, real_account: false }), Err(EngineError::Invalid(m)) if m == "real_account_not_acknowledged")
    );
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    e.disarm("test");
    let mut snap = e.snapshot().unwrap();
    snap.account_mode = Some("real".into());
    *e.snapshot.write().unwrap() = Some(snap);
    assert!(matches!(
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false
        }),
        Err(EngineError::Invalid(_))
    ));
    e.arm(&ArmAck {
        warning_read: true,
        real_account: true,
    })
    .unwrap();
}
#[tokio::test]
async fn a_find_only_engine_never_arms_and_says_so() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    e.set_find_only(true);
    assert!(!e.status().armed, "turning find-only on disarms");
    assert!(e.status().find_only);
    assert!(
        matches!(e.arm(&ArmAck { warning_read: true, real_account: false }), Err(EngineError::Invalid(m)) if m == "find_only")
    );
    assert!(!e.status().armed);
}
#[tokio::test]
async fn risk_cap_and_stale_state_are_enforced() {
    let (_, e) = ready(1_000.0).await;
    protect(&e);
    assert!(matches!(
        e.mutate(market("big", 0.1)).await,
        Err(EngineError::RiskCap)
    ));
    assert_eq!(
        e.ledger.mutation_status("big").unwrap().as_deref(),
        Some("rejected")
    );
    *e.snapshot_ms.lock().unwrap() = now_ms() - 60_000;
    assert!(matches!(
        e.mutate(market("small", 0.01)).await,
        Err(EngineError::Stale(_))
    ));
    e.refresh_snapshot().await.unwrap();
    e.snapshot
        .write()
        .unwrap()
        .as_mut()
        .unwrap()
        .quotes
        .get_mut("XAUUSD")
        .unwrap()
        .time_ms = now_ms() - 120_000;
    assert!(matches!(
        e.mutate(market("frozen", 0.01)).await,
        Err(EngineError::StaleQuote(_))
    ));
    assert_eq!(
        e.ledger.mutation_status("frozen").unwrap().as_deref(),
        Some("rejected")
    );
}
#[tokio::test]
async fn lease_conflict_disarms_the_loser() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let a = Engine::new(
        "phone",
        Settings::default(),
        ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    let b = Engine::new(
        "vps",
        Settings::default(),
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    a.refresh_snapshot().await.unwrap();
    b.refresh_snapshot().await.unwrap();
    a.arm(&ArmAck {
        warning_read: true,
        ..Default::default()
    })
    .unwrap();
    assert!(
        matches!(b.arm(&ArmAck { warning_read: true, ..Default::default() }), Err(EngineError::LeaseHeldBy(id)) if id == "phone")
    );
    a.disarm("handoff");
    b.arm(&ArmAck {
        warning_read: true,
        ..Default::default()
    })
    .unwrap();
    a.armed.store(true, Ordering::SeqCst);
    a.refresh_snapshot().await.unwrap();
    assert!(matches!(
        a.mutate(market("x", 0.1)).await,
        Err(EngineError::LeaseHeldBy(_))
    ));
    assert!(!a.armed());
}
#[tokio::test]
async fn uncertain_mutation_is_reconciled_from_broker_truth() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let mut cmd = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.1,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    tag_comment(&mut cmd, "lost-1");
    sim.send(&cmd, "lost-1").await.unwrap();
    e.ledger
        .begin_mutation("lost-1", &serde_json::to_string(&cmd).unwrap(), now_ms())
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    e.ledger
        .begin_mutation(
            "lost-2",
            &serde_json::to_string(&BrokerCommand::CancelOrder { ticket: 555 }).unwrap(),
            now_ms(),
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 2);
    assert_eq!(
        e.ledger.mutation_status("lost-1").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(
        e.ledger.mutation_status("lost-2").unwrap().as_deref(),
        Some("succeeded")
    );
    assert!(e.ledger.uncertain().unwrap().is_empty());
}
/// 24 Sep: the bridge timed out every deal-history request, so the reconcile
/// gave up and one lost send blocked every entry all day. An order the broker
/// holds settles its send without history; "never arrived" still waits for it.
#[tokio::test]
async fn a_send_in_doubt_settles_from_the_broker_when_history_times_out() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let mut arrived = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.1,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    tag_comment(&mut arrived, "arrived");
    sim.send(&arrived, "arrived").await.unwrap();
    e.ledger
        .begin_mutation(
            "arrived",
            &serde_json::to_string(&arrived).unwrap(),
            now_ms() - (20 * 60_000) - 1,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    let mut lost = arrived.clone();
    tag_comment(&mut lost, "lost");
    e.ledger
        .begin_mutation(
            "lost",
            &serde_json::to_string(&lost).unwrap(),
            now_ms() - (20 * 60_000) - 1,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    sim.deals_time_out(true);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        e.ledger.mutation_status("arrived").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(
        e.ledger.mutation_status("lost").unwrap().as_deref(),
        Some("uncertain")
    );
    // History answering again proves it never arrived: twenty minutes on,
    // nothing at the broker carries its tag (11 Nov; it used to stay in doubt).
    sim.deals_time_out(false);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        e.ledger.mutation_status("lost").unwrap().as_deref(),
        Some("rejected")
    );
}
/// Inside ten minutes an absent entry stays in doubt, however empty the
/// broker looks: it may still be on its way. If it shows up, it settles as
/// done. Past ten minutes, absence settles it as rejected (see
/// `an_entry_absent_everywhere_ten_minutes_after_its_send_is_rejected`).
#[tokio::test]
async fn an_absent_entry_stays_unknown_inside_ten_minutes_and_settles_when_it_shows_up() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let mut cmd = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.1,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    tag_comment(&mut cmd, "timed-out");
    let payload = serde_json::to_string(&cmd).unwrap();
    e.ledger
        .begin_mutation(
            "timed-out",
            &payload,
            now_ms() - ABSENT_ENTRY_SETTLES_AFTER_MS + 60_000,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    let mut fresh = cmd.clone();
    tag_comment(&mut fresh, "just-sent");
    e.ledger
        .begin_mutation(
            "just-sent",
            &serde_json::to_string(&fresh).unwrap(),
            now_ms(),
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();

    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("timed-out").unwrap().as_deref(),
        Some("uncertain")
    );
    // One just sent may still be on its way: it stays uncertain.
    assert_eq!(
        e.ledger.mutation_status("just-sent").unwrap().as_deref(),
        Some("uncertain")
    );
    // Nine minutes in, it executes.
    sim.send(&cmd, "timed-out").await.unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        e.ledger.mutation_status("timed-out").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
}

/// 11 Nov: an entry whose send never reached the broker stayed `uncertain`
/// for good, and supervision refused every later entry on the account
/// ("supervision:unresolved_entry"). Ten minutes after the send, with the
/// broker's history read after that mark and the complete book both showing
/// nothing with its tag, it settles as rejected.
#[tokio::test]
async fn an_entry_absent_everywhere_ten_minutes_after_its_send_is_rejected() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    let mut cmd = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Sell,
        volume: 0.01,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    tag_comment(&mut cmd, "never-arrived");
    e.ledger
        .begin_mutation(
            "never-arrived",
            &serde_json::to_string(&cmd).unwrap(),
            now_ms() - ABSENT_ENTRY_SETTLES_AFTER_MS - 1,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    let mut events = e.subscribe();

    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        e.ledger
            .mutation_status("never-arrived")
            .unwrap()
            .as_deref(),
        Some("rejected")
    );
    assert!(
        e.status().uncertain.is_empty(),
        "the banner clears by itself"
    );
    let receipt = e
        .ledger
        .mutation_receipt("never-arrived", &serde_json::to_string(&cmd).unwrap())
        .unwrap()
        .unwrap();
    assert!(
        !receipt.ok && receipt.error.starts_with("not at the broker"),
        "{receipt:?}"
    );
    let told = std::iter::from_fn(|| events.try_recv().ok())
        .any(|ev| matches!(ev, Event::Mutation { id, result, .. } if id == "never-arrived" && !result.ok));
    assert!(told, "the owner hears how it ended");
    assert!(
        sim.snapshot().await.unwrap().positions.is_empty(),
        "nothing was sent again"
    );
}

/// A broker whose account can go half-observed or switch login, and whose
/// history is read straight from the book (as of the call).
struct Shifting {
    sim: SimTransport,
    login: std::sync::atomic::AtomicI64,
    blank: std::sync::atomic::AtomicBool,
}
impl Shifting {
    fn new(sim: &SimTransport) -> Self {
        Self {
            sim: sim.clone(),
            login: 1.into(),
            blank: false.into(),
        }
    }
}
#[async_trait::async_trait]
impl Transport for Shifting {
    fn name(&self) -> &'static str {
        "shifting-test"
    }
    fn capabilities(&self) -> crate::transport::Capabilities {
        self.sim.capabilities()
    }
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        let mut s = self.sim.snapshot().await?;
        s.login = self.login.load(Ordering::SeqCst);
        if self.blank.load(Ordering::SeqCst) {
            s.currency.clear();
            s.positions.clear();
            s.orders.clear();
        }
        Ok(s)
    }
    async fn history(
        &self,
        symbol: &str,
        tf: crate::candles::Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.sim.history(symbol, tf, from, to).await
    }
    async fn history_latest(
        &self,
        symbol: &str,
        tf: crate::candles::Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.sim.history_latest(symbol, tf, count, before).await
    }
    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        self.sim.deals(from, to).await
    }
    async fn deals_checked(
        &self,
        from: i64,
        to: i64,
    ) -> Result<(Vec<Deal>, Option<i64>), TransportError> {
        self.sim.deals_checked(from, to).await
    }
    async fn ticks(
        &self,
        symbols: &[String],
    ) -> Result<crate::transport::TickStream, TransportError> {
        self.sim.ticks(symbols).await
    }
    async fn send(&self, cmd: &BrokerCommand, id: &str) -> Result<BrokerResult, TransportError> {
        self.sim.send(cmd, id).await
    }
}

/// A broker that answers history without saying when it was read.
struct Plain(SimTransport);
#[async_trait::async_trait]
impl Transport for Plain {
    fn name(&self) -> &'static str {
        "plain-test"
    }
    fn capabilities(&self) -> crate::transport::Capabilities {
        self.0.capabilities()
    }
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        self.0.snapshot().await
    }
    async fn history(
        &self,
        s: &str,
        tf: crate::candles::Timeframe,
        f: i64,
        t: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.0.history(s, tf, f, t).await
    }
    async fn history_latest(
        &self,
        s: &str,
        tf: crate::candles::Timeframe,
        n: usize,
        b: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.0.history_latest(s, tf, n, b).await
    }
    async fn deals(&self, from: i64, to: i64) -> Result<Vec<Deal>, TransportError> {
        self.0.deals(from, to).await
    }
    async fn ticks(
        &self,
        symbols: &[String],
    ) -> Result<crate::transport::TickStream, TransportError> {
        self.0.ticks(symbols).await
    }
    async fn send(&self, cmd: &BrokerCommand, id: &str) -> Result<BrokerResult, TransportError> {
        self.0.send(cmd, id).await
    }
}

fn lost_entry(e: &Engine, id: &str, age_ms: i64) -> BrokerCommand {
    let mut cmd = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Sell,
        volume: 0.01,
        sl: 0.0,
        tp: 0.0,
        comment: "manual".into(),
    };
    tag_comment(&mut cmd, id);
    e.ledger
        .begin_mutation(id, &serde_json::to_string(&cmd).unwrap(), now_ms() - age_ms)
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    cmd
}

#[tokio::test]
async fn an_absent_entry_inside_ten_minutes_stays_in_doubt() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    lost_entry(&e, "nine-minutes", ABSENT_ENTRY_SETTLES_AFTER_MS - 60_000);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("nine-minutes").unwrap().as_deref(),
        Some("uncertain")
    );
}

#[tokio::test]
async fn an_old_entry_the_broker_holds_or_dealt_is_accepted_not_rejected() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    // Held as a position.
    let held = lost_entry(&e, "held", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    sim.send(&held, "held").await.unwrap();
    // Filled and already closed: only its deal shows it.
    let dealt = lost_entry(&e, "dealt", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    let ticket = sim.send(&dealt, "dealt").await.unwrap().position.unwrap();
    sim.send(
        &BrokerCommand::ClosePosition {
            ticket,
            volume: None,
        },
        "dealt-close",
    )
    .await
    .unwrap();
    e.refresh_snapshot().await.unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 2);
    assert_eq!(
        e.ledger.mutation_status("held").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(
        e.ledger.mutation_status("dealt").unwrap().as_deref(),
        Some("succeeded")
    );
}

#[tokio::test]
async fn an_old_pending_entry_resting_at_the_broker_is_accepted_not_rejected() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let mut cmd = BrokerCommand::Pending {
        symbol: "XAUUSD".into(),
        kind: crate::model::OrderKind::BuyLimit,
        volume: 0.01,
        price: 1990.0,
        sl: 1980.0,
        tp: 2010.0,
        stop_limit: 0.0,
        expiry: 0,
        comment: String::new(),
    };
    tag_comment(&mut cmd, "resting");
    e.ledger
        .begin_mutation(
            "resting",
            &serde_json::to_string(&cmd).unwrap(),
            now_ms() - 3 * ABSENT_ENTRY_SETTLES_AFTER_MS,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    sim.send(&cmd, "resting").await.unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert_eq!(
        e.ledger.mutation_status("resting").unwrap().as_deref(),
        Some("succeeded")
    );
}

#[tokio::test]
async fn a_failed_history_read_never_settles_an_absent_entry() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    lost_entry(&e, "no-history", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    sim.deals_time_out(true);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("no-history").unwrap().as_deref(),
        Some("uncertain")
    );
}

/// A history whose read time is unknown proves nothing absent: a wrapper
/// that forgets to forward `deals_checked` must not turn old cached deals
/// into a rejection.
#[tokio::test]
async fn history_of_unknown_age_never_settles_an_absent_entry() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = Engine::new(
        "plain",
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(Plain(sim.clone())),
    );
    e.refresh_snapshot().await.unwrap();
    lost_entry(&e, "unknown-age", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("unknown-age").unwrap().as_deref(),
        Some("uncertain")
    );
}

/// The phone's history sits behind CachedDeals. A copy fetched before the
/// ten-minute mark cannot prove the entry absent; once it is fetched again
/// after the mark, it can.
#[tokio::test]
async fn a_cached_history_older_than_the_mark_proves_nothing_until_it_is_fetched_again() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let cached = Arc::new(crate::transport::cached_deals::CachedDeals::new(Arc::new(
        sim.clone(),
    )));
    let e = Engine::new(
        "cached",
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        cached.clone(),
    );
    e.refresh_snapshot().await.unwrap();
    cached
        .deals(now_ms() / 1000 - 3 * 86_400, now_ms() / 1000 + 60)
        .await
        .unwrap();
    let fetched = now_ms();
    tokio::time::sleep(Duration::from_millis(20)).await;
    // Ten minutes are up now, but the copy was fetched before the mark.
    lost_entry(
        &e,
        "behind-cache",
        now_ms() - fetched + ABSENT_ENTRY_SETTLES_AFTER_MS - 10,
    );
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("behind-cache").unwrap().as_deref(),
        Some("uncertain")
    );
    // Anything that may have added a deal makes the copy fetch again.
    let _ = cached
        .send(&BrokerCommand::CancelOrder { ticket: 999_999 }, "nudge")
        .await;
    let mut settled = 0;
    for _ in 0..100 {
        settled = e.reconcile_uncertain().await.unwrap();
        if settled > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(settled, 1);
    assert_eq!(
        e.ledger.mutation_status("behind-cache").unwrap().as_deref(),
        Some("rejected")
    );
}

#[tokio::test]
async fn a_half_observed_account_never_settles_an_absent_entry() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let broker = Arc::new(Shifting::new(&sim));
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    ledger.activate_account(1, "Sim").unwrap();
    let e = Engine::new(
        "half",
        Settings::default(),
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        broker.clone(),
    );
    broker.blank.store(true, Ordering::SeqCst);
    lost_entry(&e, "half-seen", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    // Never seen whole.
    assert!(e.reconcile_uncertain().await.is_err());
    assert_eq!(
        e.ledger.mutation_status("half-seen").unwrap().as_deref(),
        Some("uncertain")
    );
    // Seen whole once, then half-observed again (a reconnect).
    broker.blank.store(false, Ordering::SeqCst);
    e.refresh_snapshot().await.unwrap();
    broker.blank.store(true, Ordering::SeqCst);
    assert!(e.reconcile_uncertain().await.is_err());
    assert_eq!(
        e.ledger.mutation_status("half-seen").unwrap().as_deref(),
        Some("uncertain")
    );
}

#[tokio::test]
async fn another_accounts_entry_in_doubt_is_left_alone() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let broker = Arc::new(Shifting::new(&sim));
    let e = Engine::new(
        "switch",
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        broker.clone(),
    );
    e.refresh_snapshot().await.unwrap();
    let cmd = lost_entry(&e, "first-account", 3 * ABSENT_ENTRY_SETTLES_AFTER_MS);
    broker.login.store(2, Ordering::SeqCst);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger
            .mutation_status("first-account")
            .unwrap()
            .as_deref(),
        Some("suspended"),
        "kept for its own account"
    );
    assert!(
        e.ledger
            .mutation_receipt_for_account(
                1,
                "Sim",
                "first-account",
                &serde_json::to_string(&cmd).unwrap()
            )
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn management_commands_in_doubt_are_never_settled_by_absence() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let opened = sim
        .send(
            &BrokerCommand::Market {
                symbol: "XAUUSD".into(),
                side: Side::Buy,
                volume: 0.1,
                sl: 1990.0,
                tp: 0.0,
                comment: "seed".into(),
            },
            "seed",
        )
        .await
        .unwrap();
    let ticket = opened.position.unwrap();
    e.refresh_snapshot().await.unwrap();
    let old = now_ms() - 3 * ABSENT_ENTRY_SETTLES_AFTER_MS;
    for (id, cmd) in [
        (
            "move-stop",
            BrokerCommand::ModifyPosition {
                ticket,
                sl: 1995.0,
                tp: 0.0,
            },
        ),
        (
            "part-close",
            BrokerCommand::ClosePosition {
                ticket,
                volume: Some(0.05),
            },
        ),
    ] {
        e.ledger
            .begin_mutation(id, &serde_json::to_string(&cmd).unwrap(), old)
            .unwrap();
    }
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("move-stop").unwrap().as_deref(),
        Some("uncertain")
    );
    assert_eq!(
        e.ledger.mutation_status("part-close").unwrap().as_deref(),
        Some("uncertain")
    );
}

/// The owner's phone after the update: the entry has been in doubt for
/// hours and the history is not in yet. The first pass proves nothing; the
/// first pass after the history lands settles it.
#[tokio::test]
async fn an_old_entry_settles_once_the_history_lands() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    sim.deals_time_out(true);
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    lost_entry(&e, "since-this-morning", 6 * 3_600_000);
    assert_eq!(
        e.reconcile_uncertain().await.unwrap(),
        0,
        "no history yet: nothing proven"
    );
    assert_eq!(e.status().uncertain, vec!["since-this-morning".to_string()]);
    sim.deals_time_out(false);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert!(e.status().uncertain.is_empty());
}

/// 3.12: the app's "uncertain" banner is `EngineStatus.uncertain`. Neither
/// the end of the chase window, nor pruning, nor any number of empty
/// reconcile passes clears it; only the broker showing the outcome does.
#[tokio::test]
async fn the_uncertain_banner_clears_only_on_broker_evidence_never_on_time() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let mut cmd = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.1,
        sl: 0.0,
        tp: 0.0,
        comment: String::new(),
    };
    tag_comment(&mut cmd, "in-doubt");
    e.ledger
        .begin_mutation(
            "in-doubt",
            &serde_json::to_string(&cmd).unwrap(),
            now_ms() - 3 * 86_400_000,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    let banner = |e: &Engine| e.status().uncertain;
    assert_eq!(banner(&e), vec!["in-doubt".to_string()]);

    // The chase gives up after its window: the banner stays.
    e.chase_uncertain_every(
        "in-doubt",
        Duration::from_millis(1),
        Duration::from_millis(20),
    )
    .await;
    assert_eq!(banner(&e), vec!["in-doubt".to_string()]);
    // Pruning old rows (even "everything before the end of time") keeps it.
    e.ledger.prune(i64::MAX).unwrap();
    assert_eq!(banner(&e), vec!["in-doubt".to_string()]);
    // Reconcile passes whose history read fails keep it: time alone is not
    // evidence. (Fresh history showing nothing would settle it as rejected.)
    sim.deals_time_out(true);
    for _ in 0..3 {
        assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    }
    assert_eq!(banner(&e), vec!["in-doubt".to_string()]);

    // The broker shows the trade: now it clears.
    sim.send(&cmd, "in-doubt").await.unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 1);
    assert!(banner(&e).is_empty());
    assert_eq!(
        e.ledger.mutation_status("in-doubt").unwrap().as_deref(),
        Some("succeeded")
    );
}

struct ReceiptBroker {
    sim: SimTransport,
    receipt: std::sync::Mutex<Option<BrokerResult>>,
    settled: std::sync::atomic::AtomicUsize,
    /// Receipt lookups made.
    asked: std::sync::atomic::AtomicUsize,
    /// Sends reach the broker but their result is not heard in time.
    late_results: std::sync::atomic::AtomicBool,
    /// Sends never reach the broker, and their result is not heard either.
    lost_sends: std::sync::atomic::AtomicBool,
    /// Mutation ids that reached `send`.
    sent: std::sync::Mutex<Vec<String>>,
}
impl ReceiptBroker {
    fn new() -> Self {
        Self {
            sim: SimTransport::new(10_000.0),
            receipt: Default::default(),
            settled: Default::default(),
            asked: Default::default(),
            late_results: Default::default(),
            lost_sends: Default::default(),
            sent: Default::default(),
        }
    }
}
#[async_trait::async_trait]
impl Transport for ReceiptBroker {
    fn name(&self) -> &'static str {
        "receipt-test"
    }
    fn capabilities(&self) -> crate::transport::Capabilities {
        self.sim.capabilities()
    }
    async fn snapshot(&self) -> Result<AccountSnapshot, TransportError> {
        self.sim.snapshot().await
    }
    async fn history(
        &self,
        symbol: &str,
        tf: crate::candles::Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, TransportError> {
        self.sim.history(symbol, tf, from, to).await
    }
    async fn history_latest(
        &self,
        symbol: &str,
        tf: crate::candles::Timeframe,
        count: usize,
        before: Option<i64>,
    ) -> Result<Vec<Bar>, TransportError> {
        self.sim.history_latest(symbol, tf, count, before).await
    }
    async fn deals(&self, _: i64, _: i64) -> Result<Vec<Deal>, TransportError> {
        std::future::pending().await
    }
    async fn ticks(
        &self,
        symbols: &[String],
    ) -> Result<crate::transport::TickStream, TransportError> {
        self.sim.ticks(symbols).await
    }
    async fn send(&self, cmd: &BrokerCommand, id: &str) -> Result<BrokerResult, TransportError> {
        self.sent.lock().unwrap().push(id.to_string());
        if self.lost_sends.load(Ordering::SeqCst) {
            return Err(TransportError::Other("native trade outcome uncertain: no final broker result after 30 s; still awaiting it".into()));
        }
        let result = self.sim.send(cmd, id).await;
        if self.late_results.load(Ordering::SeqCst) {
            return Err(TransportError::Other("native trade outcome uncertain: no final broker result after 30 s; still awaiting it".into()));
        }
        result
    }
    async fn receipt(
        &self,
        _: &str,
        _: &BrokerCommand,
    ) -> Result<Option<BrokerResult>, TransportError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Ok(self.receipt.lock().unwrap().clone())
    }
    async fn settled(&self, _: &str, _: &BrokerResult) {
        self.settled.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn a_late_partial_close_receipt_settles_without_waiting_for_history() {
    let broker = Arc::new(ReceiptBroker::new());
    broker.sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = Engine::new(
        "receipts",
        Settings::default(),
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        broker.clone(),
    );
    e.refresh_snapshot().await.unwrap();
    let opened = broker
        .sim
        .send(&market("open", 0.1).command, "open")
        .await
        .unwrap();
    let ticket = opened.position.or(opened.order).unwrap();
    let command = BrokerCommand::ClosePosition {
        ticket,
        volume: Some(0.05),
    };
    e.ledger
        .begin_mutation(
            "partial",
            &serde_json::to_string(&command).unwrap(),
            now_ms() - 600_000,
        )
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    assert_eq!(
        e.reconcile_uncertain().await.unwrap(),
        0,
        "unchanged book is not rejection"
    );
    let receipt = broker.sim.send(&command, "partial").await.unwrap();
    *broker.receipt.lock().unwrap() = Some(receipt.clone());
    let count = tokio::time::timeout(Duration::from_millis(500), e.reconcile_uncertain())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(
        e.ledger.mutation_status("partial").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(broker.settled.load(Ordering::SeqCst), 1);
    assert!((broker.sim.snapshot().await.unwrap().positions[0].volume - 0.05).abs() < 1e-9);
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(broker.settled.load(Ordering::SeqCst), 1);
}

#[test]
fn pruning_forgets_old_history_but_never_an_unsettled_order() {
    let ledger = Ledger::open_memory().unwrap();
    let old = now_ms() - (Engine::KEEP_JOURNAL_DAYS + 1) * 86_400_000;
    ledger.begin_mutation("old-done", "{}", old).unwrap();
    ledger
        .finish_mutation(
            "old-done",
            &BrokerResult {
                ok: true,
                ..Default::default()
            },
            old,
        )
        .unwrap();
    ledger.begin_mutation("old-unsure", "{}", old).unwrap();
    ledger.mark_inflight_uncertain(old).unwrap();
    ledger.begin_mutation("new-done", "{}", now_ms()).unwrap();
    ledger
        .finish_mutation(
            "new-done",
            &BrokerResult {
                ok: true,
                ..Default::default()
            },
            now_ms(),
        )
        .unwrap();

    assert_eq!(
        ledger
            .prune(now_ms() - Engine::KEEP_JOURNAL_DAYS * 86_400_000)
            .unwrap(),
        1
    );
    assert_eq!(ledger.mutation_status("old-done").unwrap(), None);
    assert_eq!(
        ledger.mutation_status("old-unsure").unwrap().as_deref(),
        Some("uncertain")
    );
    assert_eq!(
        ledger.mutation_status("new-done").unwrap().as_deref(),
        Some("succeeded")
    );
}

#[test]
fn pruning_keeps_recent_minutes_and_all_hours() {
    use crate::candles::{BarStore, Timeframe};
    let bars = BarStore::open_memory().unwrap();
    let now = now_ms() / 1000;
    let bar = |time: i64| crate::model::Bar {
        time,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: 0.0,
    };
    let old = now - 100 * 86_400;
    bars.upsert("XAUUSD", Timeframe::M1, &[bar(old), bar(now - 60)])
        .unwrap();
    bars.upsert("XAUUSD", Timeframe::H1, &[bar(old)]).unwrap();
    assert_eq!(
        bars.prune(now, Engine::KEEP_M1_DAYS, Engine::KEEP_M5_DAYS)
            .unwrap(),
        1
    );
    assert_eq!(
        bars.range("XAUUSD", Timeframe::M1, 0, now, 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        bars.range("XAUUSD", Timeframe::H1, 0, now, 10)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn rules_fire_through_the_engine_once() {
    let (sim, e) = ready(10_000.0).await;
    let mut s = e.settings();
    s.default_rules.breakeven.enabled = true;
    s.default_rules.breakeven.trigger = crate::settings::Trigger::Pips(10.0);
    e.update_settings(s).unwrap();
    e.mutate(market("m1", 0.1)).await.unwrap();
    e.refresh_snapshot().await.unwrap();
    let mut rx = e.subscribe();
    let t = Tick {
        symbol: "XAUUSD".into(),
        time_ms: now_ms(),
        bid: 2001.5,
        ask: 2001.7,
    };
    sim.push_tick("XAUUSD", 2001.5, 2001.7, now_ms());
    e.on_tick(t.clone());
    e.run_rules(&t).await;
    e.run_rules(&t).await;
    assert_eq!(sim.snapshot().await.unwrap().positions[0].sl, 2000.2);
    let mut auto_count = 0;
    while let Ok(ev) = rx.try_recv() {
        if let Event::Mutation {
            auto: true, result, ..
        } = ev
        {
            assert!(result.ok);
            auto_count += 1;
        }
    }
    assert_eq!(auto_count, 1);
}
#[tokio::test]
async fn bars_backfill_and_include_forming_bar() {
    let sim = SimTransport::new(10_000.0);
    let e = engine(&sim);
    let bars = e
        .get_bars("XAUUSD", Timeframe::M5, 100, None)
        .await
        .unwrap();
    assert_eq!(bars.len(), 100);
    assert_eq!(e.bars.count("XAUUSD", Timeframe::M5).unwrap(), 200);
    let t_ms = (bars.last().unwrap().time + 300) * 1000 + 10_000;
    e.on_tick(Tick {
        symbol: "XAUUSD".into(),
        time_ms: t_ms,
        bid: 1.0,
        ask: 1.1,
    });
    let with_forming = e
        .get_bars("XAUUSD", Timeframe::M5, 100, None)
        .await
        .unwrap();
    assert_eq!(with_forming.len(), 100);
    assert_eq!(with_forming.last().unwrap().close, 1.0);
    let older = e
        .get_bars("XAUUSD", Timeframe::M5, 50, Some(bars[0].time))
        .await
        .unwrap();
    assert_eq!(older.len(), 50);
    assert!(older.last().unwrap().time < bars[0].time);
    assert_eq!(
        e.markup("XAUUSD", Timeframe::M5, 300)
            .await
            .unwrap()
            .timeframe,
        "M5"
    );
}
#[tokio::test]
async fn a_strategy_test_runs_on_the_candles_held_when_there_are_no_older_ones() {
    let sim = SimTransport::new(10_000.0);
    let e = engine(&sim);
    let st = crate::rules::strategy::Strategy {
        id: "s".into(),
        timeframe: "M15".into(),
        ..Default::default()
    };
    sim.history_time_out(true);
    // Nothing is held, so there is nothing to test on.
    assert!(e.backtest_strategy(&st, "XAUUSD", 1_500).await.is_err());
    sim.history_time_out(false);
    // Candles that stop a week ago are too old to pass for the last ones.
    let now = now_ms() / 1000;
    for (end, runs) in [(now - 7 * 86_400, false), (now, true)] {
        let bars = sim
            .history_latest("XAUUSD", Timeframe::M15, 500, Some(end))
            .await
            .unwrap();
        e.bars.upsert("XAUUSD", Timeframe::M15, &bars).unwrap();
        sim.history_time_out(true);
        let tested = e.backtest_strategy(&st, "XAUUSD", 1_500).await;
        assert_eq!(tested.is_ok(), runs, "{:?}", tested.err());
        sim.history_time_out(false);
    }
}
#[tokio::test]
async fn omitted_or_understated_risk_cannot_bypass_the_public_cap() {
    let (sim, e) = ready(100.0).await;
    protect(&e);
    for (id, hint) in [("none", None), ("zero", Some(0.0)), ("low", Some(0.01))] {
        let mut req = market(id, 0.01);
        req.risk_cash = hint;
        assert!(matches!(e.mutate(req).await, Err(EngineError::RiskCap)));
    }
    assert!(sim.snapshot().await.unwrap().positions.is_empty());
}
#[tokio::test]
async fn provider_override_retains_real_risk_in_the_ledger() {
    let (_, e) = ready(100.0).await;
    e.settings.write().unwrap().signals_ignore_risk_cap = true;
    let mut req = market("provider", 0.01);
    req.risk_cash = None;
    assert!(e.mutate_signal(req).await.unwrap().ok);
    assert!((e.ledger.reserved_total().unwrap() - 10.2).abs() < 1e-7);
}

#[tokio::test]
async fn auto_and_approved_provider_signals_execute_on_small_accounts_once() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    for mode in [Mode::Auto, Mode::Notify] {
        let (sim, e) = ready(100.0).await;
        assert!(e.settings().signals_ignore_risk_cap);
        let mut channel = ChannelConfig::new(-123, "provider");
        channel.mode = mode;
        let mut settings = e.settings();
        settings.signal_channels.push(channel);
        e.update_settings(settings).unwrap();
        let message = Inbound {
            source: None,
            channel_id: -123,
            channel: "provider".into(),
            message_id: 42,
            reply_to: None,
            edited: false,
            at_ms: now_ms(),
            text: "BUY XAUUSD NOW SL 1990 TP 2020".into(),
            voice: false,
            topic_id: None,
            topic: None,
            late: false,
        };
        let outcome = e.on_signal(message.clone()).await;
        match outcome {
            Handled::Queued { id, .. } => {
                e.approve_signal(&id, None).await.unwrap();
            }
            Handled::Placed { .. } => {}
            other => panic!("provider entry failed: {other:?}"),
        }
        assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
        assert!(e.ledger.reserved_total().unwrap() > 3.0);
        assert!(
            matches!(e.on_signal(message).await, Handled::Placed { id, .. } if id == "bkt-123-42")
        );
        assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);
    }
}
#[tokio::test]
async fn hedging_is_refused_unless_it_is_turned_on() {
    // One direction per symbol: the default (owner's rule, 30 Sep).
    let (sim, e) = ready(10_000.0).await;
    assert!(e.mutate(market("long", 0.01)).await.unwrap().ok);
    e.refresh_snapshot().await.unwrap();
    let mut opposite = market("short", 0.01);
    opposite.command = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Sell,
        volume: 0.01,
        sl: 2010.0,
        tp: 0.0,
        comment: String::new(),
    };
    assert!(
        matches!(e.mutate(opposite.clone()).await, Err(EngineError::Invalid(ref m)) if m.starts_with("hedging_not_allowed")),
        "the opposite side is refused while one direction per symbol is on"
    );
    assert_eq!(
        sim.snapshot().await.unwrap().positions.len(),
        1,
        "the opposite side never opened"
    );

    // Turned on, both directions are allowed.
    let (sim2, e2) = ready(10_000.0).await;
    let mut s = e2.settings();
    s.allow_hedging = true;
    e2.update_settings(s).unwrap();
    assert!(e2.mutate(market("long", 0.01)).await.unwrap().ok);
    e2.refresh_snapshot().await.unwrap();
    assert!(
        e2.mutate(opposite).await.unwrap().ok,
        "hedging on: both directions"
    );
    assert_eq!(sim2.snapshot().await.unwrap().positions.len(), 2);
}

#[tokio::test]
async fn an_auto_signal_against_an_open_trade_waits_and_approving_closes_the_open_side_first() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(10_000.0).await;
    protect(&e);
    let mut channel = ChannelConfig::new(-321, "provider");
    channel.mode = Mode::Auto;
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings).unwrap();
    let mut short = market("short", 0.01);
    short.command = BrokerCommand::Market {
        symbol: "XAUUSD".into(),
        side: Side::Sell,
        volume: 0.01,
        sl: 2010.0,
        tp: 0.0,
        comment: String::new(),
    };
    assert!(e.mutate(short).await.unwrap().ok);
    e.refresh_snapshot().await.unwrap();
    let sell_ticket = sim.snapshot().await.unwrap().positions[0].ticket;

    let message = Inbound {
        source: None,
        channel_id: -321,
        channel: "provider".into(),
        message_id: 7,
        reply_to: None,
        edited: false,
        at_ms: now_ms(),
        text: "BUY XAUUSD NOW SL 1990 TP 2020".into(),
        voice: false,
        topic_id: None,
        topic: None,
        late: false,
    };
    let id = match e.on_signal(message).await {
        Handled::Queued { id, summary, .. } => {
            assert!(
                summary.contains("sell"),
                "the waiting signal says why: {summary}"
            );
            id
        }
        other => panic!("an Auto buy against an open sell must wait, got {other:?}"),
    };
    assert_eq!(
        sim.snapshot().await.unwrap().positions.len(),
        1,
        "nothing placed on its own"
    );

    e.approve_signal(&id, None).await.unwrap();
    let positions = sim.snapshot().await.unwrap().positions;
    assert!(
        positions.iter().all(|p| p.ticket != sell_ticket),
        "the open sell was closed"
    );
    assert!(
        positions.iter().any(|p| p.side == Side::Buy),
        "the buy was placed"
    );
}

/// The phone was off when the trader said it. A close still closes the trade
/// it was said of; a call is history, and a trade opened since is not touched.
#[tokio::test]
async fn a_late_message_manages_only_a_trade_that_was_on_when_it_was_posted() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(10_000.0).await;
    let mut channel = ChannelConfig::new(-123, "provider");
    channel.mode = Mode::Auto;
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings).unwrap();
    let post = |message_id, at_ms, late, text: &str| Inbound {
        channel_id: -123,
        channel: "provider".into(),
        message_id,
        at_ms,
        late,
        text: text.into(),
        ..Default::default()
    };
    let on = async || sim.snapshot().await.unwrap().positions.len();
    let call = "BUY XAUUSD NOW SL 1990 TP 2020";

    let opened = e.on_signal(post(1, now_ms() - 900_000, true, call)).await;
    assert!(matches!(opened, Handled::Ignored { .. }), "{opened:?}");
    assert_eq!(on().await, 0, "a late call opens nothing");

    let placed = e.on_signal(post(2, now_ms(), false, call)).await;
    assert!(matches!(placed, Handled::Placed { .. }), "{placed:?}");
    assert_eq!(on().await, 1);

    let before = e
        .on_signal(post(3, now_ms() - 900_000, true, "Close all trades now"))
        .await;
    assert!(matches!(before, Handled::Ignored { .. }), "{before:?}");
    assert_eq!(on().await, 1, "said before this trade was opened");

    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    e.on_signal(post(4, now_ms(), true, "Close all trades now"))
        .await;
    assert_eq!(on().await, 0, "said of this trade, only heard late");
}

/// A phone that follows one trader of a forum but has not got that trader's
/// reader refuses every one of their calls: the reader is what names them.
#[tokio::test]
async fn a_followed_traders_call_is_taken_only_with_their_reader() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(10_000.0).await;
    let mut channel = ChannelConfig::new(-123, "provider");
    channel.mode = Mode::Auto;
    channel.sources = vec!["premium".into()];
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings.clone()).unwrap();
    let block = |message_id| Inbound {
        channel_id: -123,
        channel: "provider".into(),
        message_id,
        at_ms: now_ms(),
        text: "Direction: BUY XAU/USD\nEntry: 2001_1998\nSL: 1990\nTP1: 2010\nTP2: 2020".into(),
        ..Default::default()
    };
    match e.on_signal(block(1)).await {
        Handled::Ignored { reason } => assert!(reason.contains("does not follow"), "{reason}"),
        other => panic!("{other:?}"),
    }
    settings
        .signal_channels
        .iter_mut()
        .find(|c| c.id == -123)
        .unwrap()
        .dialect
        .reader = Some("forum_smc_split".into());
    e.update_settings(settings).unwrap();
    let taken = e.on_signal(block(2)).await;
    assert!(matches!(taken, Handled::Placed { .. }), "{taken:?}");
    let snap = sim.snapshot().await.unwrap();
    assert!(!snap.positions.is_empty() || !snap.orders.is_empty());
}

/// Two posts missed while the phone was off can come in the wrong order: the
/// older one never moves a stop the newer one has already set. The same post
/// heard again, by either route, closes nothing twice.
#[tokio::test]
async fn a_late_message_never_undoes_a_newer_one() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(10_000.0).await;
    let mut channel = ChannelConfig::new(-123, "provider");
    channel.mode = Mode::Auto;
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings).unwrap();
    let post = |message_id, at_ms, late, text: &str| Inbound {
        channel_id: -123,
        channel: "provider".into(),
        message_id,
        at_ms,
        late,
        text: text.into(),
        ..Default::default()
    };
    let state = async || {
        let s = sim.snapshot().await.unwrap();
        let volume: f64 = s.positions.iter().map(|p| p.volume).sum();
        (volume, s.positions.first().map(|p| p.sl))
    };
    let placed = e
        .on_signal(post(1, now_ms(), false, "BUY XAUUSD NOW SL 1990 TP 2020"))
        .await;
    assert!(matches!(placed, Handled::Placed { .. }), "{placed:?}");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let older = now_ms();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let newer = now_ms();

    let moved = e.on_signal(post(4, newer, true, "Move SL to 1995")).await;
    assert!(matches!(moved, Handled::Managed { .. }), "{moved:?}");
    assert_eq!(state().await.1, Some(1995.0));
    e.on_signal(post(3, older, true, "Move SL to 1992")).await;
    assert_eq!(state().await.1, Some(1995.0), "the older post won");

    let full = state().await.0;
    e.on_signal(post(5, now_ms(), false, "Close 50% now")).await;
    let half = state().await.0;
    assert!(half > 0.0 && half < full * 0.6, "{half} of {full}");
    e.on_signal(post(5, now_ms(), true, "Close 50% now")).await;
    let mut other_route = post(5, now_ms(), true, "Close  50% now ");
    other_route.source = Some(crate::signals::inbox::Source::PrivateTelegram);
    e.on_signal(other_route).await;
    assert_eq!(state().await.0, half, "heard again, it closed more");
}

/// A trader fixing the words of "close half" does not ask for half again.
#[tokio::test]
async fn an_edited_partial_close_is_taken_once() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(10_000.0).await;
    let mut channel = ChannelConfig::new(-123, "provider");
    channel.mode = Mode::Auto;
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings.clone()).unwrap();
    let post = |message_id, edited, text: &str| Inbound {
        channel_id: -123,
        channel: "provider".into(),
        message_id,
        edited,
        at_ms: now_ms(),
        text: text.into(),
        ..Default::default()
    };
    let volume = async || -> f64 {
        let s = sim.snapshot().await.unwrap();
        s.positions.iter().map(|p| p.volume).sum()
    };
    let placed = e
        .on_signal(post(1, false, "BUY XAUUSD NOW SL 1990 TP 2020"))
        .await;
    assert!(matches!(placed, Handled::Placed { .. }), "{placed:?}");
    let full = volume().await;
    settings
        .signal_channels
        .iter_mut()
        .find(|c| c.id == -123)
        .unwrap()
        .dialect
        .reader = Some("forum_ema_swing".into());
    e.update_settings(settings).unwrap();
    e.on_signal(post(2, false, "Make this make risk by closing 50% now"))
        .await;
    let half = volume().await;
    assert!(half > 0.0 && half < full * 0.6, "{half} of {full}");
    e.on_signal(post(2, true, "Make this half risk by closing 50% now"))
        .await;
    assert_eq!(volume().await, half, "the edit closed more");
}

#[tokio::test]
async fn management_stays_silent_unless_something_actually_changes() {
    use crate::signals::engine_ops::Handled;
    use crate::signals::inbox::Inbound;
    use crate::signals::parse::Action;
    use crate::signals::{ChannelConfig, Mode};
    let (sim, e) = ready(100.0).await;
    let mut channel = ChannelConfig::new(-123, "provider");
    channel.mode = Mode::Auto;
    let mut settings = e.settings();
    settings.signal_channels.push(channel);
    e.update_settings(settings).unwrap();
    let entry = Inbound {
        source: None,
        channel_id: -123,
        channel: "provider".into(),
        message_id: 42,
        reply_to: None,
        edited: false,
        at_ms: now_ms(),
        text: "BUY XAUUSD NOW SL 1990 TP 2020".into(),
        voice: false,
        topic_id: None,
        topic: None,
        late: false,
    };
    assert!(matches!(e.on_signal(entry).await, Handled::Placed { .. }));
    assert_eq!(sim.snapshot().await.unwrap().positions.len(), 1);

    // A first move to a known level is a real change and is reported.
    let first = e
        .manage_basket("bkt-123-42", &[Action::SetStop(1993.0)])
        .await
        .unwrap();
    assert!(
        first.contains("stop to 1993"),
        "first move should report, said {first:?}"
    );
    // Re-stating that same stop changes nothing at the broker: stay silent, so
    // the phone does not buzz "stop to 1993" a second time.
    let repeat = e
        .manage_basket("bkt-123-42", &[Action::SetStop(1993.0)])
        .await
        .unwrap();
    assert!(
        repeat.is_empty(),
        "a no-op restate must say nothing, said {repeat:?}"
    );
    // Repeating the unchanged targets is likewise silent.
    let tgt = e
        .manage_basket("bkt-123-42", &[Action::SetTargets(vec![2020.0])])
        .await
        .unwrap();
    assert!(
        tgt.is_empty(),
        "targets already at 2020 should say nothing, said {tgt:?}"
    );
    // A genuinely different stop is a real change and is announced again.
    let moved = e
        .manage_basket("bkt-123-42", &[Action::SetStop(1995.0)])
        .await
        .unwrap();
    assert!(
        moved.contains("stop to 1995"),
        "a real move should report, said {moved:?}"
    );
}

#[tokio::test]
async fn an_unlocated_entry_stays_uncertain_and_keeps_its_reservation() {
    let (_, e) = ready(10_000.0).await;
    let req = market("unknown", 0.1);
    e.ledger
        .begin_mutation(
            "unknown",
            &serde_json::to_string(&req.command).unwrap(),
            now_ms(),
        )
        .unwrap();
    e.ledger
        .reserve("unknown", "XAUUSD", 102.0, 300.0, now_ms())
        .unwrap();
    e.ledger
        .mark_uncertain("unknown", "timeout", now_ms())
        .unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("unknown").unwrap().as_deref(),
        Some("uncertain")
    );
    assert!((e.ledger.reserved_total().unwrap() - 102.0).abs() < 1e-9);
    assert!(matches!(
        e.mutate(market("next", 0.1)).await,
        Err(EngineError::Uncertain(_))
    ));
}
#[test]
fn broker_comment_keeps_the_id_and_never_splits_utf8() {
    let id = "a-very-long-unique-mutation-identity";
    let mut cmd = market(id, 0.01).command;
    if let BrokerCommand::Market { comment, .. } = &mut cmd {
        *comment = "金 gold provider with a long name".into();
    }
    tag_comment(&mut cmd, id);
    if let BrokerCommand::Market { comment, .. } = cmd {
        assert!(comment.len() <= 31);
        assert!(comment.ends_with(&short_id(id)));
    }
}

/// A leg the broker took while the send was in doubt belongs to its basket.
#[cfg(test)]
mod adopting_a_reconciled_leg {
    #[test]
    fn a_leg_id_names_its_basket() {
        // The only thread back from a recovered order to the trade it belongs
        // to is the mutation id, so the split has to be exact.
        for (id, want) in [
            (
                "bkt-1001234567890-263-leg0",
                Some(("bkt-1001234567890-263", "0")),
            ),
            (
                "bkt-1001234567891-3697-leg12",
                Some(("bkt-1001234567891-3697", "12")),
            ),
            // Not a leg: a trail, a close, or anything else must not be read
            // as one, or an unrelated ticket lands in somebody's basket.
            ("bkt-1001234567890-263-trail-2036050692-4328.00", None),
            ("bkt-1001234567890-263-legX", None),
            ("4f0afdf6-4aa9-4998-a336-26df9a58030d", None),
        ] {
            let got = id
                .rsplit_once("-leg")
                .filter(|(_, leg)| !leg.is_empty() && leg.bytes().all(|c| c.is_ascii_digit()));
            assert_eq!(got, want, "reading {id}");
        }
    }
}

/// The auto-cull's live consequence: a channel the scorecard has held must stop
/// placing on its own, while still being seen. The policy itself is tested in
/// `signals::standing`; this is the wiring that makes a verdict bite.
#[tokio::test]
async fn a_held_channel_stops_placing_but_is_never_silenced() {
    use crate::signals::standing::Standing;
    use crate::signals::{ChannelConfig, Mode};

    let sim = SimTransport::new(1_000.0);
    let e = engine(&sim);

    let mut cfg = ChannelConfig::new(-100, "provider");
    cfg.mode = Mode::Auto;

    // Nothing recorded yet: the channel trades as configured.
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Auto);

    // The heartbeat records a losing verdict for it.
    e.channel_standings.write().unwrap().insert(
        cfg.id,
        Standing::Held("profit factor 0.71 over 16 closed trades".into()),
    );

    // The verdict alone changes nothing: the owner armed this channel, and a
    // hold they have not agreed to would be the desk overruling them. It
    // keeps trading until the hold is approved.
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Auto);

    // Once approved it stops opening trades by itself -- and drops to Notify,
    // never Off, so every signal still reaches the owner to take by hand.
    {
        let mut s = e.settings.write().unwrap();
        s.auto_cull.approved_holds.push(cfg.id);
    }
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Notify);

    // Or the owner turns the asking off, and the gate acts on its own again.
    {
        let mut s = e.settings.write().unwrap();
        s.auto_cull.approved_holds.clear();
        s.auto_cull.ask_first = false;
    }
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Notify);
    {
        let mut s = e.settings.write().unwrap();
        s.auto_cull.ask_first = true;
    }

    // A channel the owner deliberately set to Off is not promoted by any of this.
    let mut off = cfg.clone();
    off.mode = Mode::Off;
    assert_eq!(e.effective_channel_mode(&off), Mode::Off);

    // And when its record recovers, it returns to auto with no manual reset.
    e.channel_standings
        .write()
        .unwrap()
        .insert(cfg.id, Standing::Admitted);
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Auto);
}

/// Turning the policy off must clear stale verdicts rather than leave a channel
/// held by a judgement nobody is making any more.
#[tokio::test]
async fn disabling_the_policy_clears_the_verdicts_it_made() {
    use crate::signals::standing::Standing;
    use crate::signals::{ChannelConfig, Mode};

    let sim = SimTransport::new(1_000.0);
    let e = engine(&sim);
    let mut cfg = ChannelConfig::new(-101, "provider");
    cfg.mode = Mode::Auto;
    e.channel_standings
        .write()
        .unwrap()
        .insert(cfg.id, Standing::Held("losing".into()));
    // An approved hold, so the verdict is actually in force before we test
    // that turning the policy off lifts it.
    e.settings
        .write()
        .unwrap()
        .auto_cull
        .approved_holds
        .push(cfg.id);
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Notify);

    // auto_cull is off by default, so the refresh must drop what it left behind.
    e.refresh_channel_standings().await;
    assert!(e.channel_standings.read().unwrap().is_empty());
    assert_eq!(e.effective_channel_mode(&cfg), Mode::Auto);
}

#[tokio::test]
async fn a_symbol_added_while_running_streams_without_a_restart() {
    let sim = SimTransport::new(10_000.0);
    sim.set_spec(SymbolSpec {
        symbol: "USDX".into(),
        ..SymbolSpec::xauusd()
    });
    let mut s = Settings::default();
    s.transport = crate::settings::TransportConfig::Sim;
    s.symbols = vec!["XAUUSD".into()];
    let e = Engine::new(
        "test",
        s,
        Arc::new(Ledger::open_memory().unwrap()),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    let mut events = e.subscribe();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let running = tokio::spawn(e.clone().run(stopped));

    // Returns once a tick for `symbol` reaches the engine, pushing one every
    // 20ms so a stream that opens late still sees one.
    async fn streamed(
        sim: &SimTransport,
        events: &mut broadcast::Receiver<Event>,
        symbol: &str,
        within_ms: u64,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(within_ms);
        let mut price = 100.0;
        while tokio::time::Instant::now() < deadline {
            price += 0.01;
            sim.push_tick(symbol, price, price + 0.02, now_ms());
            let wait = tokio::time::sleep(Duration::from_millis(20));
            tokio::pin!(wait);
            loop {
                tokio::select! {
                    ev = events.recv() => if let Ok(Event::Tick(t)) = ev { if t.symbol == symbol { return true; } },
                    _ = &mut wait => break,
                }
            }
        }
        false
    }

    assert!(
        streamed(&sim, &mut events, "XAUUSD", 3_000).await,
        "the configured symbol streams"
    );
    assert!(
        !streamed(&sim, &mut events, "USDX", 300).await,
        "a symbol nobody asked for is not streamed"
    );

    let mut s = e.settings();
    s.symbols.push("USDX".into());
    e.update_settings(s).unwrap();
    assert!(
        streamed(&sim, &mut events, "USDX", 3_000).await,
        "an added symbol must stream without a restart"
    );
    assert!(
        streamed(&sim, &mut events, "XAUUSD", 3_000).await,
        "the symbols already watched keep streaming"
    );

    let _ = stop.send(true);
    let _ = running.await;
}

#[tokio::test]
async fn chart_requests_use_the_brokers_own_spelling_of_a_symbol() {
    let sim = SimTransport::new(10_000.0);
    for name in ["XAUUSDm", "DXY.cash"] {
        sim.set_spec(SymbolSpec {
            symbol: name.into(),
            ..SymbolSpec::xauusd()
        });
    }
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    assert_eq!(
        e.broker_symbol("XAUUSDM"),
        "XAUUSDm",
        "uppercasing asked the broker for a symbol it does not have"
    );
    assert_eq!(e.broker_symbol("dxy.CASH"), "DXY.cash");
    assert_eq!(
        e.broker_symbol("XAUUSD"),
        "XAUUSD",
        "an exact name wins over a case-folded one"
    );
    assert_eq!(e.broker_symbol(" xauusd "), "XAUUSD");
    assert_eq!(
        e.broker_symbol("Unknown.x"),
        "Unknown.x",
        "an unknown name goes through as typed"
    );
}

#[tokio::test]
async fn broker_symbol_resolves_oil_index_and_suffix_aliases() {
    let sim = SimTransport::new(10_000.0);
    for name in ["USOUSD", "XBRUSD.cash", "USTEC", "EURUSDm"] {
        sim.set_spec(SymbolSpec {
            symbol: name.into(),
            ..SymbolSpec::xauusd()
        });
    }
    let e = engine(&sim);
    e.refresh_snapshot().await.unwrap();
    assert_eq!(
        e.broker_symbol("USOIL"),
        "USOUSD",
        "USOIL resolves to broker's WTI alias"
    );
    assert_eq!(
        e.broker_symbol("UKOIL"),
        "XBRUSD.cash",
        "UKOIL resolves to broker's Brent alias with suffix"
    );
    assert_eq!(
        e.broker_symbol("NAS100"),
        "USTEC",
        "NAS100 resolves to broker's Nasdaq alias"
    );
    assert_eq!(
        e.broker_symbol("EURUSD"),
        "EURUSDm",
        "base symbol resolves to broker's suffixed pair"
    );
    assert_eq!(e.broker_symbol("Unknown.x"), "Unknown.x");
}

#[tokio::test]
async fn an_undone_connection_switch_is_told_not_hidden() {
    let (_, e) = ready(10_000.0).await;
    assert_eq!(e.status().transport_notice, None);
    let mut events = e.subscribe();
    e.set_transport_notice(
        "Connection change undone: Native MT5 did not take over (no account within 60s), so the desk went back to MT5 bridge.".into(),
    );
    assert!(
        e.status()
            .transport_notice
            .unwrap()
            .contains("went back to MT5 bridge"),
        "the state carries it for a UI"
    );
    loop {
        match events.recv().await.unwrap() {
            Event::Warning { message } => {
                assert!(message.starts_with("Connection change undone"));
                break;
            }
            _ => continue,
        }
    }
}

#[tokio::test]
async fn an_unprocessed_cancel_stays_unknown_instead_of_being_resent() {
    let sim = SimTransport::new(10_000.0);
    sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let e = engine(&sim);
    let order = sim
        .send(
            &BrokerCommand::Pending {
                symbol: "XAUUSD".into(),
                kind: OrderKind::BuyLimit,
                volume: 0.1,
                price: 1990.0,
                sl: 0.0,
                tp: 0.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: String::new(),
            },
            "p",
        )
        .await
        .unwrap()
        .order
        .unwrap();
    let cancel = serde_json::to_string(&BrokerCommand::CancelOrder { ticket: order }).unwrap();
    e.ledger
        .begin_mutation("old-cancel", &cancel, now_ms() - (3 * 60_000) - 1)
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    e.ledger
        .begin_mutation("new-cancel", &cancel, now_ms())
        .unwrap();
    e.ledger.mark_inflight_uncertain(now_ms()).unwrap();
    assert_eq!(e.reconcile_uncertain().await.unwrap(), 0);
    assert_eq!(
        e.ledger.mutation_status("old-cancel").unwrap().as_deref(),
        Some("uncertain"),
        "a queued cancel can still execute later"
    );
    assert_eq!(
        e.ledger.mutation_status("new-cancel").unwrap().as_deref(),
        Some("uncertain"),
        "a cancel just sent may still be on its way"
    );
}

#[tokio::test]
async fn an_entry_in_doubt_holds_back_only_its_own_signal() {
    let (_, e) = ready(10_000.0).await;
    let first = market("bkt-1001234567893-7-leg0", 0.01);
    e.ledger
        .begin_mutation(
            "bkt-1001234567893-7-leg0",
            &serde_json::to_string(&first.command).unwrap(),
            now_ms(),
        )
        .unwrap();
    e.ledger
        .mark_uncertain("bkt-1001234567893-7-leg0", "timeout", now_ms())
        .unwrap();
    assert!(
        matches!(
            e.mutate(market("bkt-1001234567893-7-leg1", 0.01)).await,
            Err(EngineError::Uncertain(_))
        ),
        "its own next leg waits"
    );
    assert!(
        e.mutate(market("bkt-1001234567892-2538-leg0", 0.01))
            .await
            .unwrap()
            .ok,
        "another signal is not held back"
    );
}

async fn armed_receipt_engine(broker: &Arc<ReceiptBroker>) -> Arc<Engine> {
    broker.sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
    let mut s = Settings::default();
    s.transport = crate::settings::TransportConfig::Sim;
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    ledger.activate_account(1, "Sim").unwrap();
    let e = Engine::new(
        "in-doubt",
        s,
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        broker.clone(),
    );
    e.refresh_snapshot().await.unwrap();
    e.arm(&ArmAck {
        warning_read: true,
        real_account: false,
    })
    .unwrap();
    e
}

/// 30 Sep: a signal's first leg (a limit order) was in doubt, and cancelling
/// another pending order was refused until the reconcile found the leg.
#[tokio::test]
async fn a_cancel_of_another_order_goes_out_while_a_signal_entry_is_in_doubt() {
    let broker = Arc::new(ReceiptBroker::new());
    let e = armed_receipt_engine(&broker).await;
    let other = broker
        .sim
        .send(
            &BrokerCommand::Pending {
                symbol: "XAUUSD".into(),
                kind: OrderKind::BuyLimit,
                volume: 0.01,
                price: 1990.0,
                sl: 1980.0,
                tp: 0.0,
                stop_limit: 0.0,
                expiry: 0,
                comment: String::new(),
            },
            "hand-limit",
        )
        .await
        .unwrap()
        .order
        .unwrap();
    e.refresh_snapshot().await.unwrap();
    let leg = BrokerCommand::Pending {
        symbol: "XAUUSD".into(),
        kind: OrderKind::BuyLimit,
        volume: 0.01,
        price: 1995.0,
        sl: 1985.0,
        tp: 2010.0,
        stop_limit: 0.0,
        expiry: 0,
        comment: String::new(),
    };
    e.ledger
        .begin_mutation(
            "bkt-1001234567893-7-leg0",
            &serde_json::to_string(&leg).unwrap(),
            now_ms(),
        )
        .unwrap();
    e.ledger
        .mark_uncertain(
            "bkt-1001234567893-7-leg0",
            "no final broker result after 30 s",
            now_ms(),
        )
        .unwrap();

    let cancel = MutateRequest {
        client_mutation_id: "mobile-cancel-1".into(),
        command: BrokerCommand::CancelOrder { ticket: other },
        risk_cash: None,
    };
    assert!(
        e.mutate(cancel).await.unwrap().ok,
        "cancelling another order goes out"
    );
    let next_leg = MutateRequest {
        client_mutation_id: "bkt-1001234567893-7-leg1".into(),
        command: leg,
        risk_cash: Some(10.0),
    };
    assert!(
        matches!(e.mutate(next_leg).await, Err(EngineError::Uncertain(_))),
        "the same signal's next leg still waits"
    );
    assert_eq!(
        *broker.sent.lock().unwrap(),
        vec!["mobile-cancel-1".to_string()]
    );
}

/// A send handed back in doubt is chased at once and every few seconds, and
/// settles as soon as its late receipt is there, not at the next 10 s pass.
#[tokio::test]
async fn a_send_in_doubt_is_chased_until_its_late_receipt_settles_it() {
    let broker = Arc::new(ReceiptBroker::new());
    let e = armed_receipt_engine(&broker).await;
    let opened = broker
        .sim
        .send(&market("open", 0.1).command, "open")
        .await
        .unwrap();
    let ticket = opened.position.or(opened.order).unwrap();
    e.refresh_snapshot().await.unwrap();
    broker.late_results.store(true, Ordering::SeqCst);
    // A partial close: the book alone cannot prove it went through.
    let close = BrokerCommand::ClosePosition {
        ticket,
        volume: Some(0.05),
    };
    let request = MutateRequest {
        client_mutation_id: "partial".into(),
        command: close.clone(),
        risk_cash: None,
    };
    assert!(e.mutate(request).await.is_err());
    assert_eq!(
        e.ledger.mutation_status("partial").unwrap().as_deref(),
        Some("uncertain")
    );
    let queued = e
        .overdue_rx
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .try_recv()
        .unwrap();
    assert_eq!(
        queued, "partial",
        "the send in doubt is handed to the chaser"
    );

    let chaser = {
        let e = e.clone();
        tokio::spawn(async move {
            e.chase_uncertain_every(
                "partial",
                Duration::from_millis(40),
                Duration::from_secs(10),
            )
            .await
        })
    };
    // Waits for the third look, not a fixed time: a busy machine is late, but
    // a chase that looked only every 10 s would still not get there.
    tokio::time::timeout(Duration::from_secs(5), async {
        while broker.asked.load(Ordering::SeqCst) < 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("looked for at once and then again, not once per 10 s");
    assert_eq!(
        e.ledger.mutation_status("partial").unwrap().as_deref(),
        Some("uncertain")
    );
    *broker.receipt.lock().unwrap() = Some(BrokerResult {
        ok: true,
        retcode: Some(10009),
        position: Some(ticket),
        ..Default::default()
    });
    tokio::time::timeout(Duration::from_secs(2), chaser)
        .await
        .expect("chase ends once settled")
        .unwrap();
    assert_eq!(
        e.ledger.mutation_status("partial").unwrap().as_deref(),
        Some("succeeded")
    );
    assert_eq!(
        broker.settled.load(Ordering::SeqCst),
        1,
        "the transport is told, releasing its in-flight slot"
    );
}

#[tokio::test]
async fn a_newer_tick_reprices_open_positions_and_equity() {
    let (sim, e) = ready(10_000.0).await;
    assert!(e.mutate(market("reprice", 0.1)).await.unwrap().ok);
    e.refresh_snapshot().await.unwrap();
    let before = e.snapshot().unwrap();
    let p = before.positions[0].clone();
    let spec = before.specs["XAUUSD"].clone();
    e.on_tick(Tick {
        symbol: "XAUUSD".into(),
        time_ms: now_ms() + 5_000,
        bid: p.price_open + 3.0,
        ask: p.price_open + 3.2,
    });
    let after = e.snapshot().unwrap();
    let want = 3.0 / spec.tick_size * spec.tick_value * p.volume;
    assert!(
        (after.positions[0].profit - want).abs() < 1e-6,
        "profit {} want {want}",
        after.positions[0].profit
    );
    assert!((after.equity - (before.equity + want - p.profit)).abs() < 1e-6);
    let _ = sim;
}

#[tokio::test]
async fn a_closed_tickets_reservation_from_before_a_restart_is_released() {
    let (_, e) = ready(10_000.0).await;
    e.ledger
        .reserve(
            "t:987654",
            "XAUUSD",
            900.0,
            f64::MAX,
            now_ms() - 10 * 60_000,
        )
        .unwrap();
    e.refresh_snapshot().await.unwrap();
    assert!(
        e.ledger.reserved_total().unwrap() < 1e-9,
        "a ticket no longer at the broker still holds its risk"
    );
}

#[tokio::test]
async fn a_settled_requests_leftover_reservation_is_released_but_an_uncertain_one_is_kept() {
    let (_, e) = ready(10_000.0).await;
    let old = now_ms() - 10 * 60_000;
    for id in ["settled-entry", "doubtful-entry"] {
        e.ledger.begin_mutation(id, "{}", old).unwrap();
        e.ledger
            .reserve(id, "XAUUSD", 400.0, f64::MAX, old)
            .unwrap();
    }
    e.ledger
        .finish_mutation(
            "settled-entry",
            &BrokerResult {
                ok: true,
                position: Some(55),
                ..Default::default()
            },
            old,
        )
        .unwrap();
    e.ledger
        .mark_uncertain("doubtful-entry", "timeout", old)
        .unwrap();
    e.refresh_snapshot().await.unwrap();
    let keys = e.ledger.reservation_keys().unwrap();
    assert!(
        !keys.contains(&"settled-entry".to_string()),
        "a settled request still holds risk under its id"
    );
    assert!(
        keys.contains(&"doubtful-entry".to_string()),
        "an entry still in doubt must keep its risk"
    );
}

#[tokio::test]
async fn a_phone_streams_only_the_prices_it_uses() {
    let (_, e) = ready(10_000.0).await;
    let mut s = e.settings();
    s.symbols = vec!["XAUUSD".into(), "BTCUSD".into(), "USDX".into()];
    // The desk also streams its watch-only list (23 Nov); a short one keeps this readable.
    s.watch_symbols = vec!["EURUSD".into(), "btcusd".into()];
    e.update_settings(s).unwrap();
    assert_eq!(
        e.streamed_symbols(),
        vec!["XAUUSD", "BTCUSD", "USDX", "EURUSD"],
        "the desk streams its whole list and its watch list, each once"
    );
    e.set_stream_on_demand(true);
    assert_eq!(
        e.streamed_symbols(),
        vec!["XAUUSD"],
        "nothing asked for bitcoin or the dollar index"
    );
    e.want_symbols(&["BTCUSD".into()]);
    assert_eq!(
        e.streamed_symbols(),
        vec!["XAUUSD", "BTCUSD"],
        "a chart on bitcoin streams it"
    );
}

/// 30 Sep: a signal's first leg came back "trade result deadline exceeded;
/// still awaiting final broker result". Its other legs were never sent, the
/// phone said "Could not place it", and the reconcile later found the first
/// order at the broker. The rest now go once it settles, unless the signal
/// has stopped being worth placing, and the send is "awaiting", not failed.
mod held_back_legs {
    use super::*;
    use crate::signals::engine_ops::{Handled, Placement};
    use crate::signals::inbox::Inbound;
    use crate::signals::parse::Action;
    use crate::signals::store::Unsent;
    use crate::signals::{ChannelConfig, Leg, Mode, Plan};

    const CHANNEL: i64 = -777;
    const BASKET: &str = "bkt-777-9";

    fn engine_settings(mode: Mode) -> Settings {
        let mut s = Settings::default();
        s.transport = crate::settings::TransportConfig::Sim;
        let mut c = ChannelConfig::new(CHANNEL, "provider");
        c.mode = mode;
        s.signal_channels.push(c);
        s
    }
    async fn engine_on(
        broker: &Arc<ReceiptBroker>,
        ledger: Arc<Ledger>,
        mode: Mode,
    ) -> Arc<Engine> {
        let e = Engine::new(
            "in-doubt",
            engine_settings(mode),
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            broker.clone(),
        );
        e.refresh_snapshot().await.unwrap();
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        e
    }
    async fn setup_as(mode: Mode) -> (Arc<ReceiptBroker>, Arc<Ledger>, Arc<Engine>) {
        let broker = Arc::new(ReceiptBroker::new());
        broker.sim.push_tick("XAUUSD", 2000.0, 2000.2, now_ms());
        let ledger = Arc::new(Ledger::open_memory().unwrap());
        ledger.activate_account(1, "Sim").unwrap();
        let e = engine_on(&broker, ledger.clone(), mode).await;
        (broker, ledger, e)
    }
    async fn setup() -> (Arc<ReceiptBroker>, Arc<Ledger>, Arc<Engine>) {
        setup_as(Mode::Auto).await
    }
    fn plan() -> Plan {
        Plan {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            legs: vec![
                Leg {
                    entry: 1995.0,
                    volume: 0.01,
                },
                Leg {
                    entry: 1993.0,
                    volume: 0.01,
                },
                Leg {
                    entry: 1991.0,
                    volume: 0.01,
                },
            ],
            stop: 1980.0,
            targets: vec![2020.0],
            stop_assumed: false,
            risk_cash: 10.0,
            dropped_legs: 0,
            over_budget: false,
            risk_pct: 0.0,
            source: None,
            zone: None,
        }
    }
    fn msg() -> Inbound {
        Inbound {
            channel_id: CHANNEL,
            channel: "provider".into(),
            message_id: 9,
            at_ms: now_ms(),
            text: "BUY 1995-1991 SL 1980 TP 2020".into(),
            ..Default::default()
        }
    }
    fn leg(n: usize) -> String {
        format!("{BASKET}-leg{n}")
    }
    async fn orders(broker: &ReceiptBroker) -> usize {
        broker.sim.snapshot().await.unwrap().orders.len()
    }
    fn sent(broker: &ReceiptBroker) -> Vec<String> {
        broker.sent.lock().unwrap().clone()
    }
    fn basket(e: &Engine) -> crate::signals::store::Basket {
        e.signals
            .lock()
            .unwrap()
            .baskets
            .iter()
            .find(|b| b.id == BASKET)
            .cloned()
            .expect("basket recorded")
    }
    fn unsent(e: &Engine) -> Option<Unsent> {
        basket(e).unsent
    }
    fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            out.push(ev);
        }
        out
    }
    fn notes(events: &[Event]) -> Vec<(String, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::SignalManaged { title, what, .. } => Some((title.clone(), what.clone())),
                _ => None,
            })
            .collect()
    }
    fn placed(events: &[Event]) -> Vec<(String, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::SignalPlaced { title, summary, .. } => {
                    Some((title.clone(), summary.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// Places the plan with leg 0's answer lost: the broker takes it, the
    /// engine does not hear so.
    async fn first_leg_in_doubt(broker: &ReceiptBroker, e: &Engine) -> Placement {
        broker.late_results.store(true, Ordering::SeqCst);
        let placed = e
            .place_basket(&plan(), &msg())
            .await
            .expect("a leg in doubt is sent, not failed");
        broker.late_results.store(false, Ordering::SeqCst);
        placed
    }
    /// The chase finds leg 0 at the broker (or its refusal) and settles it.
    async fn settle(e: &Engine, id: &str) {
        e.refresh_snapshot().await.unwrap();
        e.chase_uncertain_every(id, Duration::from_millis(10), Duration::from_millis(500))
            .await;
    }

    #[tokio::test]
    async fn the_rest_wait_for_a_leg_in_doubt_and_go_once_it_is_adopted() {
        let (broker, _, e) = setup().await;
        let placement = first_leg_in_doubt(&broker, &e).await;
        assert!(placement.awaiting, "{placement:?}");
        assert_eq!(
            sent(&broker),
            vec![leg(0)],
            "nothing after the leg in doubt was sent"
        );
        assert_eq!(orders(&broker).await, 1);
        let held = unsent(&e).expect("the rest are kept on the basket");
        assert_eq!(held.after, leg(0));
        assert_eq!(
            held.legs.iter().map(|l| l.id.clone()).collect::<Vec<_>>(),
            vec![leg(1), leg(2)]
        );
        assert!(
            matches!(&held.legs[0].command, BrokerCommand::Pending { price, volume, sl, tp, .. }
            if *price == 1993.0 && *volume == 0.01 && *sl == 1980.0 && *tp == 2020.0),
            "{:?}",
            held.legs[0].command
        );
        // Nothing moves while the answer is still out.
        e.refresh_snapshot().await.unwrap();
        e.resume_unsent().await;
        assert_eq!(sent(&broker), vec![leg(0)]);

        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        assert_eq!(
            e.ledger.mutation_status(&leg(0)).unwrap().as_deref(),
            Some("succeeded")
        );
        assert_eq!(
            sent(&broker),
            vec![leg(0), leg(1), leg(2)],
            "the rest went, in order"
        );
        assert_eq!(orders(&broker).await, 3);
        let b = basket(&e);
        assert_eq!(b.tickets.len(), 3, "every order belongs to the basket");
        assert!(b.unsent.is_none());
        assert_eq!(b.closed_ms, 0);
        let events = drain(&mut rx);
        assert_eq!(
            placed(&events),
            vec![(
                "Gold buy placed".to_string(),
                crate::signals::words::plan_summary(&plan())
            )]
        );
        assert!(
            notes(&events).is_empty(),
            "no second notice for the same trade: {:?}",
            notes(&events)
        );
    }

    #[tokio::test]
    async fn a_second_leg_in_doubt_stops_them_again_and_the_last_follows_it() {
        let (broker, _, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        broker.late_results.store(true, Ordering::SeqCst);
        settle(&e, &leg(0)).await;
        broker.late_results.store(false, Ordering::SeqCst);
        assert_eq!(
            sent(&broker),
            vec![leg(0), leg(1)],
            "stopped on leg 1 in doubt"
        );
        let held = unsent(&e).unwrap();
        assert_eq!(held.after, leg(1));
        assert_eq!(
            held.legs.iter().map(|l| l.id.clone()).collect::<Vec<_>>(),
            vec![leg(2)]
        );
        let mut rx = e.subscribe();
        settle(&e, &leg(1)).await;
        assert_eq!(sent(&broker), vec![leg(0), leg(1), leg(2)]);
        assert_eq!(basket(&e).tickets.len(), 3);
        assert!(unsent(&e).is_none());
        assert_eq!(
            placed(&drain(&mut rx)).len(),
            1,
            "one placed notice, once it is all on"
        );
    }

    #[tokio::test]
    async fn a_leg_in_doubt_the_broker_refused_still_lets_the_rest_go() {
        let (broker, _, e) = setup().await;
        broker.lost_sends.store(true, Ordering::SeqCst);
        assert!(e.place_basket(&plan(), &msg()).await.unwrap().awaiting);
        broker.lost_sends.store(false, Ordering::SeqCst);
        assert_eq!(orders(&broker).await, 0);
        *broker.receipt.lock().unwrap() = Some(BrokerResult {
            ok: false,
            retcode: Some(10018),
            error: "market closed".into(),
            ..Default::default()
        });
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        assert_eq!(
            e.ledger.mutation_status(&leg(0)).unwrap().as_deref(),
            Some("rejected")
        );
        assert_eq!(
            orders(&broker).await,
            2,
            "the channel still wanted its other layers"
        );
        assert_eq!(basket(&e).tickets.len(), 2);
        let events = drain(&mut rx);
        let placed = placed(&events);
        assert_eq!(placed.len(), 1);
        assert!(
            placed[0]
                .1
                .ends_with("1 of the 3 orders did not go on: market closed."),
            "{}",
            placed[0].1
        );
    }

    /// Drop checks: each leaves leg 0 alone and sends nothing more.
    async fn dropped(
        e: &Engine,
        broker: &ReceiptBroker,
        rx: &mut broadcast::Receiver<Event>,
    ) -> String {
        assert!(
            !sent(broker).contains(&leg(1)),
            "a held-back leg went: {:?}",
            sent(broker)
        );
        assert!(unsent(e).is_none(), "the held-back legs are let go");
        let notes = notes(&drain(rx));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].0, "Gold buy orders not sent");
        assert!(
            notes[0].1.contains("so the other 2 orders were not sent"),
            "{}",
            notes[0].1
        );
        notes[0].1.clone()
    }

    #[tokio::test]
    async fn past_its_entry_window_the_rest_are_not_sent() {
        let (broker, _, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        e.signals
            .lock()
            .unwrap()
            .basket_mut(BASKET)
            .unwrap()
            .opened_ms = now_ms() - 241 * 60_000;
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        let said = dropped(&e, &broker, &mut rx).await;
        assert!(
            said.contains("the signal's 240-minute entry window had passed"),
            "{said}"
        );
        assert!(
            said.ends_with("What did go on is still managed."),
            "leg 0 is on: {said}"
        );
    }

    #[tokio::test]
    async fn once_the_target_prints_the_rest_are_not_sent() {
        let (broker, _, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        broker.sim.push_tick("XAUUSD", 2021.0, 2021.2, now_ms() + 1);
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        let said = dropped(&e, &broker, &mut rx).await;
        assert!(said.contains("TP1 had been reached"), "{said}");
    }

    #[tokio::test]
    async fn once_the_stop_prints_the_rest_are_not_sent_even_before_the_answer() {
        let (broker, _, e) = setup().await;
        broker.lost_sends.store(true, Ordering::SeqCst);
        e.place_basket(&plan(), &msg()).await.unwrap();
        broker.lost_sends.store(false, Ordering::SeqCst);
        broker.sim.push_tick("XAUUSD", 1979.0, 1979.2, now_ms() + 1);
        e.refresh_snapshot().await.unwrap();
        let mut rx = e.subscribe();
        e.resume_unsent().await;
        let said = dropped(&e, &broker, &mut rx).await;
        assert!(
            said.contains("price had reached the signal's target or stop"),
            "{said}"
        );
        assert!(said.ends_with("Nothing else went on."), "{said}");
        assert_eq!(
            e.ledger.mutation_status(&leg(0)).unwrap().as_deref(),
            Some("uncertain"),
            "leg 0 is still chased on its own"
        );
    }

    #[tokio::test]
    async fn with_hedging_off_an_opposite_trade_stops_the_rest() {
        let (broker, _, e) = setup().await;
        let mut s = e.settings();
        s.allow_hedging = false;
        e.update_settings(s).unwrap();
        first_leg_in_doubt(&broker, &e).await;
        broker
            .sim
            .send(
                &BrokerCommand::Market {
                    symbol: "XAUUSD".into(),
                    side: Side::Sell,
                    volume: 0.01,
                    sl: 2010.0,
                    tp: 0.0,
                    comment: String::new(),
                },
                "by-hand",
            )
            .await
            .unwrap();
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        let said = dropped(&e, &broker, &mut rx).await;
        assert!(
            said.contains("a sell on gold was open and hedging is off"),
            "{said}"
        );
    }

    #[tokio::test]
    async fn a_disarmed_account_sends_none_of_the_rest() {
        let (broker, _, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        e.disarm("user");
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        let said = dropped(&e, &broker, &mut rx).await;
        assert!(said.contains("the account had been disarmed"), "{said}");
        assert_eq!(
            basket(&e).tickets.len(),
            1,
            "leg 0 is still adopted and managed"
        );
    }

    #[tokio::test]
    async fn a_disarm_the_owner_did_not_ask_for_keeps_them_until_re_armed() {
        let (broker, ledger, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        let before = unsent(&e).unwrap();
        drop(e);
        // A restart still logging in: not armed yet, but the owner meant it to be.
        let e = Engine::new(
            "in-doubt",
            engine_settings(Mode::Auto),
            ledger,
            Arc::new(BarStore::open_memory().unwrap()),
            broker.clone(),
        );
        e.refresh_snapshot().await.unwrap();
        assert!(!e.armed());
        let mut rx = e.subscribe();
        settle(&e, &leg(0)).await;
        e.resume_unsent().await;
        assert_eq!(unsent(&e), Some(before), "kept, not dropped");
        assert!(notes(&drain(&mut rx)).is_empty());
        assert_eq!(sent(&broker), vec![leg(0)]);
        e.arm(&ArmAck {
            warning_read: true,
            real_account: false,
        })
        .unwrap();
        e.refresh_snapshot().await.unwrap();
        e.resume_unsent().await;
        assert_eq!(
            sent(&broker),
            vec![leg(0), leg(1), leg(2)],
            "re-armed, the rest go"
        );
        assert!(unsent(&e).is_none());
        // A lost lease the same.
        e.disarm("lease_lost");
        assert!(!e.owner_disarmed());
    }

    #[tokio::test]
    async fn a_channel_cancel_takes_the_held_back_legs_with_it() {
        let (broker, _, e) = setup().await;
        broker.lost_sends.store(true, Ordering::SeqCst);
        e.place_basket(&plan(), &msg()).await.unwrap();
        broker.lost_sends.store(false, Ordering::SeqCst);
        let said = e.manage_basket(BASKET, &[Action::Cancel]).await.unwrap();
        assert!(
            said.contains("2 unfilled buy orders were cancelled"),
            "{said}"
        );
        assert!(unsent(&e).is_none());
        *broker.receipt.lock().unwrap() = Some(BrokerResult {
            ok: false,
            error: "market closed".into(),
            ..Default::default()
        });
        settle(&e, &leg(0)).await;
        e.resume_unsent().await;
        assert_eq!(
            sent(&broker),
            vec![leg(0)],
            "nothing went after the channel cancelled"
        );
    }

    #[tokio::test]
    async fn the_held_back_legs_survive_a_restart() {
        let (broker, ledger, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        let before = unsent(&e).unwrap();
        drop(e);
        let e = engine_on(&broker, ledger, Mode::Auto).await;
        assert_eq!(unsent(&e), Some(before), "kept with the signal store");
        settle(&e, &leg(0)).await;
        assert_eq!(orders(&broker).await, 3);
        assert_eq!(basket(&e).tickets.len(), 3);
        assert!(unsent(&e).is_none());
    }

    #[tokio::test]
    async fn a_resume_replayed_never_places_a_leg_twice() {
        let (broker, _, e) = setup().await;
        first_leg_in_doubt(&broker, &e).await;
        let held = unsent(&e).unwrap();
        settle(&e, &leg(0)).await;
        assert_eq!(orders(&broker).await, 3);
        // A crash after the legs went and before the record was cleared.
        e.signals.lock().unwrap().basket_mut(BASKET).unwrap().unsent = Some(held);
        e.refresh_snapshot().await.unwrap();
        e.resume_unsent().await;
        e.resume_unsent().await;
        // And the same signal handled again.
        e.place_basket(&plan(), &msg()).await.unwrap();
        assert_eq!(
            sent(&broker),
            vec![leg(0), leg(1), leg(2)],
            "replays are answered from the ledger"
        );
        assert_eq!(orders(&broker).await, 3);
        assert_eq!(basket(&e).tickets.len(), 3);
        assert!(unsent(&e).is_none());
    }

    #[tokio::test]
    async fn approving_a_signal_whose_leg_is_in_doubt_says_sent_not_failed() {
        let (broker, _, e) = setup_as(Mode::Notify).await;
        let signal = Inbound {
            channel_id: CHANNEL,
            channel: "provider".into(),
            message_id: 11,
            at_ms: now_ms(),
            text: "BUY XAUUSD NOW SL 1990 TP 2020".into(),
            ..Default::default()
        };
        let Handled::Queued { id, .. } = e.on_signal(signal).await else {
            panic!("Notify queues")
        };
        broker.late_results.store(true, Ordering::SeqCst);
        let placement = e
            .approve_signal(&id, None)
            .await
            .expect("awaiting is not an error");
        broker.late_results.store(false, Ordering::SeqCst);
        assert!(placement.awaiting);
        let (title, summary, _) = e.signal_words(&id, &placement).unwrap();
        assert_eq!(title, "Gold buy sent, awaiting broker");
        assert!(
            summary.starts_with("Waiting for the broker to confirm it. Buy gold at market"),
            "{summary}"
        );
        assert!(
            e.signals
                .lock()
                .unwrap()
                .pending
                .iter()
                .any(|p| p.id == id && p.decided.as_deref() == Some("approved"))
        );
        // A second tap does not place it again.
        assert!(e.approve_signal(&id, None).await.is_err());
        let mut rx = e.subscribe();
        settle(&e, "bkt-777-11-leg0").await;
        let events = drain(&mut rx);
        assert_eq!(
            placed(&events).first().map(|p| p.0.clone()).as_deref(),
            Some("Gold buy placed")
        );
        assert_eq!(broker.sim.snapshot().await.unwrap().positions.len(), 1);
    }

    #[tokio::test]
    async fn an_auto_signal_whose_leg_is_in_doubt_is_sent_and_says_so() {
        let (broker, _, e) = setup().await;
        let mut rx = e.subscribe();
        broker.late_results.store(true, Ordering::SeqCst);
        let handled = e
            .on_signal(Inbound {
                channel_id: CHANNEL,
                channel: "provider".into(),
                message_id: 12,
                at_ms: now_ms(),
                text: "BUY XAUUSD NOW SL 1990 TP 2020".into(),
                ..Default::default()
            })
            .await;
        broker.late_results.store(false, Ordering::SeqCst);
        assert!(
            matches!(handled, Handled::Placed { awaiting: true, ref id, .. } if id == "bkt-777-12"),
            "{handled:?}"
        );
        let events = drain(&mut rx);
        assert!(events.iter().any(|ev| matches!(ev, Event::SignalSent { title, .. } if title == "Gold buy sent, awaiting broker")));
        assert!(
            placed(&events).is_empty(),
            "not called placed before the broker confirms"
        );
        let json = serde_json::to_value(&handled).unwrap();
        assert_eq!(
            json["outcome"], "placed",
            "older readers still see it as taken"
        );
        assert_eq!(json["awaiting"], true);
    }
}

#[tokio::test]
async fn chart_frames_beyond_the_stored_seven_are_built_from_a_stored_one() {
    let sim = SimTransport::new(10_000.0);
    let e = engine(&sim);
    let h2 = crate::chart_frame::ChartFrame::parse("H2").unwrap();
    let built = e.frame_bars("XAUUSD", &h2, 20, None, false).await.unwrap();
    assert_eq!(built.len(), 20);
    assert!(
        built.windows(2).all(|w| w[1].time > w[0].time),
        "oldest first, one bar each"
    );
    assert!(
        built.iter().all(|b| b.time % 7200 == 0),
        "on a UTC server, H2 opens on even hours"
    );
    let closed = &built[built.len() - 2];
    let hours = e
        .bars
        .range("XAUUSD", Timeframe::H1, closed.time, closed.time + 7200, 5)
        .unwrap();
    assert!(!hours.is_empty());
    assert_eq!(
        closed.high,
        hours.iter().map(|b| b.high).fold(f64::MIN, f64::max),
        "the H2 high is its hours' high"
    );
    let m15 = crate::chart_frame::ChartFrame::parse("M15").unwrap();
    assert_eq!(
        e.frame_bars("XAUUSD", &m15, 10, None, false)
            .await
            .unwrap()
            .len(),
        10,
        "a stored frame is served as it is"
    );
    assert_eq!(
        e.frame_markup("XAUUSD", &h2, 100).await.unwrap().timeframe,
        "H2"
    );
}

#[tokio::test]
async fn the_detailed_backtest_reads_real_ticks_only_when_a_store_holds_the_market() {
    let sim = SimTransport::new(10_000.0);
    let e = engine(&sim);
    let st = crate::rules::strategy::Strategy {
        id: "t".into(),
        timeframe: "H1".into(),
        symbols: vec!["XAUUSD".into()],
        ..Default::default()
    };
    // No store set: nothing changes.
    let inp = e
        .replay_inputs(std::slice::from_ref(&st), "XAUUSD", 200, true)
        .await
        .unwrap();
    assert!(inp.tick_store.is_none() && inp.tick_note.is_empty());
    // A store with no days for gold: not used, and the result says so.
    let root = std::env::temp_dir().join(format!("gd-engine-ticks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut s = e.settings();
    s.tick_store = root.display().to_string();
    e.update_settings(s).unwrap();
    let inp = e
        .replay_inputs(std::slice::from_ref(&st), "XAUUSD", 200, true)
        .await
        .unwrap();
    assert!(inp.tick_store.is_none());
    assert_eq!(
        inp.tick_note,
        "No real ticks are kept for XAUUSD, so ticks were not used."
    );
    let mut b = crate::rules::strategy::Backtest {
        data_quality: "m1".into(),
        ..Default::default()
    };
    inp.note(&mut b);
    assert_eq!(
        b.data_note,
        "No real ticks are kept for XAUUSD, so ticks were not used."
    );
    // A day held: the detailed path reads it; the quick path never does.
    let store = crate::rules::ticks::TickStore::new(&root);
    store
        .save_day(
            "XAUUSD",
            20_465,
            &[crate::rules::ticks::Tick {
                time_ms: 20_465 * 86_400_000,
                bid: 2000.0,
                ask: 2000.3,
            }],
            Default::default(),
        )
        .unwrap();
    let inp = e
        .replay_inputs(std::slice::from_ref(&st), "XAUUSD", 200, true)
        .await
        .unwrap();
    assert!(inp.tick_store.is_some() && inp.tick_note.is_empty());
    assert!(
        e.replay_inputs(std::slice::from_ref(&st), "XAUUSD", 200, false)
            .await
            .unwrap()
            .tick_store
            .is_none()
    );
    // A real-ticks result keeps no fallback note.
    let mut b = crate::rules::strategy::Backtest {
        data_quality: "ticks".into(),
        ..Default::default()
    };
    inp.note(&mut b);
    assert!(b.data_note.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_split_strategy_saves_its_copies_off_and_backtests_them_as_one_group() {
    let sim = SimTransport::new(10_000.0);
    let e = engine(&sim);
    let mut s = e.settings();
    s.strategies.push(crate::rules::strategy::Strategy {
        id: "b".into(),
        name: "Break".into(),
        timeframe: "H1".into(),
        symbols: vec!["XAUUSD".into()],
        session: crate::rules::strategy::Session {
            days: [true; 7],
            ..Default::default()
        },
        ..Default::default()
    });
    e.update_settings(s).unwrap();
    let split = e.split_by_session("b").unwrap();
    assert_eq!(split.copies.len(), 4);
    let saved = e.settings().strategies;
    assert_eq!(
        saved
            .iter()
            .filter(|x| x.split_from == "b" && !x.enabled)
            .count(),
        4
    );
    assert!(e.split_by_session("b").is_err(), "not twice");
    let g = e
        .backtest_group("b-london", "XAUUSD", 300, None, Default::default())
        .await
        .unwrap();
    assert_eq!(g.parts.len(), 4);
    assert!(g.peak_open <= g.max_positions);
}

fn closed_deal(time: i64, profit: f64) -> Deal {
    Deal {
        ticket: time,
        order: time,
        position_id: time,
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        entry: DealEntry::Out,
        volume: 0.01,
        price: 4000.0,
        profit,
        swap: 0.0,
        commission: 0.0,
        time,
        comment: String::new(),
    }
}

#[test]
fn the_year_line_is_worked_back_from_the_balance_and_starts_at_the_first_deal() {
    let today = 20_000i64;
    let deals = vec![
        closed_deal((today - 10) * 86_400 + 3_600, 50.0),
        closed_deal((today - 3) * 86_400 + 7_200, -20.0),
        closed_deal(today * 86_400 + 60, 5.0),
    ];
    let days = rebuild_day_closes(1_035.0, &deals, today, 365);
    // From the first deal's day to yesterday, one close each.
    assert_eq!(days.len(), 10);
    assert_eq!(days.first().unwrap().day_ms, (today - 10) * 86_400_000);
    assert_eq!(days.last().unwrap().day_ms, (today - 1) * 86_400_000);
    // Yesterday closed before today's +5; three days ago after the -20; ten days ago after the +50 only.
    assert!((days.last().unwrap().equity - 1_030.0).abs() < 1e-9);
    assert!((days[7].equity - 1_030.0).abs() < 1e-9);
    assert!((days[6].equity - 1_050.0).abs() < 1e-9);
    assert!((days[0].equity - 1_050.0).abs() < 1e-9);
    assert!(rebuild_day_closes(1_000.0, &[], today, 365).is_empty());
}

#[test]
fn deals_older_than_the_year_only_move_the_start_not_the_range() {
    let today = 20_000i64;
    let deals = vec![
        closed_deal((today - 400) * 86_400, 100.0),
        closed_deal((today - 2) * 86_400, 10.0),
    ];
    let days = rebuild_day_closes(1_110.0, &deals, today, 365);
    assert_eq!(days.len(), 2);
    assert!((days[0].equity - 1_110.0).abs() < 1e-9);
}

#[tokio::test]
async fn which_roots_were_layered_survives_a_restart() {
    let (sim, e) = ready(10_000.0).await;
    let r = e.mutate(market("root", 0.01)).await.unwrap();
    let root = r.position.unwrap();
    e.refresh_snapshot().await.unwrap();
    {
        let mut st = e.rule_state.lock().unwrap();
        st.layered.insert(root);
        e.save_layered(&st);
    }
    // A new engine on the same ledger, as after a restart.
    let again = Engine::new(
        "test",
        e.settings(),
        e.ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    again.refresh_snapshot().await.unwrap();
    assert!(again.rule_state.lock().unwrap().layered.contains(&root));
}

fn alert_at(id: &str, expires_ms: i64) -> rules::strategy::StrategyAlert {
    rules::strategy::StrategyAlert {
        id: id.into(),
        strategy_id: "s1".into(),
        name: "Breakout".into(),
        symbol: "XAUUSD".into(),
        side: Side::Buy,
        volume: 0.01,
        price: 2000.0,
        sl: 1990.0,
        tp: 2020.0,
        at_ms: now_ms(),
        expires_ms,
        command: BrokerCommand::Market {
            symbol: "XAUUSD".into(),
            side: Side::Buy,
            volume: 0.01,
            sl: 1990.0,
            tp: 2020.0,
            comment: String::new(),
        },
        decided: None,
    }
}

fn restarted(sim: &SimTransport, e: &Engine) -> Arc<Engine> {
    Engine::new(
        "test",
        e.settings(),
        e.ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    )
}

#[tokio::test]
async fn strategy_alerts_and_their_decisions_survive_a_restart() {
    let (sim, e) = ready(10_000.0).await;
    let snap = e.snapshot().unwrap();
    let st = rules::strategy::Strategy {
        id: "s1".into(),
        name: "Breakout".into(),
        ..Default::default()
    };
    let cmd = alert_at("x", 0).command;
    e.raise_strategy_alert(
        &st,
        "st:s1:XAUUSD:H1:1".into(),
        cmd.clone(),
        &snap,
        now_ms() / 1000 + 3600,
    );
    e.raise_strategy_alert(
        &st,
        "st:s1:XAUUSD:H1:2".into(),
        cmd,
        &snap,
        now_ms() / 1000 + 3600,
    );
    assert!(e.dismiss_strategy_alert("st:s1:XAUUSD:H1:2"));
    let again = restarted(&sim, &e);
    let kept = again.strategy_alerts();
    assert_eq!(kept.len(), 2, "a restart lost the pending alerts");
    assert!(
        kept.iter()
            .find(|a| a.id.ends_with(":1"))
            .unwrap()
            .decided
            .is_none()
    );
    assert_eq!(
        kept.iter()
            .find(|a| a.id.ends_with(":2"))
            .unwrap()
            .decided
            .as_deref(),
        Some("dismissed")
    );
}

#[tokio::test]
async fn restored_strategy_alerts_drop_after_a_day_and_keep_the_newest_fifty() {
    let (sim, e) = ready(10_000.0).await;
    let now = now_ms();
    let mut all = vec![alert_at("old", now - 25 * 3_600_000)];
    all.extend((0..60).map(|i| alert_at(&format!("a{i}"), now + 60_000)));
    e.ledger
        .kv_set("strategy_alerts", &serde_json::to_string(&all).unwrap())
        .unwrap();
    let again = restarted(&sim, &e);
    let kept = again.rule_state.lock().unwrap().strategy_alerts.clone();
    assert_eq!(kept.len(), 50);
    assert!(kept.iter().all(|a| a.id != "old"));
    assert_eq!(kept.last().unwrap().id, "a59");
    assert_eq!(kept.first().unwrap().id, "a10");
}

#[tokio::test]
async fn layer_risk_survives_a_restart() {
    let (sim, e) = ready(10_000.0).await;
    e.rule_state.lock().unwrap().layer_risk.insert(77, 12.5);
    e.save_layer_risk();
    let again = restarted(&sim, &e);
    assert_eq!(
        again.rule_state.lock().unwrap().layer_risk.get(&77),
        Some(&12.5)
    );
}

#[tokio::test]
async fn a_failed_ledger_write_is_told_as_a_warning_and_changes_nothing_else() {
    let (_sim, e) = ready(10_000.0).await;
    let mut events = e.subscribe();
    e.ledger.lock().execute("DROP TABLE kv", []).unwrap();
    e.save_signals();
    let mut warned = false;
    while let Ok(ev) = events.try_recv() {
        if let Event::Warning { message } = ev {
            warned |= message.contains("signals");
        }
    }
    assert!(warned, "a failed signals write said nothing");
}

#[tokio::test]
async fn currency_exposure_and_leverage_caps_refuse_entries_only_when_on() {
    let (_, e) = ready(1_000.0).await;
    assert!(
        e.mutate(market("off", 0.01)).await.unwrap().ok,
        "both caps off by default"
    );
    let (_, e) = ready(1_000.0).await;
    let mut s = e.settings();
    s.currency_exposure_cap_pct = 0.000_1;
    e.update_settings(s).unwrap();
    let err = e.mutate(market("ccy", 0.01)).await.unwrap_err().to_string();
    assert!(err.contains("Currency exposure cap"), "{err}");
    let (_, e) = ready(1_000.0).await;
    let mut s = e.settings();
    s.account_max_leverage = 0.5; // 0.01 lot of gold at 2,000 is 2,000 notional = 2x equity
    e.update_settings(s).unwrap();
    let err = e.mutate(market("lev", 0.01)).await.unwrap_err().to_string();
    assert!(err.contains("leverage cap"), "{err}");
}

/// Gold's smallest lot at a wide stop was most of a small account, whatever
/// the strategy's own risk said.
#[tokio::test]
async fn a_trade_over_the_owners_share_of_equity_is_refused_even_at_the_smallest_lot() {
    for (pct, refused) in [(0.0, false), (10.0, false), (0.1, true)] {
        let (_, e) = ready(1_000.0).await;
        let mut s = e.settings();
        s.max_trade_risk_pct = pct;
        e.update_settings(s).unwrap();
        let got = e.mutate(market("share", 0.01)).await;
        assert_eq!(got.is_err(), refused, "{pct}%: {got:?}");
        if let Err(err) = got {
            let err = err.to_string();
            assert!(err.contains("0.1% most per trade"), "{err}");
        }
    }
    // By hand too. A hand trade with no stop has no risk to measure, and the
    // cap does not turn into a demand for one: that is a rule of its own.
    for (sl, refused) in [(1990.0, true), (0.0, false)] {
        let (_, e) = ready(1_000.0).await;
        let mut s = e.settings();
        s.max_trade_risk_pct = 0.1;
        e.update_settings(s).unwrap();
        let mut req = market("hand", 0.01);
        req.risk_cash = None;
        if let BrokerCommand::Market { sl: stop, .. } = &mut req.command {
            *stop = sl;
        }
        let got = e.one_click(req).await;
        assert_eq!(got.is_err(), refused, "stop {sl}: {got:?}");
    }
    let mut s = Settings::default();
    s.max_trade_risk_pct = 101.0;
    assert!(s.validate().is_err());
}

#[tokio::test]
async fn live_spread_samples_survive_a_restart() {
    let sim = SimTransport::new(10_000.0);
    let ledger = Arc::new(Ledger::open_memory().unwrap());
    let a = Engine::new(
        "before",
        Settings::default(),
        ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    let ten_utc = 1_796_000_000 - 1_796_000_000 % 86_400 + 10 * 3_600;
    let json = {
        let mut rs = a.rule_state.lock().unwrap();
        for m in 0..25 {
            rs.observe_spread("XAUUSD", ten_utc + m * 60, 0.20 + (m % 5) as f64 * 0.01);
        }
        rs.observe_spread("XAUUSD", ten_utc + 24 * 60 + 30, 9.0); // the same minute again: not a new sample
        assert_eq!(rs.spread_profiles["XAUUSD"].median(ten_utc), Some(0.22));
        let json = rs
            .spreads_to_save(now_ms())
            .expect("first samples are saved");
        assert!(
            rs.spreads_to_save(now_ms()).is_none(),
            "nothing new, nothing saved"
        );
        rs.observe_spread("XAUUSD", ten_utc + 3_000, 0.3);
        assert!(
            rs.spreads_to_save(now_ms()).is_none(),
            "at most one save per ten minutes"
        );
        assert!(
            rs.spreads_to_save(now_ms() + rules::SPREADS_SAVE_MS)
                .is_some()
        );
        json
    };
    a.persist(rules::SPREADS_KEY, &json);
    drop(a);
    let b = Engine::new(
        "after",
        Settings::default(),
        ledger.clone(),
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim.clone()),
    );
    let rs = b.rule_state.lock().unwrap();
    assert_eq!(
        rs.spread_profiles["XAUUSD"].median(ten_utc),
        Some(0.22),
        "the hour's median is back after the restart"
    );
    assert_eq!(rs.spread_profiles["XAUUSD"].samples(ten_utc), 25);
    drop(rs);
    // A broken save is dropped, never guessed.
    ledger
        .kv_set(rules::SPREADS_KEY, r#"{"XAUUSD":{"hours":[[0.2]]}}"#)
        .unwrap();
    let c = Engine::new(
        "broken",
        Settings::default(),
        ledger,
        Arc::new(BarStore::open_memory().unwrap()),
        Arc::new(sim),
    );
    assert!(c.rule_state.lock().unwrap().spread_profiles.is_empty());
}
