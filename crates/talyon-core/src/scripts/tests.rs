use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::json;

use super::*;
use crate::model::Bar;

/// Monday 2026-09-21 00:00 UTC.
const MONDAY: i64 = 1_789_948_800;
const M15: i64 = 900;

/// Four days of M15 bars that wave up and down.
fn bars(n: usize) -> Vec<Bar> {
    let mut prev = 4000.0;
    (0..n)
        .map(|i| {
            let x = i as f64;
            let close = 4000.0 + 20.0 * (x * 0.13).sin() + x * 0.05;
            let b = Bar {
                time: MONDAY + i as i64 * M15,
                open: prev,
                high: close.max(prev) + 1.0 + (i % 7) as f64 * 0.1,
                low: close.min(prev) - 1.0 - (i % 5) as f64 * 0.1,
                close,
                volume: 100.0 + (i % 10) as f64,
            };
            prev = close;
            b
        })
        .collect()
}

fn req(source: &str, bars: Vec<Bar>) -> RunRequest {
    RunRequest {
        source: source.into(),
        inputs: BTreeMap::new(),
        symbol: "XAUUSD".into(),
        tf: "M15".into(),
        bars,
    }
}

fn run_ok(source: &str, bars: Vec<Bar>) -> RunOutput {
    let out = run(&req(source, bars), &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    out
}

fn run_err(source: &str, bars: Vec<Bar>) -> ScriptError {
    run_isolated(req(source, bars), Limits::default())
        .error
        .expect("an error")
}

/// The values of a plot, by bar, NaN where it has none.
fn plotted(out: &RunOutput, i: usize, n: usize) -> Vec<f64> {
    let b = bars(n);
    let by_time: BTreeMap<i64, f64> = out.plots[i].points.iter().copied().collect();
    b.iter()
        .map(|b| by_time.get(&b.time).copied().unwrap_or(f64::NAN))
        .collect()
}

fn same(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len());
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g.is_nan() && w.is_nan()) || (g - w).abs() < 1e-9,
            "at {i}: {g} vs {w}"
        );
    }
}

// ---- the built-ins, through a script ----------------------------------------------

#[test]
fn every_study_matches_its_known_values() {
    let n = 120;
    let b = bars(n);
    let closes: Vec<f64> = b.iter().map(|b| b.close).collect();
    let highs: Vec<f64> = b.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = b.iter().map(|b| b.low).collect();
    let cases: Vec<(&str, Vec<f64>)> = vec![
        ("sma(close, 20)", ta::sma(&closes, 20)),
        ("ema(close, 20)", ta::ema(&closes, 20)),
        ("rma(close, 14)", ta::rma(&closes, 14)),
        ("rsi(close, 14)", ta::rsi(&closes, 14)),
        ("atr(14)", ta::atr(&b, 14)),
        ("tr()", ta::true_range(&b)),
        ("highest(10)", ta::highest(&highs, 10)),
        ("lowest(10)", ta::lowest(&lows, 10)),
        ("highest(close, 5)", ta::highest(&closes, 5)),
        ("lowest(close, 5)", ta::lowest(&closes, 5)),
        ("stdev(close, 20)", ta::stdev(&closes, 20)),
        ("vwap()", ta::vwap(&b).unwrap()),
        ("change(close)", ta::change(&closes, 1)),
        ("change(close, 3)", ta::change(&closes, 3)),
        ("close - open", b.iter().map(|b| b.close - b.open).collect()),
        (
            "(high + low) / 2",
            b.iter().map(|b| (b.high + b.low) / 2.0).collect(),
        ),
        (
            "sma(close, 10) * 2 - 1",
            ta::sma(&closes, 10).iter().map(|v| v * 2.0 - 1.0).collect(),
        ),
        ("100 - close", closes.iter().map(|c| 100.0 - c).collect()),
        (
            "nz(sma(close, 10), 4000.0)",
            ta::sma(&closes, 10)
                .iter()
                .map(|v| if v.is_nan() { 4000.0 } else { *v })
                .collect(),
        ),
        // A study of a study: the NaN warm-up carries through.
        ("ema(sma(close, 5), 3)", ta::ema(&ta::sma(&closes, 5), 3)),
    ];
    for (expr, want) in cases {
        let out = run_ok(&format!("plot({expr}, \"x\");"), b.clone());
        same(&plotted(&out, 0, n), &want);
    }
    // Pine's known RSI values: flat is 50, only rising is 100.
    let flat: Vec<Bar> = (0..30)
        .map(|i| Bar {
            time: MONDAY + i * M15,
            open: 5.0,
            high: 5.0,
            low: 5.0,
            close: 5.0,
            volume: 0.0,
        })
        .collect();
    let out = run_ok("plot(rsi(close, 14), \"rsi\");", flat);
    assert_eq!(out.plots[0].points[0], (MONDAY + 14 * M15, 50.0));
}

