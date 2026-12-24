//! Accounts: the switcher above the places, the page that lists MT5 and paper
//! accounts together, adding either, arming, and the member's sign-in.

use adw::prelude::*;
use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::app::{app, watch};
use super::kit::*;
use crate::core::accounts::{
    looks_real, remove_words, switch_words, Account, NewPaper, Paper, CURRENCIES, NICKNAME_MAX,
};
use crate::core::hub::{email_problem, password_problem, AuthState, Challenge, HubAccount, Server};
use crate::core::money;

fn brand() -> String {
    app().desk.brand.name.clone()
}

// ---- the switcher ---------------------------------------------------------------

/// The account in use, above everything else. Pressed, it lists every account.
pub fn switcher() -> gtk::MenuButton {
    let (name, state) = (strong(""), quiet(""));
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_wrap(false);
    state.set_ellipsize(gtk::pango::EllipsizeMode::End);
    state.set_wrap(false);
    let b = gtk::MenuButton::builder()
        .child(&row(
            &stack(1, &[&name, &state]),
            &[&gtk::Image::from_icon_name("pan-down-symbolic")],
        ))
        .build();
    b.add_css_class("account-button");
    b.set_margin_start(8);
    b.set_margin_end(8);
    let pop = gtk::Popover::builder().width_request(320).build();
    b.set_popover(Some(&pop));
    let hide = pop.downgrade();
    pop.connect_show(move |p| {
        p.set_child(Some(&sheet(hide.clone())));
        work(
            || {
                let d = &app_desk();
                let _ = d.0.refresh_papers();
                let _ = d.0.refresh_armed();
            },
            |()| {},
        );
    });
    watch(&b, move |b, _| {
        let a = app();
        let n = a
            .desk
            .active()
            .map_or("No account in use".to_string(), |x| x.name);
        name.set_text(&n);
        state.set_text(&if a.desk.active().is_some() {
            a.account_line()
        } else {
            "Add one to start".into()
        });
        b.update_property(&[gtk::accessible::Property::Label(&format!(
            "{n}, {}. Opens your accounts",
            a.account_line()
        ))]);
    });
    b
}

/// The desk, to take to another thread.
pub struct Sent(pub std::sync::Arc<crate::service::desk::Desk>);

/// Only for the thread that draws, which then hands it on.
pub fn app_desk() -> Sent {
    DESK.get()
        .map(|d| Sent(d.clone()))
        .expect("set as the window is made")
}

static DESK: std::sync::OnceLock<std::sync::Arc<crate::service::desk::Desk>> =
    std::sync::OnceLock::new();

pub fn keep_desk(d: std::sync::Arc<crate::service::desk::Desk>) {
    let _ = DESK.set(d);
}

/// Every account, MT5 and paper, in the order they are listed everywhere.
fn everyone() -> Vec<(Account, String, Option<Paper>)> {
    let d = &app().desk;
    let mut all: Vec<_> = d
        .book()
        .accounts
        .into_iter()
        .filter(|a| !a.paper())
        .map(|a| (a.clone(), a.by_line(), None))
        .collect();
    all.extend(d.papers().into_iter().map(|p| {
        (
            Account::for_paper(&p),
            format!(
                "Paper, pretend money. {}",
                money::format(p.equity, &p.currency, false)
            ),
            Some(p),
        )
    }));
    all
}

fn key() -> String {
    let d = &app().desk;
    format!(
        "{:?} {:?} {:?} {:?} {} {:?} {:?}",
        everyone(),
        d.active().map(|a| a.id),
        d.armed(),
        d.status(),
        app().account_line(),
        d.auth.state(),
        d.brand_accounts()
    )
}

fn sheet(pop: glib::WeakRef<gtk::Popover>) -> gtk::Box {
    let shut = move || {
        if let Some(p) = pop.upgrade() {
            p.popdown();
        }
    };
    live(key, move || {
        let d = &app().desk;
        let here = d.active().map(|a| a.id);
        let list = column(2);
        for (a, detail, paper) in everyone() {
            let on = here.as_ref() == Some(&a.id);
            let b = gtk::Button::builder()
                .child(&two(
                    &format!("{}{}", if on { "✓ " } else { "" }, a.name),
                    &if on { app().account_line() } else { detail },
                ))
                .build();
            b.add_css_class("flat");
            b.update_property(&[gtk::accessible::Property::Label(&if on {
                format!("{}, in use", a.name)
            } else {
                format!("Switch to {}, {}", a.name, a.kind())
            })]);
            let shut = shut.clone();
            b.connect_clicked(move |_| {
                shut();
                if !(on && app().linked()) {
                    open_account(&a, paper.as_ref());
                }
            });
            list.append(&b);
        }
        let then = |f: fn()| {
            let shut = shut.clone();
            move || {
                shut();
                f();
            }
        };
        let all = column(12);
        all.append(&heading("Accounts"));
        if list.first_child().is_none() {
            all.append(&quiet("No account yet. Add one to start."));
        }
        all.append(&list);
        if let Some(a) = d.active() {
            all.append(&arm_row(&a));
        }
        all.append(&wrapped(&[
            &button("Add an account", then(add)),
            &link(
                "Accounts and arming",
                then(|| app().go("/settings/accounts")),
            ),
        ]));
        if !d.signed_in() {
            all.append(&row(
                &quiet("You are signed out."),
                &[&button("Sign in", then(sign_in))],
            ));
        }
        all.upcast()
    })
}

