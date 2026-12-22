//! The public MT5 broker directory: which brokers there are, which servers
//! each one runs, and where those servers answer.
//!
//! It is what every MT5 terminal asks when somebody types a broker's name.
//! Answers change rarely and a typed search repeats a lot, so they are kept:
//! fresh for [`FRESH`], and served stale for up to [`STALE`] when the
//! directory cannot be reached. Searches carry a broker or server name and
//! nothing about the member asking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use broker_wire_webterm::DirectoryConfig;
use serde::Serialize;
use serde_json::Value;

use crate::profiles::native_addresses;

const FRESH: Duration = Duration::from_secs(6 * 3600);
const STALE: Duration = Duration::from_secs(7 * 86_400);
/// The directory answers nothing both for "no such broker" and for a failed
/// request, so an empty answer is asked again soon.
const EMPTY_FRESH: Duration = Duration::from_secs(20);
/// After a failed refresh the last answer is served without asking again for
/// this long, so an outage makes nobody wait for a timeout that just happened.
const RETRY: Duration = Duration::from_secs(60);
const MAX_ENTRIES: usize = 1024;
/// Servers returned by one search. The largest brokers run about 40.
pub const MAX_SERVERS: usize = 200;
/// The directory refuses anything shorter.
pub const MIN_QUERY: usize = 3;
const MAX_QUERY: usize = 80;

/// Brokers offered before anything is typed: the name shown and what to
/// search the directory for. Any other broker is found by typing its name.
pub const SUGGESTED: &[(&str, &str)] = &[
    ("Vantage", "Vantage"),
    ("IC Markets", "IC Markets"),
    ("Pepperstone", "Pepperstone"),
    ("Exness", "Exness"),
    ("FTMO", "FTMO"),
    ("XM", "XMGlobal"),
    ("FP Markets", "FP Markets"),
    ("Fusion Markets", "Fusion Markets"),
    ("Tickmill", "Tickmill"),
    ("OANDA", "OANDA"),
    ("Admiral Markets", "Admiral"),
    ("RoboForex", "RoboForex"),
    ("FxPro", "FxPro"),
    ("AvaTrade", "Ava Trade"),
    ("HF Markets", "HF Markets"),
    ("Eightcap", "Eightcap"),
];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Server {
    /// The server's name exactly as the broker spells it. The login compares
    /// it character for character, so this and never typed text is what an
    /// account should be saved with.
    pub name: String,
    pub company: String,
    /// `demo` or `real`, going by the broker's own naming.
    pub mode: &'static str,
    pub addresses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Broker {
    pub company: String,
    pub servers: Vec<Server>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub brokers: Vec<Broker>,
    /// More servers matched than are listed: a longer name narrows it.
    pub truncated: bool,
}

struct Entry {
    at: Instant,
    /// When a refresh of this answer last failed.
    failed: Option<Instant>,
    companies: Arc<Vec<Value>>,
}

type Turn = Arc<tokio::sync::Mutex<()>>;

pub struct Directory {
    config: Mutex<Option<DirectoryConfig>>,
    entries: Mutex<HashMap<String, Entry>>,
    /// One request at a time per query: a second asker waits for the first's answer.
    turns: Mutex<HashMap<String, Turn>>,
}

impl Default for Directory {
    fn default() -> Self {
        Self::new(Some(DirectoryConfig::from_env().unwrap_or_else(|_| {
            DirectoryConfig::new(
                "https://updates.metaquotes.net/public/mt5/network",
                "mt5",
                "MetaTrader 5 Terminal/5.5830 (Windows NT 10.0.22621; x64)",
            )
        })))
    }
}

/// What may be searched for: letters, digits and the punctuation broker names
/// use. The query goes into the directory's form body as it is (it refuses an
/// encoded one), so nothing that could end or add a field is let through.
pub fn clean_query(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')' | ',' | '\'') {
                c
            } else {
                ' '
            }
        })
        .collect();
    kept.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUERY)
        .collect()
}

/// Demo or real money, by the broker's own server naming. Anything not
/// plainly a practice server counts as real money.
pub fn mode_of(server: &str) -> &'static str {
    let name = server.to_lowercase();
    if ["demo", "trial", "contest"]
        .iter()
        .any(|w| name.contains(w))
    {
        "demo"
    } else {
        "real"
    }
}