#[test]
fn crosses_values_and_bar_time_helpers() {
    let src = r#"
        let a = [1.0, 2.0, 3.0, 2.0, 1.0];
        let up = crossover(a, 2.0);
        let down = crossunder(a, [2.0, 2.0, 2.0, 2.0, 2.0]);
        print(`${up} ${down}`);
        print(`${na(0.0 / 0.0)} ${na(1.0)} ${nz(0.0 / 0.0)} ${nz(0.0 / 0.0, 7)} ${ago(a, 0)} ${ago(a, 1)} ${na(ago(a, 9))}`);
        let t = 1789948800 + 13 * 3600 + 45 * 60 + 3 * 86400;
        print(`${hour(t)} ${minute(t)} ${weekday(t)} ${day_start(t)} ${week_start(t)} ${weekday(1789948800 + 6 * 86400)}`);
        print(`${close[-1] == ago(close, 0)} ${close[-2] == ago(close, 1)}`);
        print(`${symbol} ${timeframe} ${tf_seconds} ${bar_count} ${color.red}`);
    "#;
    let out = run_ok(src, bars(10));
    assert_eq!(
        out.log[0],
        "[false, false, true, false, false] [false, false, false, false, true]"
    );
    assert_eq!(out.log[1], "true false 0.0 7 1.0 2.0 true");
    assert_eq!(
        out.log[2],
        format!("13 45 4 {} {} 7", MONDAY + 3 * 86_400, MONDAY)
    );
    assert_eq!(out.log[3], "true true");
    assert_eq!(out.log[4], "XAUUSD M15 900 10 #F23645");
}

#[test]
fn the_documented_language_works() {
    // The first script in docs/SCRIPTS.md.
    let src = r#"
        let fast = input_int("Fast length", 9, 1, 500);
        let slow = input_int("Slow length", 21, 1, 500);
        plot(ema(close, fast), "Fast EMA", color.blue);
        plot(ema(close, slow), "Slow EMA", color.orange);
        if crossover(ema(close, fast), ema(close, slow))[-1] {
            label(time[-1], low[-1], "Cross up", color.green);
        }
        fn mid(h, l) { (h + l) / 2 }
        let m = #{ hi: 1.0 };
        print(`${abs(-2)} ${min(1.0, 2.0)} ${max(1, 2)} ${floor(1.5)} ${ceiling(1.5)} ${round(2.5)} ${sqrt(16.0)}`);
        print(`${exp(0.0)} ${ln(1.0)} ${sin(0.0)} ${cos(0.0)} ${(1.9).to_int()} ${(2).to_float()} ${"hi" in m} ${mid(3.0, 1.0)}`);
        let a = [1, 2];
        a.push(3);
        print(`${a.len()} ${m.hi}`);
    "#;
    let out = run_ok(src, bars(60));
    assert_eq!(out.plots.len(), 2);
    assert_eq!(
        out.log,
        [
            "2 1.0 2 1.0 2.0 3.0 4.0",
            "1.0 0.0 0.0 1.0 1 2.0 true 2.0",
            "3 1.0"
        ]
    );
}

#[test]
fn vwap_needs_volume() {
    let flat: Vec<Bar> = bars(10)
        .into_iter()
        .map(|b| Bar { volume: 0.0, ..b })
        .collect();
    let e = run_err("let x = 1;\nplot(vwap(), \"vwap\");", flat);
    assert_eq!(e.line, Some(2));
    assert!(e.message.contains("no volume"), "{e:?}");
}

