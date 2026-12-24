//! The whole service layer against the real engine and a pretend hub. No
//! broker, and nothing leaves this computer.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::desk::{Desk, Event, Trading};
use super::host::{Answerer, Host, InProcess};
use super::keyring::{InMemory, Secrets};
use super::practice_hub::{self, Hub};
use crate::core::accounts::NewPaper;
use crate::core::engine_state::Trade;
use crate::core::markets::Quote;
use crate::core::order_draft::Draft;
use crate::core::orders::{Held, Lookup, State};

/// The library runs one engine at a time, so these take turns.
static ONE: Mutex<()> = Mutex::new(());

/// An MT5 account's config, run by the engine's own simulator instead.
struct Simulated;

impl Host for Simulated {
    fn start(&self, config: &str) -> Result<u16, String> {
        let mut c: Value = serde_json::from_str(config).unwrap();
        assert_eq!(c["transport"]["password"], "mt5-pass");
        c["transport"] = json!({ "kind": "sim" });
        c["fetch_news"] = json!(false);
        InProcess.start(&c.to_string())
    }
    fn start_paper(&self, config: &str, answer: Answerer) -> Result<u16, String> {
        InProcess.start_paper(config, answer)
    }
    fn stop(&self) {
        InProcess.stop();
    }
}

struct Rig {
    desk: Arc<Desk>,
    hub: Hub,
    told: Arc<Mutex<Vec<String>>>,
    secrets: Arc<InMemory>,
    root: PathBuf,
    _one: MutexGuard<'static, ()>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.desk.close();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn desk(
    hub: &Hub,
    root: &std::path::Path,
    secrets: Arc<InMemory>,
    told: Arc<Mutex<Vec<String>>>,
) -> Arc<Desk> {
    let mut brand = talyon_desktop_ffi::DesktopBrandProfile::open_core_default();
    brand.name = "Talyon".into();
    brand.hub_url = hub.base.clone();
    brand.hub_tenant = "talyon".into();
    let d = Desk::new(
        brand,
        root.into(),
        secrets,
        Arc::new(Simulated),
        Arc::new(move |e| {
            if let Event::Tell(w) = e {
                told.lock().unwrap().push(w);
            }
        }),
    );
    d.start();
    d
}