/// Letters and digits only, so "IC Markets" matches "ICMarketsSC-Demo".
fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `wanted` (squashed) begins at a word of `title`: "IC Markets" is in
/// "Raw IC-Markets Ltd" but not in "Global Dynamic Markets".
fn names(title: &str, wanted: &str) -> bool {
    let mut inside = false;
    title.char_indices().any(|(i, c)| {
        let starts = c.is_alphanumeric() && !inside;
        inside = c.is_alphanumeric();
        starts && squash(&title[i..]).starts_with(wanted)
    })
}

/// "Live 2" before "Live 10".
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let (mut word, mut number) = (String::new(), String::new());
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() {
            number.push(c);
        } else {
            if !number.is_empty() {
                out.push((
                    std::mem::take(&mut word),
                    number.parse().unwrap_or(u64::MAX),
                ));
                number.clear();
            }
            word.push(c);
        }
    }
    out.push((word, number.parse().unwrap_or(0)));
    out
}

fn servers_of(company: &Value) -> impl Iterator<Item = (&str, Vec<String>)> {
    company
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let name = r.get("name")?.as_str()?.trim();
            let access = r
                .get("access")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(str::to_string))
                .collect();
            (!name.is_empty()).then_some((name, access))
        })
}

fn split(addresses: Option<String>) -> Vec<String> {
    addresses
        .map(|joined| joined.split(',').map(str::to_string).collect())
        .unwrap_or_default()
}

/// The directory's answer as brokers with their servers, best match first.
fn arrange(companies: &[Value], query: &str) -> Found {
    let wanted = squash(query);
    let mut seen = std::collections::HashSet::new();
    let mut ranked: Vec<(u8, Broker)> = Vec::new();
    for company in companies {
        let title = company
            .get("company")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let mut servers: Vec<Server> = servers_of(company)
            .filter(|(name, _)| seen.insert(name.to_lowercase()))
            .map(|(name, access)| Server {
                name: name.to_string(),
                company: title.clone(),
                mode: mode_of(name),
                addresses: split(native_addresses(&access)),
            })
            .collect();
        if servers.is_empty() {
            continue;
        }
        let exact = |s: &Server| squash(&s.name) == wanted;
        let matches = |s: &Server| squash(&s.name).contains(&wanted);
        let rank = if servers.iter().any(exact) {
            0
        } else if squash(&title).starts_with(&wanted) {
            1
        } else if servers.iter().any(matches) || names(&title, &wanted) {
            2
        } else {
            3
        };
        servers.sort_by_cached_key(|s| (!exact(s), !matches(s), natural(&s.name)));
        ranked.push((
            rank,
            Broker {
                company: title,
                servers,
            },
        ));
    }
    ranked.sort_by_cached_key(|(rank, b)| (*rank, b.company.to_lowercase()));
    let mut room = MAX_SERVERS;
    let mut truncated = false;
    let mut brokers = Vec::new();
    for (_, mut broker) in ranked {
        if broker.servers.len() > room {
            truncated = true;
            broker.servers.truncate(room);
        }
        room -= broker.servers.len();
        if !broker.servers.is_empty() {
            brokers.push(broker);
        }
    }
    Found { brokers, truncated }
}

impl Directory {
    /// A directory asked through `config`; `None` never asks anyone.
    pub fn new(config: Option<DirectoryConfig>) -> Self {
        Self {
            config: Mutex::new(config),
            entries: Default::default(),
            turns: Default::default(),
        }
    }

    /// Point it elsewhere and forget what it knew (tests use a local stand-in).
    pub fn set_config(&self, config: Option<DirectoryConfig>) {
        *self.config.lock().unwrap() = config;
        self.entries.lock().unwrap().clear();
    }

    fn kept(&self, key: &str, stale: bool) -> Option<Arc<Vec<Value>>> {
        let entries = self.entries.lock().unwrap();
        let entry = entries.get(key)?;
        let waiting = entry.failed.is_some_and(|f| f.elapsed() < RETRY);
        let limit = match (stale || waiting, entry.companies.is_empty()) {
            (true, _) => STALE,
            (false, true) => EMPTY_FRESH,
            (false, false) => FRESH,
        };
        (entry.at.elapsed() < limit).then(|| entry.companies.clone())
    }

