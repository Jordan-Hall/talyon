//! What the logic needs from outside: the engine in this process, the hub, the
//! public prices and the desktop's keyring. Everything here blocks, so it runs
//! on plain threads, never on the one that draws.

pub mod brand;
pub mod desk;
pub mod feed;
pub mod host;
pub mod http;
pub mod keyring;
#[cfg(test)]
mod practice_hub;
#[cfg(test)]
mod tests;
