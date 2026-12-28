//! Trading on one chart: the Buy and Sell bar, the lines of open trades,
//! waiting orders, alerts and an order being drawn, and the card that says
//! exactly what will be sent and where. Everything is tied to the account that
//! was in use when it was started: if another comes into use, it is put away
//! and nothing is sent.

use gtk::prelude::*;
use gtk::{gdk, glib, graphene};
use gtk4 as gtk;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::accounts::app_desk;
use super::app::app;
use super::chart::{Chart, Heard};
use super::kit::*;
use super::orders;
use crate::core::alerts;
use crate::core::engine_state::Trade;
use crate::core::json::text as json_text;
use crate::core::markets::{friendly, plain as plain_symbol, same_market, Quote};
use crate::core::money::{self, plain};
use crate::core::order_draft::{at_digits, money_at_level, size_problem, stepped, Draft, Kind, Line, Spec};
use crate::core::orders::{Held, State};
use crate::core::price_axis::format_price;
use crate::core::scene::{LineId, PriceLine, Tone};
use crate::service::desk::{place, Trading};

struct Change {
    on: Trading,
    t: Trade,
    op: Value,
    title: String,
    body: String,
    yes: String,
}

#[derive(Default)]
struct O {
    on: Option<Trading>,
    draft: Option<Draft>,
    refused: String,
    busy: bool,
    /// A line of a trade or order being dragged, or put down and waiting for a yes.
    moving: Option<(i64, Line, f64)>,
    change: Option<Change>,
    picked: Option<i64>,
    shape: String,
    fix: Option<fn()>,
    dragged: bool,
}

/// What one press can put right, and what it is called.
type Fix = Option<(&'static str, fn())>;

struct Bar {
    sell: gtk::Button,
    buy: gtk::Button,
    sell_price: gtk::Label,
    buy_price: gtk::Label,
    lots: gtk::Label,
    less: gtk::Button,
    more: gtk::Button,
    one: gtk::Button,
    why: gtk::Label,
    fix: gtk::Button,
}

struct Card {
    all: gtk::Box,
    title: gtk::Label,
    lots: Figure,
    price: Figure,
    stop: Figure,
    target: Figure,
    add_stop: gtk::Button,
    add_target: gtk::Button,
    stop_row: gtk::Box,
    target_row: gtk::Box,
    words: gtk::Label,
    problem: gtk::Label,
    cancel: gtk::Button,
    send: gtk::Button,
}

pub struct Orders {
    me: Weak<Self>,
    chart: Rc<Chart>,
    symbol: RefCell<String>,
    /// Trades are not placed in the past.
    past: Cell<bool>,
    /// The size the engine was last asked to look up.
    sized: RefCell<String>,
    pub bar: gtk::Box,
    pub host: gtk::Box,
    b: Bar,
    c: Card,
    s: RefCell<O>,
}

fn small() -> gtk::Label {
    let l = gtk::Label::new(None);
    l.add_css_class("caption");
    l
}

fn line_name(l: Line) -> &'static str {
    match l {
        Line::Entry => "price",
        Line::Stop => "stop",
        Line::Target => "target",
    }
}

/// "limit", from "▲ Buy limit".
fn without_mark(s: &str) -> String {
    s.chars().skip(2).collect::<String>().to_lowercase()
}

