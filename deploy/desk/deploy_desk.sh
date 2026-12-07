#!/usr/bin/env bash
# Build the desk engine on the OVH server and have Coolify restart it.
#
#   bash deploy/desk/deploy_desk.sh                # send the source, build, restart
#   bash deploy/desk/deploy_desk.sh --first-time   # also move the desk here -> there
#   bash deploy/desk/deploy_desk.sh --build-here   # build the image on this PC, send only the image
#
# --build-here keeps compiling off the live server (see deploy/hub/deploy_ovh.sh).
#
# --first-time stops the desk engine on this PC, copies its databases through
# SQLite's backup API (they are in WAL mode, so a file copy of a live one is
# a corrupt one), and writes the server's desk.env from harness.env and
# state/native-accounts.json (demo-original). Secrets go to
# /opt/gold-desk/desk on the server, never into the Coolify compose.
set -euo pipefail

BUILD_HERE=false
FIRST_TIME=false
for a in "$@"; do
  case "$a" in
    --build-here) BUILD_HERE=true ;;
    --first-time) FIRST_TIME=true ;;
    *) echo "unknown option $a"; exit 2 ;;
  esac
done

SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
BASE=/opt/gold-desk/desk
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

ssh "$SERVER" "sudo mkdir -p $BASE/src $BASE/data $BASE/native && sudo chown -R \$(id -u):\$(id -g) $BASE/src"
context() {
  tar -C transports/rust --exclude='*/target' --exclude='target' --exclude='.git' --exclude='*.log'       -cf - Cargo.toml Cargo.lock $(cd transports/rust && ls -d */ | grep -v "^target")
}
if $BUILD_HERE; then
  CTX="$(mktemp -d -p "$ROOT/.audit" desk-build.XXXX)"
  trap 'rm -rf "$CTX"' EXIT
  echo "assembling the build context in $CTX"
  context | tar -C "$CTX" -xf -
  cp deploy/desk/Dockerfile deploy/desk/desk_health.py "$CTX/"
else
  echo "sending the source"
  context | gzip | ssh "$SERVER" "rm -rf $BASE/src/* && tar -C $BASE/src -xzf -"
  scp -q deploy/desk/Dockerfile deploy/desk/desk_health.py "$SERVER:$BASE/src/"
fi

if $FIRST_TIME; then
  echo "switching the desk engine off in this PC's watchdog"
  python tools/watchdog_skip.py engine
  echo "stopping the desk engine on this PC"
  powershell -NoProfile -Command "Get-Process gd-cored -ErrorAction SilentlyContinue | Stop-Process -Force -Confirm:\$false" || true
  echo "copying the desk's databases and secrets"
  out="$(mktemp -d)"
  python - "$out" <<'PY'
import json, re, sqlite3, sys, pathlib
out = pathlib.Path(sys.argv[1])
src = pathlib.Path("state/gd-core")
for name in ("ledger.db", "bars.db", "supervision.db"):
    a = sqlite3.connect(f"file:{src / name}?mode=ro", uri=True)
    b = sqlite3.connect(out / name)
    a.backup(b)
    b.close(); a.close()
(out / "transport.json").write_text((src / "transport.json").read_text(encoding="utf-8"), encoding="utf-8")
env = {}
for line in pathlib.Path("harness.env").read_text(encoding="utf-8").splitlines():
    m = re.match(r"\s*([A-Z_0-9]+)\s*=(.*)", line)
    if m:
        env[m.group(1)] = m.group(2).strip().strip('"')
accounts = json.loads(pathlib.Path("state/native-accounts.json").read_text(encoding="utf-8"))
accounts = accounts if isinstance(accounts, list) else accounts["accounts"]
desk = next(a for a in accounts if a["name"] == "demo-original")
(out / "profile.json").write_text(pathlib.Path(desk["profile_path"]).read_text(encoding="utf-8"), encoding="utf-8")
keep = {"CORE_TOKEN": env["CORE_TOKEN"], "MT5_ACCOUNT": env["MT5_ACCOUNT"], "MT5_PASSWORD": env["MT5_PASSWORD"],
        "MT5_SERVER": env["MT5_SERVER"], "MT5_ADDRESS": desk["address"],
        "CORE_SYMBOLS": env.get("CORE_SYMBOLS", "XAUUSD,BTCUSD,USDX")}
# Compose reads "$" in an env file as a variable: "$$" is a literal one.
(out / "desk.env").write_text("".join(f"{k}={v.replace('$', '$$')}\n" for k, v in keep.items()), encoding="utf-8")
print("prepared", ", ".join(sorted(p.name for p in out.iterdir())))
PY
  scp -q "$out"/ledger.db "$out"/bars.db "$out"/supervision.db "$out"/transport.json "$SERVER:/tmp/"
  scp -q "$out/profile.json" "$SERVER:/tmp/desk-profile.json"
  scp -q "$out/desk.env" "$SERVER:/tmp/desk.env"
  rm -rf "$out"
  ssh "$SERVER" "sudo mv /tmp/ledger.db /tmp/bars.db /tmp/supervision.db /tmp/transport.json $BASE/data/ \
    && sudo mv /tmp/desk-profile.json $BASE/native/profile.json && sudo mv /tmp/desk.env $BASE/desk.env \
    && sudo chown -R 10002:10002 $BASE/data $BASE/native && sudo chmod 600 $BASE/desk.env $BASE/native/profile.json"
fi

if $BUILD_HERE; then
  echo "building the image on this PC"
  docker build -q -t gd-desk:latest "$(cygpath -w "$CTX" 2>/dev/null || echo "$CTX")" >/dev/null
  echo built
  echo "sending the image to the server"
  docker save gd-desk:latest | gzip -1 | ssh "$SERVER" "gunzip | sudo docker load -q"
else
  # A failed build must stop here: `a && b` does not trip set -e.
  ssh "$SERVER" "cd $BASE/src && sudo docker build -q -t gd-desk:latest . >/dev/null"
  echo built
fi
COOLIFY="${COOLIFY_URL:-https://coolify.beingyou.uk}"
SERVICE="${COOLIFY_DESK_SERVICE:-$(cat secrets/coolify.desk-service 2>/dev/null || true)}"
if [[ -n "$SERVICE" ]]; then
  if ! curl -fsS -X POST -H "Authorization: Bearer $(cat secrets/coolify.token)" -H "Accept: application/json" "$COOLIFY/api/v1/services/$SERVICE/restart"; then
    # A rotated or expired API token must not leave the old image running.
    echo "Coolify API refused; recreating the service from its compose file instead"
    ssh "$SERVER" "sudo docker compose -f /data/coolify/services/$SERVICE/docker-compose.yml --project-directory /data/coolify/services/$SERVICE -p $SERVICE up -d --force-recreate"
  fi
  echo
  . deploy/common/ensure_new_image.sh
  ensure_new_image "$SERVER" gd-desk:latest gd-desk "$SERVICE"
fi
echo "done"
