#!/bin/sh
# Runs the watcher, and stops for good if Telegram rejects the session.
#
# A session used by two clients at once can be revoked by Telegram. If the
# watcher sees that (AUTH_KEY_DUPLICATED, AUTH_KEY_UNREGISTERED, a revoked
# session), restarting only repeats the rejected login: it writes
# /watch/state/STOPPED with the reason and idles until someone looks.
set -u
mkdir -p /watch/state /watch/logs
if [ -f /watch/state/STOPPED ]; then
    echo "watcher stopped: $(cat /watch/state/STOPPED); remove /watch/state/STOPPED after fixing the session"
    exec sleep infinity
fi
# The watcher keeps its session and credentials under tools/, relative to its directory.
mkdir -p /watch/tools
ln -sf /watch/session/.telegram.session /watch/tools/.telegram.session
ln -sf /watch/secrets/.telegram_api.json /watch/tools/.telegram_api.json
python /app/tools/telegram_signals.py watch \
    --engine "$DESK_URL" --token "$CORE_TOKEN" \
    --hub "$HUB_URL" --hub-token-file /watch/secrets/ingest.token \
    --audit-log /watch/logs/telegram-inbound.jsonl \
    --channel $WATCH_CHANNELS 2>&1 | tee -a /watch/logs/telegram-watch.log
if grep -q -E "AUTH_KEY_DUPLICATED|AUTH_KEY_UNREGISTERED|SessionRevoked|AuthKeyDuplicated|AuthKeyUnregistered" /watch/logs/telegram-watch.log; then
    echo "Telegram rejected the session at $(date -u)" > /watch/state/STOPPED
    echo "watcher stopped: Telegram rejected the session"
    exec sleep infinity
fi
exit 1
