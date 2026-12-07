//! Scores a model's rule JSON against the labelled sentences (T6 spike).
//!
//!   cargo run -p gd-core --example rules_model_eval -- outputs.jsonl [--show N]  [--rewrite]
//!
//! Each line of the file is {"sentence": "...", "output": "<the model's raw text>", "ms": 123, "example": false}
//! (`ms` and `example` are optional; a sentence that was one of the prompt's examples is left out of the scores).
//! Every output goes the way a rule from the keyword reader goes: serde -> `Rule::validate` -> the check that
//! every number is in the sentence -> `describe`. Then it is compared with the label.
//!
//! The number that matters most: "valid but wrong", a rule that passed every check and is not what the sentence
//! says (or a rule for a sentence that holds none). That is what would be shown to the owner as if it were read.
use serde_json::Value;
use std::collections::HashMap;
use talyon_core::rulebook::{Rule, describe};
use talyon_core::rules_english::numbers_come_from;
use talyon_core::rules_grammar::{matches_full, matches_partial};

enum Outcome {
    /// The model answered `null` (or nothing): no rule.
    Declined,
    /// Not JSON for a rule at all (the grammar should make this impossible).
    Unparseable,
    RefusedValidate(String),
    RefusedNumbers,
    Passed(Rule),
}

fn judge(sentence: &str, output: &str) -> Outcome {
    let out = output.trim();
    if out.is_empty() || out == "null" {
        return Outcome::Declined;
    }
    let mut rule: Rule = match serde_json::from_str(out) {
        Ok(r) => r,
        Err(_) => return Outcome::Unparseable,
    };
    rule.note = sentence.chars().take(200).collect();
    if let Err(e) = rule.validate() {
        return Outcome::RefusedValidate(e);
    }
    if !numbers_come_from(sentence, &rule) {
        return Outcome::RefusedNumbers;
    }
    let _ = describe(&rule); // the read-back the owner would see
    Outcome::Passed(rule)
}

/// "Rewrite then parse": [output] is the model's rewrite of the sentence. The keyword reader reads the rewrite
/// (it runs its own validate and numbers checks against the rewrite); the rule must then also have every number
/// in the ORIGINAL sentence. Anything the reader does not read as exactly one rule counts as declined.
fn judge_rewrite(sentence: &str, output: &str) -> Outcome {
    let out = output.trim();
    if out.is_empty() || out.eq_ignore_ascii_case("none") {
        return Outcome::Declined;
    }
    let read = talyon_core::rules_english::read_book(out);
    if read.rules.len() != 1 || !read.unread.is_empty() {
        return Outcome::Declined;
    }
    let mut rule = read.rules[0].rule.clone();
    rule.note = sentence.chars().take(200).collect();
    if let Err(e) = rule.validate() {
        return Outcome::RefusedValidate(e);
    }
    if !numbers_come_from(sentence, &rule) {
        return Outcome::RefusedNumbers;
    }
    Outcome::Passed(rule)
}

/// The metric names a model answered with ("a,b,c" best first, or "none"); empty when it said none.
fn picks_of(output: &str) -> Vec<talyon_core::rulebook::Metric> {
    output
        .split(',')
        .filter_map(|p| serde_json::from_value(Value::String(p.trim().to_string())).ok())
        .collect()
}

/// "Suggest the metric": the model's first pick goes to the filler, which builds the rule from the sentence
/// alone. "none" is declined; a pick the filler cannot fill (a value is not in the sentence) is counted as
/// refused (numbers). The filler never invents a value.
fn judge_fill(sentence: &str, output: &str) -> Outcome {
    let out = output.trim();
    if out.is_empty() || out.eq_ignore_ascii_case("none") {
        return Outcome::Declined;
    }
    let Some(&metric) = picks_of(out).first() else {
        return Outcome::Unparseable;
    };
    match talyon_core::rules_english::fill_rule(metric, sentence) {
        Some(rule) => Outcome::Passed(rule),
        None => Outcome::RefusedNumbers,
    }
}

#[derive(Default)]
struct Tally {
    n: usize,
    exact: usize,
    wrong: usize,
    validate: usize,
    numbers: usize,
    unparse: usize,
    declined: usize,
}

