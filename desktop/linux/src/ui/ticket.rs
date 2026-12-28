//! A new order with every choice on one page. It is always looked at once more
//! before it is sent, unless 1-click is on.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::RefCell;
use std::rc::Rc;

use super::accounts::app_desk;
use super::app::{app, watch};
use super::kit::*;
use super::orders;
use crate::core::markets::{friendly, now_ms, plain as plain_symbol, with_symbol, Quote};
use crate::core::money::{self, plain};
use crate::core::order_draft::{at_digits, broker_lots, sized, Draft, Kind, SizeBy, Spec};
use crate::core::orders::{Held, State};
use crate::core::price_axis::format_price;
use crate::service::desk::{place, Trading};

const KINDS: [(&str, &str); 4] = [
    ("market", "Now, at the market"),
    ("limit", "At a better price (limit)"),
    ("stop", "Once the price gets there (stop)"),
    ("stop_limit", "Stop, then limit"),
];

/// An idea to start the ticket from. All of it can be changed, and nothing is
/// sent until the member sends it.
#[derive(Clone, Default)]
pub struct Idea {
    pub market: String,
    pub buy: bool,
    pub stop: f64,
    pub target: f64,
    pub risk_percent: f64,
}

thread_local! {
    static FROM: RefCell<Option<Idea>> = const { RefCell::new(None) };
}

pub fn start_from(i: Idea) {
    FROM.with(|f| f.replace(Some(i)));
    app().go("/trade/new");
}

struct T {
    symbol: String,
    kind: Kind,
    buy: bool,
    by: SizeBy,
    size: f64,
    price: f64,
    limit: f64,
    sl: f64,
    tp: f64,
    /// Typed as pips away from the entry rather than as prices.
    pips: bool,
    /// Days from now it ends, and the hour; None has no end.
    ends: Option<i64>,
    sending: bool,
}

pub fn page(what: &str) -> gtk::Widget {
    let idea = FROM.with(|f| f.take());
    let first = app().state.borrow().panes[0].symbol.clone();
    let mut t = T {
        symbol: if what.is_empty() {
            first
        } else {
            what.to_string()
        },
        kind: Kind::Market,
        buy: true,
        by: SizeBy::Lots,
        size: 0.0,
        price: 0.0,
        limit: 0.0,
        sl: 0.0,
        tp: 0.0,
        pips: false,
        ends: None,
        sending: false,
    };
    if let Some(i) = idea {
        // To a price the market has.
        let digits = app()
            .desk
            .now()
            .and_then(|on| on.state.specs.get(&i.market).map(|s| s.digits));
        let fit = |p: f64| digits.map_or(p, |d| format_price(p, d).parse().unwrap_or(p));
        (t.sl, t.tp) = (fit(i.stop), fit(i.target));
        (t.symbol, t.buy) = (i.market, i.buy);
        if i.risk_percent > 0.0 {
            (t.by, t.size) = (SizeBy::Percent, i.risk_percent);
        }
    }
    let t = Rc::new(RefCell::new(t));
    let body = with_account("An order goes to the account in use.", move |_| {
        let host = column(14);
        draw(&host, &t);
        host.upcast()
    });
    super::kit::page(&[
        &wrapped(&[&go_button("Back to trades", "/trade")]),
        &orders::waiting_card(),
        &body,
    ])
}

fn pip(spec: &Spec) -> f64 {
    let s = plain_symbol(&spec.symbol);
    if spec.digits == 3 || spec.digits == 5 {
        spec.point * 10.0
    } else if s.starts_with("XAU") {
        0.1
    } else {
        spec.point.max(10f64.powi(-(spec.digits as i32)))
    }
}

fn quote(on: &Trading, symbol: &str) -> Option<Quote> {
    on.state
        .quotes
        .get(symbol)
        .filter(|q| q.bid > 0.0 && q.ask > 0.0)
        .cloned()
}