#[test]
fn lengths_are_checked_in_plain_english() {
    let e = run_err("plot(sma(close, 0), \"x\");", bars(10));
    assert!(e.message.contains("whole number from 1 to 5000"), "{e:?}");
    let e = run_err("plot(sma(close, 2.5), \"x\");", bars(10));
    assert!(e.message.contains("whole number"), "{e:?}");
    let e = run_err("let a = crossover([1.0, 2.0], close);", bars(10));
    assert!(e.message.contains("same length"), "{e:?}");
    let e = run_err("let a = [1.0, 2.0] + [1.0];", bars(10));
    assert!(e.message.contains("same length"), "{e:?}");
}

// ---- outputs ----------------------------------------------------------------------------

#[test]
fn outputs_are_the_shared_markup_shapes() {
    let src = r##"
        hline(4390.5, "Level", "#e0b25c");
        alert_level(4400, "Alert");
        hray(time[2], 4380.0, "Ray", color.blue);
        line(time[0], 4370.0, time[5], 4375.0);
        ray(time[0], 4370.0, time[5], 4375.0, colour.red);
        zone(time[1], 4410.0, time[4], 4405.0, "Supply", "#FF0000");
        label(time[3], 4360.0, 42);
        hline(0.0 / 0.0, "not drawn");
        plot(close, "Close", "#00ff00", 3);
    "##;
    let b = bars(6);
    let last = b[5].time;
    let out = run_ok(src, b.clone());
    let shapes: Vec<&str> = out.drawings.iter().map(|d| d.shape).collect();
    assert_eq!(
        shapes,
        [
            "hline",
            "hline",
            "hray",
            "trend_line",
            "ray",
            "rect",
            "text"
        ],
        "a NaN level is not drawn"
    );
    let j = serde_json::to_value(&out.drawings).unwrap();
    assert_eq!(
        j[0],
        json!({"shape": "hline", "points": [[last, 4390.5]], "text": "Level", "colour": "#E0B25C", "width": 2.0, "alert": false, "timeframe": "M15"})
    );
    assert_eq!(
        (j[1]["alert"].as_bool(), j[1]["points"][0][1].as_f64()),
        (Some(true), Some(4400.0))
    );
    assert_eq!(
        j[5]["points"],
        json!([[b[1].time, 4410.0], [b[4].time, 4405.0]])
    );
    assert_eq!(j[6]["text"], "42");
    assert_eq!(out.plots[0].colour.as_deref(), Some("#00FF00"));
    assert_eq!(out.plots[0].width, 3.0);
    assert_eq!(out.plots[0].points.len(), 6);
}

#[test]
fn bad_outputs_stop_with_their_line() {
    for (src, line, words) in [
        (
            "let x = 1;\nhline(4390.0, \"x\", \"red\");",
            2,
            "colour must be #RRGGBB",
        ),
        ("\n\nhline(-5.0);", 3, "above 0"),
        ("hline(2e9);", 1, "below 1e9"),
        ("label(12, 4390.0, \"x\");", 1, "unix seconds"),
        ("label(time[0], 4390.0, \"two\\nlines\");", 1, "line breaks"),
        ("plot([1.0, 2.0], \"short\");", 1, "one value per bar"),
        ("plot(close, \"x\", (), 50);", 1, "width"),
        (
            "for i in 0..201 { hline(4000.0 + i); }",
            1,
            "at most 200 shapes",
        ),
        (
            "for i in 0..21 { plot(close, \"p\"); }",
            1,
            "at most 20 series",
        ),
    ] {
        let e = run_err(src, bars(10));
        assert_eq!(e.line, Some(line), "{src}: {e:?}");
        assert!(e.message.contains(words), "{src}: {e:?}");
    }
}

#[test]
fn an_error_drops_the_outputs_but_keeps_the_inputs() {
    let out = run(
        &req(
            "let n = input_int(\"Length\", 5);\nhline(4000.0);\nthrow \"stop here\";",
            bars(10),
        ),
        &Limits::default(),
    );
    let e = out.error.unwrap();
    assert_eq!((e.line, e.message.as_str()), (Some(3), "stop here"));
    assert!(out.drawings.is_empty());
    assert_eq!(out.inputs.len(), 1);
}

// ---- inputs ------------------------------------------------------------------------------

