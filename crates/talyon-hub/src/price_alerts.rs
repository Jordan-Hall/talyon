//! A member's price alerts, kept by the hub so an alert set on any device is
//! the member's alert everywhere (docs/HUB.md, Price alerts).
//!
//! Three things live here:
//!
//! - the list: each member's own rules (`talyon_core::alert_rules`), by user id
//!   only, in their brand; every edit is a new version;
//! - the claim: a device that saw an alert fire asks here before it
//!   notifies, and so does the backstop. The first claim of one move wins;
//!   the other is told not to notify. Times are the hub's own clock, not the
//!   broker's, so a phone and the hub compare like with like;
//! - the backstop ([`Watch`]): the same rule on the hub's own prices (the
//!   desk's quotes, the order-flow marks for Bitcoin), so an alert still
//!   fires while the member's phone is asleep. Its prices can differ slightly
//!   from the member's broker; apps say so in one line in their settings.
//!
//! Charts and trading never come through here: they stay on the phone, direct
//! from the broker.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::storage::{Connection, OptionalExtension, params, q};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use talyon_core::alert_rules::{self as rules, AlertRule, Fire, Outcome, RuleState};

use crate::store::User;

/// Alerts one member may keep.
pub const MAX_PER_MEMBER: usize = 200;
/// Alert writes (and claims) per member per minute.
pub const WRITES_PER_MINUTE: u32 = 120;
/// Triggers kept per alert version for the history and dedupe.
const KEEP_TRIGGERS: i64 = 50;

#[derive(Debug)]
pub enum Refusal {
    Bad(String),
    NotFound,
    Db(crate::storage::Error),
}

impl From<crate::storage::Error> for Refusal {
    fn from(e: crate::storage::Error) -> Self {
        Refusal::Db(e)
    }
}

/// An alert as every app's list shows it.
#[derive(Debug, Clone, Serialize)]
pub struct AlertOut {
    #[serde(flatten)]
    pub rule: AlertRule,
    /// watching, paused, fired or expired.
    pub status: &'static str,
    pub fired_count: i64,
    pub last_fired_ms: Option<i64>,
    /// An order-flow alert while the live order flow is down: it cannot fire
    /// until the feed is back, and starts again by itself then. `status`
    /// stays the member's own choice.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub flow_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_note: Option<&'static str>,
}

/// What an order-flow alert says while the live order flow is down.
pub const FLOW_PAUSED_NOTE: &str = "Paused: no live order flow";

/// Marks the order-flow alerts in a list as paused when the live order flow
/// is down.
pub fn mark_flow_paused(list: &mut [AlertOut], flow_live: bool) {
    for a in list.iter_mut().filter(|a| a.rule.is_orderflow()) {
        a.flow_paused = !flow_live;
        a.flow_note = (!flow_live).then_some(FLOW_PAUSED_NOTE);
    }
}

/// Whether order-flow alerts are paused because the live feed is down. The
/// hub tells members once when they pause; they resume by themselves.
#[derive(Default)]
pub struct FlowPause {
    live: Mutex<Option<bool>>,
}

/// A change in the live order flow that members' alerts follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowChange {
    Paused,
    Resumed,
}

impl FlowPause {
    /// The feed's state now. The first look only learns it (a restart sends
    /// no notice); after that each change is reported once.
    pub fn observe(&self, live: bool) -> Option<FlowChange> {
        let mut was = self.live.lock().unwrap();
        let before = was.replace(live);
        match (before, live) {
            (Some(true), false) => Some(FlowChange::Paused),
            (Some(false), true) => Some(FlowChange::Resumed),
            _ => None,
        }
    }

    pub fn paused(&self) -> bool {
        *self.live.lock().unwrap() == Some(false)
    }
}

/// The one notice of a pause, to each member with an order-flow alert.
pub fn flow_pause_note() -> crate::push::PushNote {
    crate::push::PushNote {
        event_id: 0,
        channel_id: 0,
        kind: "alert_pause".into(),
        title: "Order-flow alerts paused".into(),
        body: "Live order flow has stopped, so your order-flow alerts are paused. They start again by themselves when it is back.".into(),
        image_url: None,
        alert: None,
    }
}

