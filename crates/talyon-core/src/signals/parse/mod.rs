//! Reading a trading signal out of a message written for a human.
//!
//! Each channel can have its own reader in `channels`, which knows how that
//! channel writes an order and talks a trade through. Anything a channel's
//! reader does not claim falls through to the `generic` reader, which reads the
//! shapes every channel shares -- a symbol, a direction, entries, a stop,
//! targets -- tuned per channel by its `Dialect`. `lexicon` holds what both
//! share: the words for a side, a stop, a target, and how shorthand prices
//! ("89" near 3103) are read.
//!
//! Anything that cannot be read with confidence comes back as `None` rather
//! than a guess: a misread signal places a real order. The reader returns what
//! it found, never what it assumed; filling in a missing stop is the channel
//! config's job.

use serde::{Deserialize, Serialize};

use crate::model::Side;

pub mod channels;
mod generic;
pub(crate) mod lexicon;

pub use generic::{is_replacement, layer_entries};

/// The symbol of a call that names no market a reader can recognise. It is
/// never a default market: the desk asks the user which market it is and
/// places nothing (`Refusal::NoInstrument`).
pub const NO_INSTRUMENT: &str = "?";

/// What a message asked for: a new trade, a change to one already open, or
/// nothing tradeable at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Intent {
    /// A new trade, possibly in several layers.
    Open(Draft),
    /// A change to a trade this channel already gave us.
    Manage(Vec<Action>),
    /// The channel's last call, placed again ("Same level"). The prices are the earlier call's, so whoever acts on
    /// this looks that call up.
    Again,
    /// The last call again at a new price, once its trade is over: SN's
    /// "Re-enter at <price>" after a call went out at breakeven. The side, stop
    /// and targets are that call's.
    AgainAt(f64),
    /// Commentary, a results post, an image caption: not a signal.
    None,
}

