//! What happens to a message between arriving and being traded.
//!
//! The ingest pushes everything a channel posts, including the chat, the
//! screenshots-with-captions and the "good morning" — so most of this module's
//! job is deciding what *not* to do. What survives becomes either a plan
//! waiting for approval, a plan to place now, or a change to a basket that is
//! already on.
//!
//! The decision is a pure function of the message, the channel's config and
//! what has been seen before, so every refusal is testable and none of them
//! depends on the state of the broker.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{Side, SymbolSpec};

use super::parse::{Action, Intent, read};
use super::{ChannelConfig, Mode, Plan, Refusal, plan};

/// Attribution is stamped by the ingestion boundary, never inferred from a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    PrivateTelegram,
    Hub {
        hub_id: String,
        tenant_id: String,
        member_id: i64,
    },
}

/// A message as the ingest hands it over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Inbound {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub channel_id: i64,
    #[serde(default)]
    pub channel: String,
    pub message_id: i64,
    /// The message this one replies to, which is how a channel says which
    /// trade it is managing.
    #[serde(default)]
    pub reply_to: Option<i64>,
    /// An edit of a message we have already seen: providers fix a typo in a
    /// stop more often than you would like.
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub at_ms: i64,
    pub text: String,
    /// The text was transcribed from a voice note rather than typed. Speech
    /// recognition mishears numbers, and a number is the whole trade, so
    /// nothing heard is ever acted on without the owner seeing it first.
    #[serde(default)]
    pub voice: bool,
    /// The forum topic it was posted in, for a channel that is a forum
    /// group (SIGNAL FORUM). There a post at the top of a topic replies to
    /// the topic itself, so a `reply_to` equal to this is no reply at all: it
    /// is the trader speaking to the topic, and it means that topic's trade.
    /// None everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<i64>,
    /// The forum topic's title ("ONYX"), when the watcher knows it: the
    /// topic is listed as a channel of its own under this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// It was posted while this engine was off and is only now arriving. It
    /// opens nothing: it may only manage a trade that was already on when it
    /// was posted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
}

impl Inbound {
    /// The message this one answers, leaving out the forum topic a post at
    /// the top of a topic names as its reply.
    pub fn answers(&self) -> Option<i64> {
        self.reply_to.filter(|r| Some(*r) != self.topic_id)
    }
}

/// Why a message went no further. Kept rather than discarded: when a channel
/// stops producing trades, the reasons are the first thing worth reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ignored {
    /// The channel is off.
    ChannelOff,
    /// A channel we have never been told about.
    UnknownChannel,
    /// Chat, results, commentary: no trade in it.
    NotASignal,
    /// This exact message has been handled already.
    AlreadySeen,
    /// It parsed, but it could not be turned into a trade.
    Refused(String),
    /// Management for a trade we do not hold — usually a signal from before
    /// the channel was switched on.
    NothingToManage,
    /// The channel already has as many baskets open as it is allowed.
    TooManyOpen,
    /// The channel manages its own trades, but this one is set not to follow.
    NotFollowingManagement,
}

/// What the engine should do about a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Ignore(Ignored),
    /// Tell the user, and wait for them to approve it.
    /// The plan to put in front of the owner, and the reading it came from
    /// so the plan can be worked out again if they change something.
    Ask(Box<Plan>, Box<crate::signals::parse::Draft>),
    /// Place it now, and tell the user it was placed.
    Place(Box<Plan>),
    /// Change a basket that is already on.
    Manage {
        basket: String,
        actions: Vec<Action>,
    },
    /// Close out every basket this channel has open. "Close now" is not
    /// ambiguous the way "move the stop" is: with two trades on from one
    /// channel, a human reading it closes both.
    ManageAll {
        baskets: Vec<String>,
        actions: Vec<Action>,
    },
}

