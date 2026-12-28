//! Multi-Tenant Brand-Managed & BYOK (Bring Your Own Key) Market-Data Provider Registry.
//!
//! Enforces Talyon's 3-tier key resolution waterfall:
//! 1. **Brand / White-Label Key**: When a client is running under a Talyon partner brand that
//!    provisions its own data-provider key (`brand_keys` or `TALYON_BRAND_<PROVIDER>_KEY`),
//!    the brand's key is used automatically so end clients need zero setup.
//! 2. **User BYOK (Bring Your Own Key)**: Standalone users (or brands without a key for a given
//!    provider) supply their own free-tier API keys (`byok_keys` or `TALYON_BYOK_<PROVIDER>_KEY`).
//! 3. **Zero-Key Free Public Fallback**: Always works out of the box using Yahoo Finance,
//!    SEC EDGAR XBRL, CFTC weekly COT, and free 3-venue crypto L2 WebSockets (0 API keys).
//!
//! Raw API keys are NEVER returned by status endpoints (masked previews only).

use crate::live_research::CompanyFundamentals;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Supported external market-data, macro, and fundamental providers (free-tier + optional Pro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataProviderId {
    /// Free tier (60 req/min): US stock quotes, financials (P/E, margins, debt), earnings calendar, news.
    Finnhub,
    /// Free tier: company overview, income/balance/cashflow statements, earnings surprises, macro.
    AlphaVantage,
    /// Free tier (800 req/day): FX, metals (XAU/USD), indices, equities, crypto OHLCV.
    TwelveData,
    /// Free starter tier: equity ratios, DCF, filings, earnings transcripts.
    Fmp,
    /// Free starter tier: US stocks aggregates & reference data.
    Polygon,
    /// Optional Pro-tier BYOK/Brand key: institutional CME/COMEX MBO L2 futures depth (`GC`, `ES`, `NQ`).
    Databento,
}

impl DataProviderId {
    pub const ALL: [DataProviderId; 6] = [
        DataProviderId::Finnhub,
        DataProviderId::AlphaVantage,
        DataProviderId::TwelveData,
        DataProviderId::Fmp,
        DataProviderId::Polygon,
        DataProviderId::Databento,
    ];

    pub fn key_name(self) -> &'static str {
        match self {
            Self::Finnhub => "finnhub",
            Self::AlphaVantage => "alpha_vantage",
            Self::TwelveData => "twelve_data",
            Self::Fmp => "fmp",
            Self::Polygon => "polygon",
            Self::Databento => "databento",
        }
    }

    pub fn env_suffix(self) -> &'static str {
        match self {
            Self::Finnhub => "FINNHUB",
            Self::AlphaVantage => "ALPHA_VANTAGE",
            Self::TwelveData => "TWELVE_DATA",
            Self::Fmp => "FMP",
            Self::Polygon => "POLYGON",
            Self::Databento => "DATABENTO",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Finnhub => "Finnhub",
            Self::AlphaVantage => "Alpha Vantage",
            Self::TwelveData => "Twelve Data",
            Self::Fmp => "Financial Modeling Prep",
            Self::Polygon => "Polygon.io",
            Self::Databento => "Databento (Pro CME/COMEX L2)",
        }
    }

    pub fn signup_url(self) -> &'static str {
        match self {
            Self::Finnhub => "https://finnhub.io/register",
            Self::AlphaVantage => "https://www.alphavantage.co/support/#api-key",
            Self::TwelveData => "https://twelvedata.com/register",
            Self::Fmp => "https://site.financialmodelingprep.com/register",
            Self::Polygon => "https://polygon.io/dashboard/signup",
            Self::Databento => "https://databento.com/signup",
        }
    }

    pub fn free_tier_summary(self) -> &'static str {
        match self {
            Self::Finnhub => "Free: 60 calls/min — company financials, P/E, margins, earnings calendar & news",
            Self::AlphaVantage => "Free: 25 calls/day — income/balance/cashflow statements & earnings surprises",
            Self::TwelveData => "Free: 800 calls/day — FX, XAU/USD, indices, stocks & crypto OHLCV",
            Self::Fmp => "Free: 250 calls/day — equity fundamentals, ratios & SEC summaries",
            Self::Polygon => "Free: 5 calls/min — US stock daily/historical bars & tickers",
            Self::Databento => "Paid Pro (optional): CME/COMEX L2/MBO futures orderbook depth",
        }
    }

    pub fn is_free_tier_available(self) -> bool {
        !matches!(self, Self::Databento)
    }
}

/// Which key tier is currently active for a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum KeyResolutionSource {
    /// Provisioned by the white-label brand for its clients.
    Brand { brand_id: String },
    /// Provided directly by the end user (BYOK).
    UserByok,
    /// No key configured — using Talyon's built-in 0-key public feeds (Yahoo / SEC EDGAR / CFTC / Crypto L2).
    FreePublicFallback,
}

