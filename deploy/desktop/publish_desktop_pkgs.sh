#!/usr/bin/env bash
# Self-Hosted Windows & macOS Desktop Package Publisher -> /opt/gd-hub/data/pkg
# Publishes:
#   - Windows: /pkg/install.ps1, /pkg/windows/Talyon-win64.zip, /pkg/winget/Talyon.yaml
#   - macOS:   /pkg/install-macos.sh, /pkg/macos/Talyon-macOS.zip, /pkg/homebrew/trading-field-guide.rb
#
# Usage:
#   bash deploy/desktop/publish_desktop_pkgs.sh <version>
set -euo pipefail

VERSION="${1:?usage: publish_desktop_pkgs.sh <version>}"
SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
REPO_URL="https://api.talyon.example/pkg"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

echo "==> Publishing self-hosted Windows & macOS desktop packages v${VERSION} -> ${SERVER}"
scp -q "$ROOT/deploy/windows/install.ps1" "$SERVER:/tmp/tfg-install.ps1"
scp -q "$ROOT/deploy/macos/install-macos.sh" "$SERVER:/tmp/tfg-install-macos.sh"

ssh -o ConnectTimeout=30 "$SERVER" "bash -s -- '$VERSION' '$REPO_URL'" <<'REMOTE'
set -euo pipefail
VERSION="$1"
REPO_URL="$2"
PKG_ROOT="/opt/gd-hub/data/pkg"
WORK="/tmp/tfg-desktop-build"

sudo mkdir -p "$PKG_ROOT/windows" "$PKG_ROOT/winget" "$PKG_ROOT/macos" "$PKG_ROOT/homebrew"
rm -rf "$WORK"
mkdir -p "$WORK/win/Talyon" "$WORK/mac/Talyon.app/Contents/MacOS" "$WORK/mac/Talyon.app/Contents/Resources"

# 1. Windows self-hosted ZIP + 1-line install.ps1 + Winget manifest
cp /tmp/tfg-install.ps1 "$WORK/win/Talyon/install.ps1"
cat > "$WORK/win/Talyon/Install-Talyon.bat" <<'EOF'
@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
pause
EOF
(cd "$WORK/win" && python3 -c "import shutil; shutil.make_archive('$WORK/Talyon-win64', 'zip', '.', 'Talyon')")
WIN_SHA=$(sha256sum "$WORK/Talyon-win64.zip" | awk '{print toupper($1)}')

cat > "$WORK/Talyon.yaml" <<EOF
PackageIdentifier: Talyon.Desktop
PackageVersion: ${VERSION}
PackageLocale: en-GB
Publisher: Talyon
PublisherUrl: https://talyon.example
PackageName: Talyon
PackageUrl: https://talyon.example/app?os=windows
License: Proprietary
ShortDescription: Multi-Asset Trading Terminal, Free Anonymous Demo & Structured Academy
InstallerType: zip
NestedInstallerType: portable
NestedInstallerFiles:
  - RelativeFilePath: Talyon\Install-Talyon.bat
Installers:
  - Architecture: x64
    InstallerUrl: ${REPO_URL}/windows/Talyon-win64.zip
    InstallerSha256: ${WIN_SHA}
ManifestType: singleton
ManifestVersion: 1.6.0
EOF

# 2. macOS self-hosted .app ZIP + 1-line install-macos.sh + Homebrew formula + auto-update feed
cat > "$WORK/mac/Talyon.app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Talyon</string>
  <key>CFBundleDisplayName</key><string>Talyon</string>
  <key>CFBundleIdentifier</key><string>com.golddesk.desktop.tfg</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>Talyon</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
</dict>
</plist>
EOF