/// What the decision needs to know about trades already on.
#[derive(Debug, Clone, Default)]
pub struct Open {
    /// Basket id by the message id that opened it, so a reply finds its trade.
    pub by_message: HashMap<(i64, i64), String>,
    /// The most recent basket from each channel, for the channels that manage
    /// a trade without replying to the original post — which is most of them.
    pub latest: HashMap<i64, String>,
    /// How many baskets each channel has open.
    pub counts: HashMap<i64, usize>,
    /// Every open basket per channel, for instructions that address the lot.
    pub by_channel: HashMap<i64, Vec<String>>,
    /// Each channel's most recent call, as it read, for "same level".
    pub last_call: HashMap<i64, crate::signals::parse::Draft>,
    /// For a post at the top of a forum topic: how many ideas that topic has
    /// open. `latest` and `by_channel` then hold that topic's baskets only, so
    /// "Close trade" in one trader's topic never reaches another's trade.
    pub topic_ideas: Option<usize>,
    /// For a post at the top of a forum topic: that topic's open baskets
    /// opened in the last day (`LOOSE_POST_SECS`), oldest first. A loose
    /// "GO RISK FREE NOW" with several on means all of them.
    pub topic_recent: Vec<String>,
    /// The trader who made each open basket's call, by basket id, so his
    /// `source_rules` decide whether his replies are followed.
    pub sources: HashMap<String, String>,
    /// Traders stepping away after losses (`source_rules` cool-off), with
    /// until when, unix seconds.
    pub cooling: HashMap<String, i64>,
    /// New trades already opened today (UTC day) per trader source, for
    /// `source_rules.max_trades_per_day`.
    pub trades_today: HashMap<String, u32>,
    /// The sides of each channel's bare calls placed in the last few minutes.
    /// The block that completes one needs no slot of its own, so the basket
    /// cap lets a call on that side through; the engine refuses it after all
    /// if it does not complete the bare call.
    pub bare_sides: HashMap<i64, Vec<Side>>,
}

/// How far back a loose post at the top of a forum topic reaches: the
/// trader's calls of the last day are the ones he is managing.
pub const LOOSE_POST_SECS: i64 = 24 * 3600;

/// Whether a post that names no trade can be said of every open call in a
/// forum topic: "GO RISK FREE NOW", "Out at BE", "Close trade", "take
/// partials". A price (a stop or targets at a level) belongs to one call and
/// is never laid on another.
pub fn said_of_every_call(actions: &[Action]) -> bool {
    !actions.is_empty()
        && actions.iter().all(|a| {
            matches!(
                a,
                Action::Breakeven
                    | Action::BreakevenAtLimit
                    | Action::CloseAll
                    | Action::CancelPending
                    | Action::Cancel
                    | Action::EntryMissed
                    | Action::PartialClose { .. }
                    | Action::Trail { .. }
                    | Action::CloseAt { .. }
                    | Action::TargetHit(_)
                    | Action::StopToTarget(_)
                    | Action::CancelAtCandleClose { .. }
            )
        })
}

impl Open {
    /// Explicit references must never fall back to an unrelated basket.
    /// Without a reply, management is unambiguous only with one open idea.
    pub fn target(&self, msg: &Inbound) -> Option<&String> {
        if msg.edited {
            if let Some(id) = self.by_message.get(&(msg.channel_id, msg.message_id)) {
                return Some(id);
            }
        }
        if let Some(reply) = msg.answers() {
            return self.by_message.get(&(msg.channel_id, reply));
        }
        let ideas = self
            .topic_ideas
            .unwrap_or_else(|| self.counts.get(&msg.channel_id).copied().unwrap_or(0));
        if ideas > 1 {
            return None;
        }
        self.latest.get(&msg.channel_id)
    }
}