fn rig() -> Rig {
    let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let hub = practice_hub::start(0);
    let root =
        std::env::temp_dir().join(format!("talyon-linux-test-{}", crate::core::orders::uuid()));
    let (secrets, told) = (Arc::new(InMemory::default()), Arc::new(Mutex::new(vec![])));
    Rig {
        desk: desk(&hub, &root, secrets.clone(), told.clone()),
        hub,
        told,
        secrets,
        root,
        _one: one,
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn paper(r: &Rig) -> Trading {
    r.desk.sign_in("sam@example.com", "practice-pass").unwrap();
    let p = r
        .desk
        .add_paper(&NewPaper {
            name: "Practice".into(),
            currency: "GBP".into(),
            balance: 10_000.0,
            leverage: 100,
            daily_limit: 0.0,
            max_limit: 0.0,
            target: 0.0,
        })
        .unwrap();
    r.desk.open_paper(&p).unwrap();
    ready(r)
}

fn ready(r: &Rig) -> Trading {
    until("the account and its price", || {
        r.desk
            .now()
            .filter(|t| t.state.quote("XAUUSD").is_some() && t.state.spec("XAUUSD").is_some())
    })
}

fn draft(t: &Trading, buy: bool, price: Option<f64>) -> Draft {
    Draft::new(
        "XAUUSD",
        buy,
        price,
        &t.state.quote("XAUUSD").unwrap(),
        0.1,
        2,
    )
}

fn one_trade(r: &Rig) -> (Trading, Trade) {
    until("the trade", || {
        r.desk
            .now()
            .and_then(|t| t.state.positions.first().cloned().map(|p| (t, p)))
    })
}

#[test]
fn a_member_signs_in_with_a_code_and_a_wrong_one_is_refused() {
    let r = rig();
    assert!(r
        .desk
        .sign_in("sam@example.com", "nope")
        .unwrap_err()
        .to_lowercase()
        .contains("wrong"));
    r.hub.world.lock().unwrap().wants_code = true;
    let c = r
        .desk
        .sign_in("sam@example.com", "practice-pass")
        .unwrap()
        .unwrap();
    assert!(r.desk.sign_in_code(&c, "totp", "000000").is_err() && !r.desk.signed_in());
    r.desk.sign_in_code(&c, "totp", "123456").unwrap();
    until("the member's switches", || {
        r.desk.switches().filter(|s| s.contains("journal"))
    });
    assert!(r
        .secrets
        .get("session")
        .unwrap()
        .contains("practice-refresh"));
    // A restart is still signed in, without the password.
    let again = desk(&r.hub, &r.root, r.secrets.clone(), r.told.clone());
    assert!(again.signed_in());
    again.sign_out();
    assert!(r.secrets.get("session").is_none());
    again.close();
}

#[test]
fn an_order_without_a_stop_is_placed_changed_and_closed_on_a_paper_account() {
    let r = rig();
    let t = paper(&r);
    let q: Quote = t.state.quote("XAUUSD").unwrap();
    // Pretend money is armed for the member. Disarmed, the engine says no, and that is what is told.
    let t = until("arming by itself", || {
        r.desk.now().filter(|t| t.state.armed)
    });
    r.desk.disarm(&t).unwrap();
    let held = |t: &Trading, d: &Draft| Held::order(&t.account.id, d, "Buy gold");
    let no = r.desk.send(&t, &held(&t, &draft(&t, true, None)));
    assert_eq!(no.state, State::Refused, "{}", no.words);
    r.desk.arm(&t).unwrap();
    let t = until("arming", || r.desk.now().filter(|t| t.state.armed));
    let done = r.desk.send(&t, &held(&t, &draft(&t, true, None)));
    assert_eq!(done.state, State::Placed, "{}", done.words);
    let (t, p) = one_trade(&r);
    assert_eq!((p.sl, p.tp, p.volume), (0.0, 0.0, 0.1));
    // A stop is added only because it is asked for here.
    let sl = (q.bid * 0.98).round();
    let done = r.desk.send(
        &t,
        &Held::change(&t.account.id, &t.state, &p, p.edit(sl, 0.0, None), "Stop"),
    );
    assert_eq!(done.state, State::Placed, "{}", done.words);
    let (t, p) = until("the stop", || {
        Some(one_trade(&r)).filter(|(_, p)| p.sl == sl)
    });
    let done = r.desk.send(
        &t,
        &Held::change(&t.account.id, &t.state, &p, Trade::partial(0.05), "Half"),
    );
    assert_eq!(done.state, State::Placed, "{}", done.words);
    let (t, p) = until("the part", || {
        Some(one_trade(&r)).filter(|(_, p)| p.volume == 0.05)
    });
    let done = r.desk.send(
        &t,
        &Held::change(&t.account.id, &t.state, &p, p.close(), "Close"),
    );
    assert_eq!(done.state, State::Placed, "{}", done.words);
    until("nothing open", || {
        r.desk.now().filter(|t| t.state.positions.is_empty())
    });
    // The app's own candles come from the engine now.
    assert!(r.desk.shows_broker() && r.desk.bars("XAUUSD", "M5", 50, None).unwrap().len() >= 40);
}

#[test]
fn close_everything_names_what_is_still_open() {
    let r = rig();
    let t = paper(&r);
    r.desk.arm(&t).unwrap();
    let t = until("arming", || r.desk.now().filter(|t| t.state.armed));
    let q = t.state.quote("XAUUSD").unwrap();
    for d in [
        draft(&t, true, None),
        draft(&t, true, Some((q.bid * 0.97).round())),
    ] {
        let done = r.desk.send(&t, &Held::order(&t.account.id, &d, "x"));
        assert_eq!(done.state, State::Placed, "{}", done.words);
    }
    let (t, p) = until("both", || {
        Some(one_trade(&r)).filter(|(t, _)| t.state.orders.len() == 1)
    });
    r.hub.world.lock().unwrap().closed_market = "XAUUSD".into();
    let (closed, said) = r.desk.close_everything(&t);
    assert!(!closed, "{said}");
    // The engine's own words, whole: which trade, and why.
    assert!(
        said.contains(&format!("trade #{}", p.ticket)) && said.contains("market is closed"),
        "{said}"
    );
    assert!(
        said.ends_with("1 open trade and 0 waiting orders are still there."),
        "{said}"
    );
    r.hub.world.lock().unwrap().closed_market.clear();
    // It disarmed all the same, so what is left needs arming again, as it says.
    let t = until("disarming", || r.desk.now().filter(|t| !t.state.armed));
    r.desk.arm(&t).unwrap();
    let (closed, said) = r.desk.close_everything(&t);
    assert!(closed, "{said}");
    let t = until("nothing open", || {
        r.desk.now().filter(|t| t.state.trades().count() == 0)
    });
    assert!(!t.state.armed);
    // It stays off: the engine's own heartbeat would turn it on again.
    std::thread::sleep(Duration::from_secs(7));
    assert!(!ready(&r).state.armed);
}

#[test]
fn a_lost_answer_is_never_told_as_placed_twice() {
    let r = rig();
    let t = paper(&r);
    r.desk.arm(&t).unwrap();
    let t = until("arming", || r.desk.now().filter(|t| t.state.armed));
    r.hub.world.lock().unwrap().lose_answer = true;
    let done = r.desk.send(
        &t,
        &Held::order(&t.account.id, &draft(&t, false, None), "Sell gold"),
    );
    println!("lost: {done:?}");
    if done.state == State::Unknown {
        assert!(r.desk.waiting().is_some());
        until("an answer from the account", || {
            Some(r.desk.check(&r.desk.now()?).0).filter(|l| *l == Lookup::Settled)
        });
    } else {
        assert_eq!(done.state, State::Placed, "{}", done.words);
    }
    // Sent again with the same number, so there is one trade, not two.
    one_trade(&r);
    assert_eq!(
        r.hub.world.lock().unwrap().accounts[0]["positions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_paper_account_comes_back_after_a_restart_with_its_rules() {
    let r = rig();
    let t = paper(&r);
    r.desk
        .change_settings(&t, |s| s["allow_hedging"] = json!(true))
        .unwrap();
    until("the hub's copy", || {
        r.hub
            .world
            .lock()
            .unwrap()
            .configs
            .values()
            .next()
            .filter(|c| c.0 == 1 && c.1["allow_hedging"] == true)
            .map(|_| ())
    });
    r.desk.close();
    let again = desk(&r.hub, &r.root, r.secrets.clone(), r.told.clone());
    let t = until("the account", || again.now());
    assert_eq!(t.account.name, "Practice");
    assert_eq!(
        again.core(&t, "GET", "/settings", None).unwrap()["allow_hedging"],
        true
    );
    again.close();
}

#[test]
fn a_paper_accounts_own_limits_reach_the_hub_and_come_back() {
    let r = rig();
    let t = paper(&r);
    let mut rules = r.desk.core(&t, "GET", "/propguard", None).unwrap()["rules"].clone();
    rules["enabled"] = json!(true);
    rules["initial_balance"] = json!(10_000.0);
    r.desk.core(&t, "PUT", "/propguard", Some(&rules)).unwrap();
    until("the hub's copy", || {
        let w = r.hub.world.lock().unwrap();
        let c = w.configs.values().next()?;
        (c.1["prop_guard"]["enabled"] == true).then_some(())
    });
    r.desk.close();
    let again = desk(&r.hub, &r.root, r.secrets.clone(), r.told.clone());
    let t = until("the account", || again.now());
    let kept = again.core(&t, "GET", "/propguard", None).unwrap();
    assert_eq!(kept["rules"]["enabled"], true);
    assert_eq!(kept["rules"]["initial_balance"], 10_000.0);
    again.close();
}

#[test]
fn a_strategys_settings_can_be_varied() {
    use crate::core::strategies as st;
    let r = rig();
    let t = paper(&r);
    let s = st::new("s1", &["XAUUSD".into()]);
    let v = r
        .desk
        .core(
            &t,
            "POST",
            "/strategies/sweep/choices",
            Some(&json!({ "strategy": s, "symbol": "XAUUSD" })),
        )
        .unwrap();
    let all = st::to_vary(&v);
    assert!(all.len() >= 2, "{v}");
    let side = st::side(&all, all[0]["key"].as_str().unwrap());
    assert!(side["values"][0].is_number(), "{side}");
    r.desk.close();
}

#[test]
fn switching_accounts_never_carries_an_order_across() {
    let r = rig();
    let old = paper(&r);
    let a = r
        .desk
        .connect(1, "Sim-Demo", "mt5-pass", "My demo", false)
        .unwrap();
    assert_eq!(
        r.secrets.get(&format!("mt5-password:{}", a.id)).as_deref(),
        Some("mt5-pass")
    );
    let done = r.desk.send(
        &old,
        &Held::order(&old.account.id, &draft(&old, true, None), "x"),
    );
    assert_eq!(done.state, State::Refused);
    assert!(done.words.contains("changed"));
    let t = until("the demo account", || {
        r.desk.now().filter(|t| t.account.id == a.id)
    });
    assert_eq!(
        (t.state.login, t.account.name.as_str(), t.state.armed),
        (1, "My demo", false)
    );
    // The password is in the keyring only.
    fn look(dir: &std::path::Path) {
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            if f.path().is_dir() {
                look(&f.path());
            } else {
                assert!(
                    !String::from_utf8_lossy(&std::fs::read(f.path()).unwrap_or_default())
                        .contains("mt5-pass"),
                    "{:?}",
                    f.path()
                );
            }
        }
    }
    look(&r.root);
    r.desk.remove(&a.id);
    assert!(
        r.desk.active().is_none() && r.secrets.get(&format!("mt5-password:{}", a.id)).is_none()
    );
}

#[test]
fn the_chart_is_the_same_on_every_app_and_a_copied_chart_follows_its_owner() {
    use crate::core::chart_sync::{merge, take, Changed};
    use crate::core::chart_view::AppState;
    use crate::core::drawings::{Drawing, Kind, Set};

    let r = rig();
    r.desk.sign_in("sam@example.com", "practice-pass").unwrap();
    let phone = json!({ "chart_scale": "log", "phone_only": { "x": 1.1 }, "drawings": { "XAUUSD": [{ "id": "p", "tool": "text", "text": "From the phone", "points": [{ "time": 10, "price": 4000.1 }] }, { "id": "k", "tool": "pitchfork" }] } });
    r.hub.world.lock().unwrap().charts = (3, phone);
    let mut me = AppState::default();
    let line = Drawing::new(Kind::Horizontal, 20, 4010.5);
    me.drawings
        .insert("XAUUSD".into(), Set::of(vec![line.clone()]).to_json());
    let sync = |me: &mut AppState| {
        let was = me.clone();
        let news = r
            .desk
            .edit_workspace(|saved| Ok(merge(saved, &was, 7)))
            .unwrap();
        take(me, &was, news)
    };
    let first = sync(&mut me);
    assert!(first.view && me.panes[0].view.log);
    assert_eq!(
        Set::read(&me.drawings["XAUUSD"])
            .items
            .iter()
            .map(|d| d.words.as_str())
            .collect::<Vec<_>>(),
        ["From the phone", ""]
    );
    {
        let w = r.hub.world.lock().unwrap();
        assert_eq!(
            (w.charts.0, &w.charts.1["phone_only"]),
            (4, &json!({ "x": 1.1 }))
        );
        assert_eq!(
            w.charts.1["drawings"]["XAUUSD"][1],
            json!({ "id": "k", "tool": "pitchfork" })
        );
        assert_eq!(w.charts.1["drawings"]["XAUUSD"][2]["id"], json!(line.id));
    }
    // With nothing new on either side, nothing is saved.
    assert_eq!(sync(&mut me), Changed::default());
    assert_eq!(r.hub.world.lock().unwrap().charts.0, 4);

    // Alex's drawings are only on the chart once they are copied.
    r.desk.refresh_copied().unwrap();
    assert!(r.desk.copied("XAUUSD", "M15").is_empty());
    assert!(!r
        .desk
        .change_chart("PUT", "/v1/charts/1/copy?expected_version=9", None)
        .unwrap());
    assert!(r
        .desk
        .change_chart("PUT", "/v1/charts/1/copy?expected_version=1", None)
        .unwrap());
    let words = |tf: &str| {
        r.desk
            .copied("XAUUSD", tf)
            .into_iter()
            .map(|d| d.words)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (words("M15"), words("H1")),
        (
            vec![
                "Weekly high".into(),
                "Demand".into(),
                "Wait for the close".into()
            ],
            vec!["Weekly high".to_string(), "Demand".into()]
        )
    );
    assert!(r.desk.copied("EURUSD", "M15").is_empty());
    {
        let mut w = r.hub.world.lock().unwrap();
        w.shared[0]["drawings"][0]["text"] = json!("Moved up");
        w.shared[0]["version"] = json!(2);
    }
    r.desk.refresh_copied().unwrap();
    assert_eq!(words("H1")[0], "Moved up");
    r.desk.sign_out();
    assert!(r.desk.copied("XAUUSD", "M15").is_empty());
}
