//! Persistent source revisions and receipt attribution, independent of UI history pruning.
use super::engine_ops::Handled;
use super::inbox::Inbound;
use crate::ledger::Ledger;
use crate::research::scorecard::Attribution;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS signal_journal(
 id INTEGER PRIMARY KEY, account TEXT NOT NULL, channel_id INTEGER NOT NULL,
 message_id INTEGER NOT NULL, revision TEXT NOT NULL, received_ms INTEGER NOT NULL,
 payload TEXT NOT NULL, outcome TEXT, UNIQUE(account,channel_id,message_id,revision));
CREATE INDEX IF NOT EXISTS signal_journal_account ON signal_journal(account,id);
CREATE TABLE IF NOT EXISTS signal_ownership(
 account TEXT NOT NULL, ticket INTEGER NOT NULL, source TEXT NOT NULL, label TEXT NOT NULL,
 basket TEXT NOT NULL,symbol TEXT NOT NULL, PRIMARY KEY(account,ticket,source,basket));
"#;
#[derive(Debug, Clone, Serialize)]
pub struct Record {
    pub id: i64,
    pub received_ms: i64,
    pub message: Inbound,
    pub result: serde_json::Value,
}
pub enum Receipt {
    Fresh(i64),
    Previous(Handled),
}
impl Ledger {
    pub fn signal_basket_reference(
        &self,
        account: &str,
        channel: i64,
        message: i64,
    ) -> rusqlite::Result<Option<String>> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let raw:Option<String>=conn.query_row("SELECT outcome FROM signal_journal WHERE account=?1 AND channel_id=?2 AND message_id=?3 AND outcome IS NOT NULL ORDER BY id DESC LIMIT 1",params![account,channel,message],|r|r.get(0)).optional()?;
        Ok(raw
            .and_then(|r| serde_json::from_str::<serde_json::Value>(&r).ok())
            .and_then(|v| {
                v["id"]
                    .as_str()
                    .filter(|id| id.starts_with("bkt-"))
                    .map(str::to_string)
            }))
    }
    pub fn signal_decision(
        &self,
        account: &str,
        channel: i64,
        message: i64,
        result: &Handled,
    ) -> rusqlite::Result<()> {
        let raw = serde_json::to_string(result)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        conn.execute("UPDATE signal_journal SET outcome=?4 WHERE id=(SELECT MAX(id) FROM signal_journal WHERE account=?1 AND channel_id=?2 AND message_id=?3)",params![account,channel,message,raw])?;
        Ok(())
    }
    pub fn receive_signal(
        &self,
        account: &str,
        msg: &Inbound,
        now: i64,
    ) -> rusqlite::Result<Receipt> {
        let payload = serde_json::to_string(msg)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        // Content identity is exact, not a lossy hash or an ingestion-specific timestamp.
        let revision =
            serde_json::json!([msg.text, msg.reply_to, msg.edited, msg.voice]).to_string();
        let mut conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let inserted=tx.execute("INSERT OR IGNORE INTO signal_journal(account,channel_id,message_id,revision,received_ms,payload) VALUES(?1,?2,?3,?4,?5,?6)",params![account,msg.channel_id,msg.message_id,revision,now,payload])?;
        let (id,outcome):(i64,Option<String>)=tx.query_row("SELECT id,outcome FROM signal_journal WHERE account=?1 AND channel_id=?2 AND message_id=?3 AND revision=?4",params![account,msg.channel_id,msg.message_id,revision],|r|Ok((r.get(0)?,r.get(1)?)))?;
        tx.commit()?;
        Ok(if inserted == 1 {
            Receipt::Fresh(id)
        } else {
            Receipt::Previous(
                outcome
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or(Handled::Failed {
                        reason: "prior_delivery_uncertain; no automatic replay".into(),
                    }),
            )
        })
    }
    pub fn finish_signal(&self, id: i64, outcome: &Handled) -> rusqlite::Result<()> {
        let raw = serde_json::to_string(outcome)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.lock().execute(
            "UPDATE signal_journal SET outcome=?2 WHERE id=?1",
            params![id, raw],
        )?;
        Ok(())
    }
    pub fn signal_history(&self, account: &str, limit: usize) -> rusqlite::Result<Vec<Record>> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let mut q=conn.prepare("SELECT id,received_ms,payload,outcome FROM signal_journal WHERE account=?1 ORDER BY id DESC LIMIT ?2")?;
        q.query_map(params![account,limit.min(500) as i64],|r| {
            let raw:String=r.get(2)?;let result:Option<String>=r.get(3)?;
            let message=serde_json::from_str(&raw).map_err(|e|rusqlite::Error::FromSqlConversionFailure(2,rusqlite::types::Type::Text,Box::new(e)))?;
            Ok(Record{id:r.get(0)?,received_ms:r.get(1)?,message,result:result.and_then(|s|serde_json::from_str(&s).ok()).unwrap_or(serde_json::json!({"outcome":"uncertain","reason":"processing interrupted; reconcile before replay"}))})
        })?.collect()
    }
    pub fn record_ownership(&self, account: &str, o: &Attribution) -> rusqlite::Result<()> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        conn.execute("INSERT OR IGNORE INTO signal_ownership(account,ticket,source,label,basket,symbol) VALUES(?1,?2,?3,?4,?5,?6)",params![account,o.ticket,o.source,o.label,o.basket,o.symbol])?;
        Ok(())
    }
    pub fn signal_ownership(&self, account: &str) -> rusqlite::Result<Vec<Attribution>> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let mut q = conn.prepare(
            "SELECT source,label,basket,symbol,ticket FROM signal_ownership WHERE account=?1",
        )?;
        q.query_map([account], |r| {
            Ok(Attribution {
                source: r.get(0)?,
                label: r.get(1)?,
                basket: r.get(2)?,
                symbol: r.get(3)?,
                ticket: r.get(4)?,
            })
        })?
        .collect()
    }
    /// The texts of this message that already changed a trade: it was posted,
    /// acted on, and is now edited.
    pub fn signal_texts_managed(
        &self,
        account: &str,
        channel: i64,
        message: i64,
    ) -> rusqlite::Result<Vec<String>> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let mut q = conn.prepare("SELECT payload,outcome FROM signal_journal WHERE account=?1 AND channel_id=?2 AND message_id=?3 AND outcome IS NOT NULL")?;
        let rows = q
            .query_map(params![account, channel, message], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter(|(_, outcome)| {
                serde_json::from_str::<serde_json::Value>(outcome)
                    .is_ok_and(|o| o["outcome"] == "managed")
            })
            .filter_map(|(payload, _)| serde_json::from_str::<Inbound>(&payload).ok())
            .map(|m| m.text)
            .collect())
    }
    pub fn signal_message(
        &self,
        account: &str,
        channel: i64,
        message: i64,
    ) -> rusqlite::Result<Option<Inbound>> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA)?;
        let raw:Option<String>=conn.query_row("SELECT payload FROM signal_journal WHERE account=?1 AND channel_id=?2 AND message_id=?3 ORDER BY id DESC LIMIT 1",params![account,channel,message],|r|r.get(0)).optional()?;
        raw.map(|s| {
            serde_json::from_str(&s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod provenance_tests {
    use super::*;
    use crate::signals::inbox::Source;

    #[test]
    fn provenance_is_persisted_without_changing_receipt_identity_or_legacy_rows() {
        let ledger = Ledger::open_memory().unwrap();
        let legacy = Inbound {
            channel_id: -1,
            message_id: 1,
            text: "BUY".into(),
            ..Default::default()
        };
        assert!(matches!(
            ledger.receive_signal("account", &legacy, 1).unwrap(),
            Receipt::Fresh(_)
        ));
        let mut private = legacy.clone();
        private.message_id = 2;
        private.source = Some(Source::PrivateTelegram);
        assert!(matches!(
            ledger.receive_signal("account", &private, 2).unwrap(),
            Receipt::Fresh(_)
        ));
        let mut hub = private.clone();
        hub.message_id = 3;
        hub.source = Some(Source::Hub {
            hub_id: "trusted".into(),
            tenant_id: "brand".into(),
            member_id: 42,
        });
        assert!(matches!(
            ledger.receive_signal("account", &hub, 3).unwrap(),
            Receipt::Fresh(_)
        ));
        let mut duplicate = hub.clone();
        duplicate.source = Some(Source::PrivateTelegram);
        assert!(matches!(
            ledger.receive_signal("account", &duplicate, 4).unwrap(),
            Receipt::Previous(_)
        ));
        let rows = ledger.signal_history("account", 100).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].message.source, hub.source);
        assert_eq!(rows[1].message.source, private.source);
        assert_eq!(rows[2].message.source, None);
        assert_eq!(
            ledger.signal_history("other-account", 100).unwrap().len(),
            0
        );
    }
}