// ---- the page -------------------------------------------------------------------

pub fn page_accounts(what: &str) -> gtk::Widget {
    match what {
        "add" => {
            glib::idle_add_local_once(add);
        }
        "sign-in" => {
            glib::idle_add_local_once(sign_in);
        }
        _ => {}
    }
    page(&[
        &super::settings::search(),
        &quiet("The account in use is the only one orders can go to. Opening one never places a trade. An MT5 account starts disarmed; a paper account is pretend money and needs no arming."),
        &live(key, || {
            let d = &app().desk;
            let all = column(16);
            all.append(&member());
            if let Some(a) = d.active() {
                all.append(&in_use(&a));
            }
            let list = card(&[&heading("Your accounts")]);
            list.set_widget_name("Nickname");
            let people = everyone();
            if people.is_empty() {
                list.append(&quiet("None yet. A paper account is the quickest way to try the app: pretend money at live prices."));
            }
            for (a, detail, paper) in people {
                list.append(&account_row(a, &detail, paper));
            }
            all.append(&list);
            let known: Vec<HubAccount> = d.brand_accounts().into_iter().filter(|h| !d.book().accounts.iter().any(|a| a.login == h.login && a.server.eq_ignore_ascii_case(&h.server))).collect();
            if !known.is_empty() {
                let c = card(&[&heading(&format!("Your MT5 accounts at {}", brand())), &quiet("These are known already. Log in with the MT5 password: there is nothing else to fill in.")]);
                for h in known {
                    let kind = if h.mode == "real" { "real money" } else { "demo" };
                    let (login, server) = (h.login, h.server.clone());
                    c.append(&row(&two(&login.to_string(), &format!("{server}, {kind}")), &[&primary("Log in", move || add_mt5(Some((login, server.clone()))))]));
                }
                all.append(&c);
            }
            let c = card(&[
                &heading("Add an account"),
                &quiet("MT5 account: demo or real, found by your broker’s name. Paper account: pretend money at live prices."),
                &wrapped(&[&primary("Add an account", add)]),
            ]);
            c.set_widget_name("Add an account");
            all.append(&c);
            let armed = d.armed();
            let c = card(&[&heading("Trading now")]);
            c.set_widget_name("Trading now");
            if armed.is_empty() {
                c.append(&quiet(if d.signed_in() { "Nothing is armed on any of your devices." } else { "Sign in to see which of your devices are armed." }));
            }
            for a in armed {
                let who = a.clone();
                let b = work_button(
                    if a.disarming { "Disarming…" } else { "Disarm" },
                    move || {
                        let (d, a) = (app_desk(), who.clone());
                        Some(job(move || d.0.disarm_elsewhere(&a).map(|()| format!("Asked {} to disarm.", if a.device.is_empty() { "that device" } else { &a.device }))))
                    },
                    || {},
                );
                c.append(&row(&two(&a.login.to_string(), &a.words()), &[&usable(b, !a.disarming)]));
            }
            all.append(&c);
            all.upcast()
        }),
    ])
}

fn member() -> gtk::Box {
    let d = &app().desk;
    match d.auth.state() {
        AuthState::In(u) => card(&[&row(
            &two(&format!("Signed in as {}", u.email), &format!("Your {} account tells this computer how to reach your broker’s server. Your MT5 password is never sent to {}.", brand(), brand())),
            &[&button("Sign out", sign_out)],
        )]),
        state => {
            let why = match state {
                AuthState::Ended(why) => why,
                _ => "The accounts already on this computer keep working. Sign in to add another one, and for signals, alerts and your journal.".into(),
            };
            notice(&[&strong(&format!("▲ Signed out of {}", brand())), &text(&why), &wrapped(&[&primary("Sign in", sign_in), &button("Create an account", || sign_in_at(Step::Create))])])
        }
    }
}

