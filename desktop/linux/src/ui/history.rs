//! What closed on the account in use: what it adds up to, each trade to play
//! again, and every deal behind them.

use gtk::prelude::*;
use gtk4 as gtk;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::app;
use super::kit::*;
use super::orders::digits;
use super::replay;
use super::settings::save_file;
use crate::core::clock;
use crate::core::history::{csv, day_number, Filter, Sums, PERIODS, SOURCES};
use crate::core::json::{int, num, rows, text as json_text};
use crate::core::markets::{friendly, now_ms, plain as plain_symbol};
use crate::core::money::{self, plain};
use crate::core::price_axis::format_price;
use crate::core::replay::Review;
use crate::core::trade_book::{closed, Closed};
use crate::service::desk::Trading;

/// Kept while the app runs, so coming back from a replay finds the same list.
struct Kept {
    period: String,
    from: String,
    to: String,
    filter: Filter,
    account: String,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept { period: "30".into(), from: String::new(), to: String::new(), filter: Filter::default(), account: String::new() });
}

fn kept<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
    KEPT.with(|k| f(&mut k.borrow_mut()))
}

fn market(symbol: &str) -> String {
    friendly(&plain_symbol(symbol))
}

fn day_text(seconds: i64) -> String {
    clock::iso(local(seconds))[..10].to_string()
}

/// Midnight of a day here, in seconds since 1970.
fn midnight(day: i64) -> i64 {
    let guess = day * 86_400;
    guess - (local(guess) - guess)
}

/// From, to, and the period in words.
fn span() -> (i64, i64, String) {
    let now = now_ms() / 1000;
    kept(|k| {
        let over = PERIODS
            .iter()
            .find(|p| p.0 == k.period)
            .map_or("", |p| p.2)
            .to_string();
        // An account's clock can be ahead of this computer's, so the end is a day on.
        match k.period.as_str() {
            "today" => (midnight(local(now).div_euclid(86_400)), now + 86_400, over),
            "dates" => {
                let (a, b) = (
                    day_number(&k.from).unwrap_or(0),
                    day_number(&k.to).unwrap_or(0),
                );
                let (a, b) = (a.min(b), a.max(b));
                (
                    midnight(a),
                    midnight(b + 1) - 1,
                    format!(
                        "from {} to {}",
                        clock::day(a * 86_400),
                        clock::day(b * 86_400)
                    ),
                )
            }
            days => (
                now - days.parse::<i64>().unwrap_or(30) * 86_400,
                now + 86_400,
                over,
            ),
        }
    })
}

pub fn page() -> gtk::Widget {
    let now = now_ms() / 1000;
    kept(|k| {
        if k.from.is_empty() {
            (k.from, k.to) = (day_text(now - 30 * 86_400), day_text(now));
        }
    });
    let body = with_account("Closed trades come from an account.", |on| {
        kept(|k| {
            if k.account != on.account.id {
                (k.account, k.filter) = (on.account.id.clone(), Filter::default());
            }
        });
        redrawn(whole).upcast()
    });
    super::kit::page(&[&body])
}

fn whole(again: &Again) -> gtk::Widget {
    let period = kept(|k| k.period.clone());
    let all = column(14);
    let a = again.clone();
    all.append(&chips(&PERIODS.map(|p| (p.0, p.1)), &period, move |p| {
        kept(|k| k.period = p.into());
        a.draw();
    }));
    if period == "dates" {
        all.append(&dates(again));
    }
    // Read again when a trade opens or closes: the list may have a new one.
    all.append(&live(
        || {
            app().desk.now().map_or_else(String::new, |on| {
                format!(
                    "{:?}",
                    on.state
                        .positions
                        .iter()
                        .map(|p| (p.ticket, plain(p.volume)))
                        .collect::<std::collections::BTreeSet<_>>()
                )
            })
        },
        || {
            let Some(on) = app().desk.now() else {
                return column(0).upcast();
            };
            // Worked out here: what is kept belongs to this thread.
            let (d, from, (since, to, over)) = (app_desk(), on.clone(), span());
            loaded(
                "your closed trades",
                move || {
                    // A trade belongs to the period it closed in; its opening may be older.
                    let v = d.0.core(
                        &from,
                        "GET",
                        &format!("/deals?from={}&to={to}", (since - 30 * 86_400).max(0)),
                        None,
                    )?;
                    Ok(v)
                },
                move |v, _| show(&on, &v, since, &over),
            )
        },
    ));
    all.upcast()
}

