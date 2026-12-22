//! Which of a broker's access points to use.
//!
//! A server is published with up to thirty of them and some never answer. The
//! session dials one after another, up to 3 s each and 15 s in all, so a few
//! dead ones at the front meant a login that took many seconds or never got
//! to one that works. They are tried here all at once instead, and the
//! session is handed the ones that answered, nearest first.

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long an access point has to answer.
const ANSWER_WITHIN: Duration = Duration::from_millis(2500);
/// After the first answer, how long the others have to show they are nearer,
/// or that the broker's own port is open.
const GRACE: Duration = Duration::from_millis(250);
/// Access points tried at once: a login should not look like a port scan.
const AT_ONCE: usize = 8;
/// The session takes 32 at most.
const KEEP: usize = 32;

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_multicast())
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => public(IpAddr::V4(ip)),
            None => {
                !(ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_multicast()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local())
            }
        },
    }
}

/// `seeds` (comma-separated, from the connection settings) and `learned`
/// (what the broker listed at an earlier login) in the order to dial them.
///
/// Everything stays in the list: one that did not answer goes last, not away.
/// Learned addresses are the broker's word, so private ones are dropped.
pub fn rank(seeds: &str, learned: &[String]) -> String {
    let started = Instant::now();
    let mut names: Vec<(&str, bool)> = seeds.split(',').map(|s| (s.trim(), true)).collect();
    names.extend(learned.iter().map(|s| (s.as_str(), false)));
    if names.len() < 2 {
        return seeds.to_string();
    }
    let mut list: Vec<(String, SocketAddr)> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();
    for (name, trusted) in names {
        let Ok(found) = name.to_socket_addrs() else {
            // Kept for a later try: DNS may be what is down.
            if trusted {
                unresolved.push(name.to_string());
            }
            continue;
        };
        for address in found.filter(|a| trusted || public(a.ip())) {
            if !list.iter().any(|(_, a)| *a == address) {
                list.push((name.to_string(), address));
            }
        }
    }
    let (sender, answers) = mpsc::channel();
    let tried = list.len().min(AT_ONCE);
    for (index, (_, address)) in list.iter().take(tried).enumerate() {
        let (sender, address) = (sender.clone(), *address);
        let _ = std::thread::Builder::new()
            .name("mt5-dial".into())
            .spawn(move || {
                if TcpStream::connect_timeout(&address, ANSWER_WITHIN).is_ok() {
                    let _ = sender.send(index);
                }
            });
    }
    drop(sender);
    let mut order: Vec<usize> = Vec::new();
    let mut until = Instant::now() + ANSWER_WITHIN;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        // Ends early when every attempt has finished.
        let Ok(index) = answers.recv_timeout(left) else {
            break;
        };
        if order.is_empty() {
            until = until.min(Instant::now() + GRACE);
        }
        order.push(index);
    }
    let answered = order.len();
    // Some brokers answer 443 with their web gateway only, so another port
    // that is open goes first however near the 443 one is.
    order.sort_by_key(|&i| list[i].1.port() == 443);
    order.extend(
        (0..list.len())
            .filter(|i| !order.contains(i))
            .collect::<Vec<_>>(),
    );
    tracing::info!(
        target: "talyon_core::native",
        "{answered} of {tried} broker access points answered in {} ms",
        started.elapsed().as_millis()
    );
    let mut out: Vec<String> = Vec::new();
    for address in order
        .into_iter()
        .map(|i| list[i].1.to_string())
        .chain(unresolved)
    {
        if out.len() < KEEP && !out.contains(&address) {
            out.push(address);
        }
    }
    if out.is_empty() {
        seeds.to_string()
    } else {
        out.join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_one_that_answers_goes_first_and_dead_ones_cost_nothing_extra() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let live = listener.local_addr().unwrap().to_string();
        // TEST-NET addresses: nothing answers, nothing refuses.
        let seeds = format!("192.0.2.1:443,192.0.2.2:443,192.0.2.3:443,{live}");
        let started = Instant::now();
        let ranked = rank(&seeds, &[]);
        assert_eq!(ranked.split(',').count(), 4, "none is dropped");
        assert_eq!(ranked.split(',').next(), Some(live.as_str()));
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "three dead ones took 9 s one after another: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn one_address_is_dialed_as_it_is() {
        assert_eq!(rank("broker.invalid:443", &[]), "broker.invalid:443");
    }

    #[test]
    fn private_addresses_a_broker_lists_are_never_dialed() {
        let ranked = rank(
            "192.0.2.1:443",
            &[
                "10.0.0.5:443".into(),
                "127.0.0.1:443".into(),
                "192.0.2.9:443".into(),
            ],
        );
        assert_eq!(ranked, "192.0.2.1:443,192.0.2.9:443");
    }

    #[test]
    fn a_name_that_does_not_resolve_is_kept_for_later() {
        assert_eq!(
            rank("broker.invalid:443,192.0.2.1:443", &[]),
            "192.0.2.1:443,broker.invalid:443"
        );
    }
}
