#!/usr/bin/env bash
# Install the nightly database backup on the OVH server (03:17 UTC) and run it once.
set -euo pipefail
SERVER="${OVH_SERVER:-ubuntu@203.0.113.10}"
cd "$(dirname "$0")"
scp -q backup.py "$SERVER:/tmp/gd-backup.py"
ssh "$SERVER" 'sudo install -m 755 -o root /tmp/gd-backup.py /usr/local/bin/gd-backup.py && sudo mkdir -p /opt/backups && sudo chmod 750 /opt/backups \
  && (sudo crontab -l 2>/dev/null | grep -v gd-backup.py; echo "17 3 * * * /usr/bin/python3 /usr/local/bin/gd-backup.py >> /var/log/gd-backup.log 2>&1") | sudo crontab - \
  && sudo /usr/bin/python3 /usr/local/bin/gd-backup.py'
