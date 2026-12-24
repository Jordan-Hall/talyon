//! Runs the pretend hub by itself, to try the app without contacting anyone:
//!   cargo run --example practice_hub -- 8099
//! and start the app with a brand.json whose hub_url is http://127.0.0.1:8099.

#[path = "../src/service/practice_hub.rs"]
mod practice_hub;

fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(8099);
    let hub = practice_hub::start(port);
    hub.world.lock().expect("just made").staff = true;
    println!("{}", hub.base);
    loop {
        std::thread::park();
    }
}
