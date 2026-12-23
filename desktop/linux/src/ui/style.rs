//! The app's colours over libadwaita's own, from the same values as every app.

use crate::core::colours::{colours, Palette};

pub fn css(dark: bool, palette: Palette) -> String {
    let c = colours(dark, palette);
    let h = |v: u32| format!("#{v:06x}");
    let (accent, on_accent) = if dark {
        ("#D9A441", "#0B0F14")
    } else {
        ("#8A6212", "#FFFFFF")
    };
    let high = if dark { "#212B37" } else { "#E9EDF2" };
    format!(
        "@define-color window_bg_color {bg};@define-color window_fg_color {fg};@define-color view_bg_color {surface};@define-color view_fg_color {fg};
@define-color headerbar_bg_color {bg};@define-color headerbar_fg_color {fg};@define-color sidebar_bg_color {surface};@define-color sidebar_fg_color {fg};
@define-color card_bg_color {surface};@define-color card_fg_color {fg};@define-color dialog_bg_color {surface};@define-color dialog_fg_color {fg};
@define-color popover_bg_color {raised};@define-color popover_fg_color {fg};@define-color secondary_sidebar_bg_color {surface};@define-color sidebar_backdrop_color {surface};@define-color secondary_sidebar_backdrop_color {surface};@define-color headerbar_backdrop_color {bg};
@define-color accent_bg_color {accent};@define-color accent_fg_color {on_accent};@define-color accent_color {accent};
.card {{ border: 1px solid {outline}; border-radius: 12px; box-shadow: none; }}
.pad {{ padding: 16px; }}
.notice {{ border-color: {accent}; border-left-width: 4px; }}
.strong {{ font-weight: 600; }}
.figure {{ font-size: 1.35em; font-weight: 600; font-feature-settings: \"tnum\"; }}
.place-title {{ font-family: Fraunces, Georgia, serif; font-size: 1.5em; font-weight: 600; }}
.gain {{ color: {up}; }}
.loss {{ color: {down}; }}
.problem {{ color: {fg}; font-weight: 600; }}
.chip {{ border-radius: 999px; padding: 3px 12px; background: {high}; }}
.chosen {{ box-shadow: inset 0 0 0 2px {accent}; }}
.tab {{ border-radius: 0; padding: 6px 12px; border-bottom: 3px solid transparent; background: none; }}
.tab.chosen {{ box-shadow: none; border-bottom-color: {accent}; font-weight: 600; }}
.buy {{ background: {up}; color: {ink}; font-weight: 600; }}
.sell {{ background: {down}; color: {ink}; font-weight: 600; }}
.buy:disabled, .sell:disabled {{ background: {high}; color: {muted}; }}
.chart-card {{ background: {raised}; border: 1px solid {outline}; border-radius: 12px; padding: 12px; }}
.found {{ outline: 3px solid {accent}; outline-offset: 2px; border-radius: 12px; }}
.code {{ font-family: monospace; }}
switch:checked {{ outline: 2px solid {fg}; outline-offset: 1px; }}
.account-button {{ padding: 8px 10px; }}
.bar {{ padding: 6px 10px; background: {surface}; border-bottom: 1px solid {outline}; }}
",
        bg = h(c.background),
        fg = h(c.text),
        surface = h(c.surface),
        raised = h(c.raised),
        outline = h(c.outline),
        muted = h(c.muted),
        up = h(c.up),
        down = h(c.down),
        ink = h(c.on_direction),
    )
}
