#!/usr/bin/env bash
set -euo pipefail
BRAND_DIR=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --brand-dir) BRAND_DIR="$2"; shift 2 ;;
    *) shift ;;
  esac
done

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
echo "==> Building Native Linux (GTK4 + Libadwaita + Direct GPU 240fps + AI Harness)"
cargo build --manifest-path "$ROOT/desktop/linux/Cargo.toml" --release --features native-gtk
BIN_DIR="$ROOT/desktop/linux/target/release"
if [[ -n "$BRAND_DIR" && -d "$BRAND_DIR" ]]; then
  echo "==> Stamping white-label brand overlay from $BRAND_DIR"
  for f in brand.json brand-logo.png brand-wordmark.png; do
    [[ -f "$BRAND_DIR/$f" ]] && cp "$BRAND_DIR/$f" "$BIN_DIR/$f"
  done
  cp "$BRAND_DIR"/*.desktop "$BIN_DIR/" 2>/dev/null || true
fi
echo "==> Native Linux binary ready at $BIN_DIR/talyon-desktop-linux (zero WebView)."
