//! Replays of ten seconds of recorded public BTC data from three venues
//! (fixtures/btc-3venue.jsonl: one line per message, `v` the feed, `t` the
//! receive time in ms, `m` the text as received; the sequenced feed's
//! snapshot was cut to ±$100 around the mid to keep the file small).
use talyon_orderflow::book::{BookState, Gap};
use talyon_orderflow::engine::btc_three_venues;
use talyon_orderflow::frame::Encoder;
use talyon_orderflow::venues::BtcFeeds;
use talyon_orderflow::{Aggressor, BookMsg, Engine, Normalized, Output, VenueId, VenueMask};

struct Line {
    v: String,
    t: i64,
    m: String,
}

fn fixture() -> Vec<Line> {
    let text = include_str!("../fixtures/btc-3venue.jsonl");
    text.lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let j: serde_json::Value = serde_json::from_str(l).unwrap();
            Line {
                v: j["v"].as_str().unwrap().into(),
                t: j["t"].as_i64().unwrap(),
                m: j["m"].as_str().unwrap().into(),
            }
        })
        .collect()
}

/// Run lines through the readers and the engine; `skip` drops lines by index.
fn run(lines: &[Line], skip: &[usize]) -> (Engine, Vec<Output>, usize) {
    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let mut out = Vec::new();
    let mut msgs = Vec::new();
    let mut events = 0;
    for (i, l) in lines.iter().enumerate() {
        if skip.contains(&i) {
            continue;
        }
        msgs.clear();
        let venue = feeds
            .read(&l.v, &l.m, l.t, &mut msgs)
            .expect("every recorded message reads")
            .unwrap();
        for n in msgs.drain(..) {
            events += 1;
            engine.push(venue, n, l.t, &mut out);
        }
    }
    let end = lines.last().unwrap().t + 1_000;
    engine.advance(end, &mut out);
    (engine, out, events)
}

#[test]
fn every_venue_syncs_with_no_gap() {
    let (engine, out, events) = run(&fixture(), &[]);
    assert!(events > 1_000, "{events}");
    for v in 0..3 {
        let b = engine.book(VenueId(v)).unwrap();
        assert_eq!(b.state(), BookState::Live, "venue {v}");
        assert_eq!(b.stats.gaps, 0, "venue {v}: {:?}", b.stats);
        assert!(b.stats.diffs > 20, "venue {v}: {:?}", b.stats);
        let (bid, ask) = (b.best_bid().unwrap().0, b.best_ask().unwrap().0);
        assert!(bid < ask, "venue {v} crossed: {bid} {ask}");
    }
    // The checksum venue verified every diff: any parsing slip would be a gap.
    assert!(!out.iter().any(|o| matches!(o, Output::Resync(..))));
}

#[test]
fn trade_sides_agree_with_the_book() {
    // A buy aggressor trades at or above the mid, a sell at or below.
    let lines = fixture();
    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let mut out = Vec::new();
    let (mut agree, mut disagree) = (0, 0);
    for l in &lines {
        let mut msgs = Vec::new();
        let venue = feeds.read(&l.v, &l.m, l.t, &mut msgs).unwrap().unwrap();
        for n in msgs {
            if let Normalized::Trade(t) = &n
                && let Some(b) = engine.book(venue).filter(|b| b.is_live())
                && let Some(mid) = b.mid()
            {
                let ok = match t.aggressor {
                    Aggressor::Buy => t.price >= mid,
                    Aggressor::Sell => t.price <= mid,
                };
                if ok { agree += 1 } else { disagree += 1 }
            }
            engine.push(venue, n, l.t, &mut out);
        }
    }
    assert!(agree > 50, "{agree}");
    assert!(disagree * 10 < agree, "agree {agree}, disagree {disagree}");
}