cat > "$WORK/mac/Talyon.app/Contents/MacOS/Talyon" <<EOF
#!/usr/bin/env sh
CURRENT_VER="${VERSION}"
FEED_URL="${REPO_URL}/macos/latest.json"
APP_BUNDLE="\$(cd "\$(dirname "\$0")/../.." && pwd)"
# Non-blocking background auto-update check (SHA-256 verified atomic swap)
(
  JSON=\$(curl -fsSL --max-time 8 "\$FEED_URL" 2>/dev/null) || exit 0
  REM_VER=\$(printf '%s' "\$JSON" | sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  REM_URL=\$(printf '%s' "\$JSON" | sed -n 's/.*"url"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  REM_SHA=\$(printf '%s' "\$JSON" | sed -n 's/.*"sha256"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
  [ -n "\$REM_VER" ] && [ "\$REM_VER" != "\$CURRENT_VER" ] && [ -n "\$REM_URL" ] && [ -n "\$REM_SHA" ] || exit 0
  STAGE=\$(mktemp -d)
  curl -fsSL --max-time 120 "\$REM_URL" -o "\$STAGE/update.zip" 2>/dev/null || { rm -rf "\$STAGE"; exit 0; }
  GOT_SHA=\$(shasum -a 256 "\$STAGE/update.zip" | awk '{print \$1}')
  if [ "\$GOT_SHA" = "\$REM_SHA" ]; then
    ditto -xk "\$STAGE/update.zip" "\$STAGE/out" 2>/dev/null && \
      [ -d "\$STAGE/out/Talyon.app" ] && \
      rm -rf "\$APP_BUNDLE" && mv "\$STAGE/out/Talyon.app" "\$APP_BUNDLE"
  fi
  rm -rf "\$STAGE"
) >/dev/null 2>&1 &

URL="https://talyon.example/chart"
if [ -x "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" ]; then
  exec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --app="\$URL"
elif [ -x "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser" ]; then
  exec "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser" --app="\$URL"
elif [ -x "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" ]; then
  exec "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge" --app="\$URL"
else
  exec open "\$URL"
fi
EOF
chmod 755 "$WORK/mac/Talyon.app/Contents/MacOS/Talyon"
(cd "$WORK/mac" && python3 -c "import shutil; shutil.make_archive('$WORK/Talyon-macOS', 'zip', '.', 'Talyon.app')")
MAC_SHA=$(sha256sum "$WORK/Talyon-macOS.zip" | awk '{print $1}')
MAC_SIZE=$(stat -c%s "$WORK/Talyon-macOS.zip")
NOW_UTC=$(date -u +%Y-%m-%dT%H:%M:%SZ)
VER_CODE=$(python3 -c "p=[int(x) for x in '${VERSION}'.split('.')[:3]]; print(p[0]*10000 + (p[1] if len(p)>1 else 0)*100 + (p[2] if len(p)>2 else 0))")

cat > "$WORK/macos-latest.json" <<EOF
{
  "brand": "tfg",
  "publisher": "Talyon",
  "platform": "macos",
  "arch": "universal",
  "version": "${VERSION}",
  "version_code": ${VER_CODE},
  "published_at": "${NOW_UTC}",
  "mandatory": false,
  "min_supported_version_code": 10000,
  "release_notes": "Talyon for macOS with built-in automatic updates.",
  "installer_type": "macos_zip",
  "url": "${REPO_URL}/macos/Talyon-macOS.zip",
  "sha256": "${MAC_SHA}",
  "size": ${MAC_SIZE}
}
EOF

sudo mkdir -p "$PKG_ROOT/ios"
cat > "$WORK/ios-latest.json" <<EOF
{
  "brand": "tfg",
  "version": "${VERSION}",
  "build_number": ${VER_CODE},
  "mandatory": false,
  "min_supported_build": 10000,
  "release_notes": "Talyon for iOS — live charts, anonymous demo, and structured academy.",
  "update_url": "https://talyon.example/app?os=ios"
}
EOF

cat > "$WORK/trading-field-guide.rb" <<EOF
class Talyon < Formula
  desc "Multi-Asset Trading Terminal, Free Anonymous Demo & Structured Academy"
  homepage "https://talyon.example"
  url "${REPO_URL}/macos/Talyon-macOS.zip"
  version "${VERSION}"
  sha256 "${MAC_SHA}"

  def install
    prefix.install "Talyon.app"
    bin.write_exec_script prefix/"Talyon.app/Contents/MacOS/Talyon"
  end

  def caveats
    <<~EOS
      Talyon was installed! Launch from Terminal with:
        Talyon
      Or copy into /Applications:
        cp -R "#{opt_prefix}/Talyon.app" /Applications/
    EOS
  end
end
EOF

# 3. Publish macOS & iOS feeds cleanly (Windows native Setup .exe + latest.json are published by deploy/windows/build_installer.ps1)
sudo cp /tmp/tfg-install.ps1 "$PKG_ROOT/install.ps1"
sudo cp /tmp/tfg-install-macos.sh "$PKG_ROOT/install-macos.sh"
sudo cp "$WORK/Talyon-macOS.zip" "$PKG_ROOT/macos/Talyon-macOS.zip"
sudo cp "$WORK/macos-latest.json" "$PKG_ROOT/macos/latest.json"
sudo cp "$WORK/ios-latest.json" "$PKG_ROOT/ios/latest.json"
sudo cp "$WORK/trading-field-guide.rb" "$PKG_ROOT/homebrew/trading-field-guide.rb"
sudo chmod 755 "$PKG_ROOT/install-macos.sh"
sudo chown -R 10001:10001 "$PKG_ROOT"
rm -rf "$WORK" /tmp/tfg-install.ps1 /tmp/tfg-install-macos.sh
echo "==> Published macOS & iOS desktop packages & auto-update feeds cleanly:"
find "$PKG_ROOT/windows" "$PKG_ROOT/winget" "$PKG_ROOT/macos" "$PKG_ROOT/ios" "$PKG_ROOT/homebrew" -type f 2>/dev/null | sort
REMOTE
