#!/usr/bin/env bash
# Builds signed APT, RPM and Pacman repositories for one brand from the
# unbranded Linux app that GitHub builds. Runs inside a throwaway
# debian:bookworm-slim container (it installs its tools):
#
#   /in/talyon-desktop   the program
#   /in/brand.json       the brand; its app_version is the package version
#   /in/icon.svg         the app icon
#   /keys/private.asc    the repository signing key
#   /out                 receives apt/ rpm/ arch/ gpg.asc
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq dpkg-dev apt-utils gnupg gzip zstd tar rpm createrepo-c python3 > /dev/null

export GNUPGHOME; GNUPGHOME="$(mktemp -d)"
gpg --batch --quiet --import /keys/private.asc
sign() { gpg --batch --yes --digest-algo SHA256 "$@"; }

field() { python3 -c 'import json,sys; print(json.load(open("/in/brand.json"))[sys.argv[1]])' "$1"; }
NAME="$(field name)"; VERSION="$(field app_version)"; APP_ID="$(field app_id)"
SITE="$(field website_url)"; REPO_URL="$(field hub_url)"; REPO_URL="${REPO_URL%/}/pkg"
PKG="$(python3 -c 'import re,sys; print(re.sub(r"[^a-z0-9]+","-",sys.argv[1].lower()).strip("-"))' "$NAME")"
PACKAGER="$NAME <packages@$(python3 -c 'import sys,urllib.parse as u; print(u.urlparse(sys.argv[1]).hostname)' "$SITE")>"
SUMMARY="$NAME desktop app: live charts from your own MetaTrader 5 account"
[[ "$VERSION" =~ ^[0-9]+(\.[0-9]+)+$ ]] || { echo "bad version: $VERSION"; exit 1; }
export NAME VERSION PKG PACKAGER SUMMARY SITE

# --- What every package installs ---
STAGE="$(mktemp -d)"
install -Dm755 /in/talyon-desktop "$STAGE/usr/lib/$PKG/$PKG"
if [ -d /in/models ]; then
  cp -a /in/models "$STAGE/usr/lib/$PKG/models"
fi
python3 - "$STAGE/usr/lib/$PKG/brand.json" "$REPO_URL" <<'PY'
import json, sys
brand = json.load(open("/in/brand.json"))
brand["update_feed_url"] = sys.argv[2] + "/linux/latest.json"
json.dump(brand, open(sys.argv[1], "w"), indent=2)
PY
chmod 644 "$STAGE/usr/lib/$PKG/brand.json"
install -Dm644 /in/icon.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/$PKG.svg"
mkdir -p "$STAGE/usr/bin" "$STAGE/usr/share/applications"
ln -s "../lib/$PKG/$PKG" "$STAGE/usr/bin/$PKG"
# Named after the app id: that is how a Wayland desktop finds a window's icon.
cat > "$STAGE/usr/share/applications/$APP_ID.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
Comment=$SUMMARY
Exec=$PKG
Icon=$PKG
Terminal=false
Categories=Finance;Office;
StartupWMClass=$APP_ID
EOF
GLIBC="$(python3 - <<'PY'
import re
found = re.findall(rb"GLIBC_(\d+)\.(\d+)", open("/in/talyon-desktop", "rb").read())
print("%d.%d" % max((int(a), int(b)) for a, b in found))
PY
)"

