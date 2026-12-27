#!/usr/bin/env bash
# Type-check every Linux screen, on any PC, with no GTK installed. The library tests do not compile the screens, and
# 1.3.7 failed on the server because of that. It does not link or run them.
#
#   bash tools/check-linux-screens.sh        about two minutes the first time, seconds after
set -euo pipefail
cd "$(dirname "$0")/.."
lock=desktop/linux/Cargo.toml
cargo fetch --locked --manifest-path "$lock"
# Tell each GTK crate not to look for its library: checking never links.
crates=("${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/{cairo-sys-rs,gdk-pixbuf-sys,gdk4-sys,gio-sys,glib-sys,gobject-sys,graphene-sys,gsk4-sys,gtk4-sys,libadwaita-sys,pango-sys,pangocairo-sys}-*)
for c in "${crates[@]}"; do
  [ -f "$c/Cargo.toml" ] || continue
  while read -r lib; do
    name=$(echo "$lib" | tr 'a-z.-' 'A-Z__')
    export "SYSTEM_DEPS_${name}_NO_PKG_CONFIG=1" "SYSTEM_DEPS_${name}_LIB=$lib"
  done < <(sed -nE 's/^\[package\.metadata\.system-deps\.([A-Za-z0-9_-]+)\]\r?$/\1/p' "$c/Cargo.toml")
done
CARGO_INCREMENTAL=0 cargo check --locked --manifest-path "$lock" --features native-gtk --lib --bins --examples "$@"