/// Decide what a message means.
///
/// `seen` is the set of message ids already handled for this channel; an edit
/// is allowed through it, because an edit is new information about a message
/// we may have already traded.
#[allow(clippy::too_many_arguments)]
pub fn decide(
    msg: &Inbound,
    cfg: Option<&ChannelConfig>,
    spec: &SymbolSpec,
    equity: f64,
    seen: &[i64],
    open: &Open,
    reference: f64,
    // Keep every relayer layer only when the owner opted in (signals_keep_all_layers).
    keep_all_layers: bool,
) -> Outcome {
    // A voice note is treated like any other message: what protects us is not
    // refusing to hear it, but the same realism checks a typed one passes.
    // `parse` returns nothing for a transcript that is not a signal, and `plan`
    // rejects an entry too far from the market or a stop on the wrong side --
    // which is exactly how a misheard number is caught. A note that survives
    // both sounds realistic, and is honoured. (`msg.voice` is kept for the log
    // and the app, so the owner can see a trade came from something spoken.)
    let Some(cfg) = cfg else {
        return Outcome::Ignore(Ignored::UnknownChannel);
    };
    if cfg.mode == Mode::Off {
        return Outcome::Ignore(Ignored::ChannelOff);
    }
    if !msg.edited && seen.contains(&msg.message_id) {
        return Outcome::Ignore(Ignored::AlreadySeen);
    }
    // In a forum each post is read by its topic's reader: on the topic's own
    // channel, or under the group for a trade taken before topics were channels.
    let reader_id = super::topics::channel_key(cfg.id, msg.topic_id);

    // A provider correcting a post is not giving a second trade. If this
    // message already has a basket running, the correction belongs to that
    // basket — a stop typed wrong and fixed a minute later is the case this
    // exists for, and opening a second trade on it would be the worst possible
    // reading of a helpful edit.
    if msg.edited {
        if let Some(basket) = open.by_message.get(&(msg.channel_id, msg.message_id)) {
            let actions = match read(
                reader_id,
                &msg.text,
                &cfg.dialect,
                &cfg.default_symbol,
                reference,
            ) {
                Intent::Manage(actions) => actions,
                // Re-read as an order, the parts that can still be changed on a
                // running trade are the stop and the targets. Where it gets in
                // is already history.
                Intent::Open(draft) => {
                    let mut actions = Vec::new();
                    if let Some(stop) = draft.stop.or(draft.hard_stop) {
                        actions.push(Action::SetStop(stop));
                    }
                    if !draft.targets.is_empty() {
                        actions.push(Action::SetTargets(draft.targets.clone()));
                    }
                    actions
                }
                Intent::Again | Intent::AgainAt(_) | Intent::None => Vec::new(),
            };
            let follow = cfg
                .for_source(open.sources.get(basket).map(String::as_str))
                .follow_management;
            return if actions.is_empty() {
                Outcome::Ignore(Ignored::NotASignal)
            } else if follow {
                Outcome::Manage {
                    basket: basket.clone(),
                    actions,
                }
            } else {
                Outcome::Ignore(Ignored::NotFollowingManagement)
            };
        }
    }

    let intent = match read(
        reader_id,
        &msg.text,
        &cfg.dialect,
        &cfg.default_symbol,
        reference,
    ) {
        Intent::Again => match open.last_call.get(&msg.channel_id) {
            Some(call) => Intent::Open(call.clone()),
            None => {
                return Outcome::Ignore(Ignored::Refused(
                    "the call again, but it is still open or there is none to repeat".into(),
                ));
            }
        },
        Intent::AgainAt(price) => match open.last_call.get(&msg.channel_id) {
            Some(call) => Intent::Open(crate::signals::parse::at_price(call, price)),
            None => {
                return Outcome::Ignore(Ignored::Refused(
                    "the call again, but it is still open or there is none to repeat".into(),
                ));
            }
        },
        other => other,
    };
    match intent {
        Intent::Again | Intent::AgainAt(_) | Intent::None => Outcome::Ignore(Ignored::NotASignal),
        Intent::Manage(actions) => {
            // A reply names its trade. Without one, the channel means the last
            // trade it gave us — which is what a human reading it would assume.
            let basket = open.target(msg).cloned();
            // A forum trader's loose post with several of their calls on ("GO
            // RISK FREE NOW") is said of all of them from the last day, each
            // followed or not by its trader's rules (audit fault 4).
            if basket.is_none()
                && msg.answers().is_none()
                && msg.topic_id.is_some()
                && open.topic_recent.len() > 1
                && said_of_every_call(&actions)
            {
                let baskets: Vec<String> = open
                    .topic_recent
                    .iter()
                    .filter(|b| {
                        cfg.for_source(open.sources.get(*b).map(String::as_str))
                            .follow_management
                    })
                    .cloned()
                    .collect();
                return if baskets.is_empty() {
                    Outcome::Ignore(Ignored::NotFollowingManagement)
                } else {
                    Outcome::ManageAll { baskets, actions }
                };
            }
            // Whether replies are followed is the channel's, or the rule of
            // the trader whose trade it names.
            let follow = match &basket {
                Some(b) => {
                    cfg.for_source(open.sources.get(b).map(String::as_str))
                        .follow_management
                }
                None => cfg.follow_management,
            };
            if !follow {
                return Outcome::Ignore(Ignored::NotFollowingManagement);
            }
            match basket {
                Some(basket) => Outcome::Manage { basket, actions },
                // No single basket can be named -- more than one is open and
                // the message is not a reply. That is fatal for a tweak, but
                // not for "close everything": "close now" with two trades on
                // must not leave both held because neither could be picked.
                None => {
                    // "Close now" parses as CloseAll plus CancelPending --
                    // both address the whole trade, neither needs to know
                    // which one. Anything else in the list would need naming.
                    let whole_book = actions.iter().any(|a| matches!(a, Action::CloseAll))
                        && actions
                            .iter()
                            .all(|a| matches!(a, Action::CloseAll | Action::CancelPending));
                    let all = open
                        .by_channel
                        .get(&msg.channel_id)
                        .cloned()
                        .unwrap_or_default();
                    // In a forum, a reply to a post that opened nothing here
                    // (a trader the channel does not follow, a hedge) is about
                    // that post: it closes nothing of anyone else's.
                    let elsewhere = msg.topic_id.is_some() && msg.answers().is_some();
                    if whole_book && !all.is_empty() && !elsewhere {
                        Outcome::ManageAll {
                            baskets: all,
                            actions,
                        }
                    } else {
                        Outcome::Ignore(Ignored::NothingToManage)
                    }
                }
            }
        }
        Intent::Open(draft) => {
            if !cfg.follows(&draft) {
                return Outcome::Ignore(Ignored::Refused(format!(
                    "this channel does not follow {}'s calls",
                    draft.source.as_deref().unwrap_or("this trader")
                )));
            }
            if let Some(until) = draft
                .source
                .as_deref()
                .and_then(|s| open.cooling.iter().find(|(k, _)| k.eq_ignore_ascii_case(s)))
                .map(|(_, u)| *u)
            {
                return Outcome::Ignore(Ignored::Refused(format!(
                    "{} is stepping away after losses, as his rules say, until {}",
                    draft.source.as_deref().unwrap_or("this trader"),
                    super::source_rules::until_text(until)
                )));
            }
            if msg.at_ms > 0 && !cfg.hours_allow(msg.at_ms / 1000) {
                return Outcome::Ignore(Ignored::Refused(
                    "outside your hours for this channel".into(),
                ));
            }
            if let Some(rules) = cfg.rules_for(draft.source.as_deref()) {
                if let Some(win) = rules.session {
                    if msg.at_ms > 0 && !super::source_rules::in_session(&win, msg.at_ms / 1000) {
                        return Outcome::Ignore(Ignored::Refused(format!(
                            "outside {}'s active session ({})",
                            draft.source.as_deref().unwrap_or("this trader"),
                            super::source_rules::session_text(&win),
                        )));
                    }
                }
                if let Some(cap) = rules.max_trades_per_day {
                    let count = draft
                        .source
                        .as_deref()
                        .and_then(|s| {
                            open.trades_today
                                .iter()
                                .find(|(k, _)| k.eq_ignore_ascii_case(s))
                                .map(|(_, n)| *n)
                        })
                        .unwrap_or(0);
                    if count >= cap {
                        return Outcome::Ignore(Ignored::Refused(format!(
                            "{} reached his daily limit ({cap} trades today)",
                            draft.source.as_deref().unwrap_or("this trader"),
                        )));
                    }
                }
            }
            let completes_bare = draft.side.is_some_and(|s| {
                open.bare_sides
                    .get(&msg.channel_id)
                    .is_some_and(|b| b.contains(&s))
            });
            if open.counts.get(&msg.channel_id).copied().unwrap_or(0) >= cfg.max_baskets
                && !completes_bare
            {
                return Outcome::Ignore(Ignored::TooManyOpen);
            }
            // The trader's own rules, laid over the channel's.
            let cfg = &cfg.for_source(draft.source.as_deref());
            match plan(&draft, cfg, spec, equity, reference, keep_all_layers) {
                // An auto channel places on its own -- but never from a voice
                // note. Speech-to-text mishears the digits, and the digits are
                // the trade, so a heard order is put in front of the owner to
                // approve rather than opened on a transcript. A realistic one is
                // still surfaced (and notified); only the automatic placement is
                // withheld.
                Ok(p) => match cfg.mode {
                    Mode::Auto if !msg.voice => Outcome::Place(Box::new(p)),
                    _ => Outcome::Ask(Box::new(p), Box::new(draft.clone())),
                },
                Err(why) => Outcome::Ignore(Ignored::Refused(describe(&why))),
            }
        }
    }
}

