//! Brand-configurable channel profiles and generic fallback reading.
//!
//! Open-source Talyon ships with zero pre-configured signal channels. Brands
//! configure and grant access to their own signal channels via Brand Packs or
//! `talyon-hub`, and every channel arrives in `Mode::Off` until explicitly
//! enabled by the user.

use super::{ChannelConfig, Mode};

/// Built-in topic profile overlay, if any. Open-source Talyon ships none;
/// forum topics inherit the parent group's brand-configured settings in `Mode::Off`.
pub fn topic_profile(_group: &ChannelConfig, _key: i64) -> Option<ChannelConfig> {
    None
}

/// Whether a channel is restricted to watch-only mode by built-in policy.
/// Always `false` in open-source Talyon; use [`is_watch_only`] for dialect-driven policy.
pub fn watch_only(_id: i64) -> bool {
    false
}

/// Whether a channel config is marked watch-only via its hub-configured dialect.
pub fn is_watch_only(cfg: &ChannelConfig) -> bool {
    cfg.dialect.watch_only
}

/// Remove retired channels unless they still carry an open trade (whose
/// breakeven and trailing logic needs the row until it closes).
pub fn drop_retired_ids(
    channels: &mut Vec<ChannelConfig>,
    retired_ids: &[i64],
    open: &std::collections::HashSet<i64>,
) -> Vec<String> {
    let is_retired = |id: i64| retired_ids.contains(&super::topics::split(id).0);
    let mut gone = Vec::new();
    channels.retain(|c| {
        if is_retired(c.id) && !open.contains(&c.id) {
            gone.push(c.name.clone());
            false
        } else {
            true
        }
    });
    gone
}

/// Remove any statically retired channels. Empty in open-source Talyon.
pub fn drop_retired(
    channels: &mut Vec<ChannelConfig>,
    open: &std::collections::HashSet<i64>,
) -> Vec<String> {
    drop_retired_ids(channels, &[], open)
}

/// Built-in channel profiles. Empty in open-source Talyon: brands supply
/// their own channels via Brand Packs or hub grants.
pub fn known() -> Vec<ChannelConfig> {
    Vec::new()
}

/// Generic profile for a channel, arriving safely in `Mode::Off`.
pub fn for_channel(id: i64, name: &str) -> ChannelConfig {
    let mut c = ChannelConfig::new(id, name);
    c.mode = Mode::Off;
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_source_ships_zero_preconfigured_channels() {
        assert!(known().is_empty());
        assert!(!watch_only(-1001000000001));
    }

    #[test]
    fn unknown_channel_is_read_generically_and_arrives_off() {
        let c = for_channel(-1001234567890, "Brand Channel");
        assert_eq!(
            (c.id, c.name.as_str(), c.mode),
            (-1001234567890, "Brand Channel", Mode::Off)
        );
    }

    #[test]
    fn retired_rows_go_unless_a_trade_is_open_on_them() {
        let active = -1001000000001;
        let ret_a = -1001000000015;
        let ret_b = -1001000000017;
        let ret_c = -1001000000018;
        let mut rows = vec![
            ChannelConfig::new(active, "Active Channel"),
            ChannelConfig::new(ret_a, "Retired A"),
            ChannelConfig::new(ret_b, "Retired B"),
            ChannelConfig::new(ret_c, "Retired C"),
        ];
        let retired = [ret_a, ret_b, ret_c];
        let open: std::collections::HashSet<i64> = [ret_c].into_iter().collect();
        let gone = drop_retired_ids(&mut rows, &retired, &open);
        assert_eq!(gone, vec!["Retired A".to_string(), "Retired B".to_string()]);
        assert_eq!(
            rows.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![active, ret_c]
        );
        assert_eq!(
            drop_retired_ids(&mut rows, &retired, &Default::default()).len(),
            1
        );
    }
}