/// What the message itself stated, before any channel default is applied.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub symbol: String,
    pub side: Option<Side>,
    /// Every entry the message gave, in the order written. One price is a
    /// single trade; several, or a range, are layers of one trade.
    pub entries: Vec<f64>,
    /// True when the entries came from a range ("3003-3008") rather than a
    /// list, so the channel config decides how many layers to cut it into.
    pub entry_is_range: bool,
    /// Market order: the message said "now", or gave no entry at all.
    pub market: bool,
    pub stop: Option<f64>,
    /// The wider stop some channels post behind the soft one — "hard stop 81".
    /// It is the one that means it: the soft stop moves, this is where the idea
    /// is wrong.
    pub hard_stop: Option<f64>,
    pub targets: Vec<f64>,
    /// A stop written as a distance rather than a level -- "100 pip sl",
    /// "80pip stop loss". It is still the channel's own stop, so it is used
    /// in place of the one we would otherwise invent; the price it works out
    /// to needs the symbol's pip size, which parsing does not have.
    #[serde(default)]
    pub stop_distance_pips: Option<f64>,
    /// "double lots", "2x risk" — a multiplier on this channel's base size,
    /// never on its risk budget.
    pub size_multiple: f64,
    /// The other side of a post that offers both and says so ("<price> sell /
    /// <price> buy / whichever hits"): both rest, and
    /// whichever fills first cancels the other. Only a channel's own reader
    /// sets it. Anything that does not know about it reads the first side
    /// alone, as such a post was always read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub either: Option<Box<Draft>>,
    /// Which trader in a channel that carries several made the call: FORUM
    /// TRADES tags "premium", "numbered", "deskalpha", "personal", "vip",
    /// "desk". The channel's `sources` setting chooses which ones the desk
    /// follows. Only a channel's own reader sets it; none means the channel
    /// has one voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A change to a trade that is already on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Move the stop to a stated price.
    SetStop(f64),
    /// Put the stop this many pips from the trade's entry: "80pip stop loss"
    /// said after the call. The entry is the basket's, so the price is too.
    StopPips(f64),
    /// Move the stop to one of the trade's own targets, 1-based: "set BE to
    /// TP3" locks in the third target. The channel names the target, not the
    /// price, so the price is the basket's.
    StopToTarget(usize),
    /// Move the stop to the basket's entry: risk-free, still running.
    Breakeven,
    /// Breakeven at the far price of the call's own range: "SET BE AT LOWER
    /// LIMIT" on a buy zone puts the stop at the zone's far price, not at our entry.
    BreakevenAtLimit,
    /// Close it at a time of day, UK time: "cut it around 9:50pm". The next
    /// such time after the message.
    CloseAt { hour: u8, minute: u8 },
    /// Trail the stop this many pips behind price from here on: "trail your
    /// SL 40 pips behind". It replaces the channel's usual trail distance for
    /// this trade only.
    Trail { pips: f64 },
    /// Replace the targets.
    SetTargets(Vec<f64>),
    /// Bank part of it. `fraction` is of the basket's remaining volume.
    PartialClose { fraction: f64 },
    /// Out, now, at market.
    CloseAll,
    /// The channel says to pull what has not filled: "Cancel", "Hang fire",
    /// "no longer valid", "Move to <price>". Its orders go whatever price has done
    /// -- unlike CancelPending, the cleanup after a reported target or stop,
    /// which waits for price to confirm the report.
    Cancel,
    /// Pull what has not filled when the current `minutes` candle closes:
    /// "Valid to the end of this candle, cancel if not touched".
    CancelAtCandleClose { minutes: u32 },
    /// The channel says the entry was missed: "missed us", "left without us",
    /// "it's gone". The move went without the order, so whatever never filled
    /// is pulled; anything that did fill keeps running.
    EntryMissed,
    /// A target was hit. Not an instruction — the broker has already done it —
    /// but it tells us the channel is still managing this trade.
    TargetHit(usize),
    /// A stop that only counts on a candle close: "SL is 15 min candle closure
    /// above 33.5". The level is not a price to sit a broker stop on — price
    /// may wick through it and come straight back, and the channel is still in
    /// the trade when it does. `minutes` is the candle it is judged on.
    StopOnClose { level: f64, minutes: u32 },
    /// Pull any layers of this basket that never filled. Emitted when the trade
    /// has hit a target, been stopped, or been closed: a resting entry is then
    /// chasing a move that already happened without us.
    CancelPending,
}

impl Action {
    /// Whether this sets where the trade gets out, so that of two of them the
    /// newer one stands.
    pub fn sets_levels(&self) -> bool {
        matches!(
            self,
            Action::SetStop(_)
                | Action::StopPips(_)
                | Action::StopToTarget(_)
                | Action::Breakeven
                | Action::BreakevenAtLimit
                | Action::CloseAt { .. }
                | Action::Trail { .. }
                | Action::SetTargets(_)
                | Action::StopOnClose { .. }
        )
    }
}

/// Words a channel uses for something the parser needs to recognise. Empty
/// lists mean "use the defaults", which is what every channel starts with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Dialect {
    /// Extra symbol spellings this channel uses: ("gold", "XAUUSD").
    #[serde(default)]
    pub symbols: Vec<(String, String)>,
    /// Phrases that mean buy and sell, beyond the obvious ones.
    #[serde(default)]
    pub buy_words: Vec<String>,
    #[serde(default)]
    pub sell_words: Vec<String>,
    /// When a channel posts prices short ("sl 428" meaning 2993.0), this is the
    /// power of ten to shift by. Zero means take prices as written.
    #[serde(default)]
    pub price_shift: i32,
    /// The message must contain at least one of these to be a trade at all.
    ///
    /// Every channel has a house style for an order — a marker, the word
    /// "relayer", a stop — and the things that look like orders but are not
    /// (a list of longer-term targets) do not have it. Requiring the shape is
    /// far safer than trying to list everything a person might chat about.
    #[serde(default)]
    pub require_any: Vec<String>,
    /// Phrases that mean this is talk about a trade rather than a trade:
    /// results, post-mortems, thinking out loud. Any one of them is enough.
    #[serde(default)]
    pub reject_any: Vec<String>,
    /// This channel's own words for a label the parser already knows, read
    /// as that label: "<price> re" for a relayer, "Take <price>" for a
    /// target. Whole words only, and only for this channel, because "take"
    /// means something else everywhere else.
    #[serde(default)]
    pub aliases: Vec<(String, String)>,
    /// Optional template reader name configured per channel on `talyon-hub`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader: Option<String>,
    /// When true, signals on this channel are watched only and never auto-placed.
    #[serde(default)]
    pub watch_only: bool,
}