fn dates(again: &Again) -> gtk::Box {
    let (from, to) = kept(|k| (k.from.clone(), k.to.clone()));
    let ((a, from), (b, to)) = (
        field("From, as year-month-day", &from, "2026-12-01", 12),
        field("To", &to, "2026-12-31", 12),
    );
    let again = again.clone();
    let go = primary("Show these dates", move || {
        let (f, t) = (from.text().trim().to_string(), to.text().trim().to_string());
        if day_number(&f).is_none() || day_number(&t).is_none() {
            return tell("Write each date as year-month-day, such as 2026-12-01.");
        }
        kept(|k| (k.from, k.to) = (f, t));
        again.draw();
    });
    go.set_valign(gtk::Align::End);
    line(&[&a, &b, &go])
}

fn show(on: &Trading, v: &Value, since: i64, over: &str) -> gtk::Widget {
    let trades: Rc<Vec<Closed>> = Rc::new(
        closed(v)
            .into_iter()
            .filter(|t| t.close_time >= since)
            .collect(),
    );
    let mut deals: Vec<Value> = rows(v)
        .into_iter()
        .filter(|d| int(d, "time") >= since)
        .cloned()
        .collect();
    deals.sort_by_key(|d| std::cmp::Reverse(int(d, "time")));
    kept(|k| {
        if !k.filter.market.is_empty() && !trades.iter().any(|t| t.symbol == k.filter.market) {
            k.filter.market.clear();
        }
    });
    let (o, over) = (on.clone(), over.to_string());
    let list = redrawn(move |again| {
        let all = column(14);
        let f = kept(|k| k.filter.clone());
        let shown = f.of(&trades);
        // The total is of what is listed, so the two never disagree.
        let s = Sums::of(&shown);
        let net = result(s.net, &o.state.currency);
        net.add_css_class("title-1");
        all.append(&stack(2, &[&net, &quiet(&s.words(&over))]));
        if !trades.is_empty() {
            all.append(&filters(&trades, &f, again));
        }
        if shown.is_empty() {
            all.append(&card(&[&quiet(if trades.is_empty() {
                "No trades closed in this period."
            } else {
                "No trades match. Clear the filter to see all of them."
            })]));
            return all.upcast();
        }
        all.append(&days(&o, shown.clone()));
        all.append(&sums(&s, &o.state.currency, shown));
        all.upcast()
    });
    let (o, n) = (on.clone(), deals.len());
    let booked = fold(&format!("Every deal from the broker ({n})"), move || {
        let o = o.clone();
        by_page(deals.clone(), 100, "Show older deals", move |d, list| {
            list.append(&deal(&o, d))
        })
        .upcast()
    });
    stack(14, &[&list, &booked]).upcast()
}

fn filters(trades: &[Closed], f: &Filter, again: &Again) -> gtk::Widget {
    let mut markets: Vec<(String, String)> = trades
        .iter()
        .map(|t| (t.symbol.clone(), market(&t.symbol)))
        .collect();
    markets.sort_by(|a, b| a.1.cmp(&b.1));
    markets.dedup();
    markets.insert(0, (String::new(), "All".into()));
    let set = |change: fn(&mut Filter, String)| {
        let again = again.clone();
        move |v: &str| {
            kept(|k| change(&mut k.filter, v.into()));
            again.draw();
        }
    };
    let sources: Vec<(&str, &str)> = std::iter::once(("", "Anything"))
        .chain(SOURCES.iter().map(|s| (*s, *s)))
        .collect();
    let a = again.clone();
    let clear = usable(
        named(
            button("Clear", move || {
                kept(|k| k.filter = Filter::default());
                a.draw();
            }),
            "Clear the filter",
        ),
        f.any(),
    );
    clear.set_valign(gtk::Align::End);
    wrapped(&[
        &pick("Market", &markets, &f.market, set(|f, v| f.market = v)),
        &pick(
            "Side",
            &[("", "Both"), ("buy", "▲ Buys"), ("sell", "▼ Sells")],
            &f.side,
            set(|f, v| f.side = v),
        ),
        &pick(
            "Result",
            &[("", "All"), ("won", "Won"), ("lost", "Lost")],
            &f.result,
            set(|f, v| f.result = v),
        ),
        &pick("Placed by", &sources, &f.from, set(|f, v| f.from = v)),
        &clear,
    ])
    .upcast()
}

