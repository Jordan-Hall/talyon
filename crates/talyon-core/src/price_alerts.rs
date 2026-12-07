//! The phone engine's copy of a member's price alerts, per broker account.
//!
//! The rules are `crate::alert_rules`; this keeps them, and what each one
//! remembers between quotes, in the ledger so a restart neither forgets a
//! crossing nor fires a "once" alert twice. The hub holds the member's own
//! list; the app copies it here (`replace_alert_rules`) so the engine watches
//! the broker's prices. A firing is saved before anyone is told.
use crate::alert_rules::{self, AlertRule, Fire, Outcome, RuleState};
use crate::ledger::{Ledger, Result};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;

/// An alert as a list shows it: the rule and where it stands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AlertView {
    #[serde(flatten)]
    pub rule: AlertRule,
    pub status: &'static str,
    pub fired_count: u64,
    pub last_fired_ms: Option<i64>,
}

/** What taking the hub's list did. */
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    /// Rules from the list now on this account.
    pub kept: usize,
    /// Alerts made on this account that the hub does not have yet. They are
    /// kept, never deleted by a sync: the app uploads them to the member's
    /// list, and the next sync makes them the hub's.
    pub local: Vec<AlertRule>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FiredAlert {
    pub rule: AlertRule,
    pub fire: Fire,
}

fn invalid(message: String) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(message)
}

fn read(
    tx: &rusqlite::Connection,
    account: &str,
    id: &str,
) -> Result<Option<(AlertRule, RuleState)>> {
    let row: Option<(String, String)> = tx
        .query_row(
            "SELECT rule_json,state_json FROM alert_rules WHERE account_key=?1 AND id=?2",
            params![account, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(rule, state)| decode(&rule, &state)).transpose()
}

fn decode(rule: &str, state: &str) -> Result<(AlertRule, RuleState)> {
    let rule: AlertRule = serde_json::from_str(rule).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let state: RuleState = serde_json::from_str(state).unwrap_or_default();
    let state = state.for_rule(&rule);
    Ok((rule, state))
}

fn write(
    tx: &rusqlite::Connection,
    account: &str,
    rule: &AlertRule,
    state: &RuleState,
) -> Result<()> {
    tx.execute(
        "INSERT INTO alert_rules(account_key,id,symbol,rule_json,state_json) VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(account_key,id) DO UPDATE SET symbol=excluded.symbol, rule_json=excluded.rule_json, state_json=excluded.state_json",
        params![account, rule.id, rule.symbol, serde_json::to_string(rule).expect("rule json"), serde_json::to_string(state).expect("state json")],
    )?;
    Ok(())
}

/// Keep what an unchanged alert remembers; an edit (or a new version) starts afresh.
fn upsert(tx: &rusqlite::Connection, account: &str, mut rule: AlertRule) -> Result<AlertRule> {
    rule.validate().map_err(invalid)?;
    match read(tx, account, &rule.id)? {
        Some((old, state)) if old == rule => {
            write(tx, account, &rule, &state)?;
        }
        Some((old, _)) => {
            if rule.version <= old.version {
                rule.version = old.version + 1;
            }
            write(
                tx,
                account,
                &rule,
                &RuleState {
                    version: rule.version,
                    ..RuleState::default()
                },
            )?;
        }
        None => write(
            tx,
            account,
            &rule,
            &RuleState {
                version: rule.version,
                ..RuleState::default()
            },
        )?,
    }
    Ok(rule)
}

fn view(rule: AlertRule, state: RuleState, now_ms: i64) -> AlertView {
    AlertView {
        status: alert_rules::status(&rule, &state, now_ms),
        fired_count: state.fired_count,
        last_fired_ms: state.last_fired_ms,
        rule,
    }
}

/// Copy the alerts kept before the shared rule (above, below, cross up, cross
/// down) into it once, then drop the old table.
pub(crate) fn migrate_legacy(tx: &Transaction<'_>) -> Result<()> {
    let legacy: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='price_alerts')",
        [],
        |r| r.get(0),
    )?;
    if !legacy {
        return Ok(());
    }
    let rows: Vec<(
        String,
        String,
        String,
        String,
        String,
        f64,
        bool,
        String,
        bool,
        i64,
        i64,
        Option<i64>,
        Option<f64>,
        Option<i64>,
    )> = {
        let mut q = tx.prepare("SELECT account_key,id,symbol,condition,side,level,one_shot,note,active,trigger_count,created_ms,triggered_ms,last_price,last_tick_ms FROM price_alerts")?;
        q.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
                r.get(12)?,
                r.get(13)?,
            ))
        })?
        .collect::<Result<_>>()?
    };
    for (
        account,
        id,
        symbol,
        condition,
        side,
        level,
        one_shot,
        note,
        active,
        count,
        created,
        triggered,
        last_price,
        last_ms,
    ) in rows
    {
        use alert_rules::{Direction, QuoteSide, Repeat, Trigger};
        let trigger = match condition.as_str() {
            "above" => Trigger::Above { level },
            "below" => Trigger::Below { level },
            "cross_up" => Trigger::Cross {
                level,
                direction: Direction::Up,
            },
            "cross_down" => Trigger::Cross {
                level,
                direction: Direction::Down,
            },
            _ => continue,
        };
        let side = match side.as_str() {
            "bid" => QuoteSide::Bid,
            "ask" => QuoteSide::Ask,
            _ => QuoteSide::Mid,
        };
        let rule = AlertRule {
            id,
            symbol,
            trigger,
            side,
            repeat: if one_shot {
                Repeat::Once
            } else {
                Repeat::Every
            },
            // The old "every quote" had no pause; the shortest dedupe window is the nearest.
            cooldown_ms: if one_shot {
                alert_rules::DEFAULT_COOLDOWN_MS
            } else {
                0
            },
            expires_ms: None,
            note: note.chars().take(1000).collect(),
            sound: "default".into(),
            paused: false,
            webhook_url: String::new(),
            version: 1,
            created_ms: created,
            updated_ms: created,
        };
        if rule.validate().is_err() {
            continue;
        }
        let met = match trigger {
            Trigger::Above { level } => last_price.is_some_and(|p| p >= level),
            Trigger::Below { level } => last_price.is_some_and(|p| p <= level),
            _ => false,
        };
        let state = RuleState {
            version: 1,
            last_price,
            last_ms,
            met,
            fired_count: count.max(0) as u64,
            last_fired_ms: triggered,
            finished: (!active).then_some(alert_rules::Finished::Fired),
            samples: Vec::new(),
        };
        write(tx, &account, &rule, &state)?;
    }
    tx.execute_batch("DROP TABLE price_alerts;")?;
    Ok(())
}

