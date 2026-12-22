//! The coins the hub reads from the three public exchange feeds, and each
//! one's engine settings.
//!
//! Every coin has the same three venues, numbered as
//! [`crate::engine::btc_three_venues`] numbers them: 0 is the USD reference
//! with one sequence across channels, 1 checks a CRC of its top levels, 2
//! uses update ids and is quoted in USDT, so it follows venue 0's price.
//!
//! Precisions come from the exchanges' own instrument lists (Kraken
//! `AssetPairs` `pair_decimals`, Binance.US `PRICE_FILTER`, Coinbase
//! `quote_increment`, read 21 Dec 2026). The engine keeps prices to the
//! finest of the three, so no venue's price is rounded. Kraken's checksum
//! prints prices at its own precision, which is why that one is separate.
//!
//! Bins, lots and detector sizes are BTC's scaled by price: a footprint row
//! about one hundred-thousandth of the price, a lot a few dollars, a "large
//! lot" about the same dollars as two bitcoin.

use alloc::{format, string::String, vec, vec::Vec};

use crate::book::{BookSpec, SyncRule};
use crate::detect::DetectConfig;
use crate::engine::{Config, VenueConfig};
use crate::types::VenueId;

/// One coin against the US dollar on the three venues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coin {
    /// What the hub serves it as and members ask for: "ETHUSD".
    pub sym: &'static str,
    /// What the coin is counted in on screen: "ETH".
    pub unit: &'static str,
    /// Coinbase Advanced Trade product: "ETH-USD".
    pub coinbase: &'static str,
    /// Kraken v2 symbol: "ETH/USD".
    pub kraken: &'static str,
    /// Binance.US symbol in lower case: "ethusdt".
    pub binance: &'static str,
    /// The engine's price decimals: the finest of the three venues.
    pub price_decimals: u32,
    /// Kraken's own price decimals, as its checksum prints them.
    pub kraken_price_decimals: u32,
    /// Footprint, heat map and ladder bin, in price units.
    pub tick: i64,
    /// Smallest size the frames carry, in 1e-8 of a coin.
    pub lot: i64,
    /// Detector sizes as a multiple of BTC's (more coins for the same dollars).
    pub size_x: i64,
    /// Price move that still counts as "held" for absorption, in price units.
    pub absorb_move: i64,
}

pub const BTC: Coin = Coin {
    sym: "BTCUSD",
    unit: "BTC",
    coinbase: "BTC-USD",
    kraken: "BTC/USD",
    binance: "btcusdt",
    price_decimals: 2,
    kraken_price_decimals: 1,
    tick: 100,
    lot: 10_000,
    size_x: 1,
    absorb_move: 500,
};

pub const ETH: Coin = Coin {
    sym: "ETHUSD",
    unit: "ETH",
    coinbase: "ETH-USD",
    kraken: "ETH/USD",
    binance: "ethusdt",
    price_decimals: 2,
    kraken_price_decimals: 2,
    tick: 5,
    lot: 100_000,
    size_x: 30,
    absorb_move: 20,
};

pub const SOL: Coin = Coin {
    sym: "SOLUSD",
    unit: "SOL",
    coinbase: "SOL-USD",
    kraken: "SOL/USD",
    binance: "solusdt",
    price_decimals: 2,
    kraken_price_decimals: 2,
    tick: 1,
    lot: 1_000_000,
    size_x: 600,
    absorb_move: 2,
};

pub const XRP: Coin = Coin {
    sym: "XRPUSD",
    unit: "XRP",
    coinbase: "XRP-USD",
    kraken: "XRP/USD",
    binance: "xrpusdt",
    price_decimals: 5,
    kraken_price_decimals: 5,
    tick: 2,
    lot: 100_000_000,
    size_x: 45_000,
    absorb_move: 10,
};

pub const COINS: [Coin; 4] = [BTC, ETH, SOL, XRP];

/// A coin by its symbol ("ETHUSD") or ticker ("ETH"), any case.
pub fn coin(name: &str) -> Option<Coin> {
    let n = name.trim().to_ascii_uppercase();
    COINS.iter().copied().find(|c| c.sym == n || c.unit == n)
}

impl Coin {
    /// The engine's settings for this coin on the three venues.
    pub fn three_venues(&self, symbol: &str) -> Config {
        let spec = |rule, depth| BookSpec {
            rule,
            depth,
            price_decimals: self.price_decimals,
            qty_decimals: 8,
        };
        let mut cfg = Config::btc(
            symbol,
            vec![
                VenueConfig {
                    id: VenueId(0),
                    book: spec(SyncRule::FeedSequence, None),
                    follow_basis: false,
                    label: None,
                },
                VenueConfig {
                    id: VenueId(1),
                    book: spec(
                        SyncRule::Checksum {
                            levels: 10,
                            price_decimals: self.kraken_price_decimals,
                            qty_decimals: 8,
                        },
                        Some(100),
                    ),
                    follow_basis: false,
                    label: None,
                },
                VenueConfig {
                    id: VenueId(2),
                    book: spec(SyncRule::UpdateIds, None),
                    follow_basis: true,
                    label: None,
                },
            ],
            Some(VenueId(0)),
        );
        if *self == BTC {
            return cfg;
        }
        cfg.price_decimals = self.price_decimals;
        cfg.lot = self.lot;
        cfg.heat_tick = self.tick;
        cfg.footprint_tick = self.tick;
        cfg.dom_tick = self.tick;
        cfg.imbalance_band = self.tick * 50;
        let d = DetectConfig::for_btc();
        let x = |q: i64| q.saturating_mul(self.size_x);
        cfg.detect = DetectConfig {
            large_lot_qty: x(d.large_lot_qty),
            sweep_min_qty: x(d.sweep_min_qty),
            iceberg_min_qty: x(d.iceberg_min_qty),
            absorption_min_qty: x(d.absorption_min_qty),
            absorption_max_move: self.absorb_move,
            pulled_min_qty: x(d.pulled_min_qty),
            ..d
        };
        cfg
    }

