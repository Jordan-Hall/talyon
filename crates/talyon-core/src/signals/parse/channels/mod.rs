//! Channel-specific template readers, chosen strictly by `Dialect::reader`
//! (configured per channel on the hub, never hardcoded by Telegram channel ID).
//!
//! Open-source Talyon ships with zero pre-configured private signal channels;
//! brands and private deployments configure their channel dialects on `talyon-hub`.

mod styles;

use super::{Context, Dialect, Draft, InContext, Intent};

pub trait ChannelReader: Send + Sync {
    /// What this message means on this channel.
    fn read(&self, text: &str, dialect: &Dialect, known: &str, reference: f64) -> Intent;

    /// The layer this message adds to the open trade, if it adds one: its
    /// prices, none for "now at market", and whether they are a range.
    fn read_layer(&self, text: &str, dialect: &Dialect, reference: f64)
    -> Option<(Vec<f64>, bool)>;

    /// Whether a new call re-prices this channel's unfilled call on the same
    /// side, as members move their order to it, rather than adding a second
    /// trade: "sell 4254" and ten minutes later "sell 4249".
    fn reprices(&self) -> bool {
        false
    }

    /// Whether this call's prices are taken exactly as written, without the
    /// mistyped-hundred repair (`Intent::with_typos_fixed`). For traders who
    /// post deliberate limits far from the market: moved by a hundred, such a
    /// limit becomes an order near the price instead of being refused as too
    /// far away.
    fn as_written(&self, _draft: &Draft) -> bool {
        false
    }

    /// This message in the light of what the channel said before it, and what
    /// it changes for the messages after. Most channels say nothing that
    /// carries over.
    fn in_context(
        &self,
        _text: &str,
        _dialect: &Dialect,
        _known: &str,
        _reference: f64,
        _at: i64,
        _context: &mut Context,
    ) -> InContext {
        InContext::AsWritten
    }
}

/// The reader for a channel by ID (always `None` in open-source Talyon;
/// use [`reader_for_dialect`] with hub-configured `Dialect::reader`).
pub fn reader_for(_channel_id: i64) -> Option<&'static dyn ChannelReader> {
    None
}

/// Select a template reader strictly by `dialect.reader` configured on the hub.
pub fn reader_for_dialect(dialect: &Dialect) -> Option<&'static dyn ChannelReader> {
    dialect.reader.as_deref().and_then(styles::reader)
}