/// Internal resolved credential (never serialized to API responses).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProviderKey {
    pub provider: DataProviderId,
    pub source: KeyResolutionSource,
    pub api_key: Option<String>,
}

/// Safe public status item returned by `GET /settings/providers/status` (keys masked).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderStatusView {
    pub id: DataProviderId,
    pub key_name: &'static str,
    pub display_name: &'static str,
    pub free_tier_available: bool,
    pub free_tier_summary: &'static str,
    pub signup_url: &'static str,
    pub active_source: KeyResolutionSource,
    pub has_brand_key: bool,
    pub has_byok_key: bool,
    /// Masked key preview (e.g. `"ct9x***a81f"`), never the full secret.
    pub masked_active_key: Option<String>,
}

/// Settings block persisted inside `Settings` for Brand-Managed + User BYOK keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataProviderKeysConfig {
    /// Non-empty when running under a white-label brand/partner deployment.
    pub brand_id: Option<String>,
    /// When `true` (default), a configured Brand key takes precedence for brand clients over BYOK.
    pub prefer_brand_over_byok: bool,
    /// Keys supplied by the white-label brand (`provider_key_name -> api_key`).
    pub brand_keys: HashMap<String, String>,
    /// Keys supplied by an individual user (BYOK: `provider_key_name -> api_key`).
    pub byok_keys: HashMap<String, String>,
}

impl Default for DataProviderKeysConfig {
    fn default() -> Self {
        Self {
            brand_id: None,
            prefer_brand_over_byok: true,
            brand_keys: HashMap::new(),
            byok_keys: HashMap::new(),
        }
    }
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.trim().chars().collect();
    let n = chars.len();
    if n <= 6 {
        return "***".to_string();
    }
    let head: String = chars[..3].iter().collect();
    let tail: String = chars[n - 3..].iter().collect();
    format!("{head}***{tail}")
}

impl DataProviderKeysConfig {
    fn lookup_brand(&self, p: DataProviderId) -> Option<(String, String)> {
        let env_name = format!("TALYON_BRAND_{}_KEY", p.env_suffix());
        let env_key = std::env::var(&env_name).ok();
        let cfg_key = self.brand_keys.get(p.key_name()).map(String::as_str);
        let key = non_empty(cfg_key).or_else(|| non_empty(env_key.as_deref()))?;
        let bid = self
            .brand_id
            .as_deref()
            .and_then(|s| non_empty(Some(s)))
            .or_else(|| std::env::var("TALYON_BRAND_ID").ok().and_then(|s| non_empty(Some(&s))))
            .unwrap_or_else(|| "partner_brand".to_string());
        Some((bid, key))
    }

    fn lookup_byok(&self, p: DataProviderId) -> Option<String> {
        let env_name = format!("TALYON_BYOK_{}_KEY", p.env_suffix());
        let env_key = std::env::var(&env_name).ok();
        let cfg_key = self.byok_keys.get(p.key_name()).map(String::as_str);
        non_empty(cfg_key).or_else(|| non_empty(env_key.as_deref()))
    }

    /// Resolve which API key (Brand -> BYOK -> Free Public Fallback) to use for `provider`.
    pub fn resolve(&self, provider: DataProviderId) -> ResolvedProviderKey {
        let brand = self.lookup_brand(provider);
        let byok = self.lookup_byok(provider);
        if self.prefer_brand_over_byok {
            if let Some((brand_id, key)) = brand {
                return ResolvedProviderKey {
                    provider,
                    source: KeyResolutionSource::Brand { brand_id },
                    api_key: Some(key),
                };
            }
            if let Some(key) = byok {
                return ResolvedProviderKey {
                    provider,
                    source: KeyResolutionSource::UserByok,
                    api_key: Some(key),
                };
            }
        } else {
            if let Some(key) = byok {
                return ResolvedProviderKey {
                    provider,
                    source: KeyResolutionSource::UserByok,
                    api_key: Some(key),
                };
            }
            if let Some((brand_id, key)) = brand {
                return ResolvedProviderKey {
                    provider,
                    source: KeyResolutionSource::Brand { brand_id },
                    api_key: Some(key),
                };
            }
        }
        ResolvedProviderKey {
            provider,
            source: KeyResolutionSource::FreePublicFallback,
            api_key: None,
        }
    }

    /// Build safe UI/API status list across all providers (all secrets masked).
    pub fn status_views(&self) -> Vec<ProviderStatusView> {
        DataProviderId::ALL
            .iter()
            .map(|&p| {
                let res = self.resolve(p);
                let has_brand = self.lookup_brand(p).is_some();
                let has_byok = self.lookup_byok(p).is_some();
                ProviderStatusView {
                    id: p,
                    key_name: p.key_name(),
                    display_name: p.display_name(),
                    free_tier_available: p.is_free_tier_available(),
                    free_tier_summary: p.free_tier_summary(),
                    signup_url: p.signup_url(),
                    active_source: res.source,
                    has_brand_key: has_brand,
                    has_byok_key: has_byok,
                    masked_active_key: res.api_key.as_deref().map(mask_secret),
                }
            })
            .collect()
    }
}

