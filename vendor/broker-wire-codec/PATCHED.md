# Local patch

`broker-wire-codec` 1.0.0 with these changes. In `src/profile.rs`:
`LoginProfile::answers` no longer requires the broker to run exactly the
server build written in the login profile. Brokers run different builds and
upgrade on their own; the login values and record parsers already follow the
build the broker reports. Builds older than 4072 are still refused.

`src/browser_deals.rs`, exported by `src/browser_codec.rs`, lets the browser ask
for deal history and follow prices. The requests and decoders are the crate's own.

`src/browser_desk.rs` works out the account as the apps show it (profit, equity,
margin, UTC times) from the session's own book and prices. `read_session.rs`,
`read_live_book.rs` and `read_quote_prices.rs` give it what it reads, and
`browser_history.rs` joins minutes into candles on the broker's clock
(`chart_bars_json`).

Used through `[patch.crates-io]` in the root `Cargo.toml`, and by
`tools/build-browser-wasm.mjs` for the browser module. Remove this folder and
the patch once a release of `broker-wire-codec` carries the changes.