pub fn sign_out() {
    let paper = app().desk.active().is_some_and(|a| a.paper());
    let more = if paper {
        "Your paper account closes until you sign in again."
    } else {
        "An MT5 account that is connected stays connected."
    };
    ask(
        &format!("Sign out of {}?", brand()),
        more,
        "Sign out",
        false,
        || {
            let d = app_desk();
            run(
                job(move || {
                    d.0.sign_out();
                    Ok("Signed out.".into())
                }),
                |_| {},
            );
        },
    );
}

fn in_use(a: &Account) -> gtk::Box {
    let c = card(&[&heading("Connection and arming")]);
    c.set_widget_name("Switch or arm");
    c.append(&row(&two(&a.name, &a.by_line()), &[]));
    let (title, detail) = (strong(""), quiet(""));
    c.append(&stack(2, &[&title, &detail]));
    watch(&title, move |t, _| {
        let Some(s) = app().desk.status() else { return };
        t.set_text(&format!("{} {}", s.mark(), s.title));
        detail.set_text(&s.detail);
        detail.set_visible(!s.detail.is_empty());
    });
    c.append(&live(
        || {
            app().desk.now().map_or(String::new(), |t| {
                format!(
                    "{:.2}{:.2}{:.2}",
                    t.state.balance, t.state.equity, t.state.margin_free
                )
            })
        },
        || match app().desk.now() {
            Some(t) => {
                let m = |v| money::format(v, &t.state.currency, false);
                figures(&[
                    ("Balance", m(t.state.balance)),
                    ("Equity", m(t.state.equity)),
                    ("Free margin", m(t.state.margin_free)),
                ])
                .upcast()
            }
            None => column(0).upcast(),
        },
    ));
    c.append(&arm_row(a));
    c
}

/// Whether orders can be sent, and the one button that changes it.
pub fn arm_row(a: &Account) -> gtk::Box {
    let (a, name) = (a.clone(), a.name.clone());
    live(
        || {
            format!(
                "{} {:?}",
                app().account_line(),
                app().desk.now().map(|t| t.state.armed)
            )
        },
        move || {
            let on = app().desk.now();
            let armed = on.as_ref().is_some_and(|t| t.state.armed);
            let w = match (a.view_only(), &on) {
                (true, _) => row(&two("View only", "The app never places, changes or closes a trade on this account. Stops and targets already at the broker still hold."), &[]),
                (_, None) => row(&two("○ Not connected", "Orders can be sent once it is connected."), &[]),
                (_, Some(_)) if a.paper() && armed => row(&two("● Ready, pretend money", "Orders use live prices and nothing reaches a broker."), &[&named(button("Pause", super::orders::disarm), &format!("Pause trading on {name}"))]),
                (_, Some(_)) if a.paper() => row(&two("○ Trading is paused", "No order can be sent from this computer."), &[&primary("Turn it on", super::orders::arm)]),
                (_, Some(_)) if armed => row(
                    &two("● Armed", "Orders, Auto signals, strategies that are on, breakeven and trailing can act on this account."),
                    &[&named(button("Disarm", super::orders::disarm), &format!("Disarm {name}"))],
                ),
                _ => row(&two("○ Disarmed", "No order can be sent from this computer. Stops and targets already set still hold."), &[&named(primary("Arm it…", super::orders::arm), &format!("Arm {name}"))]),
            };
            w.upcast()
        },
    )
}

