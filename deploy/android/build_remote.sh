#!/usr/bin/env bash
# Build Talyon Android APKs (and optional private Brand Packs from brands-private/)
# on a remote Docker build host and publish them to the hub's apps folder.
#
# Configure private server & brand settings in gitignored `deploy-private/android.env`:
#   TALYON_SERVER=user@host
#   TALYON_BUILD_BASE=/opt/talyon-build
#   TALYON_APPS_DIR=/opt/talyon-hub/data/apps
#   TALYON_BRAND_PACK_DIR=brands-private
#   TALYON_BRANDS="talyon:talyon"
#   TALYON_SKIP_IMAGE=1
#   TALYON_BRIDGE_APP_ID=com.old.id   build the brand under its old application id, as
#     the bridge that moves an old install to the new id (android/.../AppHandoff.kt);
#     use with --no-publish and put the APK up by hand (docs in AppHandoff.kt)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

if [[ -f "$ROOT/deploy-private/android.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT/deploy-private/android.env"
  set +a
fi

SERVER="${TALYON_SERVER:?Set TALYON_SERVER (e.g. in deploy-private/android.env)}"
BASE="${TALYON_BUILD_BASE:-/opt/talyon}"
APPS_DIR="${TALYON_APPS_DIR:-/opt/talyon-hub/data/apps}"
BRAND_PACK_DIR="${TALYON_BRAND_PACK_DIR:-brands-private}"
IMAGE="${TALYON_ANDROID_IMAGE:-talyon-android-build}"

channel=stable; publish=1; rollout=; min_version=; positional=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --channel) channel="${2:?--channel needs stable or test}"; shift 2 ;;
    --rollout) rollout="${2:?--rollout needs 1-100}"; shift 2 ;;
    --min-version) min_version="${2:?--min-version needs a version code}"; shift 2 ;;
    --no-publish) publish=; shift ;;
    --) shift; positional+=("$@"); break ;;
    *) positional+=("$1"); shift ;;
  esac
done
set -- "${positional[@]}"
version="${1:?usage: build_remote.sh [--channel stable|test] [--no-publish] <version code> [notes] [brands]}"
notes="${2:-}"
brands="${3:-${TALYON_BRANDS:-talyon:talyon}}"

sources=(android design fixtures config Cargo.toml Cargo.lock crates vendor web/public/models)
if [[ -d "$BRAND_PACK_DIR" ]]; then
  sources+=("$BRAND_PACK_DIR")
fi

if [[ -n "$publish" ]]; then out="$APPS_DIR"; no_publish=; else out="$BASE/build-out"; no_publish=1; fi

ssh "$SERVER" "sudo mkdir -p $BASE/build-src $BASE/secrets/android $out && sudo chown -R \$(id -u):\$(id -g) $BASE/build-src"
if [[ -z "$publish" ]]; then ssh "$SERVER" "sudo rm -rf $BASE/build-out/*"; fi

if [[ -n "${TALYON_SOURCE_REF:-}" ]]; then
  # Fast path on a slow upload link: the server clones the public repo itself,
  # and only the private brand pack (a few MB) travels from here.
  echo "cloning ${TALYON_SOURCE_REF} on the server (+ ${BRAND_PACK_DIR} sent from here)"
  ssh "$SERVER" "sudo rm -rf $BASE/build-src/* $BASE/build-src/.[!.]* 2>/dev/null; git clone -q --depth 1 --branch '${TALYON_SOURCE_REF}' '${TALYON_REPO_URL:-https://github.com/Jordan-Hall/talyon.git}' $BASE/build-src && rm -rf $BASE/build-src/.git"
  if [[ -d "$BRAND_PACK_DIR" ]]; then
    tar -czf - "$BRAND_PACK_DIR" | ssh "$SERVER" "tar -C $BASE/build-src -xzf -"
  fi
else
  echo "sending talyon source (+ ${BRAND_PACK_DIR} if present)"
  tar --exclude='*/build' --exclude='*/.gradle' --exclude='*/.cxx' --exclude='*/.kotlin' --exclude='*/target' --exclude='target' --exclude='.git' --exclude='*.log' \
      --exclude='*/node_modules' --exclude='android/shared/src/main/jniLibs' --exclude='android/local.properties' \
      -czf - "${sources[@]}" \
    | ssh "$SERVER" "sudo rm -rf $BASE/build-src/* && tar -C $BASE/build-src -xzf -"
fi

if [[ -f harness.env ]]; then
  grep -E '^MOBILE_HUB_URL=' harness.env | ssh "$SERVER" "cat > $BASE/build-src/harness.env"
fi

ssh "$SERVER" "if sudo test -f $BASE/watcher/secrets/.telegram_api.json; then sudo cp $BASE/watcher/secrets/.telegram_api.json $BASE/secrets/android/telegram_api.json && sudo chmod 644 $BASE/secrets/android/telegram_api.json; fi"
ssh -o ConnectTimeout=30 "$SERVER" "sudo docker ps -aq --filter name=talyon-android-build- --filter status=exited | xargs -r sudo docker rm >/dev/null; \
  sudo docker ps -aq --filter name=gd-android-build- --filter status=exited | xargs -r sudo docker rm >/dev/null; \
  sudo docker builder prune -f --filter until=168h >/dev/null" || true

