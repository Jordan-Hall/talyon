//! Hardware-free desktop execution hotkey engine (replaces physical Magic Keys hardware).
//! Pure state machine: validates armed state and converts key chords into deterministic
//! execution intents consumed by `gd-core` / `gd-sizing` / `gd-orders` / `gd-positions`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    BuyMarket,
    SellMarket,
    MoveAllWinnersToBe,
    CloseQuarter,
    CloseHalf,
    ToggleTrailing,
    SafeReverse,
    CancelAllPending,
    EmergencyFlattenAndDisarm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChord {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub chord: KeyChord,
    pub action: HotkeyAction,
    pub label: String,
    #[serde(default)]
    pub requires_armed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub enabled: bool,
    pub bindings: Vec<HotkeyBinding>,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bindings: vec![
                HotkeyBinding {
                    chord: KeyChord {
                        key: "B".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::BuyMarket,
                    label: "Shift+B · Buy market (preset risk)".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "S".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::SellMarket,
                    label: "Shift+S · Sell market (preset risk)".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "E".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::MoveAllWinnersToBe,
                    label: "Shift+E · Move winners to breakeven".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "1".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::CloseQuarter,
                    label: "Shift+1 · Close 25% of active symbol".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "2".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::CloseHalf,
                    label: "Shift+2 · Close 50% of active symbol".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "T".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::ToggleTrailing,
                    label: "Shift+T · Toggle live trailing on active position".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "R".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::SafeReverse,
                    label: "Shift+R · Safe reverse active position".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "C".into(),
                        ctrl: false,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::CancelAllPending,
                    label: "Shift+C · Cancel all pending orders".into(),
                    requires_armed: true,
                },
                HotkeyBinding {
                    chord: KeyChord {
                        key: "X".into(),
                        ctrl: true,
                        shift: true,
                        alt: false,
                    },
                    action: HotkeyAction::EmergencyFlattenAndDisarm,
                    label: "Ctrl+Shift+X · Emergency flatten & disarm".into(),
                    requires_armed: false,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HotkeyOutcome {
    Ignored,
    BlockedDisarmed {
        action: HotkeyAction,
        reason: String,
    },
    Dispatch {
        action: HotkeyAction,
        label: String,
    },
}

pub fn evaluate_hotkey(config: &HotkeyConfig, chord: &KeyChord, armed: bool) -> HotkeyOutcome {
    if !config.enabled {
        return HotkeyOutcome::Ignored;
    }
    let Some(binding) = config.bindings.iter().find(|b| {
        b.chord.ctrl == chord.ctrl
            && b.chord.shift == chord.shift
            && b.chord.alt == chord.alt
            && b.chord.key.eq_ignore_ascii_case(&chord.key)
    }) else {
        return HotkeyOutcome::Ignored;
    };
    if binding.requires_armed && !armed {
        return HotkeyOutcome::BlockedDisarmed {
            action: binding.action,
            reason: format!(
                "Engine is disarmed — confirm biometrics to arm before using {}",
                binding.label
            ),
        };
    }
    HotkeyOutcome::Dispatch {
        action: binding.action,
        label: binding.label.clone(),
    }
}