#[test]
fn inputs_have_defaults_the_user_can_change() {
    let src = r##"
        let n = input_int("Length", 14, 1, 100);
        let m = input_float("Multiplier", 2);
        let on = input_bool("Show", true);
        let c = input_colour("Colour", "#e0b25c");
        let c2 = input_color("Other", "#123456");
        let again = input_int("Length", 99);
        print(`${n} ${m} ${on} ${c} ${c2} ${again}`);
    "##;
    let out = run_ok(src, bars(3));
    assert_eq!(out.log[0], "14 2.0 true #E0B25C #123456 14");
    let spec = serde_json::to_value(&out.inputs).unwrap();
    assert_eq!(
        spec[0],
        json!({"name": "Length", "kind": "int", "default": 14, "value": 14, "min": 1.0, "max": 100.0})
    );
    assert_eq!(spec[3]["kind"], "colour");
    assert_eq!(out.inputs.len(), 5, "declaring a name again reuses it");

    let mut r = req(src, bars(3));
    r.inputs = BTreeMap::from([
        ("Length".to_string(), json!(50)),
        ("Multiplier".to_string(), json!(0.5)),
        ("Show".to_string(), json!(false)),
        ("Colour".to_string(), json!("#00ff00")),
        ("Not declared".to_string(), json!(1)),
    ]);
    let out = run(&r, &Limits::default());
    assert_eq!(out.log[0], "50 0.5 false #00FF00 #123456 50");

    for (name, bad) in [
        ("Length", json!(500)),
        ("Length", json!(2.5)),
        ("Show", json!("yes")),
        ("Colour", json!("green")),
    ] {
        let mut r = req(src, bars(3));
        r.inputs = BTreeMap::from([(name.to_string(), bad.clone())]);
        let e = run(&r, &Limits::default()).error.unwrap();
        assert!(
            e.message.contains(&format!("input `{name}`")),
            "{bad}: {e:?}"
        );
        assert!(e.line.is_some());
    }
    let e = run_err(
        "let x = input_int(\"A\", 1);\nlet y = input_bool(\"A\", true);",
        bars(3),
    );
    assert!(e.message.contains("twice"), "{e:?}");
    let e = run_err("let x = input_int(\"A\", 200, 1, 100);", bars(3));
    assert!(e.message.contains("default"), "{e:?}");
}

// ---- limits: a script over any limit stops cleanly within its budget --------------------

fn stops(src: &str, limits: Limits) -> (ScriptError, Duration) {
    let started = Instant::now();
    let out = run_isolated(req(src, bars(500)), limits);
    (out.error.expect("stopped"), started.elapsed())
}

#[test]
fn an_endless_loop_stops_on_the_step_limit() {
    // A generous clock, so it is the step limit that stops it.
    let limits = Limits {
        max_operations: 200_000,
        budget: Duration::from_secs(60),
        ..Limits::default()
    };
    let (e, took) = stops("let x = 0;\nloop { x += 1; }", limits);
    assert!(e.message.contains("too much work"), "{e:?}");
    assert_eq!(e.line, Some(2));
    assert!(took < Duration::from_secs(10), "{took:?}");
}

#[test]
fn a_slow_loop_stops_on_the_clock() {
    // Each step is a long native call, so the step limit alone would let it
    // run for minutes: the wall clock stops it.
    let limits = Limits {
        max_operations: u64::MAX / 2,
        budget: Duration::from_millis(200),
        ..Limits::default()
    };
    let (e, took) = stops("loop { let s = stdev(close, 400); }", limits);
    assert!(e.message.contains("longer than 200 ms"), "{e:?}");
    assert!(
        took < Duration::from_secs(3),
        "stopped near its budget, took {took:?}"
    );
}

