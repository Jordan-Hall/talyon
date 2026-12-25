#!/usr/bin/env bash
# Self-Hosted Multi-Distro Linux Package Repository Builder & Publisher
#
# Builds signed APT (.deb), RPM/DNF/Zypper (.rpm), Arch Pacman (.pkg.tar.zst),
# and Universal Linux bundles for Talyon and publishes them directly
# to our self-hosted hub at https://api.talyon.example/pkg/ (/opt/gd-hub/data/pkg).
#
# Usage:
#   REPO_URL=https://<hub>/pkg WEB_URL=https://<website> OVH_SERVER=<user@host> \
#     bash deploy/linux/publish_repos.sh <version> <app folder>
# The app folder holds talyon-desktop (build-linux.sh, on Ubuntu 24.04), brand.json,
# brand-logo.png and app-icon.png. DRY_RUN=1 builds everything into
# /tmp/tfg-pkg-build on the server and publishes nothing.
set -euo pipefail

VERSION="${1:?usage: publish_repos.sh <version> <app folder>}"
APP_DIR="${2:?usage: publish_repos.sh <version> <app folder>}"
for f in talyon-desktop brand.json brand-logo.png app-icon.png; do
  [[ -f "$APP_DIR/$f" ]] || { echo "There is no $f in $APP_DIR" >&2; exit 2; }
done
SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
REPO_URL="${REPO_URL:-https://api.talyon.example/pkg}"
WEB_URL="${WEB_URL:-https://talyon.example}"
DRY_RUN="${DRY_RUN:-}"
PKG_MAIL="${PKG_MAIL:-}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

echo "==> Publishing self-hosted Linux repositories (APT, RPM/DNF, Pacman, Universal) v${VERSION} -> ${SERVER}"

sed "s|https://api.talyon.example/pkg|$REPO_URL|g; s|https://talyon.example|$WEB_URL|g; s/\r\$//" "$ROOT/deploy/linux/install.sh" | ssh "$SERVER" "cat > /tmp/tfg-install.sh"
EXTRA_FILES=()
[[ -d "$APP_DIR/models" ]] && EXTRA_FILES+=(models)
tar -C "$APP_DIR" -czf - talyon-desktop brand.json brand-logo.png app-icon.png "${EXTRA_FILES[@]}" \
  | ssh "$SERVER" "rm -rf /tmp/tfg-app && mkdir -p /tmp/tfg-app && tar -C /tmp/tfg-app -xzf -"

ssh -o ConnectTimeout=30 "$SERVER" "bash -s -- '$VERSION' '$REPO_URL' '$WEB_URL' '$DRY_RUN' '$PKG_MAIL'" <<'REMOTE'
set -euo pipefail
VERSION="$1"
REPO_URL="$2"
WEB_URL="$3"
DRY_RUN="${4:-}"
PKG_MAIL="${5:-}"
PKG_ROOT="/opt/gd-hub/data/pkg"
KEY_DIR="/opt/gold-desk/secrets/linux-gpg"
WORK="/tmp/tfg-pkg-build"