    /// Coinbase subscriptions: book, trades and heartbeats.
    pub fn coinbase_subscribe(&self) -> Vec<String> {
        ["level2", "market_trades", "heartbeats"]
            .iter()
            .map(|ch| {
                format!(
                    r#"{{"type":"subscribe","product_ids":["{}"],"channel":"{ch}"}}"#,
                    self.coinbase
                )
            })
            .collect()
    }

    /// Kraken v2 subscriptions: 100-level book with snapshot, and trades.
    pub fn kraken_subscribe(&self) -> Vec<String> {
        vec![
            format!(
                r#"{{"method":"subscribe","params":{{"channel":"book","symbol":["{}"],"depth":100,"snapshot":true}},"req_id":1}}"#,
                self.kraken
            ),
            format!(
                r#"{{"method":"subscribe","params":{{"channel":"trade","symbol":["{}"],"snapshot":false}},"req_id":2}}"#,
                self.kraken
            ),
        ]
    }

    /// Binance.US combined stream: depth diffs every 100 ms and trades.
    pub fn binance_url(&self) -> String {
        format!(
            "wss://stream.binance.us:9443/stream?streams={b}@depth@100ms/{b}@trade",
            b = self.binance
        )
    }

    /// Binance.US REST depth snapshot.
    pub fn binance_snapshot_url(&self) -> String {
        format!(
            "https://api.binance.us/api/v3/depth?symbol={}&limit=1000",
            self.binance.to_ascii_uppercase()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn btc_settings_are_unchanged() {
        // Bitcoin keeps `Config::btc`'s bins, lots and detectors as they were.
        let cfg = BTC.three_venues("BTCUSD");
        assert_eq!(
            (
                cfg.price_decimals,
                cfg.lot,
                cfg.footprint_tick,
                cfg.imbalance_band
            ),
            (2, 10_000, 100, 5_000)
        );
        assert_eq!(cfg.detect, DetectConfig::for_btc());
        assert_eq!(
            cfg.venues[1].book.rule,
            SyncRule::Checksum {
                levels: 10,
                price_decimals: 1,
                qty_decimals: 8
            }
        );
        // The subscriptions the hub always sent for Bitcoin.
        assert_eq!(
            BTC.coinbase_subscribe()[0],
            r#"{"type":"subscribe","product_ids":["BTC-USD"],"channel":"level2"}"#
        );
        assert_eq!(
            BTC.kraken_subscribe()[0],
            r#"{"method":"subscribe","params":{"channel":"book","symbol":["BTC/USD"],"depth":100,"snapshot":true},"req_id":1}"#
        );
        assert_eq!(
            BTC.binance_url(),
            "wss://stream.binance.us:9443/stream?streams=btcusdt@depth@100ms/btcusdt@trade"
        );
        assert_eq!(
            BTC.binance_snapshot_url(),
            "https://api.binance.us/api/v3/depth?symbol=BTCUSDT&limit=1000"
        );
    }

    #[test]
    fn coins_are_found_by_symbol_or_ticker() {
        assert_eq!(coin("ethusd"), Some(ETH));
        assert_eq!(coin("SOL"), Some(SOL));
        assert_eq!(coin("XAUUSD"), None);
        assert_eq!(coin("DOGE"), None);
    }

    #[test]
    fn each_coin_bins_near_a_hundred_thousandth_of_its_price() {
        // Rough prices, Dec 2026, in each coin's own price units.
        for (c, price) in [
            (BTC, 9_000_000i64),
            (ETH, 300_000),
            (SOL, 15_000),
            (XRP, 200_000),
        ] {
            let cfg = c.three_venues(c.sym);
            let rows = price / cfg.footprint_tick;
            // SOL cannot go finer than its cent tick.
            assert!(
                (10_000..=200_000).contains(&rows),
                "{}: {rows} rows across the price",
                c.sym
            );
            // A large lot is worth roughly the same dollars as two bitcoin.
            let usd = cfg.detect.large_lot_qty as f64 / 1e8 * price as f64
                / 10f64.powi(c.price_decimals as i32);
            assert!(
                (60_000.0..=400_000.0).contains(&usd),
                "{}: large lot ${usd:.0}",
                c.sym
            );
            // A lot is a few dollars.
            let lot_usd = c.lot as f64 / 1e8 * price as f64 / 10f64.powi(c.price_decimals as i32);
            assert!(
                (0.5..=20.0).contains(&lot_usd),
                "{}: lot ${lot_usd:.2}",
                c.sym
            );
        }
    }
}
