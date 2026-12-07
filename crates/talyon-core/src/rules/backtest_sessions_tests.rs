use super::*;

/// 1 January 2026, a Thursday, as days since 1970.
const JAN_1_2026: i64 = 20_454;
fn at(day_of_2026: i64, hour: i64, minute: i64) -> i64 {
    (JAN_1_2026 + day_of_2026) * 86_400 + hour * 3600 + minute * 60
}
fn weekdays() -> Session {
    Session::default()
}

#[test]
fn the_same_utc_hour_lands_in_a_different_block_in_summer_and_winter() {
    // 06:30 UTC on Wednesday 14 January (GMT) is 06:30 in the UK: block 0, Asia.
    let winter = at(13, 6, 30);
    assert_eq!(uk_local(winter), (2, 6 * 60 + 30));
    // 06:30 UTC on Wednesday 15 July (BST) is 07:30: block 1, London.
    let summer = at(195, 6, 30);
    assert_eq!(uk_local(summer), (2, 7 * 60 + 30));
    assert_eq!(super::super::strategy::uk_block(winter), (2, 0));
    assert_eq!(super::super::strategy::uk_block(summer), (2, 1));
}

#[test]
fn split_counts_each_trade_by_when_it_opened_in_uk_time() {
    let trades = [
        (at(13, 6, 30), 2.0),   // Wed, GMT 06:30: Asia, block 0
        (at(195, 6, 30), -1.0), // Wed, BST 07:30: London, block 1
        (at(195, 13, 30), 1.0), // Wed, BST 14:30: London, New York, overlap; block 2
        (at(15, 21, 30), 0.02), // Fri, GMT 21:30: New York, block 4, a scratch
        (at(17, 23, 30), -0.5), // Sun, GMT 23:30: Asia, block 4
    ];
    let s = split(&trades, 0.05, &weekdays());
    let row =
        |rows: &[BucketStats], key: &str| rows.iter().find(|b| b.key == key).cloned().unwrap();
    // blocks and days each add up to the whole
    let total: f64 = trades.iter().map(|t| t.1).sum();
    for rows in [&s.blocks, &s.days] {
        assert_eq!(rows.iter().map(|b| b.trades).sum::<usize>(), trades.len());
        assert!((rows.iter().map(|b| b.total_r).sum::<f64>() - total).abs() < 1e-9);
    }
    let b: Vec<(usize, f64)> = s.blocks.iter().map(|b| (b.trades, b.total_r)).collect();
    assert_eq!(
        b.iter().map(|x| x.0).collect::<Vec<_>>(),
        vec![1, 1, 1, 0, 2]
    );
    assert!((b[4].1 + 0.48).abs() < 1e-9);
    let asia = row(&s.sessions, "asia");
    assert_eq!((asia.trades, asia.wins, asia.losses), (2, 1, 1));
    assert!((asia.total_r - 1.5).abs() < 1e-9 && (asia.average_r - 0.75).abs() < 1e-9);
    assert!((asia.gross_win_r - 2.0).abs() < 1e-9 && (asia.gross_loss_r - 0.5).abs() < 1e-9);
    let london = row(&s.sessions, "london");
    assert_eq!(london.trades, 2);
    assert!(london.total_r.abs() < 1e-9);
    let ny = row(&s.sessions, "new_york");
    assert_eq!(
        (ny.trades, ny.wins, ny.losses),
        (2, 1, 0),
        "the 0.02R trade is a scratch"
    );
    assert_eq!(row(&s.sessions, "overlap").trades, 1);
    let wed = row(&s.days, "wed");
    assert_eq!((wed.trades, wed.wins, wed.losses), (3, 2, 1));
    assert_eq!(
        (
            row(&s.days, "fri").trades,
            row(&s.days, "sun").trades,
            row(&s.days, "mon").trades
        ),
        (1, 1, 0)
    );
    assert_eq!(s.blocks[0].label, "00:00-07:00");
    assert_eq!(asia.label, "Asia (22:00-07:00)");
    assert!(s.suggested_uk_hours.is_none(), "no block has five trades");
}

#[test]
fn trade_only_these_hours_keeps_profitable_blocks_with_enough_trades() {
    let mut trades = Vec::new();
    // 12 January 2026 is a Monday. Block 2 (12-17 UK) wins on Monday and Tuesday.
    for i in 0..3 {
        trades.push((at(11, 14, i), 1.0));
        trades.push((at(12, 14, i), 1.0));
    }
    // Block 1 (07-12) loses five times, all on Wednesday, so Wednesday loses too.
    for i in 0..5 {
        trades.push((at(13, 9, i), -1.0));
    }
    // Block 3 (17-20) wins big on Thursday but only four times: not judged.
    for i in 0..4 {
        trades.push((at(14, 18, i), 3.0));
    }
    let s = split(&trades, 0.05, &weekdays());
    assert_eq!(s.suggested_uk_hours, Some([4, 4, 0, 4, 4, 0, 0]));
    // painted hours already: only what is painted can stay
    let painted = Session {
        uk_hours: Some([0b00110, 0b00010, 0, 0b00100, 0, 0, 0]),
        ..weekdays()
    };
    assert_eq!(
        split(&trades, 0.05, &painted).suggested_uk_hours,
        Some([4, 0, 0, 4, 0, 0, 0])
    );
    // nothing to change: no suggestion
    let same = Session {
        uk_hours: Some([4, 4, 0, 4, 4, 0, 0]),
        ..weekdays()
    };
    assert_eq!(split(&trades, 0.05, &same).suggested_uk_hours, None);
}