impl Orders {
    pub fn new(chart: &Rc<Chart>) -> Rc<Self> {
        let side = |word: &str, class: &str| {
            let (w, p) = (gtk::Label::new(Some(word)), small());
            let b = gtk::Button::builder()
                .child(&stack(0, &[&w, &p]))
                .width_request(104)
                .build();
            b.add_css_class(class);
            (b, p)
        };
        let (sell, sell_price) = side("▼ Sell", "sell");
        let (buy, buy_price) = side("▲ Buy", "buy");
        let lots = gtk::Label::builder().width_chars(6).build();
        let unit = small();
        unit.set_text("lots");
        let (less, more) = (gtk::Button::with_label("−"), gtk::Button::with_label("+"));
        let one = gtk::Button::new();
        one.add_css_class("flat");
        let why = quiet("");
        why.set_max_width_chars(44);
        why.set_width_chars(16);
        let fix = gtk::Button::new();
        let size = stack(0, &[&lots, &unit]);
        size.set_valign(gtk::Align::Center);
        let less = named(less, "Smaller size");
        let more = named(more, "Bigger size");
        for w in [&less, &more, &one, &fix] {
            w.set_valign(gtk::Align::Center);
        }
        let bar = super::columns::one_or_two_lines(
            &line(&[&sell, &less, &size, &more, &buy]),
            &line(&[&one, &why, &fix]),
        );
        bar.add_css_class("bar");

        let (lots_box, price, stop, target) = (
            Figure::new("Lots", 0.0, 0.01, ""),
            Figure::new("Price", 0.0, 0.01, ""),
            Figure::new("Stop", 0.0, 0.01, ""),
            Figure::new("Target", 0.0, 0.01, ""),
        );
        let (add_stop, add_target) = (
            gtk::Button::with_label("+ Stop"),
            gtk::Button::with_label("+ Target"),
        );
        let (no_stop, no_target) = (
            named(gtk::Button::with_label("×"), "Remove stop"),
            named(gtk::Button::with_label("×"), "Remove target"),
        );
        for w in [&add_stop, &add_target, &no_stop, &no_target] {
            w.set_valign(gtk::Align::End);
        }
        let (stop_row, target_row) = (
            line(&[&stop.row, &no_stop]),
            line(&[&target.row, &no_target]),
        );
        let title = heading("");
        let words = text("");
        let problem = text("");
        problem.add_css_class("problem");
        let cancel = gtk::Button::with_label("Cancel");
        let send = gtk::Button::new();
        send.add_css_class("suggested-action");
        let all = stack(
            8,
            &[
                &title,
                &wrapped(&[
                    &lots_box.row,
                    &price.row,
                    &add_stop,
                    &stop_row,
                    &add_target,
                    &target_row,
                ]),
                &words,
                &problem,
                &wrapped(&[&cancel, &send]),
            ],
        );
        all.add_css_class("chart-card");
        let host = column(0);
        host.set_halign(gtk::Align::Center);
        host.set_valign(gtk::Align::End);
        host.set_margin_start(12);
        host.set_margin_end(12);
        host.set_margin_top(12);
        host.set_margin_bottom(36);
        host.set_width_request(300);

        let me = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            chart: chart.clone(),
            symbol: RefCell::default(),
            past: Cell::new(false),
            sized: RefCell::new(String::new()),
            bar,
            host,
            b: Bar {
                sell,
                buy,
                sell_price,
                buy_price,
                lots,
                less,
                more,
                one,
                why,
                fix,
            },
            c: Card {
                all,
                title,
                lots: lots_box,
                price,
                stop,
                target,
                add_stop,
                add_target,
                stop_row,
                target_row,
                words,
                problem,
                cancel,
                send,
            },
            s: RefCell::default(),
        });
        me.listen(&no_stop, &no_target);
        me
    }

    fn listen(self: &Rc<Self>, no_stop: &gtk::Button, no_target: &gtk::Button) {
        let press = |b: &gtk::Button, f: fn(&Rc<Self>)| {
            let me = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(me) = me.upgrade() {
                    f(&me);
                }
            });
        };
        press(&self.b.sell, |m| m.start(false, None, false));
        press(&self.b.buy, |m| m.start(true, None, false));
        press(&self.b.less, |m| m.step(-1.0));
        press(&self.b.more, |m| m.step(1.0));
        press(&self.b.one, |m| {
            m.clear();
            let me = Rc::downgrade(m);
            orders::toggle_one_click(move || {
                if let Some(me) = me.upgrade() {
                    me.refresh();
                }
            });
        });
        press(&self.b.fix, |m| {
            let f = m.s.borrow().fix;
            if let Some(f) = f {
                f();
            }
        });
        press(&self.c.add_stop, |m| m.add_line(true));
        press(&self.c.add_target, |m| m.add_line(false));
        press(no_stop, |m| m.edit(|d| d.sl = 0.0));
        press(no_target, |m| m.edit(|d| d.tp = 0.0));
        press(&self.c.cancel, |m| {
            m.clear();
        });
        press(&self.c.send, |m| m.send(false));
        let typed = |f: &Figure, set: fn(&Rc<Self>, f64)| {
            let me = Rc::downgrade(self);
            f.changed(move |v| {
                if let Some(me) = me.upgrade() {
                    set(&me, v);
                }
            });
        };
        typed(&self.c.lots, |m, v| m.edit(|d| d.lots = v));
        typed(&self.c.stop, |m, v| m.edit(|d| d.sl = v));
        typed(&self.c.target, |m, v| m.edit(|d| d.tp = v));
        typed(&self.c.price, |m, v| {
            let known = m.quote().zip(m.spec());
            m.edit(|d| match known {
                Some((q, t)) if v > 0.0 => d.move_line(Line::Entry, v, t.digits, &q),
                _ => d.entry = v,
            });
        });
        self.drags(&self.b.sell, false);
        self.drags(&self.b.buy, true);
    }

    /// A side dragged off the bar: the order follows the pointer until it is let go.
    fn drags(self: &Rc<Self>, b: &gtk::Button, buy: bool) {
        let g = gtk::GestureDrag::new();
        g.set_button(gdk::BUTTON_PRIMARY);
        g.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (me, from) = (Rc::downgrade(self), b.downgrade());
        g.connect_drag_update(move |g, dx, dy| {
            let (Some(me), Some(b), Some((x, y))) = (me.upgrade(), from.upgrade(), g.start_point())
            else {
                return;
            };
            if !me.s.borrow().dragged && dx.abs() + dy.abs() < 12.0 {
                return;
            }
            // From here on it is a drag, and letting go is not a press.
            g.set_state(gtk::EventSequenceState::Claimed);
            me.s.borrow_mut().dragged = true;
            let at = b.compute_point(
                &me.chart.area,
                &graphene::Point::new((x + dx) as f32, (y + dy) as f32),
            );
            me.drag_to(
                buy,
                at.and_then(|p| me.chart.price_at(f64::from(p.x()), f64::from(p.y()))),
            );
        });
        let me = Rc::downgrade(self);
        g.connect_drag_end(move |_, _, _| {
            let Some(me) = me.upgrade() else { return };
            if std::mem::take(&mut me.s.borrow_mut().dragged) {
                let at = me.s.borrow().draft.as_ref().map(|d| d.entry);
                if let Some(price) = at {
                    me.start(buy, Some(price), false);
                }
            }
        });
        let me = Rc::downgrade(self);
        g.connect_cancel(move |_, _| {
            if let Some(me) = me.upgrade() {
                if std::mem::take(&mut me.s.borrow_mut().dragged) {
                    me.clear();
                }
            }
        });
        b.add_controller(g);
    }

    // ---- what it knows ------------------------------------------------------

    pub fn set_market(&self, symbol: &str) {
        if *self.symbol.borrow() != symbol {
            self.symbol.replace(symbol.into());
            self.clear();
        }
    }

    pub fn set_past(&self, past: bool) {
        self.past.set(past);
        self.clear();
        self.refresh();
    }

    fn market(&self) -> String {
        self.symbol.borrow().clone()
    }

    fn spec(&self) -> Option<Spec> {
        app().desk.now()?.state.spec(&self.market()).cloned()
    }

    fn broker_symbol(&self) -> Option<String> {
        app().desk.now()?.state.broker_symbol(&self.market())
    }

    /// The account's own price: never the public one in its place.
    pub fn quote(&self) -> Option<Quote> {
        let d = &app().desk;
        d.quote(&self.market())
            .filter(|q| d.shows_broker() && q.bid > 0.0 && q.ask > 0.0)
    }

    fn stop_rule(&self) -> Option<String> {
        app().desk.stop_rule(&self.broker_symbol()?)
    }

    fn one_click(&self) -> bool {
        app()
            .desk
            .active()
            .is_some_and(|a| orders::one_click(&a.id))
    }

    fn lots(&self) -> f64 {
        let kept = app()
            .state
            .borrow()
            .lots
            .get(&self.market())
            .copied();
        // A size kept from before is shown as it is. One this broker does not take is refused, not moved into its range.
        kept.unwrap_or_else(|| self.spec().map_or(0.01, |t| t.volume_min))
    }

    fn step(&self, by: f64) {
        let Some(t) = self.spec() else { return };
        let (market, lots) = (self.market(), stepped(self.lots(), by, &t));
        app().change(|s| {
            s.lots.insert(market, lots);
        });
        self.refresh();
    }

    /// Why nothing can be sent now, and what puts it right when one press can.
    pub fn blocked(&self) -> Option<(String, Fix)> {
        let d = &app().desk;
        let accounts: Fix = Some(("Open accounts", || app().go("/settings/accounts")));
        if self.past.get() {
            return Some(("This is the past. Stop the replay to trade.".into(), None));
        }
        let Some(a) = d.active() else {
            return Some((
                "No account is connected.".into(),
                Some(("Add an account", || app().go("/settings/accounts?add"))),
            ));
        };
        if d.waiting().is_some() {
            return Some((
                "An earlier request has had no answer. Check it first.".into(),
                None,
            ));
        }
        let Some(on) = d.now() else {
            let title = d.status().map_or("Not connected".into(), |s| s.title);
            return Some((
                format!("{}: {}.", a.name, title.trim_end_matches(['.', '…'])),
                accounts,
            ));
        };
        if !on.state.transport_up {
            return Some(("This account is not connected.".into(), None));
        }
        if a.view_only() {
            return Some(("This account is view only. It cannot trade.".into(), None));
        }
        if on.state.broker_symbol(&self.market()).is_none() {
            return Some((
                format!(
                    "{} has no terms for {} yet. Its broker may not offer it.",
                    a.name,
                    friendly(&self.market())
                ),
                None,
            ));
        }
        if !on.state.armed {
            let (why, fix) = if a.paper() {
                ("Trading is paused on this paper account.", "Turn it on")
            } else {
                ("Trading is off: this account is not armed.", "Arm it")
            };
            return Some((why.into(), Some((fix, orders::arm))));
        }
        None
    }

    fn problem(&self) -> Option<String> {
        if let Some((why, _)) = self.blocked() {
            return Some(why);
        }
        let (q, t) = (self.quote(), self.spec());
        let s = self.s.borrow();
        match (&s.draft, q, t) {
            (Some(d), Some(q), Some(t)) => d.problem(&q, &t, self.stop_rule().as_deref()),
            _ => Some("Waiting for a live price.".into()),
        }
    }

    // ---- drawing an order ---------------------------------------------------

    /// Buy or Sell pressed: an order now, or at `price`. `look` is one whose
    /// lines are to be dragged before it goes, so it waits for the button on
    /// its card even with 1-click on.
    pub fn start(self: &Rc<Self>, buy: bool, price: Option<f64>, look: bool) {
        if let Some((why, _)) = self.blocked() {
            return tell(&why);
        }
        let (Some(on), Some(q), Some(symbol), Some(spec)) = (
            app().desk.now(),
            self.quote(),
            self.broker_symbol(),
            self.spec(),
        ) else {
            return tell("Waiting for a live price.");
        };
        if self.s.borrow().busy {
            return;
        }
        self.clear();
        let mut d = Draft::new(&symbol, buy, price, &q, self.lots(), spec.digits);
        // Where the trader's own rule asks for a stop, one is drawn to be moved. No one else gets one.
        let rule = self.stop_rule();
        if rule.is_some() {
            d.add_line(true, &q, self.chart.span(), spec.digits);
        }
        let ready =
            self.one_click() && !look && rule.is_none() && d.problem(&q, &spec, None).is_none();
        {
            let mut s = self.s.borrow_mut();
            (s.on, s.draft) = (Some(on), Some(d));
        }
        if ready {
            self.send(true)
        } else {
            self.refresh()
        }
    }

    fn drag_to(&self, buy: bool, price: Option<f64>) {
        if self.blocked().is_some() || self.s.borrow().busy {
            return;
        }
        let (Some(on), Some(q), Some(symbol), Some(spec)) = (
            app().desk.now(),
            self.quote(),
            self.broker_symbol(),
            self.spec(),
        ) else {
            return;
        };
        let Some(price) = price else {
            self.clear();
            return;
        };
        let d = Draft::new(&symbol, buy, Some(price), &q, self.lots(), spec.digits);
        {
            let mut s = self.s.borrow_mut();
            (s.on, s.draft) = (Some(on), Some(d));
        }
        self.refresh();
    }

    fn edit(&self, f: impl FnOnce(&mut Draft)) {
        {
            let mut s = self.s.borrow_mut();
            if s.busy {
                return;
            }
            let Some(d) = s.draft.as_mut() else { return };
            f(d);
            s.refused.clear();
        }
        self.refresh();
    }

    fn add_line(&self, stop: bool) {
        if let (Some(q), Some(t)) = (self.quote(), self.spec()) {
            let span = self.chart.span();
            self.edit(|d| d.add_line(stop, &q, span, t.digits));
        }
    }

    /// `at_once` is 1-click: nobody has looked it over.
    fn send(self: &Rc<Self>, at_once: bool) {
        if self.problem().is_some() {
            return self.refresh();
        }
        let (Some(on), Some(d)) = (self.s.borrow().on.clone(), self.s.borrow().draft.clone()) else { return };
        let (me, lots, buy) = (self.clone(), d.lots, d.buy);
        orders::size_agreed(&on, &d.symbol, lots, at_once, move || {
            // Only the order that was asked about goes.
            if me.s.borrow().draft.as_ref().is_some_and(|d| d.lots == lots && d.buy == buy) {
                me.send_now()
            }
        });
    }

    fn send_now(self: &Rc<Self>) {
        if self.problem().is_some() {
            return self.refresh();
        }
        let (on, d) = {
            let mut s = self.s.borrow_mut();
            let (Some(on), Some(d), false) = (s.on.clone(), s.draft.clone(), s.busy) else {
                return;
            };
            s.busy = true;
            s.refused.clear();
            (on, d)
        };
        self.refresh();
        let about = format!(
            "{}, {} lots, {}, on {}",
            d.words(),
            plain(d.lots),
            friendly(&plain_symbol(&d.symbol)),
            place(&on.account)
        );
        let held = Held::order(&on.account.id, &d, &about);
        let (desk, me) = (app_desk(), self.clone());
        work(
            move || desk.0.send(&on, &held),
            move |o| {
                {
                    let mut s = me.s.borrow_mut();
                    s.busy = false;
                    if o.state == State::Refused {
                        s.refused = o.words.clone();
                    } else {
                        (s.draft, s.on) = (None, None);
                    }
                }
                match o.state {
                    State::Placed => tell(&format!(
                        "{} {}, {} lots.",
                        o.words,
                        d.words(),
                        plain(d.lots)
                    )),
                    // Kept on its card, where it can be put right.
                    State::Refused if me.host.is_mapped() => {}
                    _ => orders::told(&o),
                }
                me.refresh();
            },
        );
    }

    /// Puts away whatever is being drawn or looked at. True when there was something.
    pub fn clear(&self) -> bool {
        let had = {
            let mut s = self.s.borrow_mut();
            if s.busy {
                return false;
            }
            let had = s.draft.is_some() || s.change.is_some() || s.picked.is_some();
            (s.draft, s.on, s.change, s.moving, s.picked) = (None, None, None, None, None);
            s.refused.clear();
            had
        };
        if had {
            self.refresh();
        }
        had
    }

    // ---- lines on the chart -------------------------------------------------

    /// True when what happened on the chart was about one of its lines.
    pub fn heard(self: &Rc<Self>, h: &Heard) -> bool {
        match h {
            Heard::Dragging(LineId::Draft(l), Some(p)) | Heard::Dropped(LineId::Draft(l), p) => {
                if let (Some(q), Some(t)) = (self.quote(), self.spec()) {
                    let (l, p) = (*l, *p);
                    self.edit(|d| d.move_line(l, p, t.digits, &q));
                }
            }
            Heard::Dragging(LineId::Trade(t, l), p) => {
                self.s.borrow_mut().moving = p.map(|p| (*t, *l, p));
                self.show_lines();
            }
            Heard::Dropped(LineId::Trade(ticket, l), p) => {
                self.s.borrow_mut().moving = None;
                let found = app()
                    .desk
                    .now()
                    .and_then(|on| orders::find(&on.state, *ticket).map(|t| (on, t)));
                match found {
                    Some((on, t)) => self.propose(on, t, *l, *p),
                    None => self.refresh(),
                }
            }
            Heard::Dropped(LineId::Alert(id), p) => self.move_alert(id, *p),
            Heard::Pressed(LineId::Trade(t, _)) => {
                let same = self.s.borrow().picked == Some(*t);
                self.clear();
                self.s.borrow_mut().picked = (!same).then_some(*t);
                self.refresh();
            }
            Heard::Pressed(LineId::Alert(_)) => app().go("/alerts"),
            Heard::Dragging(..) | Heard::Pressed(_) => {}
            _ => return false,
        }
        true
    }

    fn move_alert(self: &Rc<Self>, id: &str, price: f64) {
        let Some(a) = app()
            .desk
            .alerts()
            .into_iter()
            .find(|a| json_text(a, "id") == id)
        else {
            return;
        };
        let (d, id, draft, me) = (
            app_desk(),
            id.to_string(),
            alerts::moved(&a, price),
            self.clone(),
        );
        work(
            move || d.0.save_alert(Some(&id), &draft),
            move |r| {
                match r {
                    Ok(()) => tell(&format!("Alert moved to {}.", plain(price))),
                    Err(e) => problem(&format!("The alert was not moved. {e}")),
                }
                me.show_lines();
            },
        );
    }

    /// A trade's line at a new price: asked about, or sent at once when 1-click is on.
    fn propose(self: &Rc<Self>, on: Trading, t: Trade, l: Line, price: f64) {
        self.clear();
        let pick = |at: Line, was: f64| if l == at { price } else { was };
        let (sl, tp, entry) = (
            pick(Line::Stop, t.sl),
            pick(Line::Target, t.tp),
            pick(Line::Entry, t.entry),
        );
        let digits = orders::digits(&on.state, &t.symbol, t.entry);
        if let Some(wrong) = t.edit_problem(sl, tp, entry, self.quote().as_ref()) {
            problem(&format!("{wrong} Nothing was changed."));
            return self.refresh();
        }
        let name = line_name(l);
        let was = match l {
            Line::Entry => t.entry,
            Line::Stop => t.sl,
            Line::Target => t.tp,
        };
        let money = on
            .state
            .specs
            .get(&t.symbol)
            .filter(|_| l != Line::Entry)
            .and_then(|s| money_at_level(t.buy(), t.entry, price, t.volume, s));
        let body = format!(
            "{}, {}to {}.{} {}.",
            orders::name(&t),
            if was > 0.0 {
                format!("from {} ", format_price(was, digits))
            } else {
                String::new()
            },
            format_price(price, digits),
            money.map_or(String::new(), |m| format!(
                " At the {name}: {}.",
                money::words(m, &on.state.currency)
            )),
            place(&on.account)
        );
        let op = t.edit(sl, tp, Some(entry));
        if self.one_click() {
            return self.send_change(
                on,
                t.clone(),
                op,
                format!("New {name} for {}", orders::name(&t)),
            );
        }
        let (title, yes) = if was > 0.0 {
            (format!("Move the {name}?"), format!("Move the {name}"))
        } else {
            (format!("Set this {name}?"), format!("Set the {name}"))
        };
        {
            let mut s = self.s.borrow_mut();
            s.moving = Some((t.ticket, l, price));
            s.change = Some(Change {
                on,
                t,
                op,
                title,
                body,
                yes,
            });
        }
        self.refresh();
    }

    fn send_change(self: &Rc<Self>, on: Trading, t: Trade, op: Value, about: String) {
        self.s.borrow_mut().busy = true;
        self.refresh();
        let me = self.clone();
        orders::send(&on, &t, op, &about, move |_| {
            me.s.borrow_mut().busy = false;
            me.clear();
            me.refresh();
        });
    }

    fn show_lines(&self) {
        let d = &app().desk;
        let market = self.market();
        let mut lines = Vec::new();
        let (on, quote, spec) = (
            d.now().filter(|_| d.shows_broker()),
            self.quote(),
            self.spec(),
        );
        let s = self.s.borrow();
        let can = self.blocked().is_none() && !s.busy;
        let cash = |m: Option<f64>, cur: &str| {
            m.map_or(String::new(), |m| format!(" {}", money::words(m, cur)))
        };
        if let Some(on) = on.as_ref().filter(|_| !self.past.get()) {
            let cur = &on.state.currency;
            let at = |ticket: i64, l: Line, was: f64| {
                s.moving
                    .filter(|m| m.0 == ticket && m.1 == l)
                    .map_or(was, |m| m.2)
            };
            for t in on
                .state
                .trades()
                .filter(|t| same_market(&t.symbol, &market))
            {
                let entry = at(t.ticket, Line::Entry, t.entry);
                let label = format!(
                    "{} {}{}",
                    without_name(t),
                    plain(t.volume),
                    if t.pending() {
                        String::new()
                    } else {
                        cash(Some(t.net), cur)
                    }
                );
                let mark = if s.picked == Some(t.ticket) {
                    "● "
                } else {
                    ""
                };
                lines.push(PriceLine {
                    id: LineId::Trade(t.ticket, Line::Entry),
                    price: entry,
                    label: format!("{mark}{label}"),
                    tone: if t.buy() { Tone::Up } else { Tone::Down },
                    drags: can && t.pending(),
                });
                for (l, name, level) in [
                    (Line::Stop, "Stop", at(t.ticket, Line::Stop, t.sl)),
                    (Line::Target, "Target", at(t.ticket, Line::Target, t.tp)),
                ] {
                    if level > 0.0 {
                        let m = on
                            .state
                            .specs
                            .get(&t.symbol)
                            .and_then(|x| money_at_level(t.buy(), entry, level, t.volume, x));
                        lines.push(PriceLine {
                            id: LineId::Trade(t.ticket, l),
                            price: level,
                            label: format!("{name}{}", cash(m, cur)),
                            tone: if l == Line::Stop {
                                Tone::Down
                            } else {
                                Tone::Up
                            },
                            drags: can,
                        });
                    }
                }
            }
        }
        for a in d
            .alerts()
            .iter()
            .filter(|a| alerts::live(a) && same_market(&json_text(a, "symbol"), &market))
        {
            if let Some(level) = alerts::level(a) {
                lines.push(PriceLine {
                    id: LineId::Alert(json_text(a, "id")),
                    price: level,
                    label: "Alert".into(),
                    tone: Tone::Plain,
                    drags: true,
                });
            }
        }
        if let (Some(o), Some(q), Some(t)) = (&s.draft, &quote, &spec) {
            let cur = on
                .as_ref()
                .map(|o| o.state.currency.clone())
                .unwrap_or_default();
            for (l, name, level) in [(Line::Target, "Target", o.tp), (Line::Stop, "Stop", o.sl)] {
                if level > 0.0 {
                    lines.push(PriceLine {
                        id: LineId::Draft(l),
                        price: level,
                        label: format!("{name}{}", cash(o.money_at(level, q, t), &cur)),
                        tone: if l == Line::Stop {
                            Tone::Down
                        } else {
                            Tone::Up
                        },
                        drags: !s.busy,
                    });
                }
            }
            let at = o.entry_at(q);
            if at > 0.0 {
                lines.push(PriceLine {
                    id: LineId::Draft(Line::Entry),
                    price: at,
                    label: format!("{} {}", o.words(), plain(o.lots)),
                    tone: if o.buy { Tone::Up } else { Tone::Down },
                    drags: !s.busy && o.kind != Kind::Market,
                });
            }
        }
        drop(s);
        self.chart.set_lines(lines);
    }

    // ---- what is around it --------------------------------------------------

    /// Everything again from the account, the price and what is being drawn.
    pub fn refresh(&self) {
        let d = &app().desk;
        let moved = {
            let s = self.s.borrow();
            !s.busy
                && (s.on.as_ref().is_some_and(|on| !d.still(on))
                    || s.change.as_ref().is_some_and(|c| !d.still(&c.on)))
        };
        if moved {
            self.clear();
            return tell(
                "The account in use changed, so the order was put away. Nothing was sent.",
            );
        }
        let gone = {
            let s = self.s.borrow();
            s.picked.is_some_and(|t| {
                d.now()
                    .is_none_or(|on| orders::find(&on.state, t).is_none())
            })
        };
        if gone {
            self.s.borrow_mut().picked = None;
        }
        self.show_bar();
        self.show_lines();
        self.show_card();
    }

    fn show_bar(&self) {
        let blocked = self.blocked();
        let (quote, spec) = (self.quote(), self.spec());
        let (mut why, fix) = blocked.map_or((None, None), |b| (Some(b.0), b.1));
        if why.is_none() && (quote.is_none() || spec.is_none()) {
            why = Some("Waiting for a live price.".into());
        }
        let busy = self.s.borrow().busy;
        let on = why.is_none() && !busy;
        // The size can still be put right with plus and minus.
        let size = spec.as_ref().filter(|_| quote.is_some()).and_then(|t| size_problem(self.lots(), t));
        let odd = size.is_some();
        why = why.or(size);
        let b = &self.b;
        let digits = spec.as_ref().map_or(2, |t| t.digits);
        let price = |p: Option<f64>| p.map_or("—".to_string(), |p| format_price(p, digits));
        b.sell_price.set_text(&price(quote.as_ref().map(|q| q.bid)));
        b.buy_price.set_text(&price(quote.as_ref().map(|q| q.ask)));
        let lots = self.lots();
        b.lots.set_text(&plain(lots));
        b.less
            .set_sensitive(on && spec.as_ref().is_some_and(|t| odd || lots > t.volume_min));
        b.more
            .set_sensitive(on && spec.as_ref().is_some_and(|t| odd || lots < t.volume_max));
        let one = self.one_click();
        if let (true, Some(on), Some(market)) = (one && on && !odd, app().desk.now(), self.broker_symbol()) {
            let key = format!("{}|{market}|{lots}", on.account.id);
            if *self.sized.borrow() != key {
                self.sized.replace(key);
                orders::size_ready(&on, &market, lots);
            }
        }
        let how = if one {
            "It is sent at once."
        } else {
            "You confirm before it is sent."
        };
        for (w, side) in [(&b.sell, "sell"), (&b.buy, "buy")] {
            w.set_sensitive(on && !odd);
            let words = why.as_ref().map_or_else(
                || {
                    format!(
                        "Press to {side} {} lots now, or drag onto the chart to set a price. {how}",
                        plain(lots)
                    )
                },
                |why| format!("Cannot {side} now. {why}"),
            );
            if w.tooltip_text().as_deref() != Some(&words) {
                w.set_tooltip_text(Some(&words));
                w.update_property(&[gtk::accessible::Property::Description(&words)]);
            }
        }
        let a = app().desk.active();
        b.one
            .set_visible(a.as_ref().is_some_and(|a| one || !a.view_only()));
        let label = if one { "✓ 1-click on" } else { "1-click off" };
        if b.one.label().as_deref() != Some(label) {
            b.one.set_label(label);
            b.one.set_tooltip_text(Some(if one {
                "Orders are sent at once. Press to be asked first."
            } else {
                "You are asked before each order. Press to change that."
            }));
        }
        b.why.set_text(why.as_deref().unwrap_or(""));
        b.why.set_visible(why.is_some());
        b.fix.set_visible(fix.is_some());
        if let Some((label, _)) = fix {
            b.fix.set_label(label);
        }
        self.s.borrow_mut().fix = fix.map(|f| f.1);
    }

    fn show_card(&self) {
        // Over the half of the chart the order is not in.
        let shape = {
            let s = self.s.borrow();
            if let Some(far) = s.draft.as_ref().and_then(|d| self.chart.fraction(d.entry)) {
                self.host.set_valign(if far > 0.55 {
                    gtk::Align::Start
                } else {
                    gtk::Align::End
                });
            } else if s.change.is_none() {
                self.host.set_valign(gtk::Align::End);
            }
            if app().desk.waiting().is_some() && !s.busy {
                "waiting".to_string()
            } else if s.draft.is_some() {
                "draft".into()
            } else if let Some(c) = &s.change {
                format!("change{}{}", c.body, s.busy)
            } else if let Some(t) = s.picked {
                let t = app()
                    .desk
                    .now()
                    .and_then(|on| orders::find(&on.state, t))
                    .map(|mut t| {
                        // The money moves with every price; the card is about the levels.
                        t.net = 0.0;
                        t
                    });
                format!("picked{t:?}{:?}", self.blocked().map(|b| b.0))
            } else {
                String::new()
            }
        };
        if shape == "draft" {
            self.show_draft();
        }
        if self.s.borrow().shape == shape {
            return;
        }
        self.s.borrow_mut().shape = shape.clone();
        clear(&self.host);
        let w: Option<gtk::Widget> = match shape.as_str() {
            "waiting" => Some(orders::waiting_card().upcast()),
            "draft" => Some(self.c.all.clone().upcast()),
            s if s.starts_with("change") => self.change_card(),
            s if s.starts_with("picked") => self.trade_card(),
            _ => None,
        };
        self.host.set_visible(w.is_some());
        if let Some(w) = w {
            w.add_css_class("chart-card");
            self.host.append(&w);
        }
    }

    fn show_draft(&self) {
        let (quote, spec, problem) = (self.quote(), self.spec(), self.problem());
        let s = self.s.borrow();
        let (Some(d), Some(on)) = (s.draft.clone(), s.on.clone()) else {
            return;
        };
        let (busy, refused) = (s.busy, s.refused.clone());
        drop(s);
        let digits = spec.as_ref().map_or(2, |t| t.digits);
        let at = quote.as_ref().map_or(d.entry, |q| d.entry_at(q));
        let c = &self.c;
        c.title.set_text(&format!(
            "{} {}{}{}",
            d.words(),
            if d.lots > 0.0 {
                format!("{} lots, ", plain(d.lots))
            } else {
                String::new()
            },
            friendly(&plain_symbol(&d.symbol)),
            if at > 0.0 {
                format!(
                    " at {}{}",
                    if d.kind == Kind::Market { "about " } else { "" },
                    format_price(at, digits)
                )
            } else {
                String::new()
            }
        ));
        c.lots.step(spec.as_ref().map_or(0.01, |t| t.volume_step));
        for (f, v) in [(&c.price, d.entry), (&c.stop, d.sl), (&c.target, d.tp)] {
            f.step(10f64.powi(-(digits as i32)));
            f.set(v);
        }
        c.lots.set(d.lots);
        c.price.row.set_visible(d.kind != Kind::Market);
        c.add_stop.set_visible(d.sl == 0.0);
        c.stop_row.set_visible(d.sl != 0.0);
        c.add_target.set_visible(d.tp == 0.0);
        c.target_row.set_visible(d.tp != 0.0);
        let risk = quote
            .as_ref()
            .zip(spec.as_ref())
            .filter(|_| d.sl > 0.0)
            .and_then(|(q, t)| d.money_at(d.sl, q, t));
        let words = match risk {
            _ if d.sl == 0.0 => "No stop set, so there is no set limit on the loss.".into(),
            Some(r) => format!("At the stop: {}.", money::words(r, &on.state.currency)),
            None => "The money at risk can’t be worked out for this market.".to_string(),
        };
        c.words
            .set_text(&format!("{words} {}.", place(&on.account)));
        let said = problem.clone().unwrap_or(refused);
        c.problem.set_text(&said);
        c.problem.set_visible(!said.is_empty());
        for f in [&c.lots, &c.price, &c.stop, &c.target] {
            f.entry.set_sensitive(!busy);
        }
        c.cancel.set_sensitive(!busy);
        c.send.set_sensitive(!busy && problem.is_none());
        let label = if busy {
            "Sending…".into()
        } else {
            format!(
                "{} Place {}",
                if d.buy { "▲" } else { "▼" },
                without_mark(&d.words()).replace(" now", "")
            )
        };
        c.send.set_label(&label);
    }

    fn act(&self, f: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let me = self.me.clone();
        move || {
            if let Some(me) = me.upgrade() {
                f(&me);
            }
        }
    }

    fn change_card(&self) -> Option<gtk::Widget> {
        let s = self.s.borrow();
        let c = s.change.as_ref()?;
        let busy = s.busy;
        let no = usable(
            button(
                "Leave it",
                self.act(|m| {
                    m.clear();
                }),
            ),
            !busy,
        );
        let yes = usable(
            primary(
                if busy { "Sending…" } else { &c.yes },
                self.act(|m| {
                    let c = m.s.borrow().change.as_ref().map(|c| {
                        (
                            c.on.clone(),
                            c.t.clone(),
                            c.op.clone(),
                            format!("{}: {}", c.title.trim_end_matches('?'), orders::name(&c.t)),
                        )
                    });
                    if let Some((on, t, op, about)) = c {
                        m.send_change(on, t, op, about);
                    }
                }),
            ),
            !busy,
        );
        Some(
            stack(
                8,
                &[&heading(&c.title), &text(&c.body), &wrapped(&[&no, &yes])],
            )
            .upcast(),
        )
    }

    fn trade_card(&self) -> Option<gtk::Widget> {
        let ticket = self.s.borrow().picked?;
        let on = app().desk.now()?;
        let t = orders::find(&on.state, ticket)?;
        let blocked = self.blocked();
        let can = blocked.is_none();
        let digits = orders::digits(&on.state, &t.symbol, t.entry);
        // Each reads the trade again as it is pressed: it may have changed since the card was made.
        let act = |f: fn(&Trading, &Trade)| {
            move || {
                if let Some((on, t)) = app()
                    .desk
                    .now()
                    .and_then(|on| orders::find(&on.state, ticket).map(|t| (on, t)))
                {
                    f(&on, &t);
                }
            }
        };
        let add = |stop: bool| {
            self.act(move |m| {
                let (Some(on), Some(q)) = (app().desk.now(), m.quote()) else {
                    return;
                };
                let Some(t) = orders::find(&on.state, ticket) else {
                    return;
                };
                let from = if t.pending() {
                    t.entry
                } else if t.buy() {
                    q.bid
                } else {
                    q.ask
                };
                let way = if t.buy() != stop { 1.0 } else { -1.0 };
                let digits = orders::digits(&on.state, &t.symbol, t.entry);
                let price = at_digits(
                    from + way * m.chart.span() * if stop { 0.1 } else { 0.2 },
                    digits,
                );
                m.propose(on, t, if stop { Line::Stop } else { Line::Target }, price);
            })
        };
        let shut = named(
            button(
                "×",
                self.act(|m| {
                    m.clear();
                }),
            ),
            "Close this card",
        );
        let level = |name: &str, none: &str, v: f64| {
            if v > 0.0 {
                format!("{name} {}", format_price(v, digits))
            } else {
                none.to_string()
            }
        };
        let about = quiet(&format!(
            "{} {}. {}, {}. Ticket {}.",
            if t.pending() { "At" } else { "Opened at" },
            format_price(t.entry, digits),
            level("Stop", "No stop", t.sl),
            level("target", "no target", t.tp),
            t.ticket
        ));
        let card = stack(8, &[&row(&heading(&orders::name(&t)), &[&shut]), &about]);
        if let Some((why, fix)) = blocked {
            card.append(&text(&why));
            if let Some((label, f)) = fix {
                card.append(&wrapped(&[&button(label, f)]));
            }
        }
        let mut all: Vec<gtk::Button> = Vec::new();
        if t.sl <= 0.0 {
            all.push(button("+ Stop", add(true)));
        }
        if t.tp <= 0.0 {
            all.push(button("+ Target", add(false)));
        }
        all.push(button("Edit…", act(orders::edit)));
        if !t.pending() {
            all.push(button("Breakeven…", act(orders::breakeven)));
            if orders::splits(&on, &t) {
                all.push(button("Close part…", act(orders::close_part)));
            }
            all.push(button("Trail…", act(orders::trail)));
        }
        all.push(button(
            if t.pending() {
                "Cancel order…"
            } else {
                "Close…"
            },
            act(orders::close),
        ));
        for b in &all {
            b.set_sensitive(can);
        }
        card.append(&wrapped(
            &all.iter()
                .map(|b| b as &dyn AsRef<gtk::Widget>)
                .collect::<Vec<_>>(),
        ));
        Some(card.upcast())
    }
}

/// "▲ Buy limit".
fn without_name(t: &Trade) -> String {
    format!(
        "{} {}",
        if t.buy() { "▲" } else { "▼" },
        crate::core::json::capital(&t.direction.replace('_', " "))
    )
}

/// A small list hung from a button, gone when it is shut.
pub fn pop(at: &impl IsA<gtk::Widget>, child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let p = gtk::Popover::builder().child(child).build();
    p.set_parent(at);
    p.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    p.popup();
    p
}