fn account_row(a: Account, detail: &str, paper: Option<Paper>) -> gtk::Box {
    let d = &app().desk;
    let here = d.active().is_some_and(|x| x.id == a.id);
    let mut words = detail.to_string();
    if let Some(p) = &paper {
        let limits: Vec<String> = [
            ("daily loss", p.daily_limit),
            ("total loss", p.max_limit),
            ("target", p.target),
        ]
        .iter()
        .filter(|l| l.1 > 0.0)
        .map(|(n, v)| format!("{n} {}%", money::plain(*v)))
        .collect();
        words += &format!(
            ", 1 to {} leverage. {}",
            p.leverage,
            if limits.is_empty() {
                "No limits.".into()
            } else {
                format!("Limits: {}.", limits.join(", "))
            }
        );
        if p.stopped {
            words += " ✕ Limit broken. Reset it to trade again.";
        }
    }
    if !a.refused.is_empty() {
        words += " ✕ Your broker refused the last login. Type the password again.";
    }
    let menu = column(2);
    let pop = gtk::Popover::builder().child(&menu).build();
    let add = |label: &str, f: Box<dyn Fn()>| {
        let p = pop.downgrade();
        menu.append(&link(label, move || {
            if let Some(p) = p.upgrade() {
                p.popdown();
            }
            f();
        }));
    };
    let it = a.clone();
    add("Nickname…", Box::new(move || nickname(&it)));
    if let Some(p) = paper.clone() {
        let q = p.clone();
        add("Edit…", Box::new(move || paper_form(Some(&p))));
        add(
            "Reset…",
            Box::new(move || {
                let id = q.id;
                ask(&format!("Reset {}?", q.name), "Its trades and history are cleared and it goes back to its starting balance. This can’t be undone.", "Reset it", true, move || {
                    let d = app_desk();
                    run(job(move || d.0.reset_paper(id).map(|()| "Reset.".into())), |_| {});
                });
            }),
        );
    }
    let it = a.clone();
    add("Remove…", Box::new(move || remove(&it)));
    let more = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .popover(&pop)
        .tooltip_text(format!("More for {}", a.name))
        .build();
    let title = format!("{}{}", if here { "✓ " } else { "" }, a.name);
    let (it, name) = (a.clone(), a.name.clone());
    let linked = here && app().linked();
    let go = named(
        button(
            if linked {
                "In use"
            } else if here {
                "Log in again"
            } else {
                "Use it"
            },
            move || open_account(&it, paper.as_ref()),
        ),
        &if here {
            format!("{name}, in use")
        } else {
            format!("Switch to {name}")
        },
    );
    let r = row(&two(&title, &words), &[&usable(go, !linked), &more]);
    r.set_margin_top(6);
    r
}

// ---- using, renaming and removing one -------------------------------------------

/// Switches to an account, after saying what that does to the one in use.
pub fn open_account(a: &Account, paper: Option<&Paper>) {
    let d = &app().desk;
    let now = d.active().filter(|x| x.id != a.id);
    let armed = now.is_some() && d.now().is_some_and(|t| t.state.armed && !t.account.paper());
    if let Some(p) = paper.cloned() {
        let name = p.name.clone();
        let go = move || {
            let (d, p) = (app_desk(), p.clone());
            app().toast(&format!("Opening {}…", p.name));
            run(
                job(move || {
                    d.0.open_paper(&p)
                        .map(|a| format!("{} is in use. Pretend money at live prices.", a.name))
                }),
                |_| {},
            );
        };
        return match now.filter(|_| armed) {
            Some(n) => ask(&format!("Switch to {name}?"), &format!("{} is armed and trading on its own. Switching disarms it. {name} is pretend money at live prices.", n.name), &format!("Disarm {} and switch", n.name), false, go),
            None => go(),
        };
    }
    let saved = d.has_password(&a.id) && a.refused.is_empty();
    let body = column(12);
    body.append(&quiet(&a.by_line()));
    let mut yes = "Log in".to_string();
    if let Some(n) = &now {
        let (words, action) = switch_words(Some(&n.name), &a.name, armed);
        body.append(&if armed {
            notice(&[&text(&format!("▲ {words}"))])
        } else {
            stack(0, &[&text(&words)])
        });
        yes = action;
    }
    if !a.refused.is_empty() {
        body.append(&notice(&[&text(&format!("✕ Your broker refused the last login: {}. Check the password first: several refusals can lock the account.", a.refused.trim_end_matches('.')))]));
    }
    let password = secret("MT5 password");
    let g = group(
        "",
        &format!(
            "{}It stays on this computer. {} never sees it.",
            if saved {
                "Leave it empty to use the saved one. "
            } else {
                ""
            },
            brand()
        ),
    );
    g.add(&password);
    body.append(&g);
    body.append(&quiet(
        "Logging in never places a trade. The account starts disarmed.",
    ));
    let id = a.id.clone();
    form(
        &format!(
            "{} {}",
            if now.is_some() {
                "Switch to"
            } else {
                "Log in to"
            },
            a.name
        ),
        &body,
        &yes,
        move || {
            let (d, id, typed) = (app_desk(), id.clone(), password.text().to_string());
            if typed.is_empty() && !saved {
                return Err("Enter your MT5 password.".into());
            }
            Ok(job(move || {
                d.0.log_in(&id, &typed).map(|a| {
                    format!(
                        "{} is in use and disarmed. Logging in to the broker…",
                        a.name
                    )
                })
            }))
        },
        || {},
    );
}

fn nickname(a: &Account) {
    let g = group(
        "",
        if a.paper() {
            "The same on all your devices."
        } else {
            "Left blank, it shows the account number and server."
        },
    );
    let e = entry("What you call it", &a.name);
    g.add(&e);
    let id = a.id.clone();
    form(
        "Nickname",
        &g,
        "Save",
        move || {
            let (d, id, name) = (app_desk(), id.clone(), e.text().to_string());
            if name.trim().chars().count() > NICKNAME_MAX {
                return Err(format!("Use {NICKNAME_MAX} letters at most."));
            }
            Ok(job(move || {
                d.0.rename(&id, &name).map(|()| "Saved.".into())
            }))
        },
        || {},
    );
}

