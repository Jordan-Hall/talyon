//! What brokers call things, in the names and words the apps use: a market by the
//! name this broker lists it under, and a refusal by what it means.

/// Canonical market-alias families across MT5 brokers (oil, metals, indices, crypto, dollar index).
const BROKER_ALIAS_FAMILIES: &[&[&str]] = &[
    &[
        "USOIL", "XTIUSD", "WTI", "USOUSD", "WTIUSD", "CL", "CRUDEOIL", "USCRUDE",
    ],
    &[
        "UKOIL", "XBRUSD", "BRENT", "UKOUSD", "XBR", "BRENTOIL", "UKCRUDE",
    ],
    &["XAUUSD", "GOLD"],
    &["XAGUSD", "SILVER"],
    &["NAS100", "USTEC", "US100", "NDX", "NQ100", "TECH100"],
    &["SPX500", "US500", "SP500", "SPX"],
    &["US30", "DJ30", "WS30", "DJI"],
    &["GER40", "DE40", "GER30", "DE30", "DAX40", "DAX"],
    &["UK100", "FTSE100", "FTSE"],
    &["DXY", "USDX", "DX"],
    &["BTCUSD", "BITCOIN"],
    &["ETHUSD", "ETHEREUM"],
];

/// Strip common broker symbol suffixes (`EURUSDm`, `USOIL.cash`, `XTIUSD.r`, `XAUUSD+`, `US500#`)
/// to obtain an uppercase canonical base name for fuzzy broker matching.
pub(crate) fn strip_broker_suffix(symbol: &str) -> String {
    let trimmed = symbol.trim();
    // Strip dot/dash/underscore suffix (`.cash`, `.r`, `.raw`, `.pro`, `.i`, `-OIL`, etc.)
    let base = trimmed
        .split(['.', '_', '-'])
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(['+', '#', '!']);
    // Strip single lowercase broker account-type suffix (`EURUSDm`, `XAUUSDc`, `BTCUSDi`)
    // when preceded by at least 4 uppercase/digit characters.
    let bytes = base.as_bytes();
    let stripped = if bytes.len() >= 5
        && matches!(
            bytes[bytes.len() - 1],
            b'm' | b'c' | b'i' | b'r' | b'e' | b'p' | b's' | b'a'
        )
        && bytes[..bytes.len() - 1]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        &base[..base.len() - 1]
    } else {
        base
    };
    stripped.to_ascii_uppercase()
}

/// Resolve a canonical requested symbol (e.g. `USOIL`, `NAS100`, `EURUSD`) to the broker's
/// actual listed symbol name when an exact or case-insensitive match was not found.
pub fn resolve_broker_alias<'a>(
    requested: &str,
    broker_specs: impl IntoIterator<Item = &'a String>,
) -> Option<String> {
    let req_norm = strip_broker_suffix(requested);
    if req_norm.is_empty() {
        return None;
    }
    let specs: Vec<&'a String> = broker_specs.into_iter().collect();
    // 1. Direct suffix match (e.g. `EURUSD` -> `EURUSDm`, `USOIL` -> `USOIL.cash`).
    if let Some(hit) = specs.iter().find(|s| strip_broker_suffix(s) == req_norm) {
        return Some((*hit).clone());
    }
    // 2. Canonical market-alias family match (e.g. `USOIL` -> `USOUSD` / `XTIUSD` / `WTI`).
    let family = BROKER_ALIAS_FAMILIES
        .iter()
        .find(|fam| fam.iter().any(|&a| a == req_norm))?;
    for &alias in *family {
        if let Some(hit) = specs.iter().find(|s| s.eq_ignore_ascii_case(alias)) {
            return Some((*hit).clone());
        }
        if let Some(hit) = specs.iter().find(|s| strip_broker_suffix(s) == alias) {
            return Some((*hit).clone());
        }
    }
    None
}

/// An MT5 trade return code in words, with the code for anyone who looks it up.
pub fn retcode_reason(code: i32) -> String {
    let what = match code {
        10004 => "the price moved (requote)",
        10006 => "the broker rejected the request",
        10007 => "the request was cancelled",
        10013 => "the request was invalid",
        10014 => "the lot size is not allowed by the broker",
        10015 => "the price is not valid",
        10016 => "the stop or target is too close to the price",
        10017 => "trading is disabled for this account or market",
        10018 => "the market is closed",
        10019 => "there is not enough free margin",
        10020 => "prices changed",
        10021 => "there were no quotes to trade on",
        10022 => "the expiry is not valid",
        10024 => "too many requests in a row",
        10026 => "the broker's server has auto-trading disabled",
        10027 => "auto-trading is disabled in the terminal",
        10029 => "the order or position is frozen",
        10030 => "the fill type is not supported",
        10031 => "there is no connection to the trade server",
        10032 => "this is allowed on live accounts only",
        10033 => "the limit of pending orders is reached",
        10034 => "the volume limit for this market is reached",
        10035 => "the order type is not allowed",
        10036 => "the position is already closed",
        10038 => "the close volume is larger than the position",
        10039 => "a close order for this position already exists",
        10040 => "the broker's limit of open positions is reached",
        10041 => "the pending order was refused on activation",
        10042 => "only buys are allowed on this market",
        10043 => "only sells are allowed on this market",
        10044 => "only closing is allowed on this market",
        10045 => "positions must be closed oldest first (FIFO)",
        10046 => "hedging is not allowed on this account",
        _ => return format!("the broker refused it (code {code})"),
    };
    format!("{what} (broker code {code})")
}