/// Members with an order-flow alert they have not paused themselves, in a
/// brand with order flow on: who hears of a pause, each once.
pub fn flow_alert_members(
    c: &Connection,
    orderflow_on: impl Fn(i64, &str) -> bool,
) -> crate::storage::Result<Vec<i64>> {
    let mut users: Vec<i64> = watched(c, true)?
        .into_iter()
        .filter(|(u, t, j)| orderflow_on(*u, t) && read_rule(j).is_some_and(|r| !r.paused))
        .map(|(u, _, _)| u)
        .collect();
    users.sort_unstable();
    users.dedup();
    Ok(users)
}

fn read_rule(json: &str) -> Option<AlertRule> {
    serde_json::from_str(json).ok()
}

fn load(c: &Connection, user_id: i64, id: &str) -> crate::storage::Result<Option<AlertRule>> {
    Ok(c.query_row(
        q(
            "SELECT rule FROM price_alerts WHERE user_id = ?1 AND id = ?2",
            "SELECT VALUE rule FROM price_alerts WHERE user_id = $p1 AND ident = $p2",
        ),
        params![user_id, id],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .and_then(|j| read_rule(&j)))
}

/// Notified triggers of this version: (count, newest hub time).
fn fired(
    c: &Connection,
    user_id: i64,
    id: &str,
    version: i64,
) -> crate::storage::Result<(i64, Option<i64>)> {
    c.query_row(
        q("SELECT COUNT(*), MAX(claimed_ms) FROM price_alert_triggers WHERE user_id = ?1 AND alert_id = ?2 AND version = ?3 AND notified = 1",
          "LET $at = (SELECT VALUE claimed_ms FROM price_alert_triggers WHERE user_id = $p1 AND alert_id = $p2 AND version = $p3 AND notified = 1);
           RETURN [[count($at), IF count($at) > 0 { math::max($at) } ELSE { NONE }]]"),
        params![user_id, id, version],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

fn out(
    c: &Connection,
    user_id: i64,
    rule: AlertRule,
    now_ms: i64,
) -> crate::storage::Result<AlertOut> {
    let (count, last) = fired(c, user_id, &rule.id, rule.version)?;
    let status = if rule.repeat == rules::Repeat::Once && count > 0 {
        "fired"
    } else if rule.expires_ms.is_some_and(|e| now_ms >= e) {
        "expired"
    } else if rule.paused {
        "paused"
    } else {
        "watching"
    };
    Ok(AlertOut {
        rule,
        status,
        fired_count: count,
        last_fired_ms: last,
        flow_paused: false,
        flow_note: None,
    })
}

/// The caller's alerts, oldest first.
pub fn list(c: &Connection, user: &User, now_ms: i64) -> crate::storage::Result<Vec<AlertOut>> {
    let rows: Vec<String> = {
        let mut st = c.prepare(q(
            "SELECT rule FROM price_alerts WHERE user_id = ?1 AND tenant_id = ?2 ORDER BY created_ms, id",
            "SELECT VALUE rule FROM (SELECT rule, created_ms, ident FROM price_alerts WHERE user_id = $p1 AND tenant_id = $p2 ORDER BY created_ms, ident)",
        ))?;
        let rows = st.query_map(params![user.id, user.tenant_id], |r| r.get(0))?;
        rows.collect::<crate::storage::Result<_>>()?
    };
    rows.iter()
        .filter_map(|j| read_rule(j))
        .map(|r| out(c, user.id, r, now_ms))
        .collect()
}

pub fn one(
    c: &Connection,
    user: &User,
    id: &str,
    now_ms: i64,
) -> crate::storage::Result<Option<AlertOut>> {
    load(c, user.id, id)?
        .map(|r| out(c, user.id, r, now_ms))
        .transpose()
}

/// A rule from a form: the derived fields dropped, the id, times and version
/// set by the hub (`id` from the path for an edit).
pub fn parse(
    v: Value,
    id: Option<&str>,
    version: i64,
    created_ms: i64,
    now_ms: i64,
) -> Result<AlertRule, String> {
    let Value::Object(mut fields) = v else {
        return Err("send the alert as a JSON object".into());
    };
    for derived in ["status", "fired_count", "last_fired_ms"] {
        fields.remove(derived);
    }
    let id = id
        .map(str::to_string)
        .or_else(|| {
            fields
                .get("id")
                .and_then(|i| i.as_str())
                .map(str::to_string)
        })
        .filter(|i| !i.trim().is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    fields.insert("id".into(), json!(id));
    fields.insert("version".into(), json!(version));
    fields.insert("created_ms".into(), json!(created_ms));
    fields.insert("updated_ms".into(), json!(now_ms));
    let rule: AlertRule = serde_json::from_value(Value::Object(fields))
        .map_err(|e| format!("invalid price alert: {e}"))?;
    rule.validate()?;
    Ok(rule)
}

fn save(c: &Connection, user: &User, rule: &AlertRule) -> crate::storage::Result<()> {
    c.execute(
        q("INSERT INTO price_alerts (user_id, id, tenant_id, symbol, market, rule, version, created_ms, updated_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (user_id, id) DO UPDATE SET symbol = excluded.symbol, market = excluded.market,
             rule = excluded.rule, version = excluded.version, updated_ms = excluded.updated_ms",
          "LET $r = (SELECT VALUE id FROM price_alerts WHERE user_id = $p1 AND ident = $p2)[0];
           IF $r = NONE {
               CREATE price_alerts SET user_id = $p1, ident = $p2, tenant_id = $p3, symbol = $p4, market = $p5, rule = $p6,
                   version = $p7, created_ms = $p8, updated_ms = $p9
           } ELSE {
               UPDATE $r SET symbol = $p4, market = $p5, rule = $p6, version = $p7, updated_ms = $p9
           }"),
        params![user.id, rule.id, user.tenant_id, rule.symbol, rules::canonical_symbol(&rule.symbol),
            serde_json::to_string(rule).expect("rule json"), rule.version, rule.created_ms, rule.updated_ms],
    )?;
    Ok(())
}

/// A new alert. `orderflow` is whether the caller's brand has order flow on.
pub fn create(
    c: &Connection,
    user: &User,
    v: Value,
    orderflow: bool,
    now_ms: i64,
) -> Result<AlertRule, Refusal> {
    let rule = parse(v, None, 1, now_ms, now_ms).map_err(Refusal::Bad)?;
    if rule.is_orderflow() && !orderflow {
        return Err(Refusal::Bad(
            "Order-flow alerts are not on for your brand".into(),
        ));
    }
    if load(c, user.id, &rule.id)?.is_some() {
        return Err(Refusal::Bad("An alert with this id already exists".into()));
    }
    let n: i64 = c.query_row(
        q(
            "SELECT COUNT(*) FROM price_alerts WHERE user_id = ?1",
            "RETURN count(SELECT VALUE id FROM price_alerts WHERE user_id = $p1)",
        ),
        [user.id],
        |r| r.get(0),
    )?;
    if n as usize >= MAX_PER_MEMBER {
        return Err(Refusal::Bad(format!(
            "You can keep up to {MAX_PER_MEMBER} price alerts. Remove one first."
        )));
    }
    save(c, user, &rule)?;
    Ok(rule)
}

/// Edit, pause, resume or move one alert: always a new version.
pub fn update(
    c: &Connection,
    user: &User,
    id: &str,
    v: Value,
    orderflow: bool,
    now_ms: i64,
) -> Result<AlertRule, Refusal> {
    let old = load(c, user.id, id)?.ok_or(Refusal::NotFound)?;
    let rule = parse(v, Some(id), old.version + 1, old.created_ms, now_ms).map_err(Refusal::Bad)?;
    if rule.is_orderflow() && !orderflow {
        return Err(Refusal::Bad(
            "Order-flow alerts are not on for your brand".into(),
        ));
    }
    save(c, user, &rule)?;
    Ok(rule)
}

pub fn delete(c: &Connection, user: &User, id: &str) -> crate::storage::Result<bool> {
    c.execute(
        q(
            "DELETE FROM price_alert_triggers WHERE user_id = ?1 AND alert_id = ?2",
            "DELETE price_alert_triggers WHERE user_id = $p1 AND alert_id = $p2",
        ),
        params![user.id, id],
    )?;
    Ok(c.execute(
        q(
            "DELETE FROM price_alerts WHERE user_id = ?1 AND id = ?2",
            "DELETE price_alerts WHERE user_id = $p1 AND ident = $p2 RETURN BEFORE",
        ),
        params![user.id, id],
    )? > 0)
}

/// A device saying "this alert fired here".
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimIn {
    pub trigger_id: String,
    pub version: i64,
    /// When the device saw it (its broker's clock): kept, not compared.
    #[serde(default)]
    pub at_ms: i64,
    #[serde(default)]
    pub price: Option<f64>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Claim {
    /// Whether the claimant should notify.
    pub notify: bool,
    /// first, repeat (the same claim again), duplicate (someone else told
    /// the member of this move) or stale (the alert has changed since).
    pub reason: &'static str,
}

/// Decide who tells the member of one firing. Run inside one transaction:
/// two claims of the same move cannot both win.
pub fn claim(
    c: &Connection,
    user_id: i64,
    alert_id: &str,
    input: &ClaimIn,
    source: &str,
    now_ms: i64,
) -> Result<Claim, Refusal> {
    if input.trigger_id.is_empty() || input.trigger_id.len() > 200 {
        return Err(Refusal::Bad("invalid trigger id".into()));
    }
    let rule = load(c, user_id, alert_id)?.ok_or(Refusal::NotFound)?;
    let seen: Option<bool> = c
        .query_row(
            q("SELECT notified FROM price_alert_triggers WHERE user_id = ?1 AND trigger_id = ?2",
              "SELECT VALUE notified FROM price_alert_triggers WHERE user_id = $p1 AND trigger_id = $p2"),
            params![user_id, input.trigger_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(notified) = seen {
        return Ok(Claim {
            notify: notified,
            reason: "repeat",
        });
    }
    if input.version != rule.version {
        return Ok(Claim {
            notify: false,
            reason: "stale",
        });
    }
    let earlier: Vec<i64> = {
        let mut st = c.prepare(q(
            "SELECT claimed_ms FROM price_alert_triggers WHERE user_id = ?1 AND alert_id = ?2 AND version = ?3 AND notified = 1",
            "SELECT VALUE claimed_ms FROM price_alert_triggers WHERE user_id = $p1 AND alert_id = $p2 AND version = $p3 AND notified = 1",
        ))?;
        let rows = st.query_map(params![user_id, alert_id, rule.version], |r| r.get(0))?;
        rows.collect::<crate::storage::Result<_>>()?
    };
    let notify = rules::claim_allowed(&rule, &earlier, now_ms);
    c.execute(
        q("INSERT INTO price_alert_triggers (user_id, trigger_id, alert_id, version, at_ms, claimed_ms, price, source, notified)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
          "CREATE price_alert_triggers SET user_id = $p1, trigger_id = $p2, alert_id = $p3, version = $p4, at_ms = $p5, claimed_ms = $p6,
         price = $p7, source = $p8, notified = $p9"),
        params![user_id, input.trigger_id, alert_id, rule.version, input.at_ms, now_ms, input.price, source, notify],
    )?;
    c.execute(
        q("DELETE FROM price_alert_triggers WHERE user_id = ?1 AND alert_id = ?2 AND rowid NOT IN
            (SELECT rowid FROM price_alert_triggers WHERE user_id = ?1 AND alert_id = ?2 ORDER BY claimed_ms DESC LIMIT ?3)",
          "LET $keep = (SELECT id, claimed_ms FROM price_alert_triggers WHERE user_id = $p1 AND alert_id = $p2 ORDER BY claimed_ms DESC LIMIT $p3).id;
           DELETE price_alert_triggers WHERE user_id = $p1 AND alert_id = $p2 AND id NOT IN $keep RETURN BEFORE"),
        params![user_id, alert_id, KEEP_TRIGGERS],
    )?;
    Ok(Claim {
        notify,
        reason: if notify { "first" } else { "duplicate" },
    })
}

/// A firing the backstop won: push it to the member.
#[derive(Debug, Clone)]
pub struct Due {
    pub user_id: i64,
    pub tenant_id: String,
    pub rule: AlertRule,
    pub fire: Fire,
    pub trigger_id: String,
}

impl Due {
    pub fn note(&self) -> crate::push::PushNote {
        let (title, body) = self.rule.fire_text(&self.fire);
        crate::push::PushNote {
            event_id: 0,
            channel_id: 0,
            kind: "price_alert".into(),
            title,
            body,
            image_url: None,
            alert: Some(crate::push::AlertPush {
                id: self.rule.id.clone(),
                symbol: self.rule.symbol.clone(),
                trigger_id: self.trigger_id.clone(),
                sound: self.rule.sound.clone(),
            }),
        }
    }
}

/// The backstop: what each alert remembers between the hub's own quotes.
/// Held in memory; after a restart the first quote only learns the side.
#[derive(Default)]
pub struct Watch {
    states: Mutex<HashMap<(i64, String), RuleState>>,
}

type Row = (i64, String, String);

fn watched(c: &Connection, orderflow: bool) -> crate::storage::Result<Vec<Row>> {
    let mut st = c.prepare(q(
        "SELECT user_id, tenant_id, rule FROM price_alerts",
        "SELECT VALUE [user_id, tenant_id, rule] FROM price_alerts",
    ))?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows
        .collect::<crate::storage::Result<Vec<Row>>>()?
        .into_iter()
        .filter(|(_, _, j)| read_rule(j).is_some_and(|r| r.is_orderflow() == orderflow))
        .collect())
}

impl Watch {
    fn run(
        &self,
        c: &Connection,
        rows: Vec<Row>,
        now_ms: i64,
        mut step: impl FnMut(&AlertRule, &mut RuleState) -> Option<Outcome>,
    ) -> crate::storage::Result<Vec<Due>> {
        let mut states = self.states.lock().unwrap();
        let mut due = Vec::new();
        for (user_id, tenant_id, json) in rows {
            let Some(rule) = read_rule(&json) else {
                continue;
            };
            let key = (user_id, rule.id.clone());
            let state = states.entry(key).or_default();
            if state.version != rule.version {
                *state = RuleState {
                    version: rule.version,
                    ..RuleState::default()
                };
            }
            // A "once" alert someone already told the member of is done here too.
            if rule.repeat == rules::Repeat::Once
                && state.finished.is_none()
                && fired(c, user_id, &rule.id, rule.version)?.0 > 0
            {
                state.finished = Some(rules::Finished::Fired);
            }
            let Some(Outcome::Fired(fire)) = step(&rule, state) else {
                continue;
            };
            let trigger_id = format!("hub:{}", rules::trigger_id(&rule, fire.at_ms));
            let input = ClaimIn {
                trigger_id: trigger_id.clone(),
                version: rule.version,
                at_ms: fire.at_ms,
                price: Some(fire.price),
            };
            match claim(c, user_id, &rule.id, &input, "hub", now_ms) {
                Ok(Claim { notify: true, .. }) => due.push(Due {
                    user_id,
                    tenant_id,
                    rule,
                    fire,
                    trigger_id,
                }),
                Ok(_) | Err(Refusal::NotFound) | Err(Refusal::Bad(_)) => {}
                Err(Refusal::Db(e)) => return Err(e),
            }
        }
        Ok(due)
    }

    /// The hub's latest prices, `(symbol, mid, quoted at)` in the feed's own
    /// names. An alert is checked only against its own market's fresh price.
    pub fn on_prices(
        &self,
        c: &Connection,
        prices: &[(String, f64, i64)],
        now_ms: i64,
    ) -> crate::storage::Result<Vec<Due>> {
        let by_market: HashMap<String, (f64, i64)> = prices
            .iter()
            .map(|(s, p, t)| (rules::canonical_symbol(s), (*p, *t)))
            .collect();
        let rows = watched(c, false)?;
        let rows: Vec<Row> = rows
            .into_iter()
            .filter(|(_, _, j)| {
                read_rule(j)
                    .is_some_and(|r| by_market.contains_key(&rules::canonical_symbol(&r.symbol)))
            })
            .collect();
        self.run(c, rows, now_ms, |rule, state| {
            let (price, at) = by_market.get(&rules::canonical_symbol(&rule.symbol))?;
            Some(rules::evaluate_price(rule, state, *price, *at))
        })
    }

    /// One order-flow mark on Bitcoin, for members whose brand has order flow on.
    pub fn on_mark(
        &self,
        c: &Connection,
        mark: &str,
        price: f64,
        qty: f64,
        at_ms: i64,
        now_ms: i64,
        orderflow_on: impl Fn(i64, &str) -> bool,
    ) -> crate::storage::Result<Vec<Due>> {
        let rows: Vec<Row> = watched(c, true)?
            .into_iter()
            .filter(|(u, t, _)| orderflow_on(*u, t))
            .collect();
        self.run(c, rows, now_ms, |rule, state| {
            Some(rules::evaluate_mark(rule, state, mark, price, qty, at_ms))
        })
    }

    /// Forget alerts that are gone.
    pub fn prune(&self, c: &Connection) -> crate::storage::Result<()> {
        let live: Vec<(i64, String)> = {
            let mut st = c.prepare(q(
                "SELECT user_id, id FROM price_alerts",
                "SELECT VALUE [user_id, ident] FROM price_alerts",
            ))?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<crate::storage::Result<_>>()?
        };
        self.states.lock().unwrap().retain(|k, _| live.contains(k));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(c: &Connection) -> User {
        let id = crate::store::create_user(c, "talyon", "m@x.test", "M", "x", "customer").unwrap();
        crate::store::user_by_id(c, id).unwrap().unwrap()
    }

    fn db() -> Connection {
        crate::db::open_in_memory().unwrap()
    }

    #[test]
    fn edits_are_new_versions_and_a_member_sees_only_their_own() {
        let c = db();
        let me = member(&c);
        let r = create(
            &c,
            &me,
            json!({"symbol":"XAUUSDm","trigger":{"type":"above","level":2400}}),
            false,
            10,
        )
        .unwrap();
        assert_eq!((r.version, r.created_ms), (1, 10));
        let moved = update(
            &c,
            &me,
            &r.id,
            json!({"symbol":"XAUUSDm","trigger":{"type":"above","level":2410},"paused":true}),
            false,
            20,
        )
        .unwrap();
        assert_eq!(
            (moved.version, moved.created_ms, moved.updated_ms),
            (2, 10, 20)
        );
        let listed = list(&c, &me, 30).unwrap();
        assert_eq!((listed.len(), listed[0].status), (1, "paused"));
        assert!(
            create(
                &c,
                &me,
                json!({"symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"}}),
                false,
                10
            )
            .is_err()
        );
        assert!(
            create(
                &c,
                &me,
                json!({"symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"}}),
                true,
                10
            )
            .is_ok()
        );
        let stranger = User {
            id: me.id + 999,
            ..me.clone()
        };
        assert!(list(&c, &stranger, 30).unwrap().is_empty());
        assert!(matches!(
            update(
                &c,
                &stranger,
                &r.id,
                json!({"symbol":"XAUUSD","trigger":{"type":"above","level":1}}),
                false,
                40
            ),
            Err(Refusal::NotFound)
        ));
        assert!(!delete(&c, &stranger, &r.id).unwrap());
        assert!(delete(&c, &me, &r.id).unwrap());
    }

    #[test]
    fn one_move_seen_by_the_phone_and_the_hub_notifies_once() {
        let c = db();
        let me = member(&c);
        let r = create(&c, &me, json!({"id":"a","symbol":"XAUUSD","trigger":{"type":"cross","level":100},"repeat":"every","cooldown_ms":0}), false, 1).unwrap();
        let phone = ClaimIn {
            trigger_id: "a:1:1000".into(),
            version: 1,
            at_ms: 1_000,
            price: Some(101.0),
        };
        assert_eq!(
            claim(&c, me.id, "a", &phone, "device", 60_000).unwrap(),
            Claim {
                notify: true,
                reason: "first"
            }
        );
        // A retry of the same claim gets the same answer.
        assert_eq!(
            claim(&c, me.id, "a", &phone, "device", 60_500)
                .unwrap()
                .notify,
            true
        );
        // The backstop sees the same move on its feed seconds later.
        let watch = Watch::default();
        watch
            .on_prices(&c, &[("XAUUSD".into(), 99.0, 50_000)], 50_000)
            .unwrap();
        let due = watch
            .on_prices(&c, &[("XAUUSD".into(), 101.0, 60_100)], 60_100)
            .unwrap();
        assert!(due.is_empty(), "the phone already told the member");
        // A later move is a new notification.
        assert!(
            watch
                .on_prices(&c, &[("XAUUSD".into(), 99.0, 200_000)], 200_000)
                .unwrap()
                .len()
                == 1
        );
        let out = one(&c, &me, &r.id, 200_001).unwrap().unwrap();
        assert_eq!((out.fired_count, out.status), (2, "watching"));
        // The phone's claim of that move comes too late to notify again.
        let late = ClaimIn {
            trigger_id: "a:1:199000".into(),
            version: 1,
            at_ms: 199_000,
            price: None,
        };
        assert_eq!(
            claim(&c, me.id, "a", &late, "device", 201_000).unwrap(),
            Claim {
                notify: false,
                reason: "duplicate"
            }
        );
        // An edited alert ignores claims made for the old version.
        update(
            &c,
            &me,
            "a",
            json!({"symbol":"XAUUSD","trigger":{"type":"cross","level":120}}),
            false,
            300_000,
        )
        .unwrap();
        let stale = ClaimIn {
            trigger_id: "a:1:300500".into(),
            version: 1,
            at_ms: 0,
            price: None,
        };
        assert_eq!(
            claim(&c, me.id, "a", &stale, "device", 300_500)
                .unwrap()
                .reason,
            "stale"
        );
    }

    #[test]
    fn the_backstop_fires_a_once_alert_once_and_skips_other_markets_and_paused() {
        let c = db();
        let me = member(&c);
        create(&c, &me, json!({"id":"g","symbol":"XAUUSDm","trigger":{"type":"above","level":2400},"note":"London"}), false, 1).unwrap();
        create(&c, &me, json!({"id":"p","symbol":"XAUUSD","trigger":{"type":"above","level":2400},"paused":true}), false, 1).unwrap();
        create(
            &c,
            &me,
            json!({"id":"b","symbol":"BTCUSD","trigger":{"type":"below","level":50000}}),
            false,
            1,
        )
        .unwrap();
        let watch = Watch::default();
        let due = watch
            .on_prices(&c, &[("XAUUSD".into(), 2401.0, 10)], 10)
            .unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].rule.id, "g");
        let note = due[0].note();
        assert_eq!(
            (note.kind.as_str(), note.title.as_str()),
            ("price_alert", "Gold price alert")
        );
        assert!(note.body.ends_with("London"));
        assert!(note.collapse_id().starts_with("alert-") && note.collapse_id().len() <= 64);
        assert!(
            watch
                .on_prices(&c, &[("XAUUSD".into(), 2399.0, 20)], 20)
                .unwrap()
                .is_empty()
        );
        assert!(
            watch
                .on_prices(&c, &[("XAUUSD".into(), 2402.0, 30)], 30)
                .unwrap()
                .is_empty(),
            "once means once"
        );
        // A fresh watcher (a hub restart) still knows the member was told.
        assert!(
            Watch::default()
                .on_prices(&c, &[("XAUUSD".into(), 2402.0, 40)], 40)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn order_flow_alerts_pause_once_and_resume_by_themselves() {
        let pause = FlowPause::default();
        // A restart only learns the state: no notice, even if it is down.
        assert_eq!(pause.observe(false), None);
        assert!(pause.paused());
        assert_eq!(pause.observe(true), Some(FlowChange::Resumed));
        assert_eq!(pause.observe(true), None);
        assert_eq!(pause.observe(false), Some(FlowChange::Paused));
        assert_eq!(pause.observe(false), None, "one notice per pause");
        assert_eq!(pause.observe(false), None);
        assert_eq!(pause.observe(true), Some(FlowChange::Resumed));
        assert!(!pause.paused());
        let fresh = FlowPause::default();
        assert_eq!(fresh.observe(true), None);
        assert_eq!(fresh.observe(false), Some(FlowChange::Paused));
    }

    #[test]
    fn a_pause_tells_each_member_with_order_flow_alerts_once_and_marks_them() {
        let c = db();
        let me = member(&c);
        create(
            &c,
            &me,
            json!({"id":"s","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"}}),
            true,
            1,
        )
        .unwrap();
        create(
            &c,
            &me,
            json!({"id":"i","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"iceberg"}}),
            true,
            1,
        )
        .unwrap();
        create(
            &c,
            &me,
            json!({"id":"g","symbol":"XAUUSD","trigger":{"type":"above","level":2400}}),
            false,
            1,
        )
        .unwrap();
        let other =
            crate::store::create_user(&c, "talyon", "o@x.test", "O", "x", "customer").unwrap();
        let other = crate::store::user_by_id(&c, other).unwrap().unwrap();
        create(&c, &other, json!({"id":"p","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"},"paused":true}), true, 1).unwrap();
        assert_eq!(
            flow_alert_members(&c, |_, _| true).unwrap(),
            vec![me.id],
            "once each; not a member who paused theirs"
        );
        assert!(
            flow_alert_members(&c, |_, _| false).unwrap().is_empty(),
            "brand without order flow"
        );
        let note = flow_pause_note();
        assert_eq!(note.kind, "alert_pause");
        assert!(note.alert.is_none());
        assert_eq!(
            note.body,
            "Live order flow has stopped, so your order-flow alerts are paused. They start again by themselves when it is back."
        );

        let mut listed = list(&c, &me, 10).unwrap();
        mark_flow_paused(&mut listed, false);
        let by = |id: &str| listed.iter().find(|a| a.rule.id == id).unwrap().clone();
        assert!(by("s").flow_paused && by("i").flow_paused);
        assert_eq!(by("s").flow_note, Some("Paused: no live order flow"));
        assert_eq!(
            by("s").status,
            "watching",
            "the member's own pause is separate"
        );
        assert!(!by("g").flow_paused, "price alerts carry on");
        let v = serde_json::to_value(by("s")).unwrap();
        assert_eq!(v["flow_paused"], true);
        assert!(
            serde_json::to_value(by("g"))
                .unwrap()
                .get("flow_paused")
                .is_none()
        );
        mark_flow_paused(&mut listed, true);
        assert!(
            listed
                .iter()
                .all(|a| !a.flow_paused && a.flow_note.is_none())
        );
    }

    #[test]
    fn orderflow_marks_reach_only_brands_with_order_flow() {
        let c = db();
        let me = member(&c);
        create(&c, &me, json!({"id":"s","symbol":"BTCUSD","trigger":{"type":"orderflow","event":"sweep"},"repeat":"every","cooldown_ms":60000}), true, 1).unwrap();
        let watch = Watch::default();
        assert!(
            watch
                .on_mark(&c, "sweep", 60_000.0, 3.0, 1_000, 1_000, |_, _| false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            watch
                .on_mark(&c, "sweep", 60_000.0, 3.0, 2_000, 2_000, |_, t| t
                    == me.tenant_id)
                .unwrap()
                .len(),
            1
        );
        assert!(
            watch
                .on_mark(&c, "iceberg", 60_000.0, 3.0, 3_000, 3_000, |_, _| true)
                .unwrap()
                .is_empty()
        );
        assert!(
            watch
                .on_mark(&c, "sweep", 60_000.0, 3.0, 4_000, 4_000, |_, _| true)
                .unwrap()
                .is_empty(),
            "cooldown"
        );
    }

    #[test]
    fn https_webhooks_are_preserved_and_non_https_rejected() {
        let c = db();
        let me = member(&c);
        assert!(create(&c, &me, json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2400},"webhook_url":"http://example.com/hook"}), false, 1).is_err());
        let saved = create(&c, &me, json!({"symbol":"XAUUSD","trigger":{"type":"above","level":2400},"webhook_url":"https://example.com/hook"}), false, 1).unwrap();
        assert_eq!(saved.webhook_url, "https://example.com/hook");
        let listed = list(&c, &me, 2).unwrap();
        assert_eq!(listed[0].rule.webhook_url, "https://example.com/hook");
    }
}
