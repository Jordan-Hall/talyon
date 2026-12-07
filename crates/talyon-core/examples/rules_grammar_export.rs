//! Prints a rule grammar for llama.cpp (T6 spike):
//!   `rules_grammar_export`          a rule or `null`
//!   `rules_grammar_export strict`   a rule only
//!   `rules_grammar_export metric`   one metric name or `none`
//!   `rules_grammar_export ranked`   three metric names, best first, or `none`
fn main() {
    use talyon_core::rules_grammar as g;
    let g = match std::env::args().nth(1).as_deref() {
        Some("strict") => g::gbnf(),
        Some("metric") => g::metric_grammar(),
        Some("ranked") => g::metric_grammar_ranked(),
        _ => g::gbnf_or_none(),
    };
    print!("{g}");
}
