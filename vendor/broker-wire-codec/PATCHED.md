# Local patch

`broker-wire-codec` 1.0.0 with one change, in `src/profile.rs`:
`LoginProfile::answers` no longer requires the broker to run exactly the
server build written in the login profile. Brokers run different builds and
upgrade on their own; the login values and record parsers already follow the
build the broker reports. Builds older than 4072 are still refused.

Used through `[patch.crates-io]` in the root `Cargo.toml`, and by
`tools/build-browser-wasm.mjs` for the browser module. Remove this folder and
the patch once a release of `broker-wire-codec` carries the change.