#[test]
fn a_missing_update_id_diff_is_a_gap_and_the_venue_drops_out() {
    let lines = fixture();
    // A depth message from the update-id venue once its stream has passed the snapshot.
    let snap = lines.iter().position(|l| l.v == "binance_rest").unwrap();
    let last_id =
        serde_json::from_str::<serde_json::Value>(&lines[snap].m).unwrap()["lastUpdateId"]
            .as_u64()
            .unwrap();
    let first_id =
        |l: &Line| serde_json::from_str::<serde_json::Value>(&l.m).unwrap()["data"]["U"].as_u64();
    let drop = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.v == "binance" && l.m.contains("depthUpdate"))
        .filter(|(_, l)| first_id(l).is_some_and(|u| u > last_id + 1))
        .nth(5)
        .expect("the stream passes the snapshot")
        .0;
    let (engine, out, _) = run(&lines, &[drop]);
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::Resync(VenueId(2), Gap::Sequence { .. })))
    );
    assert_eq!(engine.book(VenueId(2)).unwrap().state(), BookState::Stale);
    // Stale books are left out of the merge: the last heat column has no cells for it.
    let last_heat = out
        .iter()
        .rev()
        .find_map(|o| {
            if let Output::Heat(h) = o {
                Some(h)
            } else {
                None
            }
        })
        .unwrap();
    assert!(last_heat.cells[2].is_empty());
    assert!(!last_heat.cells[0].is_empty());
}

#[test]
fn a_missing_checksum_diff_is_a_gap() {
    let lines = fixture();
    // An update that changed the top of the book (its checksum differs from the one before).
    let sum = |l: &Line| {
        serde_json::from_str::<serde_json::Value>(&l.m).unwrap()["data"][0]["checksum"].as_u64()
    };
    let updates: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            l.v == "kraken"
                && l.m.contains("\"channel\":\"book\"")
                && l.m.contains("\"type\":\"update\"")
        })
        .map(|(i, _)| i)
        .collect();
    let drop = updates
        .windows(2)
        .filter(|w| sum(&lines[w[0]]) != sum(&lines[w[1]]))
        .nth(5)
        .unwrap()[1];
    let (engine, out, _) = run(&lines, &[drop]);
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::Resync(VenueId(1), Gap::Checksum { .. }))),
        "dropping an update breaks the checksum"
    );
    assert_eq!(engine.book(VenueId(1)).unwrap().state(), BookState::Stale);
}

#[test]
fn a_sequence_jump_on_the_sequenced_feed_resets_its_book() {
    let lines = fixture();
    let drop = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.v == "coinbase")
        .nth(20)
        .unwrap()
        .0;
    let (engine, out, _) = run(&lines, &[drop]);
    assert!(
        out.iter()
            .any(|o| matches!(o, Output::Resync(VenueId(0), Gap::FeedReset)))
    );
    assert_eq!(engine.book(VenueId(0)).unwrap().state(), BookState::Stale);
}

#[test]
fn resync_from_a_fresh_snapshot_brings_the_venue_back() {
    let lines = fixture();
    let snap_line = lines.iter().position(|l| l.v == "binance_rest").unwrap();
    let mut feeds = BtcFeeds::default();
    let mut engine = Engine::new(btc_three_venues("BTCUSD"));
    let mut out = Vec::new();
    let mut msgs = Vec::new();
    for l in &lines[..=snap_line] {
        msgs.clear();
        let v = feeds.read(&l.v, &l.m, l.t, &mut msgs).unwrap().unwrap();
        for n in msgs.drain(..) {
            engine.push(v, n, l.t, &mut out);
        }
    }
    // The snapshot is newer than the diff stream: the book waits for it.
    assert_eq!(engine.book(VenueId(2)).unwrap().state(), BookState::Syncing);
    let t = lines[snap_line].t;
    engine.push(
        VenueId(2),
        Normalized::Book(BookMsg::Diff {
            first: u64::MAX - 5,
            last: u64::MAX - 4,
            checksum: None,
            bids: vec![],
            asks: vec![],
        }),
        t,
        &mut out,
    );
    assert_eq!(engine.book(VenueId(2)).unwrap().state(), BookState::Stale);
    // The host fetches a snapshot again (the same one will do here), and the
    // stream that follows brings the book live.
    msgs.clear();
    feeds
        .read("binance_rest", &lines[snap_line].m, t, &mut msgs)
        .unwrap();
    for n in msgs.drain(..) {
        engine.push(VenueId(2), n, t, &mut out);
    }
    assert_eq!(engine.book(VenueId(2)).unwrap().state(), BookState::Syncing);
    for l in &lines[snap_line + 1..] {
        msgs.clear();
        let v = feeds.read(&l.v, &l.m, l.t, &mut msgs).unwrap().unwrap();
        for n in msgs.drain(..) {
            engine.push(v, n, l.t, &mut out);
        }
    }
    assert!(engine.book(VenueId(2)).unwrap().is_live());
    assert_eq!(engine.book(VenueId(2)).unwrap().stats.gaps, 1);
}