/// What a channel said earlier that changes how its next messages read, kept
/// per channel by whoever reads its messages in order -- the desk, the
/// replay, the scorer -- and handed to its reader with each message. Only a
/// channel's own reader writes it, and everything in it runs out, so a word
/// said on Monday cannot change a call on Tuesday.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    /// Calls not to take: "don't take the next two signals". How many are
    /// left, and until when (unix
    /// seconds).
    #[serde(default)]
    pub skip: u32,
    #[serde(default)]
    pub skip_until: i64,
    /// When the last call was skipped, so the layers that follow it are not
    /// added to whatever trade is still on.
    #[serde(default)]
    pub skipped_at: i64,
    /// "change sell": the block that follows is a new call on this side,
    /// replacing the one before, until `side_until`.
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub side_until: i64,
    /// The targets of the call now running, for a message that reuses them
    /// by name ("Same Target levels") instead of writing them again.
    #[serde(default)]
    pub last_targets: Vec<f64>,
    /// When a short split call was posted whose full idea has not come yet
    /// (unix seconds; 0 for none), and until when that idea is half size.
    #[serde(default)]
    pub split_at: i64,
    #[serde(default)]
    pub half_until: i64,
}

/// How a message reads given what the channel said before it.
#[derive(Debug, Clone, PartialEq)]
pub enum InContext {
    /// As written: read it the usual way.
    AsWritten,
    /// A call the channel said not to take, or one of its layers.
    Skip,
    /// Read this instead: the call the message makes with what came before
    /// it (prices and "layer" lines after "change sell"),
    /// and whether it replaces the channel's unfilled call.
    ReadAs { text: String, replaces: bool },
}

/// Read `text` from `channel_id` in the light of what it said before, and
/// remember what this message changes. `at` is when it was posted, unix
/// seconds. A channel without its own reader, or whose reader keeps no
/// context, always reads as written.
pub fn in_context(
    _channel_id: i64,
    text: &str,
    dialect: &Dialect,
    known: &str,
    reference: f64,
    at: i64,
    context: &mut Context,
) -> InContext {
    match channels::reader_for_dialect(dialect) {
        Some(reader) => reader.in_context(text, dialect, known, reference, at, context),
        None => InContext::AsWritten,
    }
}

/// Read a message with the generic reader only.
pub fn parse(text: &str, dialect: &Dialect, known: &str, reference: f64) -> Intent {
    generic::parse(text, dialect, known, reference)
}

/// Read a message: by its configured template reader (`dialect.reader`) when
/// set on the hub, else by the generic reader.
pub fn read(
    _channel_id: i64,
    text: &str,
    dialect: &Dialect,
    known: &str,
    reference: f64,
) -> Intent {
    match channels::reader_for_dialect(dialect) {
        Some(reader) => match reader.read(text, dialect, known, reference) {
            Intent::Open(d) if reader.as_written(&d) => return Intent::Open(d),
            intent => with_reported_result(intent, text),
        },
        None => generic::parse(text, dialect, known, reference),
    }
    .with_typos_fixed(known, reference)
}

