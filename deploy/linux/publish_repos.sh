#!/usr/bin/env bash
# Publishes a brand's Linux app as APT, RPM and Pacman repositories on its hub.
#
#   OVH_SERVER=ubuntu@host bash deploy/linux/publish_repos.sh <folder> "<release notes>"
#
# <folder> holds talyon-desktop (from the Talyon-linux build on GitHub),
# brand.json and icon.svg. The packages are built and signed on the server,
# which holds the signing key, then swapped in; what they replace is kept in
# /opt/gd-hub/data/pkg-before/<time>.
set -euo pipefail

FOLDER="${1:?usage: publish_repos.sh <folder> [release notes]}"
NOTES="${2:-}"
SERVER="${OVH_SERVER:?set OVH_SERVER=user@host}"
HERE="$(cd "$(dirname "$0")" && pwd)"
for f in talyon-desktop brand.json icon.svg; do
  [[ -f "$FOLDER/$f" ]] || { echo "missing $FOLDER/$f"; exit 1; }
done

WORK="$(ssh "$SERVER" 'd="$(mktemp -d /tmp/linux-packages.XXXXXX)" && mkdir "$d/in" && echo "$d"')"
scp -q "$FOLDER"/{talyon-desktop,brand.json,icon.svg} "$SERVER:$WORK/in/"
tr -d '\r' < "$HERE/build_packages.sh" | ssh "$SERVER" "cat > '$WORK/build.sh'"

ssh "$SERVER" "bash -s -- '$WORK' '$(printf %s "$NOTES" | base64 | tr -d '\n')'" <<'REMOTE'
set -euo pipefail
WORK="$1"; NOTES="$(printf %s "$2" | base64 -d)"
PKG_ROOT=/opt/gd-hub/data/pkg
KEYS=/opt/gold-desk/secrets/linux-gpg
sudo test -f "$KEYS/private.asc" || { echo "no signing key in $KEYS"; exit 1; }

mkdir "$WORK/out"
sudo docker run --rm --memory 1500m --cpus 2 \
  -v "$KEYS:/keys:ro" -v "$WORK/in:/in:ro" -v "$WORK/build.sh:/build.sh:ro" -v "$WORK/out:/out" \
  debian:bookworm-slim bash /build.sh

# The feed only tells the app that a newer version exists: packages are updated
# by the system. The AppImage it must name is the launcher already published.
sudo python3 - "$WORK" "$PKG_ROOT" "$NOTES" <<'PY'
import datetime, hashlib, json, pathlib, sys
work, root, notes = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
brand = json.loads((work / "in/brand.json").read_text())
image = next((root / "appimage").glob("*.AppImage"))
data = image.read_bytes()
feed = {"brand": brand["id"], "publisher": brand["publisher"], "platform": "linux", "arch": "x86_64",
        "version": brand["app_version"], "version_code": brand["app_version_code"],
        "published_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "mandatory": False, "min_supported_version_code": 10000, "release_notes": notes,
        "installer_type": "appimage", "url": brand["hub_url"].rstrip("/") + f"/pkg/appimage/{image.name}",
        "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
(work / "out/linux").mkdir()
(work / "out/linux/latest.json").write_text(json.dumps(feed, indent=2) + "\n")
PY

BEFORE="/opt/gd-hub/data/pkg-before/$(date -u +%Y%m%dT%H%M%SZ)"
sudo mkdir -p "$BEFORE"
sudo chown -R 10001:10001 "$WORK/out"
sudo cmp "$WORK/out/gpg.asc" "$PKG_ROOT/gpg.asc" || echo "note: gpg.asc on the server differs from this key's export"
for d in apt rpm arch linux; do
  sudo cp -a "$WORK/out/$d" "$PKG_ROOT/.new-$d"
  if sudo test -e "$PKG_ROOT/$d"; then sudo mv "$PKG_ROOT/$d" "$BEFORE/$d"; fi
  sudo mv "$PKG_ROOT/.new-$d" "$PKG_ROOT/$d"
done
sudo rm -rf "$WORK"
echo "Published. The previous packages are in $BEFORE."
sudo find "$PKG_ROOT"/{apt,rpm,arch,linux} -type f | sort
REMOTE