fn remove(a: &Account) {
    let here = app().desk.active().is_some_and(|x| x.id == a.id);
    let more = if here && !a.paper() {
        " This is the account in use: this computer disconnects from it first."
    } else {
        ""
    };
    let (id, paper, name) = (a.id.clone(), a.paper_id, a.name.clone());
    ask(
        &format!("Remove {}?", a.name),
        &format!("{}{more}", remove_words(a)),
        "Remove it",
        true,
        move || {
            let (d, id, name) = (app_desk(), id.clone(), name.clone());
            run(
                job(move || {
                    if paper > 0 {
                        d.0.delete_paper(paper)?;
                        return Ok(format!("Removed {name} from all your devices."));
                    }
                    d.0.remove(&id);
                    Ok(format!(
                        "Removed {name} from this computer. The broker account was not touched."
                    ))
                }),
                |_| {},
            );
        },
    );
}

// ---- adding one -----------------------------------------------------------------

/// Paper or MT5: the one place either is added.
pub fn add() {
    let d = adw::Dialog::builder()
        .title("Add an account")
        .content_width(460)
        .build();
    let shut = d.downgrade();
    let pick = |title: &str, about: &str, f: fn()| {
        let shut = shut.clone();
        let b = gtk::Button::builder()
            .child(&row(
                &two(title, about),
                &[&gtk::Image::from_icon_name("go-next-symbolic")],
            ))
            .build();
        b.add_css_class("card");
        b.add_css_class("pad");
        b.connect_clicked(move |_| {
            if let Some(d) = shut.upgrade() {
                d.close();
            }
            if app().desk.signed_in() {
                f()
            } else {
                sign_in_then(f)
            }
        });
        b
    };
    let all = stack(
        12,
        &[
            &pick(
                "Paper account",
                "Pretend money at live prices. Nothing reaches a broker.",
                || paper_form(None),
            ),
            &pick(
                "MT5 account",
                "Demo or real money, straight from this computer to your broker.",
                || add_mt5(None),
            ),
        ],
    );
    if !app().desk.signed_in() {
        all.append(&quiet(&format!("You sign in to {} first.", brand())));
    }
    for m in [
        gtk::Box::set_margin_start,
        gtk::Box::set_margin_end,
        gtk::Box::set_margin_bottom,
        gtk::Box::set_margin_top,
    ] {
        m(&all, 18);
    }
    let v = adw::ToolbarView::new();
    v.add_top_bar(&adw::HeaderBar::new());
    v.set_content(Some(&all));
    d.set_child(Some(&v));
    d.present(Some(&app().front()));
}

