//! What a listed US company earns, from the reports it must file with the US
//! regulator (SEC EDGAR, public domain): sales, profit, shares and its recent
//! official announcements. The app works the price measures out from these and
//! the broker's own live price; nothing here is a quote or an opinion.
//!
//! EDGAR asks automated clients to say who they are, so nothing is fetched
//! until the owner sets `[companies] contact`. One request at a time, spaced
//! out, and each company is kept for half a day.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use talyon_core::calendar_feed::parse_iso;

/// `[companies]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompaniesConfig {
    /// An email address the SEC can reach the hub's owner on. It is sent with
    /// every request, as the SEC's access rules ask. Empty: the feature is off.
    #[serde(default)]
    pub contact: String,
}

const TICKERS_URL: &str = "https://www.sec.gov/files/company_tickers.json";
const TICKERS_KEEP_MS: i64 = 24 * 3_600_000;
const COMPANY_KEEP_MS: i64 = 12 * 3_600_000;
/// After a failed fetch, wait this long before asking for the same thing again.
const RETRY_MS: i64 = 5 * 60_000;
const MAX_COMPANIES: usize = 500;
/// The SEC allows ten requests a second; this stays well under it.
const GAP: Duration = Duration::from_millis(250);
const MAX_BODY: usize = 64 * 1024 * 1024;
const DAY: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Company {
    pub ticker: String,
    pub name: String,
    pub industry: String,
    /// The last twelve months reported.
    pub last12: Option<Period>,
    /// Full financial years, oldest first, five at most.
    pub years: Vec<Period>,
    /// Shares counting options and the like (the diluted average).
    pub shares: Option<f64>,
    /// The share count moved a lot lately (often a split), so figures per
    /// share may not match today's price yet.
    pub shares_changed: bool,
    pub cash: Option<f64>,
    pub debt: Option<f64>,
    pub announcements: Vec<Announcement>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Period {
    /// Last day covered, `YYYY-MM-DD`.
    pub to: String,
    pub revenue: Option<f64>,
    pub profit: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Announcement {
    pub date: String,
    pub title: String,
    pub url: String,
}

/// Why there is nothing to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Missing {
    /// The owner has not set a contact.
    Off,
    /// Not a US-listed company (gold, a currency pair, an index, a coin).
    NotACompany,
    /// The SEC did not answer; worth trying again later.
    Unavailable,
}

type Listed = HashMap<String, (u64, String)>;

#[derive(Default)]
struct Kept {
    tickers: Option<(i64, Arc<Listed>)>,
    tickers_failed_ms: Option<i64>,
    companies: HashMap<u64, (i64, Result<Arc<Company>, Missing>)>,
}

#[derive(Default)]
pub struct Companies {
    kept: Mutex<Kept>,
    /// Held across a fetch: one request at a time, and two members asking for
    /// the same company cost one download.
    fetching: tokio::sync::Mutex<()>,
}

impl Companies {
    pub async fn get(
        &self,
        http: &reqwest::Client,
        contact: &str,
        symbol: &str,
        now_ms: i64,
    ) -> Result<Arc<Company>, Missing> {
        let contact = contact.trim();
        if contact.is_empty() {
            return Err(Missing::Off);
        }
        let wanted = tickers(symbol);
        if wanted.is_empty() {
            return Err(Missing::NotACompany);
        }
        if let Some(hit) = self.cached(&wanted, now_ms) {
            return hit;
        }
        let _one = self.fetching.lock().await;
        // Someone else may have fetched it while this waited.
        if let Some(hit) = self.cached(&wanted, now_ms) {
            return hit;
        }
        let listed = match self.listed(now_ms) {
            Some(l) => l,
            None => match fetch(http, contact, TICKERS_URL)
                .await
                .and_then(|b| read_tickers(&b))
            {
                Some(l) => {
                    let l = Arc::new(l);
                    self.kept.lock().unwrap().tickers = Some((now_ms, l.clone()));
                    l
                }
                None => {
                    self.kept.lock().unwrap().tickers_failed_ms = Some(now_ms);
                    return Err(Missing::Unavailable);
                }
            },
        };
        let Some((ticker, (cik, name))) = find(&listed, &wanted) else {
            return Err(Missing::NotACompany);
        };
        let facts = fetch(
            http,
            contact,
            &format!("https://data.sec.gov/api/xbrl/companyfacts/CIK{cik:010}.json"),
        )
        .await;
        let filed = fetch(
            http,
            contact,
            &format!("https://data.sec.gov/submissions/CIK{cik:010}.json"),
        )
        .await;
        let got = match (&facts, &filed) {
            (None, None) => Err(Missing::Unavailable),
            _ => Ok(Arc::new(company(
                ticker,
                name,
                *cik,
                facts.as_deref(),
                filed.as_deref(),
            ))),
        };
        // Half an answer is shown but asked for again soon.
        let at = if facts.is_some() && filed.is_some() {
            now_ms
        } else {
            now_ms - COMPANY_KEEP_MS + RETRY_MS
        };
        let mut k = self.kept.lock().unwrap();
        if k.companies.len() >= MAX_COMPANIES
            && let Some(oldest) = k
                .companies
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(c, _)| *c)
        {
            k.companies.remove(&oldest);
        }
        k.companies.insert(*cik, (at, got.clone()));
        got
    }

    fn listed(&self, now_ms: i64) -> Option<Arc<Listed>> {
        let k = self.kept.lock().unwrap();
        let (at, l) = k.tickers.as_ref()?;
        (now_ms - at < TICKERS_KEEP_MS).then(|| l.clone())
    }

    fn cached(&self, wanted: &[String], now_ms: i64) -> Option<Result<Arc<Company>, Missing>> {
        let Some(listed) = self.listed(now_ms) else {
            let failed = self.kept.lock().unwrap().tickers_failed_ms;
            return failed
                .is_some_and(|t| now_ms - t < RETRY_MS)
                .then_some(Err(Missing::Unavailable));
        };
        let Some((_, (cik, _))) = find(&listed, wanted) else {
            return Some(Err(Missing::NotACompany));
        };
        let k = self.kept.lock().unwrap();
        let (at, c) = k.companies.get(cik)?;
        (now_ms - at < COMPANY_KEEP_MS).then(|| c.clone())
    }
}