fn days(on: &Trading, shown: Vec<Closed>) -> gtk::Box {
    let mut nets: std::collections::BTreeMap<i64, f64> = Default::default();
    for t in &shown {
        *nets
            .entry(local(t.close_time).div_euclid(86_400))
            .or_default() += t.net;
    }
    let (on, last) = (on.clone(), std::cell::Cell::new(i64::MIN));
    let c = card(&[]);
    c.append(&by_page(shown, 50, "Show older trades", move |t, list| {
        let day = local(t.close_time).div_euclid(86_400);
        if last.replace(day) != day {
            let words = clock::full(day * 86_400);
            let name = format!(
                "{} {}",
                words.trim_end_matches(" 00:00"),
                clock::date(day * 86_400).0
            );
            list.append(&row(
                &heading(&name),
                &[&result(nets[&day], &on.state.currency)],
            ));
        }
        list.append(&trade(&on, t));
    }));
    c
}

fn trade(on: &Trading, t: &Closed) -> gtk::Box {
    let d = digits(&on.state, &t.symbol, t.open);
    let name = format!(
        "{} {} {}",
        if t.buy { "▲ Buy" } else { "▼ Sell" },
        plain(t.volume),
        market(&t.symbol)
    );
    let by = if t.comment.is_empty() {
        String::new()
    } else {
        format!(". {}", t.comment)
    };
    let about = format!(
        "{}, {} to {}, open for {}{by}",
        clock::hm(local(t.close_time)),
        format_price(t.open, d),
        format_price(t.close, d),
        clock::lasted(t.close_time - t.open_time)
    );
    let (o, deals) = (on.clone(), t.deals.clone());
    let play = named(
        button("▶ Replay", move || {
            if let Some(r) = Review::from_deals(&deals) {
                replay::open(r, Some(o.clone()));
            }
        }),
        &format!(
            "Replay {name}, {}, closed {}",
            money::words(t.net, &on.state.currency),
            when(t.close_time)
        ),
    );
    row(
        &two(&name, &about),
        &[&result(t.net, &on.state.currency), &play],
    )
}

fn sums(s: &Sums, currency: &str, shown: Vec<Closed>) -> gtk::Box {
    let n = shown.len();
    let save = button("Save as a file (CSV)…", move || {
        let all = shown.clone();
        save_file(
            &format!("trades-{}.csv", day_text(now_ms() / 1000)),
            move || Ok(csv(&all).into_bytes()),
        );
    });
    card(&[
        &heading("This period"),
        &figures(&[
            (
                "Won",
                format!("{} over {}", money::words(s.gained, currency), s.won),
            ),
            (
                "Lost",
                format!("{} over {}", money::words(-s.given, currency), s.lost),
            ),
            (
                "Average trade",
                money::words(s.net / s.count.max(1) as f64, currency),
            ),
            (
                "Won for each 1 lost",
                s.factor().map_or("—".into(), |f| format!("{f:.2}")),
            ),
        ]),
        &wrapped(&[&named(
            save,
            &format!("Save the {n} trades shown as a CSV file"),
        )]),
    ])
}

fn deal(on: &Trading, d: &Value) -> gtk::Box {
    let symbol = json_text(d, "symbol");
    let comment = json_text(d, "comment");
    let by = if comment.is_empty() {
        String::new()
    } else {
        format!(". {comment}")
    };
    let net = num(d, "profit") + num(d, "swap") + num(d, "commission");
    let (name, about) = if symbol.is_empty() {
        (
            "Money in or out".to_string(),
            format!("{}{by}", when(int(d, "time"))),
        )
    } else {
        let did = match json_text(d, "entry").as_str() {
            "in" => "opened",
            "inout" | "in_out" => "reversed",
            _ => "closed",
        };
        let price = num(d, "price");
        (
            format!(
                "{} {} {}, {did}",
                if json_text(d, "side") == "buy" {
                    "▲ Buy"
                } else {
                    "▼ Sell"
                },
                plain(num(d, "volume")),
                market(&symbol)
            ),
            format!(
                "{}, at {}{by}",
                when(int(d, "time")),
                format_price(price, digits(&on.state, &symbol, price))
            ),
        )
    };
    row(&two(&name, &about), &[&result(net, &on.state.currency)])
}
