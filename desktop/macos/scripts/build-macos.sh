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
OUT="$ROOT/desktop/macos/build"
mkdir -p "$OUT"

echo "==> Building Rust universal static library (arm64 + x86_64) for macOS Metal"
cargo build --manifest-path "$ROOT/Cargo.toml" -p talyon-desktop-ffi --release --target aarch64-apple-darwin
cargo build --manifest-path "$ROOT/Cargo.toml" -p talyon-desktop-ffi --release --target x86_64-apple-darwin
lipo -create \
  "$ROOT/target/aarch64-apple-darwin/release/libtalyon_desktop_ffi.a" \
  "$ROOT/target/x86_64-apple-darwin/release/libtalyon_desktop_ffi.a" \
  -output "$OUT/libtalyon_desktop_ffi.a"

echo "==> Generating Xcode project & archiving native macOS app"
cd "$ROOT/desktop/macos"
xcodegen generate
xcodebuild -project KedgeDesktop.xcodeproj -scheme KedgeDesktop -configuration Release \
  -archivePath "$OUT/Kedge.xcarchive" archive CODE_SIGNING_ALLOWED=NO

if [[ -n "$BRAND_DIR" && -d "$BRAND_DIR" ]]; then
  echo "==> Stamping white-label brand overlay from $BRAND_DIR"
  APP_RES="$OUT/Kedge.xcarchive/Products/Applications/Talyon.app/Contents/Resources"
  APP_PLIST="$OUT/Kedge.xcarchive/Products/Applications/Talyon.app/Contents/Info.plist"
  mkdir -p "$APP_RES"
  for f in brand.json brand-logo.png brand-wordmark.png; do
    [[ -f "$BRAND_DIR/$f" ]] && cp "$BRAND_DIR/$f" "$APP_RES/$f"
  done
  if [[ -f "$BRAND_DIR/macos-brand.json" && -f "$APP_PLIST" ]]; then
    DISPLAY_NAME=$(python3 -c "import json; print(json.load(open('$BRAND_DIR/macos-brand.json'))['CFBundleDisplayName'])")
    BUNDLE_ID=$(python3 -c "import json; print(json.load(open('$BRAND_DIR/macos-brand.json'))['CFBundleIdentifier'])")
    /usr/libexec/PlistBuddy -c "Set :CFBundleDisplayName $DISPLAY_NAME" "$APP_PLIST" || true
    /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $BUNDLE_ID" "$APP_PLIST" || true
  fi
fi

# Last, because changing anything inside the app breaks its signature. "-" is an
# ad hoc signature: Apple Silicon runs nothing unsigned, and a Developer ID needs
# the paid membership (docs/SIGNING.md).
codesign --force --deep --options runtime --sign "${MAC_SIGN_IDENTITY:--}" "$OUT/Kedge.xcarchive/Products/Applications/Talyon.app"

echo "==> Native macOS build complete (universal arm64+x86_64, zero WebView)."