/// The order as it stands, and why it cannot be sent.
fn read(on: &Trading, t: &T) -> (Option<Draft>, Option<String>) {
    let Some(spec) = on.state.specs.get(&t.symbol) else {
        return (
            None,
            Some("Waiting for the account’s terms for this market.".into()),
        );
    };
    let q = quote(on, &t.symbol).unwrap_or_else(|| Quote::new(&t.symbol, 0.0, 0.0));
    let entry = if t.kind == Kind::Market {
        if t.buy {
            q.ask
        } else {
            q.bid
        }
    } else {
        t.price
    };
    let way = if t.buy { 1.0 } else { -1.0 };
    let level = |v: f64, away: f64| {
        if t.pips && v > 0.0 && entry > 0.0 {
            at_digits(entry + way * away * v * pip(spec), spec.digits)
        } else {
            v
        }
    };
    let (sl, tp) = (level(t.sl, -1.0), level(t.tp, 1.0));
    let (lots, wrong) = match t.by {
        SizeBy::Lots => (t.size, None),
        by => match sized(by, t.size, on.state.equity, entry, sl, Some(spec)) {
            Ok((lots, _)) => (lots, None),
            Err(e) => (0.0, Some(e)),
        },
    };
    let d = Draft {
        symbol: t.symbol.clone(),
        buy: t.buy,
        kind: t.kind,
        entry: if t.kind == Kind::Market { 0.0 } else { t.price },
        sl,
        tp,
        lots,
        limit_price: if t.kind == Kind::StopLimit {
            t.limit
        } else {
            0.0
        },
        expiry: t.ends.filter(|_| t.kind != Kind::Market).unwrap_or(0),
    };
    let why = if on.account.view_only() {
        Some("This account is view only. It cannot trade.".into())
    } else if app().desk.waiting().is_some() {
        Some("An earlier request has had no answer. Check it first.".into())
    } else if !on.state.transport_up {
        Some("Reconnecting to the account. Nothing can be sent until it is back.".into())
    } else if !on.state.armed {
        Some(
            if on.account.paper() {
                "Trading is paused on this paper account."
            } else {
                "This account is not armed, so nothing can be sent."
            }
            .into(),
        )
    } else if d.expiry > 0 && d.expiry < now_ms() / 1000 + 60 {
        Some("The end must be later than now.".into())
    } else {
        wrong.or_else(|| d.problem(&q, spec, app().desk.stop_rule(&t.symbol).as_deref()))
    };
    (Some(d), why)
}

/// One quiet line when the stop may not hold. It only tells: the order works the same without it. Asked again when the
/// market or the stop changes, not with every price.
fn look_at_stop(on: &Trading, symbol: &str, distance: f64, line: &gtk::Label, asked: &Rc<RefCell<String>>) {
    let wanted = format!("{}|{symbol}|{}", on.account.id, crate::core::price_range::about(distance));
    if *asked.borrow() == wanted {
        return;
    }
    asked.replace(wanted.clone());
    let (d, on, path) = (app_desk(), on.clone(), crate::core::price_range::stop_path(symbol, distance, read_clock()));
    let (line, asked) = (line.downgrade(), asked.clone());
    work(
        move || d.0.core(&on, "GET", &path, None).unwrap_or_default(),
        move |v| {
            let Some(line) = line.upgrade().filter(|_| *asked.borrow() == wanted) else { return };
            let view = app().state.borrow().panes[0].view.clone();
            let said = crate::core::price_range::first_warning(&v, &view);
            line.set_visible(!said.is_empty());
            line.set_text(&if said.is_empty() { said } else { format!("▲ {said}") });
        },
    );
}

fn sums(on: &Trading, d: &Draft) -> String {
    let Some(spec) = on.state.specs.get(&d.symbol) else {
        return String::new();
    };
    let q = quote(on, &d.symbol).unwrap_or_else(|| Quote::new(&d.symbol, 0.0, 0.0));
    let entry = d.entry_at(&q);
    let p = |v: f64| format_price(v, spec.digits);
    let mut words = vec![if entry > 0.0 {
        format!("Entry {}.", p(entry))
    } else if d.kind == Kind::Market {
        "Waiting for a live price.".into()
    } else {
        "No entry price yet.".into()
    }];
    if d.lots > 0.0 {
        words.push(format!("{} lots.", plain(d.lots)));
    }
    if d.sl > 0.0 {
        words.push(format!(
            "Stop {}{}.",
            p(d.sl),
            d.money_at(d.sl, &q, spec)
                .map_or(String::new(), |m| format!(
                    ": {}",
                    money::words(m, &on.state.currency)
                ))
        ));
    } else if d.sl == 0.0 {
        words.push("No stop, so there is no set limit on the loss.".into());
    }
    if d.tp > 0.0 {
        words.push(format!(
            "Target {}{}.",
            p(d.tp),
            d.money_at(d.tp, &q, spec)
                .map_or(String::new(), |m| format!(
                    ": {}",
                    money::words(m, &on.state.currency)
                ))
        ));
    }
    if d.sl > 0.0 && d.tp > 0.0 && entry > 0.0 && (entry - d.sl).abs() > 0.0 {
        words.push(format!(
            "Reward to risk {:.2} to 1.",
            (d.tp - entry).abs() / (entry - d.sl).abs()
        ));
    }
    words.join(" ")
}

