//! An armed device that stops answering is a trader who thinks they are
//! trading. On 1 Dec 2026 a phone went quiet armed and nobody knew for over
//! two hours. Disarming gives the lease up, so one that lapsed instead means
//! the device, its app or its connection stopped: its owner is emailed, as a
//! push may be going to the phone that died.

use std::collections::HashMap;
use std::sync::Arc;

use crate::account_lease::TTL_MS;
use crate::storage::{Connection, params, q};

/// Quiet this long after the lease lapsed, so a lift or a tunnel says nothing.
const GRACE_MS: i64 = 2 * 60_000;
/// Older lapses are not news: a hub restart does not repeat yesterday's.
/// ponytail: what was told is in memory, so a restart within the hour can repeat one email.
const NEWS_MS: i64 = 60 * 60_000;
/// One email an account this often, however often its connection drops.
const AGAIN_MS: i64 = 60 * 60_000;

#[derive(Debug, Clone, PartialEq)]
struct Quiet {
    tenant: String,
    user: i64,
    login: i64,
    server: String,
    device: String,
    last_ms: i64,
}

fn quiet(c: &Connection, now: i64) -> crate::storage::Result<Vec<Quiet>> {
    let mut st = c.prepare(q(
        "SELECT tenant_id, user_id, login, server, device_name, expires_ms FROM account_leases WHERE expires_ms <= ?1 AND expires_ms > ?2",
        "SELECT VALUE [tenant_id, user_id, login, server, device_name, expires_ms] FROM account_leases WHERE expires_ms <= $p1 AND expires_ms > $p2",
    ))?;
    let rows = st.query_map(params![now - GRACE_MS, now - NEWS_MS], |r| {
        Ok(Quiet {
            tenant: r.get(0)?,
            user: r.get(1)?,
            login: r.get(2)?,
            server: r.get(3)?,
            device: r.get(4)?,
            last_ms: r.get::<_, i64>(5)? - TTL_MS,
        })
    })?;
    rows.collect()
}

fn words(x: &Quiet, now: i64) -> (String, String) {
    let device = if x.device.trim().is_empty() {
        "Your device"
    } else {
        x.device.trim()
    };
    let end = format!("{:04}", x.login % 10_000);
    (
        format!("{device} has stopped answering while armed"),
        format!(
            "{device} was armed on your MT5 account ending {end} and last answered {} minutes ago.\n\n\
             It may not be taking or managing trades. Stops and targets already at your broker stay there.\n\n\
             Open the app on it and check that it connects and still says armed. If you cannot, check your open trades in MT5.",
            (now - x.last_ms) / 60_000,
        ),
    )
}

impl crate::hub::Hub {
    /// Emails the owner of each device newly gone quiet; how many were sent.
    async fn tell_quiet(
        &self,
        told: &mut HashMap<(String, i64, String), i64>,
        now: i64,
    ) -> crate::storage::Result<usize> {
        told.retain(|_, at| now - *at < AGAIN_MS);
        let mut mails = Vec::new();
        {
            let c = self.db.lock().unwrap();
            for x in quiet(&c, now)? {
                let key = (x.tenant.clone(), x.login, x.server.clone());
                if told.contains_key(&key) {
                    continue;
                }
                let Some(user) = crate::store::user_in(&c, &x.tenant, x.user)? else {
                    continue;
                };
                let brand = crate::store::tenant(&c, &x.tenant)?
                    .map(|t| t.name)
                    .unwrap_or_else(|| x.tenant.clone());
                mails.push((key, brand, user.email, words(&x, now)));
            }
        }
        let mut sent = 0;
        for (key, brand, to, (subject, text)) in mails {
            match self.mailer.send_as(&brand, &to, &subject, &text).await {
                Ok(()) => {
                    told.insert(key, now);
                    sent += 1;
                }
                // Not marked as told: the next minute tries again.
                Err(e) => tracing::warn!("quiet device email not sent: {e}"),
            }
        }
        Ok(sent)
    }

    /// Every minute, once devices have had time to renew after a hub restart.
    pub fn spawn_quiet_watch(self: &Arc<Self>) {
        if !self.mailer.ready() {
            return;
        }
        let hub = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis((TTL_MS + GRACE_MS) as u64)).await;
            let mut told = HashMap::new();
            loop {
                if let Err(e) = hub.tell_quiet(&mut told, hub.now_ms()).await {
                    tracing::warn!("quiet devices: {e}");
                }
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_lease::{LeaseIn, release, take};

    #[tokio::test]
    async fn an_armed_device_gone_quiet_is_told_once_and_a_disarmed_one_never() {
        let (hub, out) = crate::for_tests_with_mail(
            Arc::new(crate::push::testing::RecordingPusher::default()),
            "t",
        );
        let (t0, m) = (1_790_000_000_000, 60_000);
        let (tenant, email) = ("talyon".to_string(), "quiet@test.io".to_string());
        let user = crate::store::create_user(
            &hub.db.lock().unwrap(),
            &tenant,
            &email,
            "Q",
            "hash",
            "owner",
        )
        .unwrap();
        let ask = LeaseIn {
            login: 10000001,
            server: "Demo".into(),
            device_id: "a".into(),
            device_name: "Pixel 7".into(),
        };
        let mut told = HashMap::new();
        take(&hub.db.lock().unwrap(), &tenant, user, &ask, t0)
            .unwrap()
            .unwrap();
        assert_eq!(hub.tell_quiet(&mut told, t0 + 4 * m).await.unwrap(), 0);
        assert_eq!(hub.tell_quiet(&mut told, t0 + 6 * m).await.unwrap(), 1);
        assert_eq!(hub.tell_quiet(&mut told, t0 + 7 * m).await.unwrap(), 0);
        let (to, subject, text) = out.sent.lock().unwrap()[0].clone();
        assert_eq!(
            (to, subject.as_str()),
            (email, "Pixel 7 has stopped answering while armed")
        );
        assert!(
            text.contains("ending 0001")
                && text.contains("6 minutes")
                && !text.contains("10000001")
        );
        // Old news after a restart.
        assert_eq!(
            hub.tell_quiet(&mut HashMap::new(), t0 + 90 * m)
                .await
                .unwrap(),
            0
        );
        release(&hub.db.lock().unwrap(), &tenant, user, &ask)
            .unwrap()
            .unwrap();
        assert_eq!(
            hub.tell_quiet(&mut HashMap::new(), t0 + 6 * m)
                .await
                .unwrap(),
            0
        );
    }
}