sudo mkdir -p "$PKG_ROOT" "$KEY_DIR"
sudo rm -rf "$WORK"
mkdir -p "$WORK/apt/pool/main" "$WORK/rpm"
# Earlier versions stay: a system too old for this one keeps what it has.
sudo cp -a "$PKG_ROOT"/apt/pool/main/*.deb "$WORK/apt/pool/main/" 2>/dev/null || true
sudo cp -a "$PKG_ROOT"/rpm/*.rpm "$WORK/rpm/" 2>/dev/null || true

# 1. Ensure persistent self-hosted GPG signing key exists on OVH
if ! sudo test -f "$KEY_DIR/private.asc"; then
  echo "==> Generating persistent Talyon Linux repo GPG signing key"
  sudo docker run --rm -v "$KEY_DIR:/keys" debian:bookworm-slim bash -c '
    apt-get update -qq && apt-get install -y -qq gnupg >/dev/null
    export GNUPGHOME=/tmp/gnupg
    mkdir -p "$GNUPGHOME" && chmod 700 "$GNUPGHOME"
    cat > /tmp/batch <<EOF
%no-protection
Key-Type: RSA
Key-Length: 4096
Name-Real: Talyon Package Signing
Name-Email: packages@talyon.example
Expire-Date: 0
%commit
EOF
    gpg --batch --generate-key /tmp/batch
    gpg --armor --export > /keys/public.asc
    gpg --armor --export-secret-keys > /keys/private.asc
    chmod 600 /keys/private.asc && chmod 644 /keys/public.asc
  '
fi

# 2. Build APT (.deb), RPM (.rpm + repodata), Arch (.pkg.tar.zst + db), and AppImage/launcher inside Docker
sudo docker run --rm \
  -v "$KEY_DIR:/keys:ro" \
  -v "$WORK:/out" \
  -v /tmp/tfg-app:/app:ro \
  -e VERSION="$VERSION" \
  -e REPO_URL="$REPO_URL" \
  -e WEB_URL="$WEB_URL" \
  -e PKG_MAIL="$PKG_MAIL" \
  debian:bookworm-slim bash -c '
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq && apt-get install -y -qq dpkg-dev apt-utils gnupg gzip zstd tar rpm createrepo-c python3 binutils file >/dev/null

export GNUPGHOME=/tmp/gnupg
mkdir -p "$GNUPGHOME" && chmod 700 "$GNUPGHOME"
gpg --batch --import /keys/private.asc >/dev/null 2>&1

# The app itself, and a small launcher that starts it. Without the app beside it, or where the app cannot run, the launcher opens the website.
STAGE=/tmp/stage
# The address a package manager shows as its maintainer: PKG_MAIL, or packages@ the website.
MAIL="${PKG_MAIL:-packages@${WEB_URL#https://}}"
APP_ID=$(python3 -c "import json; print(json.load(open(\"/app/brand.json\"))[\"app_id\"])")
LIB="$STAGE/usr/lib/trading-field-guide"
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor/1024x1024/apps" "$LIB"
install -m 755 /app/talyon-desktop "$LIB/tfg-desktop"
strip "$LIB/tfg-desktop"
install -m 644 /app/brand.json /app/brand-logo.png "$LIB/"
if [ -d /app/models ]; then cp -a /app/models "$LIB/models"; fi
install -m 644 /app/app-icon.png "$STAGE/usr/share/icons/hicolor/1024x1024/apps/$APP_ID.png"

cat > "$STAGE/usr/bin/trading-field-guide" <<EOF
#!/usr/bin/env sh
# Talyon Desktop Launcher (v${VERSION})
APP=/usr/lib/trading-field-guide/tfg-desktop
if [ -x "\$APP" ]; then
  if ! LC_ALL=C ldd "\$APP" 2>&1 | grep -q "not found"; then
    exec "\$APP" "\$@"
  fi
  echo "This system is too old for the app, or GTK 4 and libadwaita 1.5 are missing. Opening the website instead." >&2
fi
URL="$WEB_URL/chart"
for browser in google-chrome chromium chromium-browser brave-browser microsoft-edge; do
  if command -v "\$browser" >/dev/null 2>&1; then
    exec "\$browser" --app="\$URL" --class=Talyon "\$@"
  fi
done
exec xdg-open "\$URL"
EOF
chmod 755 "$STAGE/usr/bin/trading-field-guide"

# Named after the app id: that is how the desktop puts the icon on its window.
cat > "$STAGE/usr/share/applications/$APP_ID.desktop" <<EOF
[Desktop Entry]
Name=Talyon
Comment=Charts, orders and trading rules for your MT5 and paper accounts
Exec=/usr/bin/trading-field-guide
Icon=$APP_ID
Terminal=false
Type=Application
Categories=Finance;Office;
StartupWMClass=$APP_ID
EOF

# --- A. Build APT repository (Debian / Ubuntu / Mint / Pop!_OS) ---
DEB_STAGE=/tmp/deb
mkdir -p "$DEB_STAGE/DEBIAN"
cp -a "$STAGE/usr" "$DEB_STAGE/"
cat > "$DEB_STAGE/DEBIAN/control" <<EOF
Package: trading-field-guide
Version: ${VERSION}
Section: finance
Priority: optional
Architecture: amd64
Maintainer: Talyon <$MAIL>
Depends: xdg-utils, libc6 (>= 2.39), libgtk-4-1 (>= 4.12), libadwaita-1-0 (>= 1.5), libegl1, libgles2
Description: Talyon, a trading and charting app
 Charts, orders and trading rules for your MT5 and paper accounts.
EOF
mkdir -p /out/apt/pool/main /out/apt/dists/stable/main/binary-amd64
DEB_FILE="trading-field-guide_${VERSION}_amd64.deb"
dpkg-deb --build --root-owner-group "$DEB_STAGE" "/out/apt/pool/main/${DEB_FILE}" >/dev/null
(
  cd /out/apt
  dpkg-scanpackages --multiversion pool/main > dists/stable/main/binary-amd64/Packages
  gzip -9c dists/stable/main/binary-amd64/Packages > dists/stable/main/binary-amd64/Packages.gz
  cd dists/stable
  apt-ftparchive \
    -o APT::FTPArchive::Release::Origin="Talyon" \
    -o APT::FTPArchive::Release::Label="Talyon" \
    -o APT::FTPArchive::Release::Suite="stable" \
    -o APT::FTPArchive::Release::Codename="stable" \
    -o APT::FTPArchive::Release::Architectures="amd64" \
    -o APT::FTPArchive::Release::Components="main" \
    release . > Release
  gpg --batch --yes --digest-algo SHA256 -abs -o Release.gpg Release
  gpg --batch --yes --digest-algo SHA256 --clearsign -o InRelease Release
)
cp /keys/public.asc /out/gpg.asc

# --- B. Build RPM / DNF / Zypper repository (Fedora / RHEL / Rocky / openSUSE) ---
mkdir -p /tmp/rpmbuild/{BUILD,RPMS,SOURCES,SPECS,SRPMS} /out/rpm
cat > /tmp/rpmbuild/SPECS/trading-field-guide.spec <<EOF
Name:           trading-field-guide
Version:        ${VERSION}
Release:        1
Summary:        Talyon — Multi-Asset Trading & Training Desktop App
License:        Proprietary
URL:            ${WEB_URL}
BuildArch:      x86_64
# Only recommended, by library name (openSUSE names the packages differently): a hard need that an old
# system cannot meet makes dnf refuse every other update too. The launcher opens the website there.
AutoReq:        no
Requires:       xdg-utils
# GTK opens these itself, so nothing else brings them in, and without them the app stops at once.
# Rocky and RHEL 9 have them too, so they can be a hard need.
Requires:       libGLESv2.so.2()(64bit)
Requires:       libEGL.so.1()(64bit)
Recommends:     libgtk-4.so.1()(64bit)
Recommends:     libadwaita-1.so.0()(64bit)

%description
Real-time tick-by-tick charts, anonymous practice desk, and structured risk-first trading academy.

%install
mkdir -p %{buildroot}/usr
cp -a /tmp/stage/usr/* %{buildroot}/usr/

%files
/usr/bin/trading-field-guide
/usr/lib/trading-field-guide
/usr/share/applications/$APP_ID.desktop
/usr/share/icons/hicolor/1024x1024/apps/$APP_ID.png
EOF
rpmbuild --define "_topdir /tmp/rpmbuild" -bb /tmp/rpmbuild/SPECS/trading-field-guide.spec >/dev/null
cp /tmp/rpmbuild/RPMS/x86_64/*.rpm /out/rpm/
createrepo_c --quiet /out/rpm
gpg --batch --yes --detach-sign --armor /out/rpm/repodata/repomd.xml
cat > /out/rpm/trading-field-guide.repo <<EOF
[trading-field-guide]
name=Talyon
baseurl=${REPO_URL}/rpm/
enabled=1
gpgcheck=0
repo_gpgcheck=1
gpgkey=${REPO_URL}/gpg.asc
EOF

# --- C. Build Arch Linux Pacman repository (.pkg.tar.zst + db) ---
mkdir -p /tmp/archpkg /out/arch/x86_64
cp -a "$STAGE/usr" /tmp/archpkg/
INST_SIZE=$(du -sb /tmp/archpkg/usr | awk "{print \$1}")
BUILD_DATE=$(date +%s)
cat > /tmp/archpkg/.PKGINFO <<EOF
pkgname = trading-field-guide
pkgver = ${VERSION}-1
pkgdesc = Talyon — Multi-Asset Trading & Training Desktop App
url = ${WEB_URL}
builddate = ${BUILD_DATE}
packager = Talyon <$MAIL>
size = ${INST_SIZE}
arch = x86_64
depend = xdg-utils
depend = gtk4
depend = libadwaita
depend = libglvnd
EOF
PKG_FILE="trading-field-guide-${VERSION}-1-x86_64.pkg.tar.zst"
(cd /tmp/archpkg && tar --zstd -cf "/out/arch/x86_64/${PKG_FILE}" .PKGINFO usr)
# Generate valid Pacman repo DB (.db.tar.gz + .db symlink/copy)
python3 - <<PY
import hashlib, os, tarfile, io
pkg_path = "/out/arch/x86_64/${PKG_FILE}"
data = open(pkg_path, "rb").read()
md5 = hashlib.md5(data).hexdigest()
sha256 = hashlib.sha256(data).hexdigest()
desc = f"""%FILENAME%
${PKG_FILE}

%NAME%
trading-field-guide

%BASE%
trading-field-guide

%VERSION%
${VERSION}-1

%DESC%
Talyon — Multi-Asset Trading & Training Desktop App

%CSIZE%
{len(data)}

%ISIZE%
${INST_SIZE}

%MD5SUM%
{md5}

%SHA256SUM%
{sha256}

%URL%
${WEB_URL}

%ARCH%
x86_64

%BUILDDATE%
${BUILD_DATE}

%PACKAGER%
Talyon <$MAIL>

%DEPENDS%
xdg-utils
gtk4
libadwaita
libglvnd
"""
db_path = "/out/arch/x86_64/trading-field-guide.db.tar.gz"
with tarfile.open(db_path, "w:gz") as tf:
    b = desc.encode("utf-8")
    ti = tarfile.TarInfo(name="trading-field-guide-${VERSION}-1/desc")
    ti.size = len(b)
    tf.addfile(ti, io.BytesIO(b))
open("/out/arch/x86_64/trading-field-guide.db", "wb").write(open(db_path, "rb").read())
PY

# --- D. Universal standalone Linux runner + Linux auto-update feed ---
mkdir -p /out/appimage /out/linux
cp "$STAGE/usr/bin/trading-field-guide" /out/appimage/Talyon-x86_64.AppImage
chmod 755 /out/appimage/Talyon-x86_64.AppImage
APPIMG_SHA=$(sha256sum /out/appimage/Talyon-x86_64.AppImage | awk "{print \$1}")
APPIMG_SIZE=$(stat -c%s /out/appimage/Talyon-x86_64.AppImage)
NOW_UTC=$(date -u +%Y-%m-%dT%H:%M:%SZ)
VER_CODE=$(python3 -c "import os; p=[int(x) for x in os.environ[\"VERSION\"].split(\".\")[:3]]; print(p[0]*10000 + (p[1] if len(p)>1 else 0)*100 + (p[2] if len(p)>2 else 0))")
cat > /out/linux/latest.json <<EOF
{
  "brand": "tfg",
  "publisher": "Talyon",
  "platform": "linux",
  "arch": "x86_64",
  "version": "${VERSION}",
  "version_code": ${VER_CODE},
  "published_at": "${NOW_UTC}",
  "mandatory": false,
  "min_supported_version_code": 10000,
  "release_notes": "The Talyon app for Linux, by APT, DNF, Zypper or Pacman. This file only opens the website, for systems without one of those.",
  "installer_type": "appimage",
  "url": "${REPO_URL}/appimage/Talyon-x86_64.AppImage",
  "sha256": "${APPIMG_SHA}",
  "size": ${APPIMG_SIZE}
}
EOF
echo "Built APT, RPM/DNF, Pacman, Universal packages & Linux latest.json cleanly."
'

cp /tmp/tfg-install.sh "$WORK/install.sh"
chmod 755 "$WORK/install.sh"
if [[ -n "$DRY_RUN" ]]; then
  echo "==> Dry run: built in $WORK, nothing published:"
  find "$WORK" -type f | sort
  exit 0
fi
sudo rm -rf "$PKG_ROOT/rpm/repodata"
sudo cp -a "$WORK"/* "$PKG_ROOT"/
sudo chown -R 10001:10001 "$PKG_ROOT"
sudo rm -rf "$WORK" /tmp/tfg-install.sh
echo "==> Published self-hosted Linux repos to $PKG_ROOT:"
find "$PKG_ROOT" -maxdepth 4 -type f | sort
REMOTE