    async fn companies(&self, query: &str) -> Arc<Vec<Value>> {
        let key = query.to_lowercase();
        if let Some(kept) = self.kept(&key, false) {
            return kept;
        }
        let turn = self
            .turns
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default()
            .clone();
        let _mine = turn.lock().await;
        if let Some(kept) = self.kept(&key, false) {
            return kept;
        }
        let config = self.config.lock().unwrap().clone();
        let found = match &config {
            Some(config) => broker_wire_webterm::search::search_directory(query, config).await,
            None => Vec::new(),
        };
        let done = || self.turns.lock().unwrap().remove(&key);
        if found.is_empty()
            && let Some(old) = self.kept(&key, true).filter(|old| !old.is_empty())
        {
            tracing::warn!("MT5 broker directory gave nothing; serving the last answer");
            if let Some(entry) = self.entries.lock().unwrap().get_mut(&key) {
                entry.failed = Some(Instant::now());
            }
            done();
            return old;
        }
        let companies = Arc::new(found);
        let mut entries = self.entries.lock().unwrap();
        if entries.len() >= MAX_ENTRIES {
            entries.retain(|_, e| !e.companies.is_empty() && e.at.elapsed() < FRESH);
            if entries.len() >= MAX_ENTRIES
                && let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, e)| e.at)
                    .map(|(k, _)| k.clone())
            {
                entries.remove(&oldest);
            }
        }
        entries.insert(
            key.clone(),
            Entry {
                at: Instant::now(),
                failed: None,
                companies: companies.clone(),
            },
        );
        drop(entries);
        done();
        companies
    }

    /// Brokers and their servers for a typed broker or server name.
    pub async fn search(&self, raw: &str) -> Found {
        let mut query = clean_query(raw);
        // "XM" is too short for the directory and "AvaTrade" is not how it
        // spells it: a suggested broker's name means that broker.
        if let Some((_, ask)) = SUGGESTED
            .iter()
            .find(|(name, _)| squash(name) == squash(&query))
        {
            query = (*ask).to_string();
        }
        if query.chars().count() < MIN_QUERY {
            return Found::default();
        }
        arrange(&self.companies(&query).await, &query)
    }

    /// One server by name, whatever the case it was typed in: its own
    /// spelling and where it answers.
    pub async fn find(&self, server: &str) -> Option<Server> {
        let query = clean_query(server);
        if query.chars().count() < MIN_QUERY {
            return None;
        }
        let wanted = server.trim().to_lowercase();
        let companies = self.companies(&query).await;
        let mut hits: Vec<(String, String, Vec<String>)> = companies
            .iter()
            .flat_map(|c| {
                let company = c.get("company").and_then(Value::as_str).unwrap_or("");
                servers_of(c).map(move |(n, a)| (n.to_string(), company.trim().to_string(), a))
            })
            .filter(|(name, _, _)| name.to_lowercase() == wanted)
            .collect();
        // Two names may differ only in case: the one typed exactly wins.
        hits.sort_by_key(|(name, _, _)| name != server.trim());
        let (name, company, _) = hits.first().cloned()?;
        let access: Vec<String> = hits
            .into_iter()
            .filter(|(n, _, _)| *n == name)
            .flat_map(|(_, _, a)| a)
            .collect();
        Some(Server {
            mode: mode_of(&name),
            addresses: split(native_addresses(&access)),
            name,
            company,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn companies() -> Vec<Value> {
        vec![
            json!({"company": "Global Dynamic Markets", "results": [
                {"name": "GlobalDynamic-Real", "access": ["a1.example.net:443"]}]}),
            json!({"company": "Raw Trading Ltd", "results": [
                {"name": "ICMarketsSC-MT5-10", "access": ["a10.example.net:443"]},
                {"name": "ICMarketsSC-MT5-2", "access": ["10.1.1.1:443", "a2.example.net:443", "a2.example.net:1950"]},
                {"name": "ICMarketsSC-Demo", "access": ["a3.example.net:443"]}]}),
            json!({"company": "IC Markets (EU) Ltd", "results": [
                {"name": "ICMarketsEU-Demo", "access": ["a4.example.net:443"]}]}),
        ]
    }

    #[test]
    fn brokers_come_best_match_first_with_servers_in_counting_order() {
        let found = arrange(&companies(), "IC Markets");
        let order: Vec<_> = found.brokers.iter().map(|b| b.company.as_str()).collect();
        assert_eq!(
            order,
            [
                "IC Markets (EU) Ltd",
                "Raw Trading Ltd",
                "Global Dynamic Markets"
            ]
        );
        let raw: Vec<_> = found.brokers[1]
            .servers
            .iter()
            .map(|s| (s.name.as_str(), s.mode))
            .collect();
        assert_eq!(
            raw,
            [
                ("ICMarketsSC-Demo", "demo"),
                ("ICMarketsSC-MT5-2", "real"),
                ("ICMarketsSC-MT5-10", "real")
            ]
        );
        assert!(!found.truncated);
        let exact = arrange(&companies(), "ICMarketsSC-MT5-10");
        assert_eq!(exact.brokers[0].servers[0].name, "ICMarketsSC-MT5-10");
    }

    #[test]
    fn a_long_answer_says_it_was_cut() {
        let many: Vec<Value> = (0..MAX_SERVERS + 5)
            .map(|i| json!({"name": format!("Big-Live {i}"), "access": []}))
            .collect();
        let found = arrange(&[json!({"company": "Big", "results": many})], "big");
        assert_eq!(found.brokers[0].servers.len(), MAX_SERVERS);
        assert!(found.truncated);
    }

    #[test]
    fn a_query_cannot_add_fields_to_the_request() {
        assert_eq!(clean_query("  IC   Markets "), "IC Markets");
        assert_eq!(clean_query("ftmo&code=mt4"), "ftmo code mt4");
        assert_eq!(clean_query("a%26b+c\r\n"), "a 26b c");
        assert_eq!(clean_query(&"x".repeat(500)).len(), MAX_QUERY);
    }

    #[test]
    fn only_plainly_practice_servers_are_demo() {
        assert_eq!(mode_of("Exness-MT5Trial8"), "demo");
        assert_eq!(mode_of("FTMO-Demo2"), "demo");
        assert_eq!(mode_of("FTMO-Server3"), "real");
    }

    /// A stand-in directory that counts requests and can stop answering.
    async fn stand_in(hits: Arc<AtomicUsize>, up: Arc<std::sync::atomic::AtomicBool>) -> Directory {
        use axum::{Router, routing::post};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/",
            post(move || {
                let (hits, up) = (hits.clone(), up.clone());
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    if up.load(Ordering::SeqCst) {
                        json!({"result": companies()}).to_string()
                    } else {
                        "Forbidden".to_string()
                    }
                }
            }),
        );
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Directory::new(Some(DirectoryConfig::new(url, "mt5", "test")))
    }

    #[tokio::test]
    async fn one_request_serves_everyone_asking_and_an_outage_serves_the_last_answer() {
        let hits = Arc::new(AtomicUsize::new(0));
        let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let d = Arc::new(stand_in(hits.clone(), up.clone()).await);
        let asked = futures::future::join_all((0..8).map(|_| d.search("IC Markets"))).await;
        assert!(asked.iter().all(|f| f.brokers.len() == 3));
        d.search("ic markets").await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "kept, and shared while in flight"
        );

        up.store(false, Ordering::SeqCst);
        let past = Instant::now().checked_sub(FRESH + Duration::from_secs(1));
        if let Some(past) = past {
            d.entries.lock().unwrap().get_mut("ic markets").unwrap().at = past;
            let asked = futures::future::join_all((0..8).map(|_| d.search("IC Markets"))).await;
            assert!(
                asked.iter().all(|f| f.brokers.len() == 3),
                "stale beats nothing"
            );
            assert_eq!(
                hits.load(Ordering::SeqCst),
                2,
                "one failed refresh, not one per person asking"
            );
        }
        assert!(d.search("Unknown Broker").await.brokers.is_empty());
        assert!(
            d.search("ic").await.brokers.is_empty(),
            "too short is never asked"
        );
    }

    #[tokio::test]
    async fn a_server_is_found_in_any_case_and_keeps_the_brokers_spelling() {
        let up = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let d = stand_in(Default::default(), up).await;
        let s = d.find(" icmarketssc-mt5-2 ").await.unwrap();
        assert_eq!(s.name, "ICMarketsSC-MT5-2");
        assert_eq!(s.company, "Raw Trading Ltd");
        assert_eq!(s.addresses, ["a2.example.net:1950", "a2.example.net:443"]);
        assert!(d.find("ICMarketsSC-MT5-3").await.is_none());
    }

    /// The real directory. `cargo test -p talyon-hub --lib live_directory -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks MetaQuotes' public directory"]
    async fn live_directory_finds_servers_of_unrelated_brokers() {
        let d = Directory::default();
        for name in ["FTMO-Server3", "vantagemarkets-live 7", "ICMarketsSC-Demo"] {
            let s = d
                .find(name)
                .await
                .unwrap_or_else(|| panic!("{name} not found"));
            println!(
                "{} | {} | {} | {}",
                s.name,
                s.company,
                s.mode,
                s.addresses.len()
            );
            assert!(s.name.eq_ignore_ascii_case(name) && !s.addresses.is_empty());
        }
    }
}