async fn fetch(http: &reqwest::Client, contact: &str, url: &str) -> Option<Vec<u8>> {
    tokio::time::sleep(GAP).await;
    let sent = http
        .get(url)
        .header("User-Agent", format!("company-facts {contact}"))
        .timeout(Duration::from_secs(30))
        .send()
        .await;
    let mut r = match sent {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::warn!("company facts: HTTP {} from {url}", r.status());
            return None;
        }
        Err(e) => {
            tracing::warn!("company facts: {}", e.without_url());
            return None;
        }
    };
    let mut body = Vec::new();
    while let Ok(chunk) = r.chunk().await.inspect_err(|e| {
        tracing::warn!("company facts: {e}");
        body.clear();
    }) {
        let Some(chunk) = chunk else { break };
        if body.len() + chunk.len() > MAX_BODY {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    (!body.is_empty()).then_some(body)
}

/// The tickers a broker's symbol may stand for, best guess first: `AAPL.US`,
/// `#AAPL`, `AAPL.OQ`, `BRK.B`. Empty for markets known not to be companies.
fn tickers(symbol: &str) -> Vec<String> {
    let raw = symbol.trim().trim_start_matches('#');
    let s = raw.to_ascii_uppercase();
    let ok = |t: &str| {
        !t.is_empty() && t.len() <= 7 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let root = s.split(['.', '_', ':', '/']).next().unwrap_or("");
    // Names such as GOLD and BTC are tickers too; at a broker they are the market.
    let market = talyon_core::market_models::normalize_symbol(root);
    // No US ticker has a digit in it; index names (US30, GER40) do.
    if market != root
        || root.bytes().any(|b| b.is_ascii_digit())
        || talyon_core::model::is_index(root)
        || root.starts_with("XA")
        || root.starts_with("BTC")
        || root.starts_with("ETH")
    {
        return Vec::new();
    }
    let mut out = vec![s.replace(['.', '/'], "-"), root.to_string()];
    // AAPLm: a lower-case ending is the broker's.
    if let Some(t) = raw.strip_suffix(|c: char| c.is_ascii_lowercase())
        && t.bytes().all(|b| b.is_ascii_uppercase())
    {
        out.insert(0, t.to_string());
    }
    out.retain(|t| ok(t));
    out.dedup();
    out
}

fn find<'a>(listed: &'a Listed, wanted: &'a [String]) -> Option<(&'a str, &'a (u64, String))> {
    wanted
        .iter()
        .find_map(|t| listed.get(t).map(|c| (t.as_str(), c)))
}

fn read_tickers(body: &[u8]) -> Option<Listed> {
    #[derive(Deserialize)]
    struct Row {
        cik_str: u64,
        ticker: String,
        title: String,
    }
    let rows: HashMap<String, Row> = serde_json::from_slice(body).ok()?;
    (!rows.is_empty()).then(|| {
        rows.into_values()
            .map(|r| (r.ticker.to_ascii_uppercase(), (r.cik_str, r.title)))
            .collect()
    })
}

#[derive(Deserialize)]
struct Fact {
    start: Option<String>,
    end: String,
    val: f64,
    #[serde(default)]
    filed: String,
}

#[derive(Deserialize)]
struct Concept {
    units: HashMap<String, Vec<Fact>>,
}

/// Only the lines read here; the file holds hundreds more.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct UsGaap {
    revenues: Option<Concept>,
    revenue_from_contract_with_customer_excluding_assessed_tax: Option<Concept>,
    revenue_from_contract_with_customer_including_assessed_tax: Option<Concept>,
    revenues_net_of_interest_expense: Option<Concept>,
    sales_revenue_net: Option<Concept>,
    net_income_loss: Option<Concept>,
    profit_loss: Option<Concept>,
    weighted_average_number_of_diluted_shares_outstanding: Option<Concept>,
    cash_and_cash_equivalents_at_carrying_value: Option<Concept>,
    long_term_debt: Option<Concept>,
    long_term_debt_noncurrent: Option<Concept>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Dei {
    #[serde(rename = "EntityCommonStockSharesOutstanding")]
    shares: Option<Concept>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Groups {
    #[serde(rename = "us-gaap")]
    us_gaap: UsGaap,
    dei: Dei,
}

#[derive(Deserialize)]
struct FactsFile {
    facts: Groups,
}

/// Days covered, both ends counted from 1970, to the amount last reported.
type Spans = BTreeMap<(i64, i64), f64>;

fn day(s: &str) -> Option<i64> {
    Some(parse_iso(s)? as i64 / DAY)
}

/// `YYYY-MM-DD` of a day counted from 1970.
fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (
        doy - (153 * mp + 2) / 5 + 1,
        if mp < 10 { mp + 3 } else { mp - 9 },
    );
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Every span one line was reported for; a restated amount replaces the old.
fn spans(c: &Option<Concept>, unit: &str) -> Spans {
    let mut seen: BTreeMap<(i64, i64), (&str, f64)> = BTreeMap::new();
    let facts = c.as_ref().and_then(|c| c.units.get(unit));
    for f in facts.into_iter().flatten() {
        let Some(end) = day(&f.end) else { continue };
        let start = f.start.as_deref().and_then(day).unwrap_or(end);
        let e = seen.entry((start, end)).or_insert((&f.filed, f.val));
        if f.filed.as_str() >= e.0 {
            *e = (&f.filed, f.val);
        }
    }
    seen.into_iter().map(|(k, (_, v))| (k, v)).collect()
}

fn newest(s: &Spans) -> Option<i64> {
    s.keys().map(|k| k.1).max()
}

/// Companies change which line they report sales on. The one used most
/// recently leads (the larger when two are current); the others fill in the
/// years before it.
fn merged(mut lines: Vec<Spans>) -> Spans {
    lines.retain(|s| !s.is_empty());
    lines.sort_by(|a, b| {
        let key = |s: &Spans| (newest(s), last12(s).map_or(0.0, |x| x.1));
        let (a, b) = (key(a), key(b));
        b.0.cmp(&a.0).then(b.1.total_cmp(&a.1))
    });
    let mut out = Spans::new();
    for s in lines {
        for (k, v) in s {
            out.entry(k).or_insert(v);
        }
    }
    out
}

fn is_year(k: &(i64, i64)) -> bool {
    (350..=380).contains(&(k.1 - k.0))
}

/// The last twelve months and the day they end: the last full year, plus this
/// year so far, less the same part of last year.
fn last12(s: &Spans) -> Option<(i64, f64)> {
    let (year, total) = s
        .iter()
        .filter(|(k, _)| is_year(k))
        .max_by_key(|(k, _)| k.1)?;
    let near = |a: i64, b: i64| (a - b).abs() <= 10;
    let so_far = s
        .iter()
        .filter(|(k, _)| k.1 > year.1 && near(k.0, year.1) && !is_year(k))
        .max_by_key(|(k, _)| k.1);
    let part = so_far.and_then(|(k, now)| {
        s.iter()
            .find(|(p, _)| near(p.0, k.0 - 364) && near(p.1, k.1 - 364))
            .map(|(_, before)| (k.1, total + now - before))
    });
    Some(part.unwrap_or((year.1, *total)))
}

fn latest(c: &Option<Concept>, unit: &str) -> Option<(i64, f64)> {
    // The shortest span ending last is the most recent count.
    spans(c, unit)
        .into_iter()
        .max_by_key(|(k, _)| (k.1, k.0))
        .map(|(k, v)| (k.1, v))
}

fn company(
    ticker: &str,
    listed_name: &str,
    cik: u64,
    facts: Option<&[u8]>,
    filed: Option<&[u8]>,
) -> Company {
    let g = facts
        .and_then(|b| serde_json::from_slice::<FactsFile>(b).ok())
        .map(|f| f.facts)
        .unwrap_or_default();
    let u = &g.us_gaap;
    let usd = |c| spans(c, "USD");
    let revenue = merged(vec![
        usd(&u.revenue_from_contract_with_customer_excluding_assessed_tax),
        usd(&u.revenues),
        usd(&u.revenue_from_contract_with_customer_including_assessed_tax),
        usd(&u.revenues_net_of_interest_expense),
        usd(&u.sales_revenue_net),
    ]);
    let mut profit = usd(&u.net_income_loss);
    if profit.is_empty() {
        profit = usd(&u.profit_loss);
    }
    // Sales and profit are only set side by side when they end together.
    let (r12, p12) = (last12(&revenue), last12(&profit));
    let to = r12.map(|x| x.0).max(p12.map(|x| x.0));
    let at = |x: Option<(i64, f64)>| x.filter(|x| Some(x.0) == to).map(|x| x.1);
    let last = to.map(|t| Period {
        to: date(t),
        revenue: at(r12),
        profit: at(p12),
    });
    let mut years: BTreeMap<i64, Period> = BTreeMap::new();
    for (k, v) in revenue.iter().filter(|(k, _)| is_year(k)) {
        years.insert(
            k.1,
            Period {
                to: date(k.1),
                revenue: Some(*v),
                profit: None,
            },
        );
    }
    for (k, v) in profit.iter().filter(|(k, _)| is_year(k)) {
        years
            .entry(k.1)
            .or_insert_with(|| Period {
                to: date(k.1),
                revenue: None,
                profit: None,
            })
            .profit = Some(*v);
    }
    let years: Vec<Period> = {
        let skip = years.len().saturating_sub(5);
        years.into_values().skip(skip).collect()
    };
    // Companies drop lines over the years (JPMorgan's cash line ends in 2018),
    // so a count or balance older than the latest report is left out.
    let current = |c: &Option<Concept>, unit: &str| {
        latest(c, unit).filter(|x| to.is_some_and(|t| x.0 >= t - 10))
    };
    let diluted = current(
        &u.weighted_average_number_of_diluted_shares_outstanding,
        "shares",
    );
    let outstanding = current(&g.dei.shares, "shares");
    let shares = diluted.or(outstanding).map(|x| x.1).filter(|v| *v > 0.0);
    let shares_changed = matches!((diluted, outstanding), (Some((_, d)), Some((at, o)))
        if d > 0.0 && diluted.is_some_and(|x| at >= x.0) && !(0.6..=1.7).contains(&(o / d)));
    let mut c = Company {
        ticker: ticker.to_string(),
        name: listed_name.to_string(),
        industry: String::new(),
        last12: last,
        years,
        shares,
        shares_changed,
        cash: current(&u.cash_and_cash_equivalents_at_carrying_value, "USD").map(|x| x.1),
        debt: [&u.long_term_debt, &u.long_term_debt_noncurrent]
            .into_iter()
            .filter_map(|c| current(c, "USD"))
            .max_by_key(|x| x.0)
            .map(|x| x.1),
        announcements: Vec::new(),
    };
    if let Some(f) = filed.and_then(|b| serde_json::from_slice::<Submissions>(b).ok()) {
        if !f.name.is_empty() {
            c.name = f.name;
        }
        c.industry = f.sic_description.unwrap_or_default();
        c.announcements = announcements(cik, &f.filings.recent);
    }
    c
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Submissions {
    #[serde(default)]
    name: String,
    sic_description: Option<String>,
    filings: Filings,
}

#[derive(Deserialize)]
struct Filings {
    recent: Recent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recent {
    form: Vec<String>,
    filing_date: Vec<String>,
    accession_number: Vec<String>,
    primary_document: Vec<String>,
    #[serde(default)]
    items: Vec<String>,
}

fn announcements(cik: u64, r: &Recent) -> Vec<Announcement> {
    let plain = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
    };
    (0..r.form.len())
        .filter_map(|i| {
            let title = title(&r.form[i], r.items.get(i).map_or("", String::as_str))?;
            let (number, doc) = (r.accession_number.get(i)?, r.primary_document.get(i)?);
            (plain(number) && plain(doc)).then(|| Announcement {
                date: r.filing_date.get(i).cloned().unwrap_or_default(),
                title,
                url: format!(
                    "https://www.sec.gov/Archives/edgar/data/{cik}/{}/{doc}",
                    number.replace('-', "")
                ),
            })
        })
        .take(8)
        .collect()
}

/// A filing in plain words; `None` for the kinds of no interest here.
fn title(form: &str, items: &str) -> Option<String> {
    match form {
        "10-K" | "20-F" | "40-F" => return Some("Full-year report".into()),
        "10-Q" => return Some("Quarterly report".into()),
        "6-K" => return Some("Company update".into()),
        "8-K" => {}
        _ => return None,
    }
    let what: Vec<&str> = items
        .split(',')
        .filter_map(|i| {
            Some(match i.trim() {
                "1.01" => "Signed a major agreement",
                "1.02" => "Ended a major agreement",
                "1.03" => "Bankruptcy",
                "1.05" => "Cyber-security incident",
                "2.01" => "Bought or sold a business",
                "2.02" => "Results announced",
                "2.03" => "Took on new debt",
                "2.05" => "Restructuring costs",
                "2.06" => "Wrote down assets",
                "3.01" => "Stock exchange listing notice",
                "4.02" => "Past accounts can no longer be relied on",
                "5.01" => "Change of control",
                "5.02" => "Change of directors or executives",
                "5.07" => "Shareholder vote results",
                _ => return None,
            })
        })
        .collect();
    Some(if what.is_empty() {
        "Company announcement".into()
    } else {
        what.join(", ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fact(start: &str, end: &str, val: f64, filed: &str) -> serde_json::Value {
        json!({"start": start, "end": end, "val": val, "filed": filed, "form": "x"})
    }

    fn facts() -> Vec<u8> {
        let rev = json!([
            fact("2024-01-01", "2024-12-31", 100.0, "2025-02-01"),
            fact("2025-01-01", "2025-12-31", 120.0, "2026-02-01"),
            // Restated later: the newer filing wins.
            fact("2025-01-01", "2025-12-31", 121.0, "2026-05-01"),
            fact("2025-01-01", "2025-06-30", 55.0, "2025-08-01"),
            fact("2025-04-01", "2025-06-30", 30.0, "2025-08-01"),
            fact("2026-01-01", "2026-06-30", 70.0, "2026-08-01"),
            fact("2026-04-01", "2026-06-30", 36.0, "2026-08-01"),
        ]);
        let old = json!([fact("2023-01-01", "2023-12-31", 90.0, "2024-02-01")]);
        let profit = json!([
            fact("2025-01-01", "2025-12-31", 12.0, "2026-02-01"),
            fact("2025-01-01", "2025-06-30", 5.0, "2025-08-01"),
            fact("2026-01-01", "2026-06-30", -1.0, "2026-08-01"),
        ]);
        serde_json::to_vec(&json!({"cik": 1, "facts": {
            "dei": {"EntityCommonStockSharesOutstanding": {"units": {"shares": [{"end": "2026-07-20", "val": 100.0, "filed": "2026-08-01"}]}}},
            "us-gaap": {
                "RevenueFromContractWithCustomerExcludingAssessedTax": {"units": {"USD": rev}},
                "SalesRevenueNet": {"units": {"USD": old}},
                "NetIncomeLoss": {"units": {"USD": profit}},
                "WeightedAverageNumberOfDilutedSharesOutstanding": {"units": {"shares": [fact("2026-01-01", "2026-06-30", 11.0, "2026-08-01"), fact("2026-04-01", "2026-06-30", 10.0, "2026-08-01")]}},
                "CashAndCashEquivalentsAtCarryingValue": {"units": {"USD": [{"end": "2018-12-31", "val": 278.0, "filed": "2019-02-01"}]}},
                "LongTermDebt": {"units": {"USD": [{"end": "2014-06-30", "val": 9.0, "filed": "2014-08-01"}]}},
                "LongTermDebtNoncurrent": {"units": {"USD": [{"end": "2026-06-30", "val": 7.0, "filed": "2026-08-01"}]}},
                "SomethingElse": {"units": {"USD": []}}
            }
        }}))
        .unwrap()
    }

    #[test]
    fn last_twelve_months_add_this_year_and_drop_the_same_part_of_last() {
        let c = company("ABC", "Abc Inc", 1, Some(&facts()), None);
        let l = c.last12.unwrap();
        assert_eq!(l.to, "2026-06-30");
        assert_eq!(l.revenue, Some(121.0 + 70.0 - 55.0));
        assert_eq!(l.profit, Some(12.0 - 1.0 - 5.0));
        let years: Vec<_> = c
            .years
            .iter()
            .map(|y| (y.to.as_str(), y.revenue, y.profit))
            .collect();
        assert_eq!(
            years,
            [
                ("2023-12-31", Some(90.0), None),
                ("2024-12-31", Some(100.0), None),
                ("2025-12-31", Some(121.0), Some(12.0)),
            ]
        );
        assert_eq!(c.shares, Some(10.0)); // the latest quarter's, not the half year's
        assert!(c.shares_changed); // 100 outstanding against 10: a split
    }

    #[test]
    fn a_missing_part_year_leaves_the_last_full_year() {
        let mut s = Spans::new();
        let d = |t| day(t).unwrap();
        s.insert((d("2025-01-01"), d("2025-12-31")), 10.0);
        s.insert((d("2026-01-01"), d("2026-03-31")), 4.0);
        assert_eq!(last12(&s), Some((d("2025-12-31"), 10.0)));
        assert_eq!(last12(&Spans::new()), None);
        assert_eq!(date(d("2024-02-29")), "2024-02-29");
    }

    #[test]
    fn broker_names_become_tickers_and_markets_do_not() {
        assert_eq!(tickers("AAPL"), ["AAPL"]);
        assert_eq!(tickers("AAPL.US"), ["AAPL-US", "AAPL"]);
        assert_eq!(tickers("#TSLA"), ["TSLA"]);
        assert_eq!(tickers("BRK.B")[0], "BRK-B");
        assert_eq!(tickers("NVDAm")[0], "NVDA");
        for m in [
            "XAUUSD", "GOLD", "XAGUSD.r", "BTCUSD", "ETHUSD", "US100", "US30", "NAS100", "GER40",
        ] {
            assert!(tickers(m).is_empty(), "{m}");
        }
    }

    #[test]
    fn a_balance_older_than_the_latest_report_is_left_out() {
        let c = company("ABC", "ABC", 1, Some(&facts()), None);
        assert_eq!(c.cash, None);
        assert_eq!(c.debt, Some(7.0));
        assert_eq!(c.shares, Some(10.0));
    }

    /// `SEC_FACTS=<folder of companyfacts files> cargo test -- --ignored real_filings`
    #[test]
    #[ignore = "reads real SEC files from SEC_FACTS"]
    fn real_filings() {
        let dir = std::env::var("SEC_FACTS").expect("SEC_FACTS");
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let body = std::fs::read(f.path()).unwrap();
            let c = company("T", "T", 1, Some(&body), None);
            println!("{:?} {}", f.file_name(), serde_json::to_string(&c).unwrap());
            assert!(
                c.last12
                    .is_some_and(|p| p.revenue.is_some() && p.profit.is_some())
            );
        }
    }

    #[test]
    fn announcements_are_plain_and_link_to_the_filing() {
        let r: Recent = serde_json::from_value(json!({
            "form": ["4", "8-K", "8-K", "10-Q", "8-K"],
            "filingDate": ["2026-12-01", "2026-11-02", "2026-10-02", "2026-08-01", "2026-07-01"],
            "accessionNumber": ["1-1-1", "0000000001-26-000002", "0000000001-26-000003", "0000000001-26-000004", "x\"y"],
            "primaryDocument": ["a.xml", "a8k.htm", "b.htm", "q.htm", "z.htm"],
            "items": ["", "2.02,9.01", "9.01", "", "5.02"]
        }))
        .unwrap();
        let a = announcements(7, &r);
        let titles: Vec<_> = a.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Results announced",
                "Company announcement",
                "Quarterly report"
            ]
        );
        assert_eq!(
            a[0].url,
            "https://www.sec.gov/Archives/edgar/data/7/000000000126000002/a8k.htm"
        );
    }

    #[tokio::test]
    async fn off_until_a_contact_is_set_and_quiet_after_a_failure() {
        let c = Companies::default();
        let http = reqwest::Client::new();
        assert_eq!(c.get(&http, " ", "AAPL", 0).await, Err(Missing::Off));
        assert_eq!(
            c.get(&http, "a@b.c", "XAUUSD", 0).await,
            Err(Missing::NotACompany)
        );
        c.kept.lock().unwrap().tickers_failed_ms = Some(1_000);
        assert_eq!(
            c.get(&http, "a@b.c", "AAPL", 2_000).await,
            Err(Missing::Unavailable)
        );
        let mut l = Listed::new();
        l.insert("AAPL".into(), (1, "Apple".into()));
        c.kept.lock().unwrap().tickers = Some((0, Arc::new(l)));
        assert_eq!(
            c.get(&http, "a@b.c", "EURUSD", 2_000).await,
            Err(Missing::NotACompany)
        );
        let kept = Arc::new(company("AAPL", "Apple", 1, None, None));
        c.kept
            .lock()
            .unwrap()
            .companies
            .insert(1, (0, Ok(kept.clone())));
        assert_eq!(c.get(&http, "a@b.c", "AAPL.US", 2_000).await, Ok(kept));
    }
}