impl Tally {
    fn pct(&self, k: usize) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            100.0 * k as f64 / self.n as f64
        }
    }
    fn refused(&self) -> usize {
        self.validate + self.numbers + self.unparse
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .first()
        .expect("usage: rules_model_eval outputs.jsonl [--show N]");
    let show: usize = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);

    let rewrite = args.iter().any(|a| a == "--rewrite");
    let fill = args.iter().any(|a| a == "--fill");
    // (set, has a rule) -> sentences, first pick right, label in the first three, picked some metric
    let mut pickstat: HashMap<(&'static str, bool), [usize; 4]> = HashMap::new();
    // (set) -> sentences with a rule, filled exactly when the filler is given the RIGHT metric
    let mut ceiling: HashMap<&'static str, [usize; 3]> = HashMap::new();
    let model: Vec<Value> =
        serde_json::from_str(include_str!("../src/rules_model_cases.json")).expect("model cases");
    let reader: Vec<Value> = serde_json::from_str(include_str!("../src/rules_english_cases.json"))
        .expect("reader cases");
    // sentence -> (label, set, full labels?)
    let mut labels: HashMap<String, (Value, &'static str, bool)> = HashMap::new();
    for c in &model {
        labels.insert(
            c["say"].as_str().unwrap().to_string(),
            (c["expect"].clone(), "harder", true),
        );
    }
    for c in &reader {
        labels
            .entry(c["say"].as_str().unwrap().to_string())
            .or_insert((c["expect"].clone(), "reader", false));
    }

    let text = std::fs::read_to_string(path).expect("read the outputs file");
    // Each tally is keyed by (set, has a rule label).
    let mut tallies: HashMap<(&'static str, bool), Tally> = HashMap::new();
    let mut wrong_list: Vec<String> = vec![];
    let (mut unknown, mut skipped, mut ms): (usize, usize, Vec<f64>) = (0, 0, vec![]);
    let mut seen = std::collections::HashSet::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let row: Value = serde_json::from_str(line).expect("each line is JSON");
        let sentence = row["sentence"].as_str().expect("sentence");
        let output = row["output"].as_str().unwrap_or("");
        if let Some(m) = row["ms"].as_f64() {
            ms.push(m);
        }
        if row["example"].as_bool() == Some(true) {
            skipped += 1;
            continue;
        }
        let Some((label, set, full)) = labels.get(sentence) else {
            unknown += 1;
            continue;
        };
        if !seen.insert(sentence.to_string()) {
            continue;
        }
        let has_rule = !label.is_null();
        let t = tallies.entry((*set, has_rule)).or_default();
        t.n += 1;
        if fill {
            let picks = picks_of(output);
            let st = pickstat.entry((*set, has_rule)).or_default();
            st[0] += 1;
            if !picks.is_empty() {
                st[3] += 1;
            }
            if has_rule {
                let want: talyon_core::rulebook::Metric =
                    serde_json::from_value(label["metric"].clone()).expect("label metric");
                if picks.first() == Some(&want) {
                    st[1] += 1;
                }
                if picks.iter().take(3).any(|p| *p == want) {
                    st[2] += 1;
                }
                let ce = ceiling.entry(*set).or_default();
                ce[0] += 1;
                match talyon_core::rules_english::fill_rule(want, sentence) {
                    Some(r) => {
                        let good = if *full {
                            matches_full(&r, label).unwrap_or(false)
                        } else {
                            matches_partial(&r, label)
                        };
                        if good { ce[1] += 1 } else { ce[2] += 1 }
                    }
                    None => {}
                }
            }
        }
        match if fill {
            judge_fill(sentence, output)
        } else if rewrite {
            judge_rewrite(sentence, output)
        } else {
            judge(sentence, output)
        } {
            Outcome::Declined => t.declined += 1,
            Outcome::Unparseable => t.unparse += 1,
            Outcome::RefusedValidate(_) => t.validate += 1,
            Outcome::RefusedNumbers => t.numbers += 1,
            Outcome::Passed(rule) => {
                let ok = has_rule
                    && if *full {
                        matches_full(&rule, label).unwrap_or(false)
                    } else {
                        matches_partial(&rule, label)
                    };
                if ok {
                    t.exact += 1;
                } else {
                    t.wrong += 1;
                    let want = if has_rule {
                        describe(
                            &talyon_core::rules_grammar::label_rule(label).unwrap_or(rule.clone()),
                        )
                    } else {
                        "no rule".to_string()
                    };
                    wrong_list.push(format!("[{set}] {sentence:?}\n      wanted: {want}\n      got:    {}\n      model:  {}", describe(&rule), output.trim()));
                }
            }
        }
    }

    println!(
        "scored {} sentences ({} prompt examples left out, {} not in the labelled sets)\n",
        tallies.values().map(|t| t.n).sum::<usize>(),
        skipped,
        unknown
    );
    let mut all = Tally::default();
    for set in ["harder", "reader"] {
        for has_rule in [true, false] {
            let Some(t) = tallies.get(&(set, has_rule)) else {
                continue;
            };
            let name = if set == "harder" {
                "harder sentences (the reader leaves them unread)"
            } else {
                "reader's labelled set (minus prompt examples)"
            };
            if has_rule {
                println!("{name}, sentences WITH a rule: {}", t.n);
                println!(
                    "  exact match:            {:>4}  {:>5.1}%",
                    t.exact,
                    t.pct(t.exact)
                );
                println!(
                    "  valid but WRONG:        {:>4}  {:>5.1}%",
                    t.wrong,
                    t.pct(t.wrong)
                );
                println!(
                    "  refused by the checks:  {:>4}  {:>5.1}%  (validate {}, numbers not in sentence {}, not a rule {})",
                    t.refused(),
                    t.pct(t.refused()),
                    t.validate,
                    t.numbers,
                    t.unparse
                );
                println!(
                    "  declined (null):        {:>4}  {:>5.1}%",
                    t.declined,
                    t.pct(t.declined)
                );
            } else {
                println!("{name}, sentences with NO rule: {}", t.n);
                println!(
                    "  produced a rule that passed every check: {:>4}  {:>5.1}%",
                    t.wrong,
                    t.pct(t.wrong)
                );
                println!(
                    "  produced a rule the checks refused:      {:>4}  {:>5.1}%  (validate {}, numbers {}, not a rule {})",
                    t.refused(),
                    t.pct(t.refused()),
                    t.validate,
                    t.numbers,
                    t.unparse
                );
                println!(
                    "  declined (null), as it should:           {:>4}  {:>5.1}%",
                    t.declined,
                    t.pct(t.declined)
                );
            }
            println!();
            all.n += t.n;
            all.exact += t.exact;
            all.wrong += t.wrong;
            all.validate += t.validate;
            all.numbers += t.numbers;
            all.unparse += t.unparse;
            all.declined += t.declined;
        }
    }
    if fill {
        println!(
            "METRIC PICK (the model's first pick, and the label among its three ranked picks):"
        );
        for set in ["harder", "reader"] {
            if let Some(st) = pickstat.get(&(set, true)) {
                let p = |k: usize| 100.0 * k as f64 / st[0].max(1) as f64;
                println!(
                    "  [{set}] sentences with a rule: {}  first pick right {} ({:.1}%)  label in top 3 {} ({:.1}%)",
                    st[0],
                    st[1],
                    p(st[1]),
                    st[2],
                    p(st[2])
                );
            }
            if let Some(st) = pickstat.get(&(set, false)) {
                println!(
                    "  [{set}] sentences with NO rule: {}  picked a metric anyway {} ({:.1}%)",
                    st[0],
                    st[3],
                    100.0 * st[3] as f64 / st[0].max(1) as f64
                );
            }
            if let Some(ce) = ceiling.get(set) {
                println!(
                    "  [{set}] ceiling: given the RIGHT metric the filler is exact on {} of {}, wrong on {}, no rule on {}",
                    ce[1],
                    ce[0],
                    ce[2],
                    ce[0] - ce[1] - ce[2]
                );
            }
        }
        println!();
    }
    println!("ALL scored sentences: {}", all.n);
    println!(
        "  exact rules: {}  (a null for a sentence with no rule is the right answer and is counted under declined)",
        all.exact
    );
    println!(
        "  VALID BUT WRONG (shown to the owner as read, but wrong): {} = {:.1}%",
        all.wrong,
        all.pct(all.wrong)
    );
    println!(
        "  refused by the checks: {} = {:.1}%",
        all.refused(),
        all.pct(all.refused())
    );
    println!(
        "  declined: {} = {:.1}%",
        all.declined,
        all.pct(all.declined)
    );
    if !ms.is_empty() {
        ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        println!(
            "\nseconds per sentence on the server: mean {:.2}, median {:.2}, slowest {:.2} ({} timed)",
            mean / 1000.0,
            ms[ms.len() / 2] / 1000.0,
            ms[ms.len() - 1] / 1000.0,
            ms.len()
        );
    }
    if !wrong_list.is_empty() {
        println!(
            "\nvalid-but-wrong rules (first {show} of {}):",
            wrong_list.len()
        );
        for w in wrong_list.iter().take(show) {
            println!("  {w}");
        }
    }
}