#[test]
fn huge_data_stops_at_its_size_limit() {
    // A generous clock, so it is the size limit that stops each one.
    let limits = Limits {
        max_array_len: 5_000,
        max_map_len: 500,
        budget: Duration::from_secs(60),
        ..Limits::default()
    };
    let (e, _) = stops("let a = [];\nloop { a.push(1); }", limits);
    assert!(
        e.message
            .contains("an array grew too large (the limit is 5000 items)"),
        "{e:?}"
    );
    assert_eq!(e.line, Some(2));
    let (e, _) = stops("let s = \"x\";\nloop { s += s; }", limits);
    assert!(e.message.contains("a string grew too large"), "{e:?}");
    let (e, _) = stops("let a = [];\nloop { a.push(close); }", limits);
    assert!(
        e.message.contains("an array grew too large"),
        "arrays inside arrays count: {e:?}"
    );
    let (e, _) = stops(
        "let m = #{};\nlet i = 0;\nloop { m[`k${i}`] = i; i += 1; }",
        limits,
    );
    assert!(e.message.contains("a map grew too large"), "{e:?}");
}

#[test]
fn deep_recursion_stops_at_the_call_limit() {
    let (e, _) = stops("fn down(n) { down(n + 1) }\ndown(0);", Limits::default());
    assert!(e.message.contains("too deeply"), "{e:?}");
    // Mutual recursion too.
    let (e, _) = stops(
        "fn a(n) { b(n) }\nfn b(n) { a(n) }\na(1);",
        Limits::default(),
    );
    assert!(e.message.contains("too deeply"), "{e:?}");
}

#[test]
fn deep_nesting_is_refused_when_compiled() {
    let src = format!("let x = {}1{};", "(".repeat(200), ")".repeat(200));
    let e = check(&src).unwrap_err();
    assert!(e.message.contains("nests too deeply"), "{e:?}");
    let big = format!("// {}\n", "x".repeat(MAX_SOURCE_BYTES));
    assert!(check(&big).unwrap_err().message.contains("at most 64 KB"));
}

#[test]
fn too_many_bars_or_bad_bars_are_refused() {
    let limits = Limits {
        max_bars: 50,
        ..Limits::default()
    };
    assert!(
        run(&req("hline(1.0);", bars(51)), &limits)
            .error
            .unwrap()
            .message
            .contains("at most 50 bars")
    );
    let mut b = bars(5);
    b.swap(1, 2);
    assert!(
        run(&req("hline(1.0);", b), &Limits::default())
            .error
            .unwrap()
            .message
            .contains("oldest first")
    );
    let mut b = bars(5);
    b[3].close = f64::NAN;
    assert!(
        run(&req("hline(1.0);", b), &Limits::default())
            .error
            .is_some()
    );
}

// ---- the sandbox --------------------------------------------------------------------------

#[test]
fn a_script_reaches_nothing_beyond_the_vocabulary() {
    // Every host function registered is in the vocabulary (or series arithmetic).
    let engine = vocab::engine(vocab::Ctx::new(
        &[],
        "",
        "",
        BTreeMap::new(),
        Limits::default(),
    ));
    let mut names: Vec<String> = engine
        .gen_fn_signatures(false)
        .iter()
        .map(|s| s.split(['(', ' ']).next().unwrap().to_string())
        .collect();
    names.sort();
    names.dedup();
    let mut allowed: Vec<String> = VOCABULARY
        .iter()
        .chain(vocab::OPERATORS)
        .map(|s| s.to_string())
        .collect();
    allowed.sort();
    assert_eq!(names, allowed);
    // And Rhai's own library brings no clock, file, process or network.
    let everything = engine.gen_fn_signatures(true).join("\n").to_lowercase();
    for word in [
        "timestamp",
        "elapsed",
        "sleep",
        "file",
        "open_",
        "read",
        "write",
        "http",
        "socket",
        "command",
        "spawn",
        "env",
        "exit",
    ] {
        assert!(
            !everything
                .lines()
                .any(|l| l.split('(').next().unwrap().contains(word)),
            "{word} is reachable"
        );
    }

    for (src, words) in [
        ("timestamp();", "no function `timestamp`"),
        ("sleep(1);", "no function `sleep`"),
        ("open_file(\"/etc/passwd\");", "no function `open_file`"),
        (
            "http_get(\"https://example.com\");",
            "no function `http_get`",
        ),
        ("place_order(\"XAUUSD\", 1.0);", "no function `place_order`"),
        ("buy(0.01);", "no function `buy`"),
        ("sell(0.01);", "no function `sell`"),
        ("close_position(1);", "no function `close_position`"),
        ("modify_order(1, 4390.0);", "no function `modify_order`"),
        (
            "let f = Fn(\"timestamp\");\nf.call();",
            "no function `timestamp`",
        ),
    ] {
        let e = run_err(src, bars(3));
        assert!(e.message.contains(words), "{src}: {e:?}");
    }
    // eval and import are not in the language at all.
    for src in ["eval(\"1 + 1\");", "import \"x\" as y;", "let x = eval;"] {
        assert!(check(src).is_err(), "{src}");
    }
    // Unknown names are caught when compiled, with their line.
    let e = check("let a = 1;\nlet b = position;").unwrap_err();
    assert_eq!(
        (e.line, e.message.as_str()),
        (Some(2), "unknown name `position`")
    );
    // print is only a log line, capped.
    let out = run_ok("for i in 0..500 { print(i); }", bars(3));
    assert_eq!(out.log.len(), 100);
}

