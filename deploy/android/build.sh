#!/usr/bin/env bash
# Inside the build container: build one brand's release APK, sign it with the
# key every earlier build used, and publish it where the hub serves updates.
#
#   gd-android-build <flavour> <hub tenant> <version code> [notes]
#
# GD_APP (native, the only app since the React Native one was removed on
# 12 Nov 2026) and GD_CHANNEL (stable|test, default stable) say which app and
# which channel; see build_on_server.sh. With
# GD_NO_PUBLISH=1 the signed APK is only left in /out/<app>-<tenant>-<name>.apk
# (build_on_server.sh mounts a scratch folder there, not the hub's apps).
# GD_ROLLOUT (1-100) and GD_MIN_VERSION (a version code) go into latest.json
# as rollout_percent and min_version_code; left empty, the feed has neither.
#
# Mounts: /src (android, transports/rust, design, harness.env
# with only the address keys), /keys/debug.keystore (read-only), /out (the
# hub's data/apps, or a scratch folder with GD_NO_PUBLISH).
set -euo pipefail
flavour="$1"; tenant="$2"; version="$3"; notes="${4:-}"
if [[ -z "$notes" && -n "${GD_NOTES_B64:-}" ]]; then
  notes="$(printf '%s' "$GD_NOTES_B64" | base64 -d 2>/dev/null || true)"
fi
app="${GD_APP:-native}"; channel="${GD_CHANNEL:-stable}"; no_publish="${GD_NO_PUBLISH:-}"
name="1.0.$version"
stamp="$(date +%s)"
export SOURCE_DATE_EPOCH="$stamp"
cap="$(tr '[:lower:]' '[:upper:]' <<< "${flavour:0:1}")${flavour:1}"

case "$app/$channel" in
  native/stable) dest="/out/$tenant"; path="/v1/app/$tenant" ;;
  native/test) dest="/out/$tenant/test"; path="/v1/app/$tenant/test" ;;
  *) echo "unknown app/channel $app/$channel"; exit 2 ;;
esac

# Monotonic Android versionCode guard: never emit an APK whose manifest versionCode
# is <= the currently published version_code or version_name (prevents INSTALL_FAILED_VERSION_DOWNGRADE).
if [[ -z "$no_publish" && -f "$dest/latest.json" ]]; then
  prev_max="$(python3 -c '
import json, sys
d = json.load(open(sys.argv[1]))
vc = int(d.get("version_code") or 0)
vn = str(d.get("version_name") or "").split(".")[-1]
vn_i = int(vn) if vn.isdigit() else 0
print(max(vc, vn_i))
' "$dest/latest.json" 2>/dev/null || echo 0)"
  if [[ "$version" -le "$prev_max" ]]; then
    version=$((prev_max + 1))
    name="1.0.$version"
    echo "bumped versionCode to $version (above previous $prev_max) to prevent INSTALL_FAILED_VERSION_DOWNGRADE"
  fi
fi

cd /src/android
# Sent from Windows: the wrapper may carry CRLF line ends.
sed -i 's/\r$//' gradlew
# Load app-level Telegram API credentials from read-only /keys when present so
# non-technical users connect Telegram in 1 tap without typing an API ID/hash.
if [[ -f /keys/telegram_api.json ]]; then
  export GD_TELEGRAM_API_ID="$(python3 -c 'import json; d=json.load(open("/keys/telegram_api.json")); print(d.get("api_id", 0))' 2>/dev/null || echo 0)"
  export GD_TELEGRAM_API_HASH="$(python3 -c 'import json; d=json.load(open("/keys/telegram_api.json")); print(d.get("api_hash", ""))' 2>/dev/null || echo '')"
fi
# Kotlin compiles inside Gradle's own JVM: a separate compiler daemon would
# ask for a second 2 GB under the container's cap.
common=(--no-daemon -Parm64Only "-PversionCode=$version" -PallowArmedBuild --max-workers=2 -q
        -Pkotlin.compiler.execution.strategy=in-process)
if [[ -f /src/brands-private/brands.json ]]; then
  common+=("-PbrandPackDir=/src/brands-private")
fi
if [[ -f /tdlib/arm64-v8a/libtdjson.so ]]; then
  common+=("-PtdlibJniDir=/tdlib" "-PrequireNativeTelegram")
fi
if [[ -z "${TALYON_SKIP_TESTS:-${GD_SKIP_TESTS:-}}" ]]; then
  ./gradlew "${common[@]}" "-PnativeNdkVersion=26.3.11579264" ":shared:test${cap}DebugUnitTest"
fi
./gradlew "${common[@]}" "-PnativeNdkVersion=26.3.11579264" ":app:assemble${cap}Release"
unsigned="app/build/outputs/apk/$flavour/release/app-$flavour-release-unsigned.apk"

