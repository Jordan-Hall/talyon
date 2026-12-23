//! Public prices, for charts while no account is connected. Read only: nothing
//! here can place, change or close an order.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::http::{self, To};
use crate::core::json::seg;
use crate::core::markets::{now_ms, parse_bars, parse_quotes, parse_tick, Bar, Quote};

const KEEP: Duration = Duration::from_secs(30);

pub struct Feed {
    base: String,
    live: AtomicBool,
    stop: AtomicBool,
    quotes: Mutex<BTreeMap<String, Quote>>,
    bars: Mutex<HashMap<String, (Instant, Vec<Bar>)>>,
}

impl Feed {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.into(),
            live: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            quotes: Mutex::default(),
            bars: Mutex::default(),
        }
    }

    pub fn live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// The market's price now, or None: an old one is not its price now.
    pub fn quote(&self, symbol: &str) -> Option<Quote> {
        self.quotes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(symbol)
            .filter(|q| q.is_live(now_ms()))
            .cloned()
    }

    pub fn symbols(&self) -> Vec<String> {
        self.quotes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    pub fn bars(&self, symbol: &str, tf: &str, count: i64) -> Result<Vec<Bar>, String> {
        let key = format!("{symbol}:{tf}:{count}");
        if let Some((at, bars)) = self
            .bars
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            if at.elapsed() < KEEP {
                return Ok(bars.clone());
            }
        }
        let url = format!(
            "{}/v1/public/market/bars?symbol={}&tf={}&count={}",
            self.base,
            seg(symbol),
            seg(tf),
            count.clamp(1, 500)
        );
        let a = http::ask(To::Web, "GET", &url, None, None)
            .map_err(|_| "The prices could not be reached. Check your connection.".to_string())?;
        if !a.ok() {
            return Err(if a.status == 404 {
                "There are no public prices for this market.".into()
            } else {
                "The prices could not be read just now.".into()
            });
        }
        let bars = parse_bars(&a.body);
        self.bars
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, (Instant::now(), bars.clone()));
        Ok(bars)
    }

    /// Follows the one stream of prices, and starts it again when it is lost.
    pub fn start(
        self: &Arc<Self>,
        price: impl Fn(Quote) + Send + 'static,
        state: impl Fn(bool) + Send + 'static,
    ) {
        let me = self.clone();
        std::thread::spawn(move || {
            let mut wait = 3;
            while !me.stop.load(Ordering::Relaxed) {
                let _ = http::follow(
                    &format!("{}/v1/public/market/ticks", me.base),
                    None,
                    false,
                    |name, data| {
                        let got = match name {
                            "snapshot" => parse_quotes(data),
                            "tick" => parse_tick(data).into_iter().collect(),
                            _ => vec![],
                        };
                        if !got.is_empty() {
                            wait = 3;
                            if !me.live.swap(true, Ordering::Relaxed) {
                                state(true);
                            }
                        }
                        for q in got {
                            me.quotes
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .insert(q.symbol.clone(), q.clone());
                            price(q);
                        }
                        !me.stop.load(Ordering::Relaxed)
                    },
                );
                if me.live.swap(false, Ordering::Relaxed) {
                    state(false);
                }
                for _ in 0..wait * 5 {
                    if me.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                wait = (wait * 2).min(30);
            }
        });
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