fn encode_all(out: &[Output], mask: VenueMask) -> Vec<String> {
    let enc = Encoder::new(&btc_three_venues("BTCUSD"));
    out.iter().filter_map(|o| enc.encode(o, mask, 0)).collect()
}

#[test]
fn same_input_same_frames() {
    let lines = fixture();
    let (_, a, _) = run(&lines, &[]);
    let (_, b, _) = run(&lines, &[]);
    assert_eq!(a, b);
    assert_eq!(
        encode_all(&a, VenueMask::ALL),
        encode_all(&b, VenueMask::ALL)
    );
}

#[test]
fn frames_cover_every_kind_and_merge_venues() {
    let (engine, out, _) = run(&fixture(), &[]);
    let frames = encode_all(&out, VenueMask::ALL);
    for k in [
        "\"k\":\"heat\"",
        "\"k\":\"trades\"",
        "\"k\":\"bar\"",
        "\"k\":\"dom\"",
        "\"k\":\"tape\"",
        "\"k\":\"status\"",
    ] {
        assert!(frames.iter().any(|f| f.contains(k)), "no {k} frame");
    }
    for f in &frames {
        let j: serde_json::Value = serde_json::from_str(f).unwrap_or_else(|e| panic!("{e}: {f}"));
        assert_eq!(j["type"], "orderflow");
        assert_eq!(j["v"], 1);
    }
    // Every heat frame with cells carries a usable colour scale, for all
    // venues and for one.
    for mask in [VenueMask::ALL, VenueMask(0b001), VenueMask(0b100)] {
        for f in encode_all(&out, mask)
            .iter()
            .filter(|f| f.contains("\"k\":\"heat\""))
        {
            let j: serde_json::Value = serde_json::from_str(f).unwrap();
            if j["q"].as_array().unwrap().is_empty() {
                continue;
            }
            let (lo, hi) = (j["lo"].as_u64().unwrap(), j["hi"].as_u64().unwrap());
            assert!(lo >= 1 && hi > lo, "mask {mask:?}: lo {lo} hi {hi}");
        }
    }
    // The USDT venue follows the USD reference by a small shift.
    let basis = engine.basis(2);
    assert!(basis.abs() < 20_000, "basis {basis} cents");
    // Merged heat has more resting size than any single venue's.
    let heat = out
        .iter()
        .rev()
        .find_map(|o| {
            if let Output::Heat(h) = o {
                Some(h.clone())
            } else {
                None
            }
        })
        .unwrap();
    let total = |m: u8| -> u64 {
        (0..heat.cells[0].len())
            .map(|i| {
                (0..3)
                    .filter(|v| m & (1 << v) != 0)
                    .map(|v| heat.cells[v].get(i).copied().unwrap_or(0) as u64)
                    .sum::<u64>()
            })
            .sum()
    };
    assert!(
        total(0b111) > total(0b001) && total(0b111) > total(0b010) && total(0b111) > total(0b100)
    );
    // The best bid of the merged view is below the best ask.
    let dom = out
        .iter()
        .rev()
        .find_map(|o| {
            if let Output::Dom(d) = o {
                Some(d.view(VenueMask::ALL))
            } else {
                None
            }
        })
        .unwrap();
    assert!(
        dom.best_bid.unwrap() < dom.best_ask.unwrap() + 2_000,
        "{:?} {:?}",
        dom.best_bid,
        dom.best_ask
    );
    assert_eq!(dom.rows.len(), 80);
    // A single-venue mask only carries that venue.
    let one = encode_all(&out, VenueMask(0b010));
    let mut prints = 0;
    for f in one.iter().filter(|f| f.contains("\"k\":\"tape\"")) {
        let j: serde_json::Value = serde_json::from_str(f).unwrap();
        for p in j["p"].as_array().unwrap() {
            assert_eq!(p[1], 1);
            prints += 1;
        }
    }
    assert!(prints > 0);
}