# --- APT (Debian, Ubuntu, Mint, Pop!_OS) ---
DEB="$(mktemp -d)"; chmod 755 "$DEB"
cp -a "$STAGE/usr" "$DEB/"; mkdir "$DEB/DEBIAN"
cat > "$DEB/DEBIAN/control" <<EOF
Package: $PKG
Version: $VERSION
Section: finance
Priority: optional
Architecture: amd64
Maintainer: $PACKAGER
Installed-Size: $(du -sk "$STAGE/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), libgcc-s1, libgtk-4-1 (>= 4.8), libadwaita-1-0 (>= 1.2), libegl1, libgles2
Recommends: gnome-keyring | kwalletmanager
Homepage: $SITE
Description: $SUMMARY
EOF
mkdir -p /out/apt/pool/main /out/apt/dists/stable/main/binary-amd64
dpkg-deb --build --root-owner-group "$DEB" "/out/apt/pool/main/${PKG}_${VERSION}_amd64.deb" > /dev/null
(
  cd /out/apt
  dpkg-scanpackages --multiversion pool/main > dists/stable/main/binary-amd64/Packages 2> /dev/null
  gzip -9kf dists/stable/main/binary-amd64/Packages
  cd dists/stable
  apt-ftparchive \
    -o APT::FTPArchive::Release::Origin="$NAME" -o APT::FTPArchive::Release::Label="$NAME" \
    -o APT::FTPArchive::Release::Suite=stable -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures=amd64 -o APT::FTPArchive::Release::Components=main \
    release . > /tmp/Release
  mv /tmp/Release Release
  sign -abs -o Release.gpg Release
  sign --clearsign -o InRelease Release
)
gpg --batch --armor --export > /out/gpg.asc

# --- RPM (Fedora, RHEL family, openSUSE) ---
RPM="$(mktemp -d)"; mkdir -p "$RPM/SPECS" /out/rpm
# The libraries are named by file, because Fedora and openSUSE name the packages differently.
cat > "$RPM/SPECS/app.spec" <<EOF
%global debug_package %{nil}
%global __os_install_post %{nil}
AutoReqProv: no
Name: $PKG
Version: $VERSION
Release: 1
Summary: $SUMMARY
License: LicenseRef-MITNC-1.0
URL: $SITE
Requires: libc.so.6(GLIBC_$GLIBC)(64bit), libgtk-4.so.1()(64bit), libadwaita-1.so.0()(64bit), libEGL.so.1()(64bit), libGLESv2.so.2()(64bit), libgcc_s.so.1()(64bit)

%description
$SUMMARY

%install
mkdir -p %{buildroot}
cp -a $STAGE/usr %{buildroot}/

%files
/usr/bin/$PKG
%dir /usr/lib/$PKG
/usr/lib/$PKG/$PKG
/usr/lib/$PKG/brand.json
/usr/share/applications/$APP_ID.desktop
/usr/share/icons/hicolor/scalable/apps/$PKG.svg
EOF
rpmbuild --quiet --target x86_64 --define "_topdir $RPM" -bb "$RPM/SPECS/app.spec"
cp "$RPM"/RPMS/x86_64/*.rpm /out/rpm/
createrepo_c --quiet /out/rpm
sign --detach-sign --armor /out/rpm/repodata/repomd.xml
cat > "/out/rpm/$PKG.repo" <<EOF
[$PKG]
name=$NAME
baseurl=$REPO_URL/rpm/
enabled=1
gpgcheck=0
repo_gpgcheck=1
gpgkey=$REPO_URL/gpg.asc
EOF

# --- Pacman (Arch, Manjaro, EndeavourOS) ---
mkdir -p /out/arch/x86_64
python3 - "$STAGE" <<'PY'
import hashlib, io, os, pathlib, shutil, subprocess, sys, tarfile, time
env, stage = os.environ, pathlib.Path(sys.argv[1])
name, version = env["PKG"], env["VERSION"] + "-1"
repo = pathlib.Path("/out/arch/x86_64")
package = repo / f"{name}-{version}-x86_64.pkg.tar.zst"
size = sum(p.lstat().st_size for p in stage.rglob("*") if not p.is_dir())
built = str(int(time.time()))
depends = ["glibc", "gcc-libs", "gtk4", "libadwaita", "libglvnd"]
info = [("pkgname", name), ("pkgbase", name), ("pkgver", version), ("pkgdesc", env["SUMMARY"]), ("url", env["SITE"]),
        ("builddate", built), ("packager", env["PACKAGER"]), ("size", size), ("arch", "x86_64"),
        *(("depend", d) for d in depends), ("optdepend", "gnome-keyring: saves your sign-in")]
(stage / ".PKGINFO").write_text("".join(f"{k} = {v}\n" for k, v in info))
subprocess.run(["tar", "--zstd", "--owner=0", "--group=0", "-C", stage, "-cf", package, ".PKGINFO", "usr"], check=True)
data = package.read_bytes()
fields = {"FILENAME": package.name, "NAME": name, "BASE": name, "VERSION": version, "DESC": env["SUMMARY"],
          "CSIZE": len(data), "ISIZE": size, "MD5SUM": hashlib.md5(data).hexdigest(),
          "SHA256SUM": hashlib.sha256(data).hexdigest(), "URL": env["SITE"], "ARCH": "x86_64",
          "BUILDDATE": built, "PACKAGER": env["PACKAGER"], "DEPENDS": "\n".join(depends)}
desc = "".join(f"%{k}%\n{v}\n\n" for k, v in fields.items()).encode()
with tarfile.open(repo / f"{name}.db.tar.gz", "w:gz") as db:
    folder = tarfile.TarInfo(f"{name}-{version}"); folder.type = tarfile.DIRTYPE; folder.mode = 0o755
    db.addfile(folder)
    entry = tarfile.TarInfo(f"{name}-{version}/desc"); entry.size = len(desc)
    db.addfile(entry, io.BytesIO(desc))
shutil.copyfile(repo / f"{name}.db.tar.gz", repo / f"{name}.db")
PY
echo "Built $PKG $VERSION (glibc $GLIBC or newer) for APT, RPM and Pacman."
