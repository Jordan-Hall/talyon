#!/usr/bin/env sh
# Talyon — Self-Hosted macOS Installer
# Usage:
#   curl -fsSL https://api.talyon.example/pkg/install-macos.sh | sh
set -eu

REPO_BASE="${TFG_REPO_BASE:-https://api.talyon.example/pkg}"
APP_DIR="/Applications/Talyon.app"
if [ ! -w "/Applications" ]; then
  APP_DIR="$HOME/Applications/Talyon.app"
fi

echo "==> Installing Talyon to $APP_DIR"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

curl -fsSL "$REPO_BASE/macos/Talyon-macOS.zip" -o "$TMP/tfg.zip"
unzip -q "$TMP/tfg.zip" -d "$TMP/extracted"
mkdir -p "$(dirname "$APP_DIR")"
rm -rf "$APP_DIR"
mv "$TMP/extracted/Talyon.app" "$APP_DIR"
chmod +x "$APP_DIR/Contents/MacOS/Talyon"
echo "==> Installed! Opening Talyon..."
open "$APP_DIR" || true