#[test]
fn meta_and_downsampled_heat() {
    let cfg = btc_three_venues("BTCUSD");
    let meta: serde_json::Value = serde_json::from_str(&Encoder::new(&cfg).meta(&cfg)).unwrap();
    assert_eq!(meta["source"], "Exchange data");
    assert_eq!(meta["venues"][2]["label"], "Exchange 3");
    assert_eq!(
        (meta["pd"].as_i64(), meta["lot"].as_i64()),
        (Some(2), Some(10_000))
    );
    let (_, out, _) = run(&fixture(), &[]);
    let cols: Vec<_> = out
        .iter()
        .filter_map(|o| {
            if let Output::Heat(h) = o {
                Some(h.clone())
            } else {
                None
            }
        })
        .filter(|h| h.cells[0].len() > 0)
        .collect();
    let d = talyon_orderflow::engine::downsample_heat(&cols, cols[0].t_ms, 5_000).unwrap();
    // Every cell is at least what any single column showed at that price.
    for c in &cols {
        for (i, q) in c.cells[0].iter().enumerate() {
            let at = ((c.p0 - d.p0) / d.tick) as usize + i;
            assert!(d.cells[0][at] >= *q);
        }
    }
    assert_eq!(d.dur_ms, 5_000);
}

/// Hours of columns are kept packed: real ones come back exactly, and small.
#[test]
fn recorded_heat_columns_pack_small_and_come_back() {
    use talyon_orderflow::packed::PackedHeat;
    let (_, out, _) = run(&fixture(), &[]);
    let (mut packed, mut plain) = (0, 0);
    for o in &out {
        if let Output::Heat(h) = o {
            let p = PackedHeat::pack(h);
            assert_eq!(&p.unpack(), h);
            packed += p.bytes();
            plain += h.cells.iter().map(|c| c.len() * 4).sum::<usize>();
        }
    }
    assert!(packed > 0 && packed * 3 < plain, "{packed} of {plain}");
}

#[test]
fn l2_hft_scorer_replays_three_venue_btc_fixture_deterministically() {
    use talyon_orderflow::hft_scorer::L2HftScorer;
    let (_, out, _) = run(&fixture(), &[]);
    let mut s1 = L2HftScorer::with_default_microstructure();
    let mut s2 = L2HftScorer::with_default_microstructure();
    let mut v1 = Vec::new();
    let mut v2 = Vec::new();
    for o in &out {
        if let Some(v) = s1.observe_output(o) {
            v1.push(v);
        }
        if let Some(v) = s2.observe_output(o) {
            v2.push(v);
        }
    }
    assert!(
        v1.len() >= 10,
        "expected >= 10 scored DOM snapshots, got {}",
        v1.len()
    );
    assert_eq!(v1, v2, "L2HftScorer must be byte-for-byte deterministic");
    for v in &v1 {
        let sum = v.probs[0] + v.probs[1] + v.probs[2];
        assert!((sum - 1.0).abs() < 1e-6 && sum.is_finite());
        assert!(v.toxicity >= 0.0 && v.toxicity <= 1.0);
        assert!(v.engram_token < 625);
    }
}
