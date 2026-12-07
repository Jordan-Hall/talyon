#!/usr/bin/env bash
# Build the Telegram watcher on the OVH server and have Coolify restart it.
#
#   bash deploy/watcher/deploy_watcher.sh                # rebuild, restart
#   bash deploy/watcher/deploy_watcher.sh --first-time   # move it here -> there
#
# Only one client may use the Telegram session at a time, or Telegram can
# revoke it. --first-time therefore, in this order: switches the watcher off
# in this PC's watchdog (WATCHDOG_SKIP) so nothing here starts it again,
# stops the watcher and its wrapper here, copies the session through
# SQLite's backup API, and only then lets the server's start.
set -euo pipefail

SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
BASE=/opt/gold-desk/watcher
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

ssh "$SERVER" "sudo mkdir -p $BASE/build $BASE/session $BASE/secrets $BASE/state $BASE/logs $BASE/models && sudo chown \$(id -u):\$(id -g) $BASE/build"
scp -q tools/telegram_signals.py deploy/watcher/Dockerfile deploy/watcher/entry.sh "$SERVER:$BASE/build/"

if [[ "${1:-}" == "--first-time" ]]; then
  echo "switching the watcher off in this PC's watchdog"
  python tools/watchdog_skip.py watcher
  echo "stopping the watcher on this PC"
  powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { (\$_.Name -like 'python*' -and \$_.CommandLine -like '*telegram_signals.py*watch*') -or (\$_.Name -eq 'powershell.exe' -and \$_.CommandLine -like '*-File*run_watch.ps1*' -and \$_.ProcessId -ne \$PID) } | ForEach-Object { Stop-Process -Id \$_.ProcessId -Force -Confirm:\$false }"
  sleep 3
  if powershell -NoProfile -Command "@(Get-CimInstance Win32_Process | Where-Object { \$_.Name -like 'python*' -and \$_.CommandLine -like '*telegram_signals.py*watch*' }).Count" | grep -qv '^0'; then
    echo "a watcher is still running here; not moving the session"; exit 1
  fi
  out="$(mktemp -d)"
  python - "$out" <<'PY'
import re, sqlite3, sys, pathlib
out = pathlib.Path(sys.argv[1])
a = sqlite3.connect("file:tools/.telegram.session?mode=ro", uri=True)
b = sqlite3.connect(out / ".telegram.session")
a.backup(b); b.close(); a.close()
env = {}
for line in pathlib.Path("harness.env").read_text(encoding="utf-8").splitlines():
    m = re.match(r"\s*([A-Z_0-9]+)\s*=(.*)", line)
    if m:
        env[m.group(1)] = m.group(2).strip().strip('"')
ps = pathlib.Path("tools/run_watch.ps1").read_text(encoding="utf-8")
channels = re.findall(r"'(-100\d+)'", ps.split("$channels = @(")[1].split(")")[0])
# Compose reads "$" in an env file as a variable: "$$" is a literal one.
(out / "watcher.env").write_text(f"CORE_TOKEN={env['CORE_TOKEN'].replace('$', '$$')}\nWATCH_CHANNELS={' '.join(channels)}\n", encoding="utf-8")
print(f"session copied; {len(channels)} channels")
PY
  scp -q "$out/.telegram.session" "$SERVER:/tmp/.telegram.session"
  scp -q "$out/watcher.env" "$SERVER:/tmp/watcher.env"
  scp -q tools/.telegram_api.json secrets/hub/ingest.token "$SERVER:/tmp/"
  rm -rf "$out"
  ssh "$SERVER" "sudo mv /tmp/.telegram.session $BASE/session/ && sudo mv /tmp/.telegram_api.json /tmp/ingest.token $BASE/secrets/ \
    && sudo mv /tmp/watcher.env $BASE/watcher.env && sudo chmod 600 $BASE/watcher.env \
    && sudo chown -R 10003:10003 $BASE/session $BASE/secrets $BASE/state $BASE/logs $BASE/models \
    && sudo chmod 700 $BASE/secrets $BASE/session && sudo find $BASE/secrets $BASE/session -type f -exec chmod 600 {} +"
fi

echo "building the image on the server"
ssh "$SERVER" "cd $BASE/build && sudo docker build -q -t gd-watcher:latest . >/dev/null && echo built"
COOLIFY="${COOLIFY_URL:-https://coolify.beingyou.uk}"
SERVICE="${COOLIFY_WATCHER_SERVICE:-$(cat secrets/coolify.watcher-service 2>/dev/null || true)}"
if [[ -n "$SERVICE" ]]; then
  if ! curl -fsS -X POST -H "Authorization: Bearer $(cat secrets/coolify.token)" -H "Accept: application/json" "$COOLIFY/api/v1/services/$SERVICE/restart"; then
    # A rotated or expired API token must not leave the old image running.
    echo "Coolify API refused; recreating the service from its compose file instead"
    ssh "$SERVER" "sudo docker compose -f /data/coolify/services/$SERVICE/docker-compose.yml --project-directory /data/coolify/services/$SERVICE -p $SERVICE up -d --force-recreate"
  fi
  echo
  . deploy/common/ensure_new_image.sh
  ensure_new_image "$SERVER" gd-watcher:latest gd-watcher "$SERVICE"
fi
echo "done"
