#!/usr/bin/env bash
# Builds the Linux app. Needs libgtk-4-dev and libadwaita-1-dev.
#   build-linux.sh [--view-only-brokers] [--brand-dir <folder made by deploy/desktop/brand_desktop.py>]
# --view-only-brokers: nobody can trade a broker account from this build. The engine refuses.
set -euo pipefail
BRAND_DIR=""
FEATURES="native-gtk"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --brand-dir) BRAND_DIR="${2:?--brand-dir needs a folder}"; shift 2 ;;
    --view-only-brokers) FEATURES="native-gtk,view-only-brokers"; shift ;;
    *) echo "Not known: $1" >&2; exit 2 ;;
  esac
done
if [[ -n "$BRAND_DIR" && ! -f "$BRAND_DIR/brand.json" ]]; then
  echo "There is no brand.json in $BRAND_DIR" >&2
  exit 2
fi

HERE="$(cd "$(dirname "$0")/.." && pwd)"
if [[ "$FEATURES" == *view-only-brokers* ]]; then
  # The engine must refuse before anything is built to be handed out.
  cargo test --manifest-path "$HERE/../../Cargo.toml" -p talyon-desktop-ffi --features view-only-brokers --lib view_only_build
fi
cargo build --manifest-path "$HERE/Cargo.toml" --release --locked --features "$FEATURES"
BIN_DIR="${CARGO_TARGET_DIR:-$HERE/target}/release"
if [[ -n "$BRAND_DIR" ]]; then
  for f in brand.json brand-logo.png brand-wordmark.png; do
    [[ -f "$BRAND_DIR/$f" ]] && cp "$BRAND_DIR/$f" "$BIN_DIR/$f"
  done
  for f in "$BRAND_DIR"/*.desktop; do
    [[ -f "$f" ]] || continue
    cp "$f" "$BIN_DIR/"
    # Named as the launcher asks for it.
    if [[ -f "$BRAND_DIR/app-icon.png" ]]; then
      cp "$BRAND_DIR/app-icon.png" "$BIN_DIR/$(sed -n 's/^Icon=//p' "$f").png"
    fi
  done
else
  cp "$HERE/packaging/com.talyon.desktop.desktop" "$BIN_DIR/"
  cp "$HERE/../../design/brands/talyon/app-icon.svg" "$BIN_DIR/com.talyon.desktop.svg"
fi
echo "Ready: $BIN_DIR/talyon-desktop"