#[test]
fn the_same_script_draws_the_same_every_time() {
    for ex in examples() {
        let a = run_isolated(req(ex.source, bars(400)), Limits::default());
        let b = run_isolated(req(ex.source, bars(400)), Limits::default());
        let c = run(&req(ex.source, bars(400)), &Limits::default());
        assert!(a.error.is_none(), "{}: {:?}", ex.id, a.error);
        let (a, b, c) = (
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap(),
            serde_json::to_string(&c).unwrap(),
        );
        assert_eq!(a, b, "{}", ex.id);
        assert_eq!(a, c, "{}", ex.id);
    }
}

#[test]
fn compiled_scripts_are_cached() {
    let src = "let cached = 1; hline(4000.0);";
    let a = compile(src, &Limits::default()).unwrap();
    let b = compile(src, &Limits::default()).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
}

#[test]
fn errors_carry_line_and_column() {
    let e = check("let a = 1;\nlet b = (2 + ;\n").unwrap_err();
    assert_eq!(e.line, Some(2), "{e:?}");
    assert!(e.column.is_some());
    let e = run_err("fn f(x) {\n  x.no_such_thing()\n}\nf(1);", bars(3));
    assert_eq!(e.line, Some(2), "the line inside the function: {e:?}");
    let e = run_err("let x = [1, 2];\nlet y = x[5];", bars(3));
    assert_eq!(e.line, Some(2), "{e:?}");
    let e = run_err("hline(\"4390\");", bars(3));
    assert!(e.message.contains("must be a number"), "{e:?}");
    let e = run_err("plot(1.0, \"x\");", bars(3));
    assert!(e.message.contains("plot was given the wrong kind"), "{e:?}");
}

// ---- the shipped examples -----------------------------------------------------------------

fn example(id: &str) -> &'static str {
    examples().into_iter().find(|e| e.id == id).unwrap().source
}

#[test]
fn previous_day_levels_are_yesterdays_high_and_low() {
    let b = bars(4 * 96 + 10); // Monday to Thursday, and a little of Friday
    let out = run_ok(example("previous-day-levels"), b.clone());
    let thursday = MONDAY + 3 * 86_400;
    let day: Vec<&Bar> = b
        .iter()
        .filter(|x| x.time >= thursday && x.time < thursday + 86_400)
        .collect();
    let hi = day.iter().map(|x| x.high).fold(f64::MIN, f64::max);
    let lo = day.iter().map(|x| x.low).fold(f64::MAX, f64::min);
    let got: Vec<(f64, bool, &str)> = out
        .drawings
        .iter()
        .map(|d| (d.points[0].1, d.alert, d.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (hi, true, "Previous day high"),
            (lo, true, "Previous day low")
        ]
    );
    // With alerts off they are plain levels.
    let mut r = req(example("previous-day-levels"), b);
    r.inputs.insert("Alert on the levels".into(), json!(false));
    assert!(
        run(&r, &Limits::default())
            .drawings
            .iter()
            .all(|d| !d.alert)
    );
    // On the first day there is no previous one.
    assert!(
        run_ok(example("previous-day-levels"), bars(50))
            .drawings
            .is_empty()
    );
}