impl Ledger {
    pub fn alert_rules(&self, account: &str, now_ms: i64) -> Result<Vec<AlertView>> {
        let conn = self.lock();
        let mut q =
            conn.prepare("SELECT rule_json,state_json FROM alert_rules WHERE account_key=?1")?;
        let mut out = q
            .query_map([account], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .map(|row| {
                let (rule, state) = row?;
                decode(&rule, &state).map(|(r, s)| view(r, s, now_ms))
            })
            .collect::<Result<Vec<_>>>()?;
        out.sort_by(|a, b| (a.rule.created_ms, &a.rule.id).cmp(&(b.rule.created_ms, &b.rule.id)));
        Ok(out)
    }

    /// The markets this account's alerts watch (live ones only).
    pub fn alert_rule_symbols(&self, account: &str, now_ms: i64) -> Result<Vec<String>> {
        Ok(self
            .alert_rules(account, now_ms)?
            .into_iter()
            .filter(|a| a.status == "watching")
            .map(|a| a.rule.symbol)
            .collect())
    }

    /// A new alert. Refuses an id already in use rather than replacing it.
    pub fn create_alert_rule(&self, account: &str, rule: AlertRule) -> Result<AlertRule> {
        if account.trim().is_empty() {
            return Err(invalid("account required".into()));
        }
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if read(&tx, account, &rule.id)?.is_some() {
            return Err(invalid("duplicate_price_alert".into()));
        }
        let rule = upsert(&tx, account, rule)?;
        tx.commit()?;
        Ok(rule)
    }

    /// Edit, pause, resume or move an alert. Returns `None` for an unknown id.
    pub fn update_alert_rule(&self, account: &str, rule: AlertRule) -> Result<Option<AlertRule>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if read(&tx, account, &rule.id)?.is_none() {
            return Ok(None);
        }
        let rule = upsert(&tx, account, rule)?;
        tx.commit()?;
        Ok(Some(rule))
    }

    pub fn delete_alert_rule(&self, account: &str, id: &str) -> Result<bool> {
        Ok(self.lock().execute(
            "DELETE FROM alert_rules WHERE account_key=?1 AND id=?2",
            params![account, id],
        )? > 0)
    }