pub(crate) fn describe(why: &Refusal) -> String {
    match why {
        Refusal::NoSide => "no direction in the message".to_string(),
        Refusal::WatchOnly => "a watched topic: shown here, never placed".to_string(),
        Refusal::NoInstrument => "which market is this? The message names none, so nothing was placed: check it and place it yourself".to_string(),
        Refusal::SymbolNotAllowed(s) => format!("{s} is not on this channel's list"),
        Refusal::TooSmall => "smaller than the broker's minimum".to_string(),
        Refusal::StopWrongSide => "the stop is on the wrong side of the entry".to_string(),
        Refusal::StopTooFar(p) => format!("the stop is {p:.0} pips away — the message was misread"),
        Refusal::EntryTooFar(p) => format!("the entry is {p:.1}% from the market — the message was misread"),
        Refusal::NoTargetAhead => "every target is behind the entry — nowhere to take profit".to_string(),
        Refusal::ChannelMisconfigured(field) => {
            format!("this channel's {field} setting is not a usable number — fix the channel, the message may be fine")
        }
        Refusal::StopNotStated => {
            "this channel gave no stop, and is set to require one rather than be given ours".to_string()
        }
    }
}

/// A plan waiting for a decision, as the app sees it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pending {
    /// A reviewed layer addition belongs to this existing basket.
    #[serde(default)]
    pub parent_basket: Option<String>,
    pub id: String,
    pub channel_id: i64,
    pub channel: String,
    pub message_id: i64,
    pub at_ms: i64,
    /// The message as posted, so the approval screen shows what the provider
    /// said rather than only our reading of it.
    pub text: String,
    pub plan: Plan,
    /// The message's own reading, kept so the plan can be worked out again
    /// when the owner changes something before approving. Re-planning is the
    /// only honest way to edit: a wider stop has to be paid for in lot size,
    /// and that sum belongs to the engine, not to the screen asking for it.
    #[serde(default)]
    pub draft: crate::signals::parse::Draft,
    /// Set when the user has decided, so a decided signal is never silently
    /// re-queued by an edit.
    #[serde(default)]
    pub decided: Option<String>,
    /// Open trades on the other side when it arrived, with hedging off:
    /// approving it closes the ones still open, then places it.
    #[serde(default)]
    pub opposite: Vec<i64>,
    /// The post the message answered and the forum topic it was posted in,
    /// so the trade placed on approval is found by replies as the message
    /// would have been.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> SymbolSpec {
        SymbolSpec {
            reference_price: 3013.0,
            symbol: "XAUUSD".into(),
            digits: 2,
            point: 0.01,
            tick_size: 0.01,
            tick_value: 1.0,
            volume_min: 0.01,
            volume_step: 0.01,
            volume_max: 100.0,
            contract_size: 100.0,
            ..Default::default()
        }
    }

    fn msg(text: &str) -> Inbound {
        Inbound {
            channel_id: -100,
            channel: "Test".into(),
            message_id: 1,
            text: text.into(),
            ..Default::default()
        }
    }

    fn cfg(mode: Mode) -> ChannelConfig {
        let mut c = ChannelConfig::new(-100, "Test");
        c.mode = mode;
        c.default_symbol = "XAUUSD".into();
        c
    }

    const SIGNAL: &str = "GOLD BUY 3003\nSL 2983\nTP 3023";

    const FORUM: i64 = -1001000000001;

    fn forum_channel(sources: &[&str]) -> ChannelConfig {
        let mut c = ChannelConfig::new(FORUM, "SIGNAL FORUM");
        c.mode = Mode::Auto;
        c.sources = sources.iter().map(|s| s.to_string()).collect();
        c
    }

    #[test]
    fn a_traders_replies_are_followed_by_his_rule() {
        use crate::signals::source_rules::SourceRules;
        let mut c = forum_channel(&[]);
        c.follow_management = false;
        c.source_rules.insert(
            "deskalpha".into(),
            SourceRules {
                follow_management: Some(true),
                ..Default::default()
            },
        );
        let reply = Inbound {
            channel_id: FORUM,
            message_id: 30,
            reply_to: Some(20),
            topic_id: Some(2),
            text: "Move Sl to 2893".into(),
            ..Default::default()
        };
        let mut open = Open::default();
        open.by_message.insert((FORUM, 20), "xau".into());
        open.sources.insert("xau".into(), "deskalpha".into());
        assert!(
            matches!(decide(&reply, Some(&c), &spec(), 5_000.0, &[], &open, 2903.0, false), Outcome::Manage { basket, .. } if basket == "xau")
        );
        open.sources.insert("xau".into(), "premium".into());
        assert_eq!(
            decide(
                &reply,
                Some(&c),
                &spec(),
                5_000.0,
                &[],
                &open,
                2903.0,
                false
            ),
            Outcome::Ignore(Ignored::NotFollowingManagement)
        );
    }

    #[test]
    fn sources_and_topics_stay_out_of_the_json_an_older_app_sees_until_set() {
        let plain = serde_json::to_value(ChannelConfig::new(-1, "x")).unwrap();
        assert!(plain.get("sources").is_none());
        let back: ChannelConfig = serde_json::from_value(plain).unwrap();
        assert!(back.sources.is_empty());
        let set = serde_json::to_value(forum_channel(&["personal"])).unwrap();
        assert_eq!(set["sources"], serde_json::json!(["personal"]));
        // A payload without a topic reads as before, and keeps none.
        let m: Inbound =
            serde_json::from_str(r#"{"channel_id":-1,"message_id":2,"reply_to":1,"text":"x"}"#)
                .unwrap();
        assert_eq!((m.topic_id, m.answers()), (None, Some(1)));
        assert!(serde_json::to_value(&m).unwrap().get("topic_id").is_none());
    }

    #[test]
    fn in_a_forum_a_post_at_the_top_of_a_topic_answers_no_post() {
        let m: Inbound = serde_json::from_str(
            r#"{"channel_id":-1,"message_id":20,"reply_to":19,"topic_id":19,"text":"Close"}"#,
        )
        .unwrap();
        assert_eq!(m.answers(), None);
        let r: Inbound = serde_json::from_str(
            r#"{"channel_id":-1,"message_id":21,"reply_to":181,"topic_id":19,"text":"Close"}"#,
        )
        .unwrap();
        assert_eq!(r.answers(), Some(181));
    }

    #[test]
    fn open_source_config_channels_json_ships_empty() {
        let raw = include_str!("../../../../config/channels.json");
        let all: serde_json::Map<String, serde_json::Value> = serde_json::from_str(raw).unwrap();
        assert!(
            all.is_empty(),
            "open-source Talyon must ship with zero pre-configured signal channels"
        );
    }

    #[test]
    fn a_channel_that_is_off_trades_nothing() {
        let out = decide(
            &msg(SIGNAL),
            Some(&cfg(Mode::Off)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::ChannelOff));
    }

    #[test]
    fn a_channel_we_do_not_know_is_never_traded_by_accident() {
        let out = decide(
            &msg(SIGNAL),
            None,
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::UnknownChannel));
    }

    #[test]
    fn a_voice_note_is_surfaced_but_never_auto_placed() {
        // Same realistic order, one typed and one heard, on an auto channel:
        // the typed one is placed, the heard one is put in front of the owner.
        // Speech mishears the digits, so a transcript proposes, it never opens
        // a trade on its own -- even where the channel would.
        let typed = decide(
            &msg(SIGNAL),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(
            matches!(typed, Outcome::Place(_)),
            "typed auto signal places: {typed:?}"
        );

        let mut heard = msg(SIGNAL);
        heard.voice = true;
        let out = decide(
            &heard,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(
            matches!(out, Outcome::Ask(..)),
            "a heard order is asked, not auto-placed: {out:?}"
        );
    }

    #[test]
    fn an_unrealistic_voice_note_is_dropped_by_the_same_checks_as_text() {
        // Recogniser mush: no side, no price. It is not a signal whether typed
        // or heard, so it is ignored -- which is what "honour it if it sounds
        // realistic" means in practice.
        let mut heard = msg("right so anyway the kettle was on and then");
        heard.voice = true;
        let out = decide(
            &heard,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(
            matches!(out, Outcome::Ignore(_)),
            "garbled speech is not a signal: {out:?}"
        );
    }

    #[test]
    fn a_heard_management_instruction_is_honoured() {
        // "break even" is a real instruction and carries no risky
        // entry price, so a voice note may act on it like a typed one.
        let mut open = Open::default();
        open.by_message.insert((-100, 1), "basket-1".into());
        open.latest.insert(-100, "basket-1".into());
        open.counts.insert(-100, 1);
        let mut heard = msg("move to break even now, about 02");
        heard.voice = true;
        let out = decide(
            &heard,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert!(
            matches!(out, Outcome::Manage { .. }),
            "a heard BE should be honoured: {out:?}"
        );
    }

    #[test]
    fn notify_asks_and_auto_places() {
        let ask = decide(
            &msg(SIGNAL),
            Some(&cfg(Mode::Notify)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(matches!(ask, Outcome::Ask(..)), "{ask:?}");
        let place = decide(
            &msg(SIGNAL),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(matches!(place, Outcome::Place(_)), "{place:?}");
    }

    /// The case this is for: a provider posts a stop, spots the typo, edits
    /// the post. Reading that as a second trade would be the worst possible
    /// use of a correction.
    #[test]
    fn correcting_a_post_changes_the_trade_it_opened_rather_than_opening_another() {
        let mut open = Open::default();
        open.by_message.insert((-100, 1), "basket-1".into());
        open.latest.insert(-100, "basket-1".into());
        open.counts.insert(-100, 1);

        let mut m = msg("GOLD BUY 3003
SL 2988
TP 3023");
        m.edited = true;
        let out = decide(
            &m,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[1],
            &open,
            3013.0,
            false,
        );
        match out {
            Outcome::Manage { basket, actions } => {
                assert_eq!(basket, "basket-1");
                assert!(actions.contains(&Action::SetStop(2988.0)), "{actions:?}");
                assert!(
                    actions.iter().any(|a| matches!(a, Action::SetTargets(_))),
                    "{actions:?}"
                );
            }
            other => panic!("an edit to a running trade must manage it: {other:?}"),
        }
    }

    #[test]
    fn an_edit_to_a_message_with_no_trade_is_still_read_as_one() {
        let mut m = msg(SIGNAL);
        m.edited = true;
        let out = decide(
            &m,
            Some(&cfg(Mode::Notify)),
            &spec(),
            5_000.0,
            &[1],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(matches!(out, Outcome::Ask(..)), "{out:?}");
    }

    #[test]
    fn the_same_message_is_never_traded_twice() {
        let out = decide(
            &msg(SIGNAL),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[1],
            &Open::default(),
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::AlreadySeen));
    }

    #[test]
    fn an_edit_is_read_again_because_it_is_new_information() {
        // Providers fix a typo in a stop more often than you would like, and
        // the fix has to reach the trade.
        let mut m = msg(SIGNAL);
        m.edited = true;
        let out = decide(
            &m,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[1],
            &Open::default(),
            3013.0,
            false,
        );
        assert!(matches!(out, Outcome::Place(_)), "{out:?}");
    }

    #[test]
    fn a_reply_manages_the_trade_it_replies_to() {
        let mut open = Open::default();
        open.by_message.insert((-100, 7), "basket-a".into());
        open.latest.insert(-100, "basket-b".into());
        let mut m = msg("Move SL to BE");
        m.reply_to = Some(7);
        let out = decide(
            &m,
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert_eq!(
            out,
            Outcome::Manage {
                basket: "basket-a".into(),
                actions: vec![Action::Breakeven]
            }
        );
    }

    #[test]
    fn an_unknown_reply_never_manages_the_latest_trade() {
        let mut open = Open::default();
        open.latest.insert(-100, "unrelated".into());
        let mut m = msg("close half now");
        m.reply_to = Some(999);
        for edited in [false, true] {
            m.edited = edited;
            assert_eq!(
                decide(
                    &m,
                    Some(&cfg(Mode::Auto)),
                    &spec(),
                    5000.0,
                    &[],
                    &open,
                    3013.0,
                    false
                ),
                Outcome::Ignore(Ignored::NothingToManage)
            );
        }
    }

    #[test]
    fn unthreaded_management_does_not_guess_between_two_open_trades() {
        let mut open = Open::default();
        open.latest.insert(-100, "latest".into());
        open.counts.insert(-100, 2);
        assert_eq!(
            decide(
                &msg("close all now"),
                Some(&cfg(Mode::Auto)),
                &spec(),
                5000.0,
                &[],
                &open,
                3013.0,
                false
            ),
            Outcome::Ignore(Ignored::NothingToManage)
        );
    }

    #[test]
    fn an_edited_opening_post_belongs_to_its_own_basket_before_its_reply_parent() {
        let mut open = Open::default();
        open.by_message.insert((-100, 1), "own".into());
        open.by_message.insert((-100, 7), "parent".into());
        let mut m = msg(SIGNAL);
        m.reply_to = Some(7);
        m.edited = true;
        assert_eq!(open.target(&m).map(String::as_str), Some("own"));
        assert!(
            matches!(decide(&m, Some(&cfg(Mode::Auto)), &spec(), 5000.0, &[], &open, 3013.0, false),
            Outcome::Manage { basket, .. } if basket == "own")
        );
    }

    #[test]
    fn management_with_no_reply_means_the_latest_trade_from_that_channel() {
        let mut open = Open::default();
        open.latest.insert(-100, "basket-b".into());
        let out = decide(
            &msg("close half now"),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert_eq!(
            out,
            Outcome::Manage {
                basket: "basket-b".into(),
                actions: vec![Action::PartialClose { fraction: 0.5 }]
            }
        );
    }

    #[test]
    fn management_for_a_trade_we_do_not_hold_does_nothing() {
        let out = decide(
            &msg("Move SL to BE"),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::NothingToManage));
    }

    #[test]
    fn a_channel_that_posts_and_forgets_can_be_told_to_ignore_its_own_updates() {
        let mut c = cfg(Mode::Auto);
        c.follow_management = false;
        let mut open = Open::default();
        open.latest.insert(-100, "basket-b".into());
        let out = decide(
            &msg("Move SL to BE"),
            Some(&c),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::NotFollowingManagement));
    }

    #[test]
    fn a_channel_cannot_open_more_baskets_than_it_is_allowed() {
        let mut c = cfg(Mode::Auto);
        c.max_baskets = 1;
        let mut open = Open::default();
        open.counts.insert(-100, 1);
        let out = decide(
            &msg(SIGNAL),
            Some(&c),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::TooManyOpen));
        // A bare call on the other side placed minutes ago does not open the cap...
        open.bare_sides.insert(-100, vec![Side::Sell]);
        let out = decide(
            &msg(SIGNAL),
            Some(&c),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::TooManyOpen));
        // ...one on its side does: the block that completes it needs no slot
        // (audit fault 14). The engine refuses it if it does not complete it.
        open.bare_sides.insert(-100, vec![Side::Buy]);
        let out = decide(
            &msg(SIGNAL),
            Some(&c),
            &spec(),
            5_000.0,
            &[],
            &open,
            3013.0,
            false,
        );
        assert!(matches!(out, Outcome::Place(_)), "{out:?}");
    }

    #[test]
    fn chat_is_ignored_and_says_why() {
        let out = decide(
            &msg("Morning all, watching gold today"),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        assert_eq!(out, Outcome::Ignore(Ignored::NotASignal));
    }

    #[test]
    fn a_contradictory_signal_is_refused_with_the_reason_kept() {
        let out = decide(
            &msg("GOLD BUY 3003\nSL 3013"),
            Some(&cfg(Mode::Auto)),
            &spec(),
            5_000.0,
            &[],
            &Open::default(),
            3013.0,
            false,
        );
        match out {
            Outcome::Ignore(Ignored::Refused(why)) => assert!(why.contains("wrong side"), "{why}"),
            other => panic!("{other:?}"),
        }
    }
}
