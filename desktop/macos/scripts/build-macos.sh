#!/usr/bin/env bash
# Builds the universal Mac app into desktop/macos/build/Kedge.xcarchive.
#   --brand-dir DIR   put a brand's name, colours, logo, icon and version into it
# CODE_SIGN_IDENTITY names the certificate for a branded app. Without one it is
# signed for this Mac only.
set -euo pipefail
BRAND_DIR=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --brand-dir)
      [[ $# -ge 2 && -d "$2" ]] || { echo "error: --brand-dir needs a folder that exists" >&2; exit 1; }
      BRAND_DIR="$(cd "$2" && pwd)"; shift 2 ;;
    *) echo "error: unknown option $1" >&2; exit 1 ;;
  esac
done

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="$ROOT/desktop/macos/build"
mkdir -p "$OUT"

echo "==> Building the engine for arm64 and x86_64"
cargo build --manifest-path "$ROOT/Cargo.toml" -p talyon-desktop-ffi --release --target aarch64-apple-darwin
cargo build --manifest-path "$ROOT/Cargo.toml" -p talyon-desktop-ffi --release --target x86_64-apple-darwin
lipo -create \
  "$ROOT/target/aarch64-apple-darwin/release/libtalyon_desktop_ffi.a" \
  "$ROOT/target/x86_64-apple-darwin/release/libtalyon_desktop_ffi.a" \
  -output "$OUT/libtalyon_desktop_ffi.a"

echo "==> Generating the Xcode project and archiving the app"
cd "$ROOT/desktop/macos"
xcodegen generate
xcodebuild -project KedgeDesktop.xcodeproj -scheme KedgeDesktop -configuration Release \
  -destination "generic/platform=macOS" -archivePath "$OUT/Kedge.xcarchive" archive

if [[ -n "$BRAND_DIR" ]]; then
  echo "==> Adding the brand from $BRAND_DIR"
  APP="$OUT/Kedge.xcarchive/Products/Applications/Kedge.app"
  PLIST="$APP/Contents/Info.plist"
  mkdir -p "$APP/Contents/Resources"
  for f in brand.json brand-logo.png brand-wordmark.png; do
    if [[ -f "$BRAND_DIR/$f" ]]; then cp "$BRAND_DIR/$f" "$APP/Contents/Resources/$f"; fi
  done
  # The icon: a finished app.icns, or a square app-icon.png of 1024 pixels to make one from.
  ICON="$APP/Contents/Resources/AppIcon.icns"
  if [[ -f "$BRAND_DIR/app.icns" ]]; then
    cp "$BRAND_DIR/app.icns" "$ICON"
    plutil -replace CFBundleIconFile -string AppIcon "$PLIST"
  elif [[ -f "$BRAND_DIR/app-icon.png" ]]; then
    SET="$OUT/AppIcon.iconset"
    mkdir -p "$SET"
    for size in 16 32 128 256 512; do
      sips -z "$size" "$size" "$BRAND_DIR/app-icon.png" --out "$SET/icon_${size}x${size}.png" >/dev/null
      sips -z "$((size * 2))" "$((size * 2))" "$BRAND_DIR/app-icon.png" --out "$SET/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$SET" -o "$ICON"
    plutil -replace CFBundleIconFile -string AppIcon "$PLIST"
  fi
  # read_json FILE KEY: nothing when the key is not there.
  read_json() { python3 -c 'import json, sys; print(json.load(open(sys.argv[1], encoding="utf-8")).get(sys.argv[2], ""))' "$1" "$2"; }
  stamp() {
    [[ -n "$2" ]] || return 0
    plutil -replace "$1" -string "$2" "$PLIST"
  }
  if [[ -f "$BRAND_DIR/macos-brand.json" ]]; then
    for key in CFBundleDisplayName CFBundleName CFBundleIdentifier; do
      value="$(read_json "$BRAND_DIR/macos-brand.json" "$key")"
      stamp "$key" "$value"
    done
  fi
  # The updater compares these with what the brand has published.
  if [[ -f "$BRAND_DIR/brand.json" ]]; then
    version="$(read_json "$BRAND_DIR/brand.json" app_version)"
    code="$(read_json "$BRAND_DIR/brand.json" app_version_code)"
    stamp CFBundleShortVersionString "$version"
    stamp CFBundleVersion "$code"
  fi
  # Changing anything inside breaks the signature, and macOS then refuses to open the app.
  codesign --force --options runtime --preserve-metadata=entitlements --sign "${CODE_SIGN_IDENTITY:--}" "$APP"
  codesign --verify --strict "$APP"
fi

echo "==> Done: $OUT/Kedge.xcarchive"