bt="$ANDROID_HOME/build-tools/37.0.0"
work="$(mktemp -d)"
"$bt/zipalign" -f -p 4 "$unsigned" "$work/aligned.apk"
"$bt/apksigner" sign --ks /keys/debug.keystore --ks-pass pass:android --key-pass pass:android \
    --out "$work/app.apk" "$work/aligned.apk"
"$bt/apksigner" verify "$work/app.apk"
# The feed names the application id, so a phone never offers one app the other's APK.
app_id="$("$bt/aapt2" dump packagename "$work/app.apk")"
# What the phone calls the app; the download page says so while it is not the site's name.
app_name="$("$bt/aapt2" dump badging "$work/app.apk" 2>/dev/null | sed -n "s/^application-label:'\(.*\)'$/\1/p" || true)"

if [[ -n "$no_publish" ]]; then
  out="/out/$app-$tenant-$name.apk"
  cp "$work/app.apk" "$out"
  echo "built $app $tenant $name ($app_id) $(stat -c %s "$out") bytes, not published: $out"
  exit 0
fi

mkdir -p "$dest"
hub="$(sed -n 's/^MOBILE_HUB_URL=//p' /src/harness.env | tr -d '"\r' | sed 's:/*$::')"
size="$(stat -c %s "$work/app.apk")"
sha256="$(sha256sum "$work/app.apk" | cut -d' ' -f1)"

# Delta updates (docs/HANDOVER.md, Over-the-air updates): a zstd patch from
# each of the last few builds of this brand and channel to this one. A phone
# running one of them downloads the patch (5-20 MB) instead of the whole APK,
# rebuilds the APK from its own copy and checks it against this sha256; any
# other phone, or any failure, takes the full APK. The current app.apk comes
# first: stable kept no app-<name>.apk history before patches existed.
patch_route="$path/patch"
[[ "$channel" == test ]] && patch_route="$path"
current_name="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("version_name",""))' "$dest/latest.json" 2>/dev/null || true)"
patches_tsv="$work/patches.tsv"; : > "$patches_tsv"
if command -v zstd >/dev/null; then
  seen=" $sha256 "; made=0
  for from in "$dest/app.apk" $(ls -t "$dest"/app-1.0.*.apk 2>/dev/null); do
    [[ -f "$from" && "$made" -lt "${GD_PATCH_FROM:-3}" ]] || continue
    from_app_id="$("$bt/aapt2" dump packagename "$from" 2>/dev/null || true)"
    [[ -n "$from_app_id" && "$from_app_id" != "$app_id" ]] && continue
    from_sha="$(sha256sum "$from" | cut -d' ' -f1)"
    [[ "$seen" == *" $from_sha "* ]] && continue
    seen+="$from_sha "
    from_name="$(basename "$from" .apk)"; from_name="${from_name#app-}"
    [[ "$from_name" == app ]] && from_name="$current_name"
    file="patch-${from_sha:0:16}-${sha256:0:16}.zst"
    if ! zstd -q -f -19 --long=31 --patch-from="$from" "$work/app.apk" -o "$work/$file"; then
      echo "no patch from $(basename "$from"): zstd failed"; continue
    fi
    psize="$(stat -c %s "$work/$file")"
    # A patch near the size of the APK saves nothing and costs the phone the rebuild.
    if (( psize * 10 > size * 7 )); then echo "no patch from $(basename "$from"): $psize bytes"; continue; fi
    printf '%s\t%s\t%s\t%s\t%s\n' "$from_name" "$from_sha" "$file" "$psize" \
        "$(sha256sum "$work/$file" | cut -d' ' -f1)" >> "$patches_tsv"
    made=$((made + 1))
  done
else
  echo "zstd is not in the build image: no patches, phones take the full APK"
fi

cp "$work/app.apk" "$dest/app-$name.apk"
# The patches and the APK before the feed that names them, so a phone never
# sees a feed for a file not yet in place.
while IFS=$'\t' read -r _ _ file _ _; do cp "$work/$file" "$dest/$file"; done < "$patches_tsv"
cp "$work/app.apk" "$dest/app.apk.new" && mv -f "$dest/app.apk.new" "$dest/app.apk"
# Written by Python so the feed is always valid JSON: a broken feed would stop
# every phone of the brand finding updates. Phones from before patches ignore
# the "patches" list.
FEED_STAMP="$stamp" FEED_NAME="$name" FEED_SIZE="$size" FEED_SHA="$sha256" FEED_URL="$hub$path/app.apk" \
FEED_APP_ID="$app_id" FEED_APP_NAME="$app_name" FEED_CHANNEL="$channel" FEED_NOTES="$notes" FEED_PATCH_BASE="$hub$patch_route" \
FEED_ROLLOUT="${GD_ROLLOUT:-}" FEED_MIN_VERSION="${GD_MIN_VERSION:-}" \
python3 - "$patches_tsv" > "$dest/latest.json.new" <<'PY'
import json, os, sys
e = os.environ
patches = []
for line in open(sys.argv[1]):
    from_name, from_sha, file, size, sha = line.rstrip("\n").split("\t")
    patches.append({"from_version": from_name, "from_sha256": from_sha,
                    "url": e["FEED_PATCH_BASE"] + "/" + file, "size": int(size), "sha256": sha})
feed = {
    "version_code": int(e["FEED_STAMP"]), "version_name": e["FEED_NAME"], "size": int(e["FEED_SIZE"]),
    "sha256": e["FEED_SHA"], "url": e["FEED_URL"], "app_id": e["FEED_APP_ID"], "app_name": e["FEED_APP_NAME"], "channel": e["FEED_CHANNEL"],
    "notes": e["FEED_NOTES"], "patches": patches,
}
# Staged rollout and oldest supported build: only when asked for, so a plain
# publish writes the same feed as before.
if e.get("FEED_ROLLOUT"):
    pct = int(e["FEED_ROLLOUT"])
    if not 1 <= pct <= 100:
        sys.exit("GD_ROLLOUT must be 1-100")
    feed["rollout_percent"] = pct
if e.get("FEED_MIN_VERSION"):
    low = int(e["FEED_MIN_VERSION"])
    if low < 1:
        sys.exit("GD_MIN_VERSION must be above 0")
    feed["min_version_code"] = low
print(json.dumps(feed))
PY
mv -f "$dest/latest.json.new" "$dest/latest.json"
# A patch to an older build is never asked for once the feed has moved on.
for old in "$dest"/patch-*.zst; do
  if [[ -f "$old" && "$old" != *"-${sha256:0:16}.zst" ]]; then rm -f "$old"; fi
done
# Keep only the builds the next patches can start from (the disk is shared with the live hub and desk).
ls -t "$dest"/app-1.0.*.apk 2>/dev/null | tail -n +$(( ${GD_PATCH_FROM:-3} + 2 )) | xargs -r rm -f
# When publishing stable, also advance test/ if test is older (hardlinked, zero extra disk space)
# so testers with "Test builds" enabled never get stuck behind stable.
if [[ "$app/$channel" == "native/stable" ]]; then
  test_dir="$dest/test"
  mkdir -p "$test_dir"
  test_stamp="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("version_code",0))' "$test_dir/latest.json" 2>/dev/null || echo 0)"
  if [[ "${test_stamp:-0}" -lt "$stamp" ]]; then
    ln -f "$dest/app.apk" "$test_dir/app.apk.new" && mv -f "$test_dir/app.apk.new" "$test_dir/app.apk"
    while IFS=$'\t' read -r _ _ file _ _; do
      ln -f "$dest/$file" "$test_dir/$file.new" && mv -f "$test_dir/$file.new" "$test_dir/$file"
    done < "$patches_tsv"
    for old in "$test_dir"/patch-*.zst; do
      if [[ -f "$old" && "$old" != *"-${sha256:0:16}.zst" ]]; then rm -f "$old"; fi
    done
    FEED_STAMP="$stamp" FEED_NAME="$name" FEED_SIZE="$size" FEED_SHA="$sha256" FEED_URL="$hub$path/test/app.apk" \
    FEED_APP_ID="$app_id" FEED_APP_NAME="$app_name" FEED_CHANNEL="test" FEED_NOTES="$notes" FEED_PATCH_BASE="$hub$path/test" \
    FEED_ROLLOUT="${GD_ROLLOUT:-}" FEED_MIN_VERSION="${GD_MIN_VERSION:-}" \
    python3 - "$patches_tsv" > "$test_dir/latest.json.new" <<'PY'
import json, os, sys
e = os.environ
patches = []
for line in open(sys.argv[1]):
    from_name, from_sha, file, size, sha = line.rstrip("\n").split("\t")
    patches.append({"from_version": from_name, "from_sha256": from_sha,
                    "url": e["FEED_PATCH_BASE"] + "/" + file, "size": int(size), "sha256": sha})
feed = {
    "version_code": int(e["FEED_STAMP"]), "version_name": e["FEED_NAME"], "size": int(e["FEED_SIZE"]),
    "sha256": e["FEED_SHA"], "url": e["FEED_URL"], "app_id": e["FEED_APP_ID"], "app_name": e["FEED_APP_NAME"], "channel": e["FEED_CHANNEL"],
    "notes": e["FEED_NOTES"], "patches": patches,
}
if e.get("FEED_ROLLOUT"):
    feed["rollout_percent"] = int(e["FEED_ROLLOUT"])
if e.get("FEED_MIN_VERSION"):
    feed["min_version_code"] = int(e["FEED_MIN_VERSION"])
print(json.dumps(feed))
PY
    mv -f "$test_dir/latest.json.new" "$test_dir/latest.json"
  fi
fi
echo "published $app $channel $tenant $name ($app_id) stamp $stamp $size bytes, $(wc -l < "$patches_tsv") patches"