fn draw(host: &gtk::Box, t: &Rc<RefCell<T>>) {
    clear(host);
    let Some(on) = app().desk.now() else { return };
    if on.state.specs.is_empty() {
        host.append(&live(
            || {
                app()
                    .desk
                    .now()
                    .map_or(0, |o| o.state.specs.len())
                    .to_string()
            },
            {
                let (h, t) = (host.downgrade(), t.clone());
                let seen = std::cell::Cell::new(false);
                move || {
                    // The terms arrived: the form can be made.
                    if app().desk.now().is_some_and(|o| !o.state.specs.is_empty())
                        && !seen.replace(true)
                    {
                        let (h, t) = (h.clone(), t.clone());
                        glib::idle_add_local_once(move || {
                            if let Some(h) = h.upgrade() {
                                draw(&h, &t);
                            }
                        });
                    }
                    quiet("Waiting for the account’s terms for its markets…").upcast()
                }
            },
        ));
        return;
    }
    {
        let mut t = t.borrow_mut();
        if !on.state.specs.contains_key(&t.symbol) {
            t.symbol = on
                .state
                .broker_symbol(&t.symbol)
                .or_else(|| on.state.specs.keys().next().cloned())
                .unwrap_or_default();
        }
        if t.size <= 0.0 && t.by == SizeBy::Lots {
            let kept = app()
                .state
                .borrow()
                .lots
                .get(&plain_symbol(&t.symbol))
                .copied();
            t.size = kept.unwrap_or_else(|| on.state.specs.get(&t.symbol).map_or(0.01, |s| s.volume_min));
        }
    }
    let Some(spec) = on.state.specs.get(&t.borrow().symbol).cloned() else {
        return;
    };
    let step = 10f64.powi(-(spec.digits as i32));
    let again = {
        let (h, t) = (host.downgrade(), t.clone());
        Rc::new(move |f: &dyn Fn(&mut T)| {
            f(&mut t.borrow_mut());
            let (h, t) = (h.clone(), t.clone());
            // After the press has been dealt with: the button pressed is taken away.
            glib::idle_add_local_once(move || {
                if let Some(h) = h.upgrade() {
                    draw(&h, &t);
                }
            });
        })
    };
    let refresh: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let field = |label: &str, v: f64, step: f64, hint: &str, set: fn(&mut T, f64)| {
        let f = Figure::new(label, v, step, hint);
        let (t, r) = (t.clone(), refresh.clone());
        f.changed(move |v| {
            set(&mut t.borrow_mut(), v);
            let f = r.borrow().clone();
            if let Some(f) = f {
                f();
            }
        });
        f
    };
    let now = t.borrow();
    let c = card(&[&quiet(&format!("For {}.", place(&on.account)))]);

    let g = group("", "");
    let markets: Vec<(String, String)> = on
        .state
        .specs
        .keys()
        .map(|k| (k.clone(), with_symbol(&plain_symbol(k))))
        .collect();
    let market = Choice::new("Market", &markets, &now.symbol);
    let a = again.clone();
    market.changed(move |k| {
        let k = k.to_string();
        a(&move |t| {
            t.symbol = k.clone();
            (t.price, t.limit, t.sl, t.tp) = (0.0, 0.0, 0.0, 0.0);
        });
    });
    let kind = Choice::new("When", &KINDS, now.kind.code());
    let a = again.clone();
    kind.changed(move |k| {
        let kind = [Kind::Market, Kind::Limit, Kind::Stop, Kind::StopLimit]
            .into_iter()
            .find(|x| x.code() == k)
            .unwrap_or(Kind::Market);
        a(&move |t| t.kind = kind);
    });
    g.add(&market.row);
    g.add(&kind.row);
    c.append(&g);

    let side = |buy: bool| {
        let price = quiet("—");
        price.set_wrap(false);
        price.set_xalign(0.5);
        let on = now.buy == buy;
        let label = gtk::Label::new(Some(&format!(
            "{}{}",
            if on { "✓ " } else { "" },
            if buy { "▲ Buy at" } else { "▼ Sell at" }
        )));
        let b = gtk::Button::builder()
            .child(&stack(2, &[&label, &price]))
            .width_request(150)
            .build();
        if on {
            b.add_css_class("chosen");
        }
        let a = again.clone();
        b.connect_clicked(move |_| a(&move |t| t.buy = buy));
        (b, price)
    };
    let ((sell, bid), (buy, ask_price)) = (side(false), side(true));
    let spread = quiet("");
    c.append(&wrapped(&[&sell, &buy, &spread]));

    if now.kind != Kind::Market {
        let prices = wrapped(&[&field(
            if now.kind == Kind::StopLimit {
                "Price that sets it off"
            } else {
                "Price"
            },
            now.price,
            step,
            "",
            |t, v| t.price = v,
        )
        .row]);
        if now.kind == Kind::StopLimit {
            prices.append(&field("Limit price", now.limit, step, "", |t, v| t.limit = v).row);
        }
        c.append(&prices);
        c.append(&ends(now.ends, again.clone()));
    }

    let by = |b: SizeBy| match b {
        SizeBy::Lots => "lots",
        SizeBy::Cash => "cash",
        SizeBy::Percent => "percent",
    };
    c.append(&strong("Size by"));
    let (a, least) = (again.clone(), spec.volume_min);
    c.append(&chips(
        &[
            ("lots", "Lots"),
            ("cash", "Cash at risk"),
            ("percent", "Percent of equity"),
        ],
        by(now.by),
        move |k| {
            let (by, size) = match k {
                "cash" => (SizeBy::Cash, 0.0),
                "percent" => (SizeBy::Percent, 1.0),
                _ => (SizeBy::Lots, least),
            };
            a(&move |t| (t.by, t.size) = (by, size));
        },
    ));
    let (label, by_step, quick): (String, f64, &[f64]) = match now.by {
        SizeBy::Lots => (
            "Lots".into(),
            spec.volume_step,
            &[0.01, 0.05, 0.1, 0.25, 0.5, 1.0],
        ),
        SizeBy::Cash => (format!("Cash at risk ({})", on.state.currency), 10.0, &[]),
        SizeBy::Percent => (
            "Percent of equity at risk".into(),
            0.25,
            &[0.25, 0.5, 1.0, 2.0],
        ),
    };
    let size = field(&label, now.size, by_step, "", |t, v| t.size = v);
    let sizes = wrapped(&[&size.row]);
    for v in quick
        .iter()
        .copied()
        .filter(|v| now.by != SizeBy::Lots || (broker_lots(*v, &spec) - v).abs() < 1e-9)
    {
        let e = size.entry.clone();
        let b = button(
            &if now.by == SizeBy::Percent {
                format!("{}%", plain(v))
            } else {
                plain(v)
            },
            move || e.set_text(&plain(v)),
        );
        b.set_valign(gtk::Align::End);
        sizes.append(&b);
    }
    c.append(&sizes);

    let (n, s) = if now.pips {
        ("pips away", 1.0)
    } else {
        ("optional", step)
    };
    let stop = field(&format!("Stop ({n})"), now.sl, s, "None", |t, v| t.sl = v);
    let target = field(&format!("Target ({n})"), now.tp, s, "None", |t, v| t.tp = v);
    c.append(&wrapped(&[&stop.row, &target.row]));
    let a = again.clone();
    c.append(&chips(
        &[("price", "As prices"), ("pips", "In pips from the entry")],
        if now.pips { "pips" } else { "price" },
        move |k| {
            let pips = k == "pips";
            a(&move |t| (t.pips, t.sl, t.tp) = (pips, 0.0, 0.0));
        },
    ));

    let (words, wrong) = (text(""), text(""));
    wrong.add_css_class("problem");
    let warning = super::kit::quiet("");
    warning.set_visible(false);
    let one = orders::one_click(&on.account.id);
    let kind_words = if now.kind == Kind::Market {
        String::new()
    } else {
        format!(" {}", now.kind.words())
    };
    let send = gtk::Button::with_label(&if one {
        format!(
            "{}{kind_words}",
            if now.buy {
                "▲ Place buy"
            } else {
                "▼ Place sell"
            }
        )
    } else {
        "Review the order".into()
    });
    send.add_css_class("suggested-action");
    let t2 = t.clone();
    send.connect_clicked(move |b| review(b, &t2, one));
    c.append(&words);
    c.append(&warning);
    c.append(&wrong);
    c.append(&wrapped(&[&send]));
    drop(now);

    let show: Rc<dyn Fn()> = {
        let (t, words, wrong, send) = (t.clone(), words.clone(), wrong.clone(), send.downgrade());
        let (warning, asked) = (warning.clone(), Rc::new(RefCell::new(String::new())));
        Rc::new(move || {
            let (Some(on), Some(send)) = (app().desk.now(), send.upgrade()) else {
                return;
            };
            let t = t.borrow();
            let q = quote(&on, &t.symbol);
            let digits = on.state.specs.get(&t.symbol).map_or(2, |s| s.digits);
            let p = |v: Option<f64>| v.map_or("—".into(), |v| format_price(v, digits));
            bid.set_text(&p(q.as_ref().map(|q| q.bid)));
            ask_price.set_text(&p(q.as_ref().map(|q| q.ask)));
            spread.set_text(&q.as_ref().map_or(String::new(), |q| {
                format!(
                    "Spread {}",
                    crate::core::markets::spread(&t.symbol, q, digits)
                )
            }));
            let (d, why) = read(&on, &t);
            if let Some(d) = d.as_ref() {
                let entry = q.as_ref().map_or(0.0, |q| d.entry_at(q));
                if entry > 0.0 {
                    look_at_stop(&on, &d.symbol, if d.sl > 0.0 { (entry - d.sl).abs() } else { 0.0 }, &warning, &asked);
                }
            }
            words.set_text(&d.map_or(String::new(), |d| sums(&on, &d)));
            // A price box nobody has typed in yet is not a mistake.
            let yet = t.kind != Kind::Market
                && (t.price == 0.0 || t.kind == Kind::StopLimit && t.limit == 0.0)
                && on.state.armed;
            wrong.set_text(&why.as_ref().map_or(String::new(), |w| {
                if yet {
                    "Enter the price to go on.".into()
                } else {
                    format!("▲ {w}")
                }
            }));
            wrong.set_visible(why.is_some());
            send.set_sensitive(why.is_none() && !t.sending);
        })
    };
    refresh.replace(Some(show.clone()));
    watch(&words, move |_, _| show());
    host.append(&c);
}

