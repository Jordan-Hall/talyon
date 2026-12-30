//! One JSON request a line in, one JSON answer a line out, for testing [`talyon_core::adviser`].
use std::io::{BufRead, Write};
use talyon_core::{adviser as a, ask::Question};

fn main() {
    let out = std::io::stdout();
    for line in std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .filter(|l| !l.trim().is_empty())
    {
        let v: serde_json::Value = serde_json::from_str(&line).expect("json");
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let form = || serde_json::from_value::<a::Form>(v["form"].clone()).ok();
        let r = match v["op"].as_str().unwrap_or("") {
            "grammar" => serde_json::json!({"grammar": a::form_grammar()}),
            "boxes" => {
                let f = form().unwrap_or_default();
                serde_json::json!({"decision": a::answer_boxes(&f, v["held"].as_str()), "empty": a::empty_boxes(&f)})
            }
            "prefill" => {
                serde_json::json!({"form": a::prefill(&text("typed")).map(|f| serde_json::json!({
                "kind": f.kind, "n": f.n, "side": f.side, "day": f.day,
                "parts": f.parts.iter().map(|p| serde_json::json!({"pct": p.pct, "price": p.price})).collect::<Vec<_>>()}))})
            }
            "read" => {
                serde_json::json!({"form": a::read_plain(&text("typed")).map(|f| serde_json::json!({
                "kind": f.kind, "n": f.n, "side": f.side, "day": f.day,
                "parts": f.parts.iter().map(|p| serde_json::json!({"pct": p.pct, "price": p.price})).collect::<Vec<_>>()}))})
            }
            "outside" => serde_json::json!({"text": a::outside(&text("text"), &text("tag"))}),
            // With `typed`, the figures must come from it. Without, they are the app's own.
            "answer" => {
                let typed = text("typed");
                let mut f = form().unwrap_or_else(|| a::Form {
                    kind: "open".into(),
                    ..Default::default()
                });
                f.settle();
                if !typed.is_empty() {
                    f.keep_only_numbers_in(&typed);
                }
                let q: Option<Question> = serde_json::from_value(v["question"].clone()).ok();
                let d = a::decide(&f, q.as_ref().map(|q| (q, [].as_slice())));
                let (shown, refused) = a::shown(&d, &typed, &text("pasted"), v["reply"].as_str());
                serde_json::json!({"decision": d, "shown": shown, "refused": refused})
            }
            other => serde_json::json!({"error": format!("unknown op {other}")}),
        };
        writeln!(out.lock(), "{r}").unwrap();
    }
}