#[test]
fn session_ranges_are_zones_per_day_and_session() {
    let b = bars(4 * 96);
    let out = run_ok(example("session-ranges"), b.clone());
    assert_eq!(out.drawings.len(), 9, "three days by three sessions");
    assert!(out.drawings.iter().all(|d| d.shape == "rect"));
    // Thursday's London session: 07:00 to 15:45 bars.
    let thursday = MONDAY + 3 * 86_400;
    let london: Vec<&Bar> = b
        .iter()
        .filter(|x| x.time >= thursday + 7 * 3600 && x.time < thursday + 16 * 3600)
        .collect();
    let d = out
        .drawings
        .iter()
        .find(|d| d.text == "London" && d.points[0].0 == thursday + 7 * 3600)
        .unwrap();
    assert_eq!(
        d.points[0].1,
        london.iter().map(|x| x.high).fold(f64::MIN, f64::max)
    );
    assert_eq!(
        d.points[1],
        (
            thursday + 16 * 3600,
            london.iter().map(|x| x.low).fold(f64::MAX, f64::min)
        )
    );
    assert_eq!(d.colour.as_deref(), Some("#FF9800"));
    // Fewer days, one session off.
    let mut r = req(example("session-ranges"), b.clone());
    r.inputs = BTreeMap::from([
        ("Days".to_string(), json!(1)),
        ("Asia".to_string(), json!(false)),
    ]);
    assert_eq!(run(&r, &Limits::default()).drawings.len(), 2);
    // Nothing on a daily chart.
    let mut r = req(example("session-ranges"), b);
    r.tf = "D1".into();
    assert!(run(&r, &Limits::default()).drawings.is_empty());
}

#[test]
fn ema_cross_labels_crosses_and_alerts_the_last() {
    let b = bars(400);
    let closes: Vec<f64> = b.iter().map(|x| x.close).collect();
    let (fast, slow) = (ta::ema(&closes, 9), ta::ema(&closes, 21));
    let crosses: Vec<usize> = (1..b.len())
        .filter(|&i| ta::crossover(&fast, &slow)[i] || ta::crossunder(&fast, &slow)[i])
        .collect();
    assert!(
        crosses.len() > 10,
        "the test series crosses often: {}",
        crosses.len()
    );
    let out = run_ok(example("ema-cross"), b.clone());
    assert_eq!(out.plots.len(), 2);
    assert_eq!(out.plots[0].title, "EMA 9");
    let labels: Vec<i64> = out
        .drawings
        .iter()
        .filter(|d| d.shape == "text")
        .map(|d| d.points[0].0)
        .collect();
    let want: Vec<i64> = crosses.iter().rev().take(10).map(|&i| b[i].time).collect();
    assert_eq!(labels, want);
    let last = *crosses.last().unwrap();
    let alerts: Vec<f64> = out
        .drawings
        .iter()
        .filter(|d| d.alert)
        .map(|d| d.points[0].1)
        .collect();
    assert_eq!(alerts, [b[last].high, b[last].low]);
}

#[test]
fn atr_bands_sit_a_multiple_of_atr_around_the_ema() {
    let b = bars(300);
    let closes: Vec<f64> = b.iter().map(|x| x.close).collect();
    let mid = ta::ema(&closes, 20);
    let atr = ta::atr(&b, 14);
    let mut r = req(example("atr-bands"), b.clone());
    r.inputs.insert("Multiplier".into(), json!(1.5));
    let out = run(&r, &Limits::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.plots.len(), 3);
    let upper: Vec<f64> = mid.iter().zip(&atr).map(|(m, a)| m + a * 1.5).collect();
    same(&plotted(&out, 1, 300), &upper);
    let levels: Vec<f64> = out.drawings.iter().map(|d| d.points[0].1).collect();
    assert!(
        (levels[0] - upper[299]).abs() < 1e-9
            && (levels[1] - (mid[299] - atr[299] * 1.5)).abs() < 1e-9,
        "{levels:?}"
    );
}

#[test]
fn every_example_compiles_declares_inputs_and_runs_on_few_bars() {
    for ex in examples() {
        check(ex.source).unwrap_or_else(|e| panic!("{}: {e}", ex.id));
        for n in [0, 1, 5] {
            let out = run(&req(ex.source, bars(n)), &Limits::default());
            assert!(
                out.error.is_none(),
                "{} on {n} bars: {:?}",
                ex.id,
                out.error
            );
            assert!(!out.inputs.is_empty(), "{}", ex.id);
        }
    }
}