/// When a waiting order ends, if it does.
fn ends(now: Option<i64>, again: Rc<impl Fn(&dyn Fn(&mut T)) + 'static>) -> gtk::Box {
    let b = column(8);
    let on = Toggle::new(
        "Ends by itself",
        "It is cancelled at this time if it has not filled.",
        now.is_some(),
    );
    let g = group("", "");
    g.add(&on.row);
    b.append(&g);
    let a = again.clone();
    on.changed(move |on| {
        // The end of today, or of tomorrow when that is close.
        let t = glib::DateTime::now_local().ok().and_then(|n| {
            let n = if n.hour() >= 21 {
                n.add_days(1).ok()?
            } else {
                n
            };
            glib::DateTime::from_local(n.year(), n.month(), n.day_of_month(), 22, 0, 0.0).ok()
        });
        let at = t.map(|t| t.to_unix());
        a(&move |t| t.ends = if on { at } else { None });
    });
    let Some(at) = now else { return b };
    let pick = gtk::Calendar::new();
    let (hour, minute) = (
        gtk::SpinButton::with_range(0.0, 23.0, 1.0),
        gtk::SpinButton::with_range(0.0, 59.0, 5.0),
    );
    if let Ok(d) = glib::DateTime::from_unix_local(at) {
        pick.select_day(&d);
        hour.set_value(f64::from(d.hour()));
        minute.set_value(f64::from(d.minute()));
    }
    hour.update_property(&[gtk::accessible::Property::Label("Hour")]);
    minute.update_property(&[gtk::accessible::Property::Label("Minute")]);
    let set = {
        let (pick, hour, minute) = (pick.clone(), hour.clone(), minute.clone());
        Rc::new(move || {
            let d = pick.date();
            let at = glib::DateTime::from_local(
                d.year(),
                d.month(),
                d.day_of_month(),
                hour.value_as_int(),
                minute.value_as_int(),
                0.0,
            )
            .ok()
            .map(|d| d.to_unix());
            again(&move |t| t.ends = at.or(t.ends));
        })
    };
    let s = set.clone();
    pick.connect_day_selected(move |_| s());
    for w in [&hour, &minute] {
        let s = set.clone();
        w.connect_value_changed(move |_| s());
    }
    b.append(&line(&[&quiet("At"), &hour, &quiet(":"), &minute]));
    b.append(&pick);
    b
}

