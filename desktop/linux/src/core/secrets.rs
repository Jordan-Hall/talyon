//! Takes secrets out of text before it is logged or shown.

use base64::Engine as _;
use std::sync::Mutex;

use super::json::seg;

pub const HIDDEN: &str = "[hidden]";

/// Every password typed in the app is added here first. A line that would have
/// carried it, plainly or written another way, carries "[hidden]" instead.
#[derive(Default)]
pub struct Scrubber(Mutex<Vec<String>>);

impl Scrubber {
    pub fn add(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        let quoted = serde_json::to_string(secret).unwrap_or_default();
        let forms = [
            secret.to_string(),
            quoted[1..quoted.len() - 1].to_string(),
            seg(secret),
            seg(secret).replace("%20", "+"),
            base64::engine::general_purpose::STANDARD.encode(secret),
            hex::encode(secret),
            hex::encode_upper(secret),
        ];
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        for f in forms {
            if !all.contains(&f) {
                all.push(f);
            }
        }
        // Longest first, so a longer form is never left half replaced.
        all.sort_by_key(|f| std::cmp::Reverse(f.len()));
    }

    pub fn clean(&self, text: &str) -> String {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().fold(text.to_string(), |t, f| {
            if t.contains(f.as_str()) {
                t.replace(f.as_str(), HIDDEN)
            } else {
                t
            }
        })
    }

    /// What the engine said, safe to show. A message that still talks about a
    /// password is not repeated at all.
    pub fn engine_text(&self, text: &str) -> String {
        let clean = self.clean(text).trim().to_string();
        if clean.is_empty() {
            return "Try again.".into();
        }
        if clean.to_lowercase().contains("password") || clean.contains(HIDDEN) {
            return "The engine refused its settings.".into();
        }
        let short: String = clean.chars().take(300).collect();
        format!("{}.", short.trim_end_matches('.'))
    }
}

/// One line of the connection log, already clean.
pub fn log_line(
    scrub: &Scrubber,
    when: &str,
    name: &str,
    ok: bool,
    fields: &[(&str, String)],
    error: &str,
) -> String {
    let one = |v: &str| {
        let flat: String = scrub
            .clean(v)
            .replace(['\r', '\n'], " ")
            .chars()
            .take(600)
            .collect();
        if flat.contains(' ') {
            format!("\"{}\"", flat.replace('"', "'"))
        } else {
            flat
        }
    };
    let mut line = format!("{when} {name} ok={ok}");
    for (k, v) in fields {
        line.push_str(&format!(" {k}={}", one(v)));
    }
    if !error.is_empty() {
        line.push_str(&format!(" error={}", one(error)));
    }
    scrub.clean(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_never_reaches_a_log_however_it_is_written() {
        let s = Scrubber::default();
        let pw = "p@ss w\"ord+1";
        s.add(pw);
        for form in [
            pw.to_string(),
            serde_json::to_string(pw).unwrap(),
            seg(pw),
            hex::encode(pw),
            base64::engine::general_purpose::STANDARD.encode(pw),
        ] {
            let line = log_line(
                &s,
                "now",
                "x",
                false,
                &[("k", format!("a {form} b"))],
                &form,
            );
            assert!(!line.contains("ss w") && !line.contains(&form), "{line}");
            assert!(line.contains(HIDDEN));
        }
        assert_eq!(s.clean("nothing here"), "nothing here");
        assert_eq!(
            s.engine_text("bad password"),
            "The engine refused its settings."
        );
        assert_eq!(s.engine_text("port in use"), "port in use.");
    }
}