impl Intent {
    /// A price in a call that cannot be what the channel meant, read the way a
    /// member reads it: the hundreds were mistyped. "SL 3149" on a buy at
    /// 3068 is 3049; "SL 2725" on a sell at 2818 is 2825; a zone "2967 -
    /// 3060" is 3067 - 3060. A price is only moved when, as written, it is
    /// more than $50 from where it belongs (a zone end from the other end, a
    /// stop or target from the entry) and moving its hundreds puts it on the
    /// right side within $50. Anything else is left as the channel wrote it.
    fn with_typos_fixed(self, known: &str, reference: f64) -> Intent {
        match self {
            // `reference` is the quote of the channel's own market: a call in
            // another market (bitcoin, oil, a pair) is not read against it.
            // A call naming no market is read against the channel's own, as
            // its shorthand is: the user is asked which market it is.
            Intent::Open(d)
                if !d.symbol.is_empty()
                    && d.symbol != NO_INSTRUMENT
                    && !known.is_empty()
                    && d.symbol != known =>
            {
                Intent::Open(d)
            }
            Intent::Open(d) => Intent::Open(typos_fixed(d, reference)),
            other => other,
        }
    }
}

/// Gold is written in its last two digits and a hundreds the reader knows;
/// the same last digits nearest `anchor`, and a hundred either side.
pub(crate) fn hundreds_near(price: f64, anchor: f64) -> [f64; 3] {
    let low = price.rem_euclid(100.0);
    let base = ((anchor - low) / 100.0).round() * 100.0 + low;
    [base - 100.0, base, base + 100.0]
}

fn typos_fixed(mut d: Draft, market: f64) -> Draft {
    const FAR: f64 = 50.0;
    // Only gold's scale: a hundred is a typo there, not a move. SP500
    // trades in the same range, and a hundred points is a real move there.
    if !(1_000.0..10_000.0).contains(&market) || crate::model::is_index(&d.symbol) {
        return d;
    }
    let Some(side) = d.side else { return d };
    // A call far above the market's scale -- a bitcoin call ("Sl 80900")
    // read against the gold quote -- is not gold with a typo. (Shorthand is
    // small, never large, so nothing gold writes is caught by this.)
    let off_scale = |p: f64| p > market * 2.0;
    if d.entries
        .iter()
        .chain(d.stop.iter())
        .chain(d.targets.iter())
        .any(|p| off_scale(*p))
    {
        return d;
    }
    let sign = side.sign();
    // The whole call a hundred out, entries, stop and targets alike: DS's
    // "3091 - 3084 / SL 3083" with gold at 2991. Nothing inside the call can
    // tell, so the market does, and only for a call too far away to be taken
    // as written (the desk refuses an entry 2% from the market) that lands
    // within reach of the market moved by whole hundreds.
    if let Some(first) = d.entries.first().copied() {
        if (first - market).abs() > market * 0.015 {
            let shift = ((market - first) / 100.0).round() * 100.0;
            if shift != 0.0 && (first + shift - market).abs() <= FAR {
                d.entries.iter_mut().for_each(|e| *e += shift);
                d.stop = d.stop.map(|s| s + shift);
                d.hard_stop = d.hard_stop.map(|s| s + shift);
                d.targets.iter_mut().for_each(|t| *t += shift);
            }
        }
    }
    // A zone end far from its partner: "2967 - 3060" is 3067 - 3060.
    if let [first, second] = d.entries[..] {
        let mend = |p: f64, partner: f64| {
            if (p - partner).abs() > FAR {
                hundreds_near(p, partner)
                    .into_iter()
                    .find(|q| (q - partner).abs() <= FAR)
                    .unwrap_or(p)
            } else {
                p
            }
        };
        // The end nearer the market is the one written right.
        if (first - market).abs() <= (second - market).abs() {
            d.entries[1] = mend(second, first);
        } else {
            d.entries[0] = mend(first, second);
        }
    }
    // The entry mistyped instead: when the stop and the targets agree with
    // the market and the entry does not, the entry is moved by hundreds.
    if let (Some(lo), Some(hi)) = (
        d.targets.iter().copied().reduce(f64::min),
        d.targets.iter().copied().reduce(f64::max),
    ) {
        let middle = (lo + hi) / 2.0;
        let far_from = |x: f64| d.entries.iter().all(|e| (e - x).abs() > FAR);
        if hi - lo <= 2.0 * FAR
            && (middle - market).abs() <= 2.0 * FAR
            && far_from(middle)
            && far_from(market)
        {
            if let Some(first) = d.entries.first().copied() {
                if let Some(fixed) = hundreds_near(first, market)
                    .into_iter()
                    .find(|q| (q - market).abs() <= FAR)
                {
                    let shift = fixed - first;
                    d.entries.iter_mut().for_each(|e| *e += shift);
                    d.stop = d.stop.map(|s| {
                        if (s - first).abs() <= FAR {
                            s + shift
                        } else {
                            s
                        }
                    });
                }
            }
        }
    }
    let entry = d.entries.first().copied().unwrap_or(market);
    let fix = |price: f64, ahead: f64| -> f64 {
        // `ahead`: +1 for a target (beyond the entry in the trade's favour),
        // -1 for a stop.
        // Within reach it is theirs, even on the wrong side of one layer: a
        // zone's TP1 often sits inside the zone.
        if (price - entry).abs() <= FAR {
            return price;
        }
        let right_side = |p: f64| (p - entry) * sign * ahead > 0.0;
        hundreds_near(price, entry)
            .into_iter()
            .filter(|p| right_side(*p) && (p - entry).abs() <= FAR)
            .min_by(|a, b| (a - entry).abs().total_cmp(&(b - entry).abs()))
            .unwrap_or(price)
    };
    d.stop = d.stop.map(|s| fix(s, -1.0));
    d.hard_stop = d.hard_stop.map(|s| fix(s, -1.0));
    d.targets = d.targets.iter().map(|t| fix(*t, 1.0)).collect();
    d
}