/// Optional live fundamental enrichment via Finnhub free-tier API (`stock/metric?metric=all`)
/// using the resolved Brand or BYOK key. Gracefully returns `None` if no key or request fails.
pub async fn fetch_finnhub_fundamentals(
    client: &reqwest::Client,
    symbol: &str,
    api_key: &str,
) -> Option<CompanyFundamentals> {
    let url = format!(
        "https://finnhub.io/api/v1/stock/metric?symbol={}&metric=all&token={}",
        symbol.trim().to_ascii_uppercase(),
        api_key.trim()
    );
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let j: serde_json::Value = resp.json().await.ok()?;
    let m = j.get("metric")?;

    let rev_growth = m.get("revenueGrowthTTMYoy").and_then(|v| v.as_f64());
    let gross_margin = m.get("grossMarginTTM").and_then(|v| v.as_f64());
    let op_margin = m.get("operatingMarginTTM").and_then(|v| v.as_f64());
    let debt_eq = m.get("totalDebt/totalEquityAnnual").and_then(|v| v.as_f64());
    let pe = m.get("peTTM").and_then(|v| v.as_f64());

    let growth = match rev_growth {
        Some(g) if g >= 15.0 => "high",
        Some(g) if g >= 2.0 => "steady",
        Some(_) => "shrinking",
        None => "",
    };
    let margins = match (gross_margin, op_margin) {
        (Some(gm), Some(om)) if gm >= 45.0 && om >= 18.0 => "expanding",
        (_, Some(om)) if om < 5.0 => "compressing",
        (Some(_), _) | (_, Some(_)) => "stable",
        _ => "",
    };
    let balance = match debt_eq {
        Some(de) if de <= 0.45 => "netcash",
        Some(de) if de >= 1.50 => "leveraged",
        Some(_) => "healthy",
        None => "",
    };
    let valuation = match pe {
        Some(p) if p > 0.0 && p <= 16.0 => "cheap",
        Some(p) if p > 38.0 => "stretched",
        Some(p) if p > 0.0 => "fair",
        _ => "",
    };

    Some(CompanyFundamentals {
        growth: growth.to_string(),
        margins: margins.to_string(),
        balance: balance.to_string(),
        valuation: valuation.to_string(),
        guidance: String::new(),
        earnings: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_key_overrides_byok_for_brand_clients_and_falls_back_cleanly() {
        let mut cfg = DataProviderKeysConfig::default();
        cfg.brand_id = Some("acme-desk".into());
        cfg.brand_keys
            .insert("finnhub".into(), "brand_secret_finnhub_12345".into());
        cfg.byok_keys
            .insert("finnhub".into(), "user_byok_finnhub_99999".into());
        cfg.byok_keys
            .insert("fmp".into(), "user_byok_fmp_77777".into());
        // A key saved before FRED was withdrawn is still read without complaint, and never used.
        cfg.byok_keys.insert("fred".into(), "left_over_key".into());

        // Finnhub has Brand key -> Brand key wins for brand client!
        let fh = cfg.resolve(DataProviderId::Finnhub);
        assert_eq!(
            fh.source,
            KeyResolutionSource::Brand {
                brand_id: "acme-desk".into()
            }
        );
        assert_eq!(fh.api_key.as_deref(), Some("brand_secret_finnhub_12345"));

        // FMP has no Brand key -> gracefully uses User BYOK!
        let fr = cfg.resolve(DataProviderId::Fmp);
        assert_eq!(fr.source, KeyResolutionSource::UserByok);
        assert_eq!(fr.api_key.as_deref(), Some("user_byok_fmp_77777"));

        // AlphaVantage has neither -> zero-key public fallback!
        let av = cfg.resolve(DataProviderId::AlphaVantage);
        assert_eq!(av.source, KeyResolutionSource::FreePublicFallback);
        assert!(av.api_key.is_none());

        // Status views NEVER expose full raw keys
        let views = cfg.status_views();
        assert!(!serde_json::to_string(&views).unwrap().to_lowercase().contains("fred"));
        let fh_view = views.iter().find(|v| v.id == DataProviderId::Finnhub).unwrap();
        assert_eq!(fh_view.masked_active_key.as_deref(), Some("bra***345"));
        assert!(fh_view.has_brand_key && fh_view.has_byok_key);
    }

    #[test]
    fn standalone_user_without_brand_uses_byok() {
        let mut cfg = DataProviderKeysConfig::default();
        cfg.byok_keys
            .insert("twelve_data".into(), "td_user_key_abcdef".into());
        let td = cfg.resolve(DataProviderId::TwelveData);
        assert_eq!(td.source, KeyResolutionSource::UserByok);
        assert_eq!(td.api_key.as_deref(), Some("td_user_key_abcdef"));
    }
}
