#!/usr/bin/env bash
# Build the Python BTC and gold desk on the OVH server in watch mode (it logs
# setups, places and posts nothing) and have Coolify restart it.
#
#   bash deploy/strategies/deploy_strategies.sh               # send src, build, restart
#   bash deploy/strategies/deploy_strategies.sh --first-time  # also move it here -> there
#
# --first-time switches the desk and its workers off in this PC's watchdog,
# stops and disables the GoldDesk task here, and writes the server's settings:
# harness.env with the PC's paths replaced and every symbol on APPLY=0, fed by
# the desk engine (gd-desk) and checking in with the hub (gd-hub).
set -euo pipefail

SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
BASE=/opt/gold-desk/strategies
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

ssh "$SERVER" "sudo mkdir -p $BASE/build $BASE/state $BASE/logs $BASE/data $BASE/secrets && sudo chown -R \$(id -u):\$(id -g) $BASE/build"
tar --exclude='__pycache__' --exclude='*.pyc' -czf - src deploy/strategies/Dockerfile \
  | ssh "$SERVER" "rm -rf $BASE/build/* && tar -C $BASE/build -xzf - && mv $BASE/build/deploy/strategies/Dockerfile $BASE/build/ && rm -rf $BASE/build/deploy"

if [[ "${1:-}" == "--first-time" ]]; then
  echo "switching the desk and its workers off in this PC's watchdog"
  python tools/watchdog_skip.py desk
  python tools/watchdog_skip.py worker
  echo "stopping and disabling the GoldDesk task here"
  powershell -NoProfile -Command "Stop-ScheduledTask -TaskName GoldDesk -ErrorAction SilentlyContinue; Disable-ScheduledTask -TaskName GoldDesk -ErrorAction SilentlyContinue | Out-Null; Get-CimInstance Win32_Process | Where-Object { \$_.Name -like 'python*' -and (\$_.CommandLine -like '*src.dual_desk*' -or \$_.CommandLine -like '*src.dual_worker*' -or \$_.CommandLine -like '*src.dual_mt5_host*' -or \$_.CommandLine -like '*src.calendar_feed*') } | ForEach-Object { Stop-Process -Id \$_.ProcessId -Force -Confirm:\$false }" || true
  out="$(mktemp -d)"
  python - "$out" <<'PY'
import re, sys, pathlib
out = pathlib.Path(sys.argv[1])
drop = re.compile(r"^(MT5_FILES_DIR|APPLY_[A-Z0-9_]+|APPLY|BROKER_TRANSPORT|CORE_URL|DUAL_START_[A-Z0-9_]+|DUAL_STARTUP_TIMEOUT_SECONDS|STRATEGY_ALERT_[A-Z_]+|"
                  r"WATCHDOG_[A-Z_]+|TELEGRAM[A-Z_]*|MOBILE_[A-Z_]+|BRIDGE_[A-Z_]+|CORE_FIND_ONLY|MT5_PASSWORD)\s*=")
kept = [l for l in pathlib.Path("harness.env").read_text(encoding="utf-8").splitlines()
        if not drop.match(l.strip()) and not re.search(r"=\s*\"?[A-Za-z]:[\\\\/]", l)]
symbols = next((l.split("=", 1)[1].strip() for l in kept if l.startswith("DUAL_SYMBOLS=")), "XAUUSD,BTCUSD")
kept += ["", "# On the OVH server: watch only; the hub URL and token are for the check-in.",
         "MT5_FILES_DIR=/app/state/mt5files", "BROKER_TRANSPORT=core", "CORE_URL=http://gd-desk:8791",
         "DUAL_START_MT5_HOST=false", "DUAL_START_MOBILE=false", "DUAL_START_BRIDGE=false", "DUAL_START_CALENDAR=true",
         "DUAL_STARTUP_TIMEOUT_SECONDS=300",
         "STRATEGY_ALERT_URL=http://gd-hub:8795/v1/ingest/telegram",
         "STRATEGY_ALERT_TOKEN_FILE=/app/secrets/ingest.token"]
kept += [f"APPLY_{s.strip()}=0" for s in symbols.split(",") if s.strip()]
(out / "harness.env").write_text("\n".join(kept) + "\n", encoding="utf-8")
print("settings written;", len(kept), "lines; symbols", symbols)
PY
  scp -q "$out/harness.env" "$SERVER:/tmp/strategies.env"
  scp -q secrets/hub/ingest.token "$SERVER:/tmp/strategies-ingest.token"
  rm -rf "$out"
  ssh "$SERVER" "sudo mv /tmp/strategies.env $BASE/harness.env && sudo mv /tmp/strategies-ingest.token $BASE/secrets/ingest.token \
    && sudo chown -R 10004:10004 $BASE/state $BASE/logs $BASE/data $BASE/secrets && sudo chmod 644 $BASE/harness.env \
    && sudo chmod 700 $BASE/secrets && sudo chmod 600 $BASE/secrets/ingest.token"
fi

echo "building the image on the server"
ssh "$SERVER" "cd $BASE/build && sudo docker build -q -t gd-strategies:latest . >/dev/null && echo built"
COOLIFY="${COOLIFY_URL:-https://coolify.beingyou.uk}"
SERVICE="${COOLIFY_STRATEGIES_SERVICE:-$(cat secrets/coolify.strategies-service 2>/dev/null || true)}"
if [[ -n "$SERVICE" ]]; then
  if ! curl -fsS -X POST -H "Authorization: Bearer $(cat secrets/coolify.token)" -H "Accept: application/json" "$COOLIFY/api/v1/services/$SERVICE/restart"; then
    # A rotated or expired API token must not leave the old image running.
    echo "Coolify API refused; recreating the service from its compose file instead"
    ssh "$SERVER" "sudo docker compose -f /data/coolify/services/$SERVICE/docker-compose.yml --project-directory /data/coolify/services/$SERVICE -p $SERVICE up -d --force-recreate"
  fi
  echo
fi
echo "done"
