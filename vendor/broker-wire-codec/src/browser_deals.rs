//! Deal history and quote subscriptions for the browser. Times stay on the
//! broker's own clock and tickets stay exact, as decimal strings.
use crate::{
    ProtocolError, Result,
    records::Deal,
    requests::make_trade_history_request,
    trade_history::{TradeHistory, decode_trade_history},
};
use serde_json::{Value, json};

/// Most deals handed over in one answer; ask for a shorter time instead.
const MAX_DEALS: usize = 20_000;
/// Most markets followed at once: every one costs the broker and the page.
pub(crate) const MAX_SUBSCRIPTIONS: usize = 200;

/// The body of command 101 asking for deals from `from` to `to`, broker-clock seconds.
pub(crate) fn request(from: i64, to: i64) -> Result<Vec<u8>> {
    if from < 0 || to <= from {
        return Err(ProtocolError::new(
            "deal history needs a start before its end",
        ));
    }
    Ok(make_trade_history_request(33, from, to))
}

/// The body of command 105 that follows exactly these markets.
pub(crate) fn subscription(ids: &[i32]) -> Result<Vec<u8>> {
    if ids.is_empty() || ids.len() > MAX_SUBSCRIPTIONS {
        return Err(ProtocolError::new("follow between 1 and 200 markets"));
    }
    Ok(crate::subscription::make_subscription_payload(ids))
}

fn row(d: &Deal) -> Result<Value> {
    if [d.price_open, d.profit, d.commission, d.swap]
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err(ProtocolError::new("native deal value is not a number"));
    }
    Ok(json!({
        "ticket": d.ticket.to_string(),
        "order": d.order.to_string(),
        "position": d.position.to_string(),
        "symbol": d.symbol,
        "kind": d.kind,
        "entry": d.entry,
        "server_seconds": d.time.to_string(),
        "price": d.price_open,
        "volume_units": d.volume.to_string(),
        "profit": d.profit,
        "commission": d.commission,
        "swap": d.swap,
        "comment": d.comment,
    }))
}

/// `{"schema_version":1,"deals":[...]}` sorted by ticket. Kinds other than buy (0) and sell (1)
/// are money in and out of the account.
pub(crate) fn deals_json(body: &[u8]) -> Result<String> {
    let TradeHistory::Deals(deals) = decode_trade_history(body)? else {
        return Err(ProtocolError::new("expected deal history"));
    };
    if deals.len() > MAX_DEALS {
        return Err(ProtocolError::new("too many deals in one history answer"));
    }
    let rows = deals.iter().map(row).collect::<Result<Vec<_>>>()?;
    Ok(json!({"schema_version": 1, "deals": rows}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(deals: &[[u8; 672]]) -> Vec<u8> {
        let mut bytes = vec![33];
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(1i32.to_le_bytes());
        bytes.extend(1u64.to_le_bytes());
        bytes.extend(2i32.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        bytes.extend((deals.len() as i32).to_le_bytes());
        deals.iter().for_each(|d| bytes.extend(d));
        bytes
    }

    #[test]
    fn deals_keep_exact_tickets_and_their_own_price() {
        let mut deal = [0; 672];
        deal[..8].copy_from_slice(&u64::MAX.to_le_bytes());
        deal[192..200].copy_from_slice(&2600.5f64.to_le_bytes());
        let out: Value = serde_json::from_str(&deals_json(&answer(&[deal])).unwrap()).unwrap();
        assert_eq!(out["deals"][0]["ticket"], u64::MAX.to_string());
        assert_eq!(out["deals"][0]["price"], 2600.5);
        deal[192..200].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(deals_json(&answer(&[deal])).is_err());
        assert!(deals_json(&[32, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    }

    #[test]
    fn requests_are_bounded() {
        assert_eq!(request(1, 2).unwrap(), make_trade_history_request(33, 1, 2));
        assert!(request(2, 2).is_err());
        assert!(subscription(&[]).is_err());
        assert!(subscription(&[1; 201]).is_err());
        assert_eq!(subscription(&[1, 200]).unwrap()[0], 9);
    }
}