free=$(ssh -o ConnectTimeout=30 "$SERVER" "df --output=avail -B1G / | tail -1" | tr -d '[:space:]')
if [[ -z "$free" || "$free" -lt 8 ]]; then echo "only ${free:-?} GB free on $SERVER: not building"; exit 1; fi

scp -q deploy/android/Dockerfile deploy/android/build.sh "$SERVER:/tmp/"
if [[ -n "${TALYON_SKIP_IMAGE:-${GD_SKIP_IMAGE:-}}" ]] && ssh "$SERVER" "sudo docker image inspect $IMAGE >/dev/null 2>&1"; then
  ssh "$SERVER" "mkdir -p /tmp/talyon-android && mv /tmp/Dockerfile /tmp/build.sh /tmp/talyon-android/ && cd /tmp/talyon-android \
      && printf 'FROM %s\nCOPY build.sh /usr/local/bin/gd-android-build\nRUN chmod +x /usr/local/bin/gd-android-build\n' '$IMAGE' > Dockerfile.script \
      && sudo docker build -q -f Dockerfile.script -t $IMAGE . >/dev/null && sudo docker image prune -f >/dev/null \
      && echo toolchain kept, build.sh updated"
else
  ssh "$SERVER" "mkdir -p /tmp/talyon-android && mv /tmp/Dockerfile /tmp/build.sh /tmp/talyon-android/ && sudo docker build -q -t $IMAGE /tmp/talyon-android >/dev/null && echo toolchain ready"
fi

GRADLE_VOL="${TALYON_GRADLE_VOL:-talyon-gradle-cache}"
CARGO_REG_VOL="${TALYON_CARGO_REG_VOL:-talyon-cargo-registry}"
CARGO_TARGET_VOL="${TALYON_CARGO_TARGET_VOL:-talyon-cargo-target}"
PNPM_VOL="${TALYON_PNPM_VOL:-talyon-pnpm-store}"

for pair in $brands; do
  flavour="${pair%%:*}"; tenant="${pair##*:}"
  name="talyon-android-build-$channel-$tenant"
  echo "building $flavour for $tenant ($version)"
  tdlib_mount=""
  if ssh "$SERVER" "sudo test -f $BASE/tdlib/arm64-v8a/libtdjson.so"; then
    tdlib_mount="-v $BASE/tdlib:/tdlib:ro"
  fi
  notes_b64="$(printf '%s' "$notes" | base64 -w0 2>/dev/null || printf '%s' "$notes" | base64 | tr -d '\n')"
  ssh "$SERVER" "sudo docker rm -f $name >/dev/null 2>&1; sudo docker run -d --name $name --memory 4g --cpus 2 \
      -v $BASE/build-src:/src -v $BASE/secrets/android:/keys:ro -v $out:/out $tdlib_mount \
      -v $GRADLE_VOL:/root/.gradle -v $CARGO_REG_VOL:/opt/cargo/registry -v $PNPM_VOL:/root/.local/share/pnpm \
      -e CARGO_TARGET_DIR=/cargo-target -v $CARGO_TARGET_VOL:/cargo-target \
      -e GD_APP=native -e GD_CHANNEL=$channel -e GD_NO_PUBLISH=$no_publish -e GD_ROLLOUT=$rollout -e GD_MIN_VERSION=$min_version -e GD_NOTES_B64=$notes_b64 -e TALYON_SKIP_TESTS=${TALYON_SKIP_TESTS:-} -e ORG_GRADLE_PROJECT_bridgeApplicationId=${TALYON_BRIDGE_APP_ID:-} -e GD_BUILD_REVISION=$(git rev-parse --short=8 HEAD 2>/dev/null || true) \
      $IMAGE $flavour $tenant $version >/dev/null"
  while [[ "$(ssh -o ConnectTimeout=30 "$SERVER" "sudo docker inspect -f '{{.State.Running}}' $name" 2>/dev/null | tr -d '[:space:]')" != "false" ]]; do sleep 20; done
  code="$(ssh "$SERVER" "sudo docker inspect -f '{{.State.ExitCode}}' $name")"
  ssh "$SERVER" "sudo docker logs --tail 10 $name 2>&1"
  [[ "$code" == "0" ]] || { echo "build for $tenant failed ($code)"; exit 1; }
done

if [[ -n "$publish" ]]; then
  ssh "$SERVER" "sudo chmod -R a+rX $APPS_DIR"
else
  mkdir -p dist
  ssh "$SERVER" "sudo chmod -R a+rX $BASE/build-out"
  scp -q "$SERVER:$BASE/build-out/*.apk" dist/
  ls -l dist/*.apk
fi
echo "done"