/// A reported target or stop ("TP1 hit", "SL hit") pulls the trade's unfilled
/// layers whatever else the channel's reader made of the message: the broker
/// may not hold the channel's targets, so its report is the backstop for
/// "TP1 is in, cancel the layers". It never closes a filled leg.
fn with_reported_result(intent: Intent, text: &str) -> Intent {
    let reported = generic::reported_result(text);
    match intent {
        Intent::Open(_) | Intent::Again | Intent::AgainAt(_) => intent,
        _ if reported.is_empty() => intent,
        Intent::Manage(mut actions) => {
            for a in reported {
                if !actions.contains(&a) {
                    actions.push(a);
                }
            }
            Intent::Manage(actions)
        }
        Intent::None => Intent::Manage(reported),
    }
}

/// The last call re-entered at `price`: one entry there, its side, stop and
/// targets kept.
pub fn at_price(call: &Draft, price: f64) -> Draft {
    Draft {
        entries: vec![price],
        entry_is_range: false,
        market: false,
        ..call.clone()
    }
}

/// Whether a new call from `channel_id` re-prices its unfilled call on the
/// same side (see `ChannelReader::reprices`). Prefer [`reprices_dialect`].
pub fn reprices(channel_id: i64) -> bool {
    channels::reader_for(channel_id).is_some_and(|r| r.reprices())
}

/// Whether a new call on this channel re-prices its unfilled call on the same
/// side, determined from `dialect.reader`.
pub fn reprices_dialect(dialect: &Dialect) -> bool {
    channels::reader_for_dialect(dialect).is_some_and(|r| r.reprices())
}