    /// Make this account's alerts the member's list from the hub: add and
    /// change what differs, remove what the hub removed, and keep what an
    /// unchanged alert remembers. Alerts made here that the hub has never had
    /// are kept and returned for the app to upload. Invalid rules are skipped.
    pub fn replace_alert_rules(&self, account: &str, rules: &[AlertRule]) -> Result<Replaced> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(String, String, String)> = {
            let mut q =
                tx.prepare("SELECT id,origin,rule_json FROM alert_rules WHERE account_key=?1")?;
            q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_>>()?
        };
        let mut local = Vec::new();
        for (id, origin, json) in rows
            .iter()
            .filter(|(id, _, _)| !rules.iter().any(|r| &r.id == id))
        {
            if origin == "hub" {
                tx.execute(
                    "DELETE FROM alert_rules WHERE account_key=?1 AND id=?2",
                    params![account, id],
                )?;
            } else if let Ok(rule) = serde_json::from_str::<AlertRule>(json) {
                local.push(rule);
            }
        }
        let mut kept = 0;
        for rule in rules {
            if rule.validate().is_err() {
                continue;
            }
            // The hub's version is the truth: store it as given.
            match read(&tx, account, &rule.id)? {
                Some((old, state)) if old == *rule => write(&tx, account, rule, &state)?,
                _ => write(
                    &tx,
                    account,
                    rule,
                    &RuleState {
                        version: rule.version,
                        ..RuleState::default()
                    },
                )?,
            }
            tx.execute(
                "UPDATE alert_rules SET origin='hub' WHERE account_key=?1 AND id=?2",
                params![account, rule.id],
            )?;
            kept += 1;
        }
        tx.commit()?;
        local.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
        Ok(Replaced { kept, local })
    }

    /// One broker quote against this account's alerts on `symbol`. Each
    /// alert's memory is saved in the same transaction that decides it fired,
    /// so two racing quotes cannot both fire a "once" alert.
    pub fn evaluate_alert_rules(
        &self,
        account: &str,
        symbol: &str,
        bid: f64,
        ask: f64,
        time_ms: i64,
    ) -> Result<Vec<FiredAlert>> {
        if !bid.is_finite() || !ask.is_finite() || bid <= 0.0 || ask < bid || time_ms <= 0 {
            return Ok(Vec::new());
        }
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(String, String)> = {
            let mut q = tx.prepare(
                "SELECT rule_json,state_json FROM alert_rules WHERE account_key=?1 AND symbol=?2",
            )?;
            q.query_map(params![account, symbol], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_>>()?
        };
        let mut fired = Vec::new();
        for (rule_json, state_json) in rows {
            let Ok((rule, mut state)) = decode(&rule_json, &state_json) else {
                continue;
            };
            if state.finished.is_some() || rule.is_orderflow() {
                continue;
            }
            let before = state.clone();
            let outcome =
                alert_rules::evaluate_price(&rule, &mut state, rule.side.price(bid, ask), time_ms);
            if state != before {
                tx.execute(
                    "UPDATE alert_rules SET state_json=?3 WHERE account_key=?1 AND id=?2",
                    params![
                        account,
                        rule.id,
                        serde_json::to_string(&state).expect("state json")
                    ],
                )?;
            }
            if let Outcome::Fired(fire) = outcome {
                fired.push(FiredAlert { rule, fire });
            }
        }
        tx.commit()?;
        Ok(fired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alert_rules::{Direction, QuoteSide, Repeat, Trigger};

    fn rule(
        id: &str,
        symbol: &str,
        trigger: Trigger,
        side: QuoteSide,
        repeat: Repeat,
    ) -> AlertRule {
        AlertRule {
            id: id.into(),
            symbol: symbol.into(),
            trigger,
            side,
            repeat,
            cooldown_ms: 0,
            expires_ms: None,
            note: "Review gold".into(),
            sound: "default".into(),
            paused: false,
            webhook_url: String::new(),
            version: 1,
            created_ms: 1,
            updated_ms: 1,
        }
    }
    fn cross_up(id: &str, symbol: &str) -> AlertRule {
        rule(
            id,
            symbol,
            Trigger::Cross {
                level: 100.0,
                direction: Direction::Up,
            },
            QuoteSide::Mid,
            Repeat::Once,
        )
    }

    #[test]
    fn distinct_quotes_in_the_same_millisecond_can_cross() {
        let ledger = Ledger::open_memory().unwrap();
        ledger
            .create_alert_rule("a", cross_up("gold", "XAUUSD"))
            .unwrap();
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 98.0, 100.0, 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 100.0, 102.0, 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn invalid_and_duplicate_creation_cannot_replace_existing_alerts() {
        let ledger = Ledger::open_memory().unwrap();
        let original = rule(
            "gold",
            "XAUUSD",
            Trigger::Above { level: 100.0 },
            QuoteSide::Mid,
            Repeat::Once,
        );
        ledger.create_alert_rule("a", original.clone()).unwrap();
        let mut replacement = original.clone();
        replacement.trigger = Trigger::Above { level: 200.0 };
        assert!(ledger.create_alert_rule("a", replacement.clone()).is_err());
        assert_eq!(ledger.alert_rules("a", 1).unwrap()[0].rule, original);
        for level in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            replacement.id = "invalid".into();
            replacement.trigger = Trigger::Above { level };
            assert!(ledger.create_alert_rule("a", replacement.clone()).is_err());
        }
        assert_eq!(ledger.alert_rules("a", 1).unwrap().len(), 1);
    }

    #[test]
    fn racing_ticks_fire_a_once_alert_once() {
        let ledger = std::sync::Arc::new(Ledger::open_memory().unwrap());
        ledger
            .create_alert_rule(
                "a",
                rule(
                    "gold",
                    "XAUUSD",
                    Trigger::Above { level: 100.0 },
                    QuoteSide::Mid,
                    Repeat::Once,
                ),
            )
            .unwrap();
        let workers: Vec<_> = (1..=8)
            .map(|time| {
                let ledger = ledger.clone();
                std::thread::spawn(move || {
                    ledger
                        .evaluate_alert_rules("a", "XAUUSD", 101.0, 102.0, time)
                        .unwrap()
                        .len()
                })
            })
            .collect();
        assert_eq!(
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .sum::<usize>(),
            1
        );
        let view = &ledger.alert_rules("a", 9).unwrap()[0];
        assert_eq!((view.fired_count, view.status), (1, "fired"));
    }

    #[test]
    fn accounts_and_markets_do_not_share_crossing_state() {
        let ledger = Ledger::open_memory().unwrap();
        for (account, symbol) in [("a", "XAUUSD"), ("a", "BTCUSD"), ("b", "XAUUSD")] {
            ledger
                .create_alert_rule(account, cross_up(symbol, symbol))
                .unwrap();
            assert!(
                ledger
                    .evaluate_alert_rules(account, symbol, 98.0, 100.0, 1)
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 100.0, 102.0, 2)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(ledger.alert_rules("b", 2).unwrap()[0].status, "watching");
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "BTCUSD", 100.0, 102.0, 2)
                .unwrap()
                .len(),
            1
        );
        assert!(!ledger.delete_alert_rule("b", "BTCUSD").unwrap());
    }

    #[test]
    fn restart_preserves_crossing_and_once_firing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alerts.sqlite");
        let ledger = Ledger::open(&path).unwrap();
        ledger
            .create_alert_rule(
                "a",
                rule(
                    "gold",
                    "XAUUSD",
                    Trigger::Cross {
                        level: 100.0,
                        direction: Direction::Down,
                    },
                    QuoteSide::Bid,
                    Repeat::Once,
                ),
            )
            .unwrap();
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 101.0, 102.0, 1)
                .unwrap()
                .is_empty()
        );
        drop(ledger);
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 100.0, 101.0, 2)
                .unwrap()
                .len(),
            1
        );
        drop(ledger);
        let ledger = Ledger::open(&path).unwrap();
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 101.0, 102.0, 3)
                .unwrap()
                .is_empty()
        );
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 99.0, 100.0, 4)
                .unwrap()
                .is_empty()
        );
        assert_eq!(ledger.alert_rules("a", 4).unwrap()[0].fired_count, 1);
    }

    #[test]
    fn quote_sides_are_respected() {
        let ledger = Ledger::open_memory().unwrap();
        for (id, side) in [
            ("bid", QuoteSide::Bid),
            ("ask", QuoteSide::Ask),
            ("mid", QuoteSide::Mid),
        ] {
            ledger
                .create_alert_rule(
                    "a",
                    rule(
                        id,
                        "XAUUSD",
                        Trigger::Above { level: 100.0 },
                        side,
                        Repeat::Every,
                    ),
                )
                .unwrap();
        }
        let fired = ledger
            .evaluate_alert_rules("a", "XAUUSD", 99.0, 101.0, 10)
            .unwrap();
        let mut ids: Vec<_> = fired.iter().map(|f| f.rule.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["ask", "mid"]);
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 99.0, 101.0, 10)
                .unwrap()
                .is_empty()
        );
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 110.0, 111.0, 9)
                .unwrap()
                .is_empty(),
            "an older quote is ignored"
        );
        assert!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", f64::NAN, 111.0, 11)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 110.0, 111.0, 11)
                .unwrap()
                .len(),
            1,
            "only the bid had not been above yet"
        );
    }

    #[test]
    fn edits_and_pauses_are_new_versions_and_sync_keeps_unchanged_memory() {
        let ledger = Ledger::open_memory().unwrap();
        let first = ledger
            .create_alert_rule("a", cross_up("gold", "XAUUSD"))
            .unwrap();
        ledger
            .evaluate_alert_rules("a", "XAUUSD", 98.0, 98.0, 1)
            .unwrap();
        let mut paused = first.clone();
        paused.paused = true;
        let paused = ledger.update_alert_rule("a", paused).unwrap().unwrap();
        assert_eq!(paused.version, 2);
        assert_eq!(ledger.alert_rules("a", 2).unwrap()[0].status, "paused");
        assert!(
            ledger
                .update_alert_rule("a", cross_up("nope", "XAUUSD"))
                .unwrap()
                .is_none()
        );

        // The hub's list replaces the account's: unchanged keeps its side, others go.
        // A hub alert later removed at the hub goes; one made only here stays
        // (returned for upload) until the hub has it.
        let gone = cross_up("gone", "XAUUSD");
        ledger
            .replace_alert_rules("a", &[paused.clone(), gone])
            .unwrap();
        let other = cross_up("btc", "BTCUSD");
        ledger.create_alert_rule("a", other.clone()).unwrap();
        let mut hub = paused.clone();
        hub.paused = false;
        hub.version = 7;
        let out = ledger.replace_alert_rules("a", &[hub.clone()]).unwrap();
        assert_eq!((out.kept, out.local), (1, vec![other.clone()]));
        let views = ledger.alert_rules("a", 3).unwrap();
        assert_eq!(
            views.iter().map(|v| v.rule.id.as_str()).collect::<Vec<_>>(),
            ["btc", "gold"],
            "the hub's removal went; the local one stayed"
        );
        assert_eq!(views[1].rule.version, 7);
        // Uploaded and in the hub's next list: the hub's from then on.
        ledger
            .replace_alert_rules("a", &[hub.clone(), other])
            .unwrap();
        assert!(
            ledger
                .replace_alert_rules("a", &[hub.clone()])
                .unwrap()
                .local
                .is_empty()
        );
        assert_eq!(ledger.alert_rules("a", 3).unwrap().len(), 1);
        ledger
            .evaluate_alert_rules("a", "XAUUSD", 98.0, 98.0, 3)
            .unwrap();
        ledger.replace_alert_rules("a", &[hub]).unwrap();
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 101.0, 101.0, 4)
                .unwrap()
                .len(),
            1,
            "the side learned before the sync was kept"
        );
    }

    #[test]
    fn old_alert_rows_move_into_the_shared_rule_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE price_alerts(account_key TEXT NOT NULL, id TEXT NOT NULL, symbol TEXT NOT NULL,
                condition TEXT NOT NULL, side TEXT NOT NULL, level REAL NOT NULL, one_shot INTEGER NOT NULL, note TEXT NOT NULL,
                active INTEGER NOT NULL, trigger_count INTEGER NOT NULL, created_ms INTEGER NOT NULL, triggered_ms INTEGER,
                last_price REAL, last_tick_ms INTEGER, PRIMARY KEY(account_key,id));
                INSERT INTO price_alerts VALUES ('a','x','XAUUSD','cross_up','bid',100,1,'n',1,0,5,NULL,99,6);
                INSERT INTO price_alerts VALUES ('a','y','XAUUSD','above','mid',90,1,'',0,1,5,7,95,7);").unwrap();
        }
        let ledger = Ledger::open(&path).unwrap();
        let views = ledger.alert_rules("a", 8).unwrap();
        assert_eq!(views.len(), 2);
        assert_eq!(
            views[0].rule.trigger,
            Trigger::Cross {
                level: 100.0,
                direction: Direction::Up
            }
        );
        assert_eq!(views[1].status, "fired");
        assert_eq!(
            ledger
                .evaluate_alert_rules("a", "XAUUSD", 101.0, 102.0, 8)
                .unwrap()
                .len(),
            1,
            "the remembered side carried over"
        );
        drop(ledger);
        let ledger = Ledger::open(&path).unwrap();
        assert_eq!(ledger.alert_rules("a", 9).unwrap().len(), 2);
        // The first sync with a member's (still empty) hub list must not
        // delete them: they come back to be uploaded instead.
        let out = ledger.replace_alert_rules("a", &[]).unwrap();
        assert_eq!((out.kept, out.local.len()), (0, 2));
        assert_eq!(ledger.alert_rules("a", 9).unwrap().len(), 2);
    }
}
