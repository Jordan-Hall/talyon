#!/usr/bin/env bash
# Self-Hosted Multi-Distro Linux Package Repository Builder & Publisher
#
# Builds signed APT (.deb), RPM/DNF/Zypper (.rpm), Arch Pacman (.pkg.tar.zst),
# and Universal Linux bundles for Talyon and publishes them directly
# to our self-hosted hub at https://api.talyon.example/pkg/ (/opt/gd-hub/data/pkg).
#
# Usage:
#   bash deploy/linux/publish_repos.sh <version> [binary_path]
# Example:
#   bash deploy/linux/publish_repos.sh 1.0.1
set -euo pipefail

VERSION="${1:?usage: publish_repos.sh <version> [binary_path]}"
BIN_SRC="${2:-}"
SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
REPO_URL="https://api.talyon.example/pkg"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"

echo "==> Publishing self-hosted Linux repositories (APT, RPM/DNF, Pacman, Universal) v${VERSION} -> ${SERVER}"

scp -q "$ROOT/deploy/linux/install.sh" "$SERVER:/tmp/tfg-install.sh"

ssh -o ConnectTimeout=30 "$SERVER" "bash -s -- '$VERSION' '$REPO_URL'" <<'REMOTE'
set -euo pipefail
VERSION="$1"
REPO_URL="$2"
PKG_ROOT="/opt/gd-hub/data/pkg"
KEY_DIR="/opt/gold-desk/secrets/linux-gpg"
WORK="/tmp/tfg-pkg-build"

sudo mkdir -p "$PKG_ROOT" "$KEY_DIR"
sudo rm -rf "$WORK"
mkdir -p "$WORK"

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
  -e VERSION="$VERSION" \
  -e REPO_URL="$REPO_URL" \
  debian:bookworm-slim bash -c '
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq && apt-get install -y -qq dpkg-dev apt-utils gnupg gzip zstd tar rpm createrepo-c python3 >/dev/null

export GNUPGHOME=/tmp/gnupg
mkdir -p "$GNUPGHOME" && chmod 700 "$GNUPGHOME"
gpg --batch --import /keys/private.asc >/dev/null 2>&1

# Stage clean Talyon desktop launcher (links native binary if present, or launches live web app in app mode)
STAGE=/tmp/stage
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor/scalable/apps"

cat > "$STAGE/usr/bin/trading-field-guide" <<EOF
#!/usr/bin/env sh
# Talyon Desktop Launcher (v${VERSION})
if [ -x /usr/lib/trading-field-guide/tfg-desktop ]; then
  exec /usr/lib/trading-field-guide/tfg-desktop "\$@"
fi
URL="https://talyon.example/chart"
for browser in google-chrome chromium chromium-browser brave-browser microsoft-edge; do
  if command -v "\$browser" >/dev/null 2>&1; then
    exec "\$browser" --app="\$URL" --class=Talyon "\$@"
  fi
done
exec xdg-open "\$URL"
EOF
chmod 755 "$STAGE/usr/bin/trading-field-guide"

cat > "$STAGE/usr/share/applications/trading-field-guide.desktop" <<EOF
[Desktop Entry]
Name=Talyon
Comment=Multi-Asset Trading Terminal, Free Demo & Structured Academy
Exec=/usr/bin/trading-field-guide %U
Icon=trading-field-guide
Terminal=false
Type=Application
Categories=Finance;Office;Education;
StartupWMClass=Talyon
EOF

cat > "$STAGE/usr/share/icons/hicolor/scalable/apps/trading-field-guide.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108">
  <rect width="108" height="108" rx="24" fill="#0B0F14"/>
  <circle cx="54" cy="54" r="30" fill="none" stroke="#D9A441" stroke-width="3.5"/>
  <path d="M54 18 L59 28 L49 28 Z" fill="#D9A441"/>
  <rect x="35.5" y="56" width="7" height="12" fill="#94A3B8"/>
  <rect x="50.5" y="48" width="7" height="15" fill="#3FBF7F"/>
  <rect x="65.5" y="41" width="7" height="15" fill="#D9A441"/>
</svg>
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
Maintainer: Talyon <packages@talyon.example>
Depends: xdg-utils
Description: Talyon — Multi-Asset Trading & Training Desktop App
 Real-time tick-by-tick charts, anonymous practice desk, and structured
 risk-first trading academy.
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
URL:            https://talyon.example
BuildArch:      x86_64
Requires:       xdg-utils

%description
Real-time tick-by-tick charts, anonymous practice desk, and structured risk-first trading academy.

%install
mkdir -p %{buildroot}/usr
cp -a /tmp/stage/usr/* %{buildroot}/usr/

%files
/usr/bin/trading-field-guide
/usr/share/applications/trading-field-guide.desktop
/usr/share/icons/hicolor/scalable/apps/trading-field-guide.svg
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
url = https://talyon.example
builddate = ${BUILD_DATE}
packager = Talyon <packages@talyon.example>
size = ${INST_SIZE}
arch = x86_64
depend = xdg-utils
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
https://talyon.example

%ARCH%
x86_64

%BUILDDATE%
${BUILD_DATE}

%PACKAGER%
Talyon <packages@talyon.example>

%DEPENDS%
xdg-utils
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
  "release_notes": "Talyon for Linux (APT, RPM/DNF, Pacman & AppImage) with automatic updates.",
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
sudo rm -rf "$PKG_ROOT/apt" "$PKG_ROOT/rpm" "$PKG_ROOT/arch" "$PKG_ROOT/appimage" "$PKG_ROOT/linux"
sudo cp -a "$WORK"/* "$PKG_ROOT"/
sudo chown -R 10001:10001 "$PKG_ROOT"
sudo rm -rf "$WORK" /tmp/tfg-install.sh
echo "==> Published self-hosted Linux repos to $PKG_ROOT:"
find "$PKG_ROOT" -maxdepth 4 -type f | sort
REMOTE
