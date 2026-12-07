//! Speech-to-text evaluation helper: how often does the assistant reader produce the labelled
//! action from a transcript?
//!
//!   assistant_eval <in.jsonl> [out.jsonl]
//!
//! The transcript goes in as the recogniser wrote it: `read_request` tidies it itself (`speech_text::tidy_speech`).
//! Each input line is {"text": "...", "expected": {...action...}, ...}. The text goes through
//! `read_request`; a line matches when the reader returns an Action equal to `expected` (numbers
//! compared as numbers). With an out file, one {"id", "ok", "got"} line is written per input
//! line (`id` is copied from the input when it has one). Prints the match rate.
//! Example only: nothing in the app uses it.

use serde_json::{Value, json};
use std::io::Write;
use talyon_core::assistant::{Reading, read_request};

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() < 1e-9
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args
        .next()
        .expect("usage: assistant_eval <in.jsonl> [out.jsonl]");
    let mut out = args
        .next()
        .map(|p| std::fs::File::create(p).expect("cannot create the out file"));
    let text = std::fs::read_to_string(&input).expect("cannot read the input");
    let (mut n, mut ok) = (0usize, 0usize);
    let mut misses: Vec<String> = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line).expect("each line is JSON");
        let said = v["text"].as_str().unwrap_or("");
        let got = match read_request(said) {
            Reading::Action { action, .. } => serde_json::to_value(action).unwrap_or(Value::Null),
            Reading::Ask { question, .. } => json!({"ask": question}),
            Reading::Unknown { .. } => Value::Null,
        };
        let good = same(&got, &v["expected"]);
        n += 1;
        if good {
            ok += 1;
        } else if misses.len() < 12 {
            misses.push(format!("  {said:?} -> {got}"));
        }
        if let Some(f) = out.as_mut() {
            writeln!(
                f,
                "{}",
                json!({"id": v.get("id").cloned().unwrap_or(Value::Null), "ok": good, "got": got})
            )
            .unwrap();
        }
    }
    for m in &misses {
        println!("{m}");
    }
    println!(
        "match {ok}/{n} ({:.1}%)",
        if n == 0 {
            0.0
        } else {
            ok as f64 * 100.0 / n as f64
        }
    );
}