fn add_mt5(known: Option<(i64, String)>) {
    let fixed = known.is_some();
    let (number, name) = known.map_or((String::new(), String::new()), |k| (k.0.to_string(), k.1));
    let login = entry("MT5 account number", &number);
    login.set_input_purpose(gtk::InputPurpose::Digits);
    let server = entry("Broker or server", &name);
    login.set_sensitive(!fixed);
    server.set_sensitive(!fixed);
    let password = secret("MT5 password");
    let nick = entry("Nickname (optional)", "");
    let view = Toggle::new(
        "View only",
        "Watch this account without the app ever placing, changing or closing a trade on it.",
        false,
    );
    // A build that never trades a broker account has nothing to choose.
    let asks = !talyon_desktop_ffi::BROKERS_VIEW_ONLY;
    view.row
        .set_visible(asks && looks_real(&name) && !name.is_empty());
    let g = group(
        "",
        if asks {
            "Connects this computer straight to your MT5 broker."
        } else {
            "Connects this computer straight to your MT5 broker. This version shows broker accounts without trading them. Trade them from the phone app or MetaTrader. Paper accounts trade here."
        },
    );
    g.add(&login);
    g.add(&server);
    let why = quiet("Type your broker’s name and pick the server. It is in the email from your broker, and in MT5 under your account name.");
    why.set_visible(!fixed);
    let found = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    found.add_css_class("boxed-list");
    found.set_visible(false);
    let h = group(
        "",
        &format!(
            "The password stays on this computer{}. {} never sees it.",
            if app().desk.keeps_secrets() {
                ", in your desktop’s keyring"
            } else {
                ""
            },
            brand()
        ),
    );
    h.add(&password);
    h.add(&nick);
    h.add(&view.row);
    let body = stack(12, &[&g, &why, &found, &h]);
    if let Some(a) = app().desk.active() {
        body.append(&quiet(&format!(
            "This leaves {}: connecting a new account disconnects it first.",
            a.name
        )));
    }
    body.append(&quiet(
        "Connecting never places a trade. The account starts disarmed.",
    ));

    // Looks for the broker a moment after the typing stops.
    let turn = Rc::new(Cell::new(0));
    let picked: Rc<RefCell<String>> = Rc::new(RefCell::new(name));
    let look = {
        let (server, why, found, view, picked, turn) = (
            server.clone(),
            why.clone(),
            found.clone(),
            view.clone(),
            picked.clone(),
            turn.clone(),
        );
        Rc::new(move || {
            let q = server.text().trim().to_string();
            view.row
                .set_visible(asks && !q.is_empty() && looks_real(&q));
            if *picked.borrow() == q {
                return;
            }
            turn.set(turn.get() + 1);
            let mine = turn.get();
            let (server, why, found, turn, picked) = (
                server.clone(),
                why.clone(),
                found.clone(),
                turn.clone(),
                picked.clone(),
            );
            glib::timeout_add_local_once(Duration::from_millis(350), move || {
                if turn.get() != mine {
                    return;
                }
                why.set_text("Searching…");
                let (d, asked) = (app_desk(), q.clone());
                work(
                    move || d.0.find_servers(&asked),
                    move |r| {
                        if turn.get() != mine {
                            return;
                        }
                        found.remove_all();
                        let offer =
                            |title: &str,
                             detail: &str,
                             then: String,
                             server_now: Option<Server>| {
                                let r = adw::ActionRow::builder()
                                    .title(glib::markup_escape_text(title))
                                    .subtitle(glib::markup_escape_text(detail))
                                    .activatable(true)
                                    .build();
                                let (server, picked, why, all) =
                                    (server.clone(), picked.clone(), why.clone(), found.clone());
                                r.connect_activated(move |_| {
                                if let Some(s) = &server_now {
                                    picked.replace(s.name.clone());
                                    why.set_text(&if s.reachable { s.detail() } else { format!("{} lists no address for this server, so it may not connect.", s.company) });
                                    all.set_visible(false);
                                }
                                server.set_text(&then);
                                server.set_position(-1);
                            });
                                found.append(&r);
                            };
                        match r {
                            Err(e) => why.set_text(&format!(
                                "Could not search brokers. {e} You can type the exact server name."
                            )),
                            Ok((servers, start)) => {
                                why.set_text(&match (servers.is_empty(), q.chars().count()) {
                                    (true, 0) => "Pick a broker, or type its name.".to_string(),
                                    (true, 1..=2) => "Type at least 3 letters.".into(),
                                    (true, _) => format!("No MT5 server found for “{q}”. Try the broker’s company name, or the exact server name from its email."),
                                    _ => "Pick your server.".into(),
                                });
                                if servers.is_empty() && q.chars().count() < 3 {
                                    start.iter().take(8).for_each(|(name, query)| {
                                        offer(name, "", query.clone(), None)
                                    });
                                }
                                servers.into_iter().take(12).for_each(|s| {
                                    offer(&s.name.clone(), &s.detail(), s.name.clone(), Some(s))
                                });
                            }
                        }
                        found.set_visible(found.first_child().is_some());
                    },
                );
            });
        })
    };
    let l = look.clone();
    server.connect_changed(move |_| l());
    if !fixed {
        picked.replace("\u{0}".into());
        look();
    }
    form(
        "Connect an MT5 account",
        &body,
        "Connect account",
        move || {
            let Ok(number) = login.text().trim().parse::<i64>() else {
                return Err("Enter your MT5 account number.".into());
            };
            let (server, password, name, only) = (
                server.text().trim().to_string(),
                password.text().to_string(),
                nick.text().to_string(),
                view.on() && view.row.is_visible(),
            );
            if server.is_empty() {
                return Err("Choose your server.".into());
            }
            if password.is_empty() {
                return Err("Enter your MT5 password.".into());
            }
            if name.trim().chars().count() > NICKNAME_MAX {
                return Err(format!(
                    "Use {NICKNAME_MAX} letters at most for the nickname."
                ));
            }
            let d = app_desk();
            Ok(job(move || {
                d.0.connect(number, &server, &password, &name, only)
                    .map(|a| {
                        format!(
                            "{} is saved on this computer. Logging in to the broker…",
                            a.name
                        )
                    })
            }))
        },
        || {},
    );
}

