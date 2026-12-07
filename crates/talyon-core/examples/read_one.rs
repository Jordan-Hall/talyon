//! What a channel's reader makes of one message: read_one <channel id> <market> < text
use std::io::Read;
use talyon_core::signals::parse::{Dialect, read};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    println!(
        "{:?}",
        read(
            a[1].parse().unwrap(),
            &text,
            &Dialect::default(),
            "XAUUSD",
            a[2].parse().unwrap()
        )
    );
}
