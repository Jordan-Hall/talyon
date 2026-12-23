#!/usr/bin/env bash
# Build and deploy talyon-hub + web to a self-hosted server.
#
# Configure private server settings in gitignored `deploy-private/hub.env`
# (or export them in the environment):
#   TALYON_SERVER=user@host
#   TALYON_HUB_HOST=api.example.com
#   TALYON_HUB_DIR=/opt/talyon-hub
#   TALYON_IMAGE_TAG=talyon-hub:latest
#   TALYON_HUB_TOML=deploy-private/talyon-hub.toml
#   TALYON_HUB_REMOTE_TOML=talyon-hub.toml
#   TALYON_COOLIFY_URL=https://coolify.example.com
#   TALYON_COOLIFY_SERVICE=<service-id>
#   TALYON_COOLIFY_TOKEN_FILE=secrets/coolify.token
#   TALYON_CONTAINER_NAME=talyon-hub
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

if [[ -f "$ROOT/deploy-private/hub.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT/deploy-private/hub.env"
  set +a
fi

SERVER="${TALYON_SERVER:?Set TALYON_SERVER (e.g. in deploy-private/hub.env)}"
HUB_HOST="${TALYON_HUB_HOST:?Set TALYON_HUB_HOST (e.g. in deploy-private/hub.env)}"
DIR="${TALYON_HUB_DIR:-/opt/talyon-hub}"
IMAGE_TAG="${TALYON_IMAGE_TAG:-talyon-hub:latest}"
REMOTE_TOML="${TALYON_HUB_REMOTE_TOML:-talyon-hub.toml}"
CARGO_JOBS="${TALYON_CARGO_JOBS:-2}"

echo "backing up hub database"
ssh "$SERVER" "sudo python3 -c \"import sqlite3,time,os; p='$DIR/data/hub.db'; os.path.exists(p) and (lambda s,d: (s.backup(d), d.close(), print('backed up')))(sqlite3.connect(p), sqlite3.connect('$DIR/data/hub-before-deploy-'+time.strftime('%Y%m%d-%H%M%S')+'.db'))\""

ssh "$SERVER" "sudo mkdir -p $DIR/src $DIR/data $DIR/secrets && sudo chown -R \$(id -u):\$(id -g) $DIR/src"
echo "sending talyon source to $SERVER:$DIR/src"
tar --exclude='*/target' --exclude='target' --exclude='*/node_modules' --exclude='web/dist' --exclude='.git' --exclude='*.log' \
    -czf - Cargo.toml Cargo.lock crates vendor web design fixtures deploy/hub/Dockerfile \
  | ssh "$SERVER" "rm -rf $DIR/src/* && tar -C $DIR/src -xzf -"

echo "building $IMAGE_TAG on $SERVER"
# The build is silent for minutes: without keepalives the connection can drop and the deploy hangs.
ssh -o ServerAliveInterval=30 "$SERVER" "cd $DIR/src && sudo docker build -q -f deploy/hub/Dockerfile --build-arg CARGO_JOBS=$CARGO_JOBS -t $IMAGE_TAG . >/dev/null"
echo "built $IMAGE_TAG"

if [[ -n "${TALYON_HUB_TOML:-}" && -f "$ROOT/$TALYON_HUB_TOML" ]]; then
  scp -q "$ROOT/$TALYON_HUB_TOML" "$SERVER:/tmp/$REMOTE_TOML"
  ssh "$SERVER" "sudo mv /tmp/$REMOTE_TOML $DIR/$REMOTE_TOML"
fi

if [[ -n "${TALYON_COOLIFY_SERVICE:-}" ]]; then
  SERVICE="$TALYON_COOLIFY_SERVICE"
  TOKEN_FILE="${TALYON_COOLIFY_TOKEN_FILE:-secrets/coolify.token}"
  echo "restarting service $SERVICE"
  if [[ -n "${TALYON_COOLIFY_URL:-}" && -f "$ROOT/$TOKEN_FILE" ]]; then
    if ! curl -fsS -X POST -H "Authorization: Bearer $(cat "$ROOT/$TOKEN_FILE")" -H "Accept: application/json" "$TALYON_COOLIFY_URL/api/v1/services/$SERVICE/restart"; then
      echo "Coolify API refused; recreating from compose file"
      ssh "$SERVER" "sudo docker compose -f /data/coolify/services/$SERVICE/docker-compose.yml --project-directory /data/coolify/services/$SERVICE -p $SERVICE up -d --force-recreate"
    fi
  else
    ssh "$SERVER" "sudo docker compose -f /data/coolify/services/$SERVICE/docker-compose.yml --project-directory /data/coolify/services/$SERVICE -p $SERVICE up -d --force-recreate"
  fi
  echo
  if [[ -f "$ROOT/deploy/common/ensure_new_image.sh" ]]; then
    # shellcheck disable=SC1091
    . "$ROOT/deploy/common/ensure_new_image.sh"
    ensure_new_image "$SERVER" "$IMAGE_TAG" "${TALYON_CONTAINER_NAME:-talyon-hub-$SERVICE}" "$SERVICE"
  fi
fi

echo "verifying https://$HUB_HOST/health"
# The proxy answers 503 until the first health check passes, 30 s after the start.
curl -fsS --retry 24 --retry-delay 5 --retry-all-errors "https://$HUB_HOST/health"
echo
echo "done: https://$HUB_HOST/health"