fn review(b: &gtk::Button, t: &Rc<RefCell<T>>, one: bool) {
    let Some(on) = app().desk.now() else { return };
    let (d, why) = read(&on, &t.borrow());
    let (Some(d), None) = (d, why) else { return };
    let digits = on.state.specs.get(&d.symbol).map_or(2, |s| s.digits);
    let p = |v: f64| format_price(v, digits);
    let market = friendly(&plain_symbol(&d.symbol));
    let about = format!(
        "{}, {} lots, {market}, on {}",
        d.words(),
        plain(d.lots),
        place(&on.account)
    );
    let body = format!(
        "{} {} lots of {market}{}{}.\n{}, {}{}.\n\n{}\n\n{}",
        d.words(),
        plain(d.lots),
        if d.kind == Kind::Market {
            String::new()
        } else {
            format!(" at {}", p(d.entry))
        },
        if d.limit_price > 0.0 {
            format!(", then a limit at {}", p(d.limit_price))
        } else {
            String::new()
        },
        if d.sl > 0.0 {
            format!("Stop {}", p(d.sl))
        } else {
            "No stop".into()
        },
        if d.tp > 0.0 {
            format!("target {}", p(d.tp))
        } else {
            "no target".into()
        },
        if d.expiry > 0 {
            format!(", ends {}", when(d.expiry))
        } else {
            String::new()
        },
        sums(&on, &d),
        if on.account.real_money() {
            format!("▲ Real money, on {}.", on.account.name)
        } else {
            format!("On {}.", place(&on.account))
        }
    );
    let (t, b, id) = (t.clone(), b.clone(), on.account.id.clone());
    let yes = format!(
        "{} {} lots",
        if d.buy { "▲ Buy" } else { "▼ Sell" },
        plain(d.lots)
    );
    let shown = (d.symbol.clone(), d.buy, d.kind, plain(d.lots));
    let send = move || {
        // The price moved on while it was being read: it is checked once more as it leaves.
        let Some(on) = app().desk.now().filter(|n| n.account.id == id) else {
            return problem("The account in use changed. Nothing was sent.");
        };
        let (d, why) = read(&on, &t.borrow());
        let Some(d) = d.filter(|d| (d.symbol.clone(), d.buy, d.kind, plain(d.lots)) == shown) else {
            return problem("The order changed while it was being read. Nothing was sent.");
        };
        if let Some(w) = why {
            return problem(&w);
        }
        t.borrow_mut().sending = true;
        b.set_sensitive(false);
        let held = Held::order(&on.account.id, &d, &about);
        let (desk, t, b, about) = (app_desk(), t.clone(), b.clone(), about.clone());
        work(
            move || desk.0.send(&on, &held),
            move |o| {
                t.borrow_mut().sending = false;
                b.set_sensitive(true);
                if o.state == State::Placed {
                    tell(&format!("{} {about}.", o.words));
                    return app().go("/trade");
                }
                orders::told(&o);
            },
        );
    };
    let (asked, market, lots) = (on.clone(), d.symbol.clone(), d.lots);
    let send = Rc::new(send);
    let go = move || {
        let send = send.clone();
        orders::size_agreed(&asked, &market, lots, one, move || send())
    };
    if one {
        go()
    } else {
        ask("Send this order?", &body, &yes, false, go)
    }
}
