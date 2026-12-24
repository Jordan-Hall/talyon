//! Talyon for the Linux desktop.
//!
//! `core` decides, `service` talks to the engine, the hub and the keyring, and
//! `ui` draws. Only `ui` needs GTK.

pub mod core;
pub mod service;
#[cfg(feature = "native-gtk")]
pub mod ui;