pub fn paper_form(edit: Option<&Paper>) {
    let n = |v: f64| {
        if v > 0.0 {
            money::plain(v)
        } else {
            String::new()
        }
    };
    let name = entry("Name", edit.map_or("My paper account", |p| &p.name));
    let start = edit.map_or(10_000.0, |p| p.balance);
    let balance = entry(
        if edit.is_some() {
            "Balance"
        } else {
            "Starting balance"
        },
        &money::plain(start),
    );
    let all: Vec<(&str, &str)> = CURRENCIES.iter().map(|c| (*c, *c)).collect();
    let currency = Choice::new("Currency", &all, edit.map_or("GBP", |p| &p.currency));
    currency.row.set_sensitive(edit.is_none());
    let leverage = entry(
        "Leverage, 1 to",
        &edit.map_or(100, |p| p.leverage).to_string(),
    );
    let g = group(
        "",
        "Pretend money at live prices. Nothing reaches a broker.",
    );
    g.add(&name);
    g.add(&balance);
    g.add(&currency.row);
    g.add(&leverage);
    let (day, total, target) = (
        entry("Daily loss, %", &n(edit.map_or(0.0, |p| p.daily_limit))),
        entry("Total loss, %", &n(edit.map_or(0.0, |p| p.max_limit))),
        entry("Target, %", &n(edit.map_or(0.0, |p| p.target))),
    );
    let h = group("Limits like a prop firm’s", "Leave them empty for none.");
    h.add(&day);
    h.add(&total);
    h.add(&target);
    let id = edit.map(|p| p.id);
    form(
        &edit.map_or("New paper account".to_string(), |p| {
            format!("Edit {}", p.name)
        }),
        &stack(16, &[&g, &h]),
        if edit.is_some() { "Save" } else { "Create it" },
        move || {
            let limit = |e: &adw::EntryRow| {
                if e.text().trim().is_empty() {
                    Ok(0.0)
                } else {
                    money::typed(&e.text())
                        .filter(|v| *v >= 0.0)
                        .ok_or("A limit is a number above 0, or empty for none.")
                }
            };
            let p = NewPaper {
                name: name.text().trim().into(),
                currency: currency.get(),
                balance: money::typed(&balance.text()).ok_or("Enter the balance as a number.")?,
                leverage: leverage
                    .text()
                    .trim()
                    .parse()
                    .map_err(|_| "Enter the leverage as a whole number.")?,
                daily_limit: limit(&day)?,
                max_limit: limit(&total)?,
                target: limit(&target)?,
            };
            if let Some(e) = p.problem() {
                return Err(e.into());
            }
            let d = app_desk();
            Ok(job(move || match id {
                Some(id) => {
                    d.0.edit_paper(id, &p, (p.balance - start).abs() > 1e-9)
                        .map(|()| "Saved.".into())
                }
                None => {
                    let made = d.0.add_paper(&p)?;
                    // Not opened over an account that is armed: that is the member's to say.
                    if d.0
                        .now()
                        .is_some_and(|t| t.state.armed && !t.account.paper())
                    {
                        return Ok(format!(
                            "{} is ready. Switch to it when you want to use it.",
                            made.name
                        ));
                    }
                    d.0.open_paper(&made)
                        .map(|a| format!("{} is in use. Pretend money at live prices.", a.name))
                }
            }))
        },
        || {},
    );
}

// ---- signing in -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Step {
    In,
    Create,
    Forgot,
    Reset,
}

pub fn sign_in() {
    sign_in_at(Step::In);
}

fn sign_in_at(step: Step) {
    show_sign_in(step, "", || {});
}

fn sign_in_then(f: fn()) {
    show_sign_in(Step::In, "", f);
}