/// A layer for an open trade, by the channel's configured template reader when set.
pub fn read_layer(
    _channel_id: i64,
    text: &str,
    dialect: &Dialect,
    reference: f64,
) -> Option<(Vec<f64>, bool)> {
    match channels::reader_for_dialect(dialect) {
        Some(reader) => reader.read_layer(text, dialect, reference),
        None => generic::layer_entries(text, dialect, reference),
    }
}

#[cfg(test)]
mod typo_tests {
    use super::{Draft, typos_fixed};
    use crate::model::Side;

    fn call(side: Side, entries: &[f64], stop: f64, targets: &[f64]) -> Draft {
        Draft {
            side: Some(side),
            entries: entries.to_vec(),
            stop: Some(stop),
            targets: targets.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn a_mistyped_hundred_is_read_as_the_channel_meant_it() {
        // A buy zone with its stop a hundred high.
        assert_eq!(
            typos_fixed(
                call(Side::Buy, &[3068.0, 3063.0], 3149.0, &[3071.0]),
                3069.0
            )
            .stop,
            Some(3049.0)
        );
        // A sell with its stop a hundred low.
        assert_eq!(
            typos_fixed(
                call(Side::Sell, &[2818.0, 2821.0], 2725.0, &[2815.0]),
                2817.0
            )
            .stop,
            Some(2825.0)
        );
        // Targets and stop all written a hundred low on a buy.
        let d = typos_fixed(
            call(
                Side::Buy,
                &[2982.0, 2978.0],
                2874.0,
                &[2886.0, 2888.0, 2903.0],
            ),
            2983.0,
        );
        assert_eq!(
            (d.stop, d.targets),
            (Some(2974.0), vec![2986.0, 2988.0, 3003.0])
        );
        // One end of the zone a hundred low.
        let d = typos_fixed(
            call(Side::Buy, &[2967.0, 3060.0], 3059.0, &[3069.0]),
            3063.0,
        );
        assert_eq!((d.entries, d.stop), (vec![3067.0, 3060.0], Some(3059.0)));
        // Stop and target agree with the market: the entry is what is wrong.
        let d = typos_fixed(
            call(Side::Buy, &[2811.0, 2808.0], 2903.0, &[2914.0, 2917.0]),
            2910.0,
        );
        assert_eq!((d.entries, d.stop), (vec![2911.0, 2908.0], Some(2903.0)));
        // Every price a hundred high: only the market can say so.
        let d = typos_fixed(
            call(Side::Buy, &[3091.0, 3084.0], 3083.0, &[3093.0, 3095.0]),
            2991.7,
        );
        assert_eq!(
            (d.entries, d.stop, d.targets),
            (vec![2991.0, 2984.0], Some(2983.0), vec![2993.0, 2995.0])
        );
        // Entry and stop two hundred low, targets right.
        let d = typos_fixed(
            call(Side::Buy, &[2772.0], 2768.0, &[2975.0, 2978.0, 2984.0]),
            2973.0,
        );
        assert_eq!(
            (d.entries, d.stop, d.targets),
            (vec![2972.0], Some(2968.0), vec![2975.0, 2978.0, 2984.0])
        );
    }

    #[test]
    fn a_price_that_can_be_meant_is_left_alone() {
        // A swing target 200 away, a 60-dollar stop and a TP1 inside the zone.
        let d = call(
            Side::Buy,
            &[3213.0, 3208.0],
            3153.0,
            &[3210.0, 3273.0, 3413.0],
        );
        assert_eq!(typos_fixed(d.clone(), 3214.0), d);
        // A limit a little way off is a limit.
        let far = call(Side::Sell, &[3053.0, 3058.0], 3063.0, &[3043.0]);
        assert_eq!(typos_fixed(far.clone(), 3013.0), far);
        // Not gold's scale.
        let btc = call(Side::Buy, &[65_000.0], 64_000.0, &[66_000.0]);
        assert_eq!(typos_fixed(btc.clone(), 65_100.0), btc);
    }
}