fn show_sign_in(step: Step, known: &str, then: fn()) {
    let b = brand();
    let (name, email, code) = (
        entry("Your name", ""),
        entry("Email", known),
        entry("Code from the email", ""),
    );
    email.set_input_purpose(gtk::InputPurpose::Email);
    let password = secret(&if step == Step::Reset {
        "New password".to_string()
    } else {
        format!("{b} password")
    });
    let g = group(
        "",
        &match step {
            Step::In => format!("Your {b} password. This is not your MT5 password."),
            Step::Create => format!("Choose a password of at least 10 characters for {b}. This is not your MT5 password."),
            Step::Forgot => "We email you a code to choose a new password with.".into(),
            Step::Reset => "Type the code from the email, and a new password of at least 10 characters. Every device is signed out.".into(),
        },
    );
    if step == Step::Create {
        g.add(&name);
    }
    g.add(&email);
    if step == Step::Reset {
        g.add(&code);
    }
    if step != Step::Forgot {
        g.add(&password);
    }
    let body = stack(12, &[&g]);
    let here: Rc<RefCell<Option<glib::WeakRef<adw::Dialog>>>> = Rc::default();
    let to = |label: &str, step: Step| {
        let (here, email) = (here.clone(), email.clone());
        link(label, move || {
            if let Some(d) = here.borrow().as_ref().and_then(|d| d.upgrade()) {
                d.close();
            }
            show_sign_in(step, &email.text(), then);
        })
    };
    body.append(&match step {
        Step::In => wrapped(&[
            &to("Create an account", Step::Create),
            &to("Forgot your password?", Step::Forgot),
        ]),
        Step::Forgot => wrapped(&[
            &to("I have a code", Step::Reset),
            &to("Back to sign in", Step::In),
        ]),
        _ => wrapped(&[&to("Back to sign in", Step::In)]),
    });
    let (title, yes) = match step {
        Step::In => (format!("Sign in to {b}"), "Sign in"),
        Step::Create => (format!("Create your {b} account"), "Create account"),
        Step::Forgot => ("Reset your password".into(), "Email me a code"),
        Step::Reset => ("Choose a new password".into(), "Save new password"),
    };
    let wants: std::sync::Arc<std::sync::Mutex<Option<Challenge>>> = std::sync::Arc::default();
    let (w, mail) = (wants.clone(), email.clone());
    let d = form(
        &title,
        &body,
        yes,
        move || {
            let (d, w) = (app_desk(), w.clone());
            let (name, email, code, password) = (
                name.text().to_string(),
                email.text().trim().to_string(),
                code.text().to_string(),
                password.text().to_string(),
            );
            if let Some(e) = email_problem(&email) {
                return Err(e.into());
            }
            if matches!(step, Step::Create | Step::Reset) {
                if let Some(e) = password_problem(&password) {
                    return Err(e);
                }
            }
            match step {
                Step::In if password.is_empty() => Err("Enter your password.".into()),
                Step::Create if name.trim().is_empty() => Err("Enter your name.".into()),
                Step::Reset if code.trim().is_empty() => {
                    Err("Enter the code from the email.".into())
                }
                _ => Ok(job(move || {
                    match step {
                    Step::In => match d.0.sign_in(&email, &password)? {
                        None => Ok("Signed in.".into()),
                        Some(c) => {
                            *w.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
                            Ok(String::new())
                        }
                    },
                    Step::Create => d.0.register(&name, &email, &password).map(|()| "Your account is ready. Next, add a trading account.".into()),
                    Step::Forgot => d.0.forgot(&email).map(|()| format!("If {email} has an account, we have emailed it a code.")),
                    Step::Reset => d.0.reset_password(&email, &code, &password).map(|()| "Password changed, and every device signed out. Sign in with the new one.".into()),
                }
                })),
            }
        },
        move || match step {
            Step::Forgot => show_sign_in(Step::Reset, &mail.text(), then),
            Step::Reset => show_sign_in(Step::In, &mail.text(), then),
            _ => match wants.lock().unwrap_or_else(|e| e.into_inner()).take() {
                Some(c) => second_step(c, then),
                None => then(),
            },
        },
    );
    here.replace(Some(d.downgrade()));
}

/// The code after the password, for an account with two-step sign-in.
fn second_step(c: Challenge, then: fn()) {
    let named = |m: &str| match m {
        "email" => "A code by email",
        "recovery" => "A recovery code",
        _ => "My authenticator app",
    };
    let ways: Vec<(String, &str)> = c.methods.iter().map(|m| (m.clone(), named(m))).collect();
    let first = ways.first().map_or("totp".to_string(), |w| w.0.clone());
    let method = Choice::new("How to confirm it is you", &ways, &first);
    let code = entry("Code", "");
    let g = group("", "Your account asks for a second step.");
    if ways.len() > 1 {
        g.add(&method.row);
    }
    g.add(&code);
    let it = c.clone();
    let send = work_button(
        "Email me a code",
        move || {
            let (d, c) = (app_desk(), it.clone());
            Some(job(move || {
                d.0.email_code(&c)
                    .map(|()| "A code is on its way to your email.".into())
            }))
        },
        || {},
    );
    send.set_visible(first == "email");
    let s = send.clone();
    method.changed(move |m| s.set_visible(m == "email"));
    form(
        "One more step",
        &stack(12, &[&g, &wrapped(&[&send])]),
        "Verify",
        move || {
            let (d, c, m, code) = (app_desk(), c.clone(), method.get(), code.text().to_string());
            if code.trim().is_empty() {
                return Err("Type the code.".into());
            }
            Ok(job(move || {
                d.0.sign_in_code(&c, if m.is_empty() { "totp" } else { &m }, &code)
                    .map(|()| "Signed in.".into())
            }))
        },
        then,
    );
}
