#!/bin/sh
# Installs the acme-desk package on a clean system from the repository at $1,
# the way a user does, and starts it. Used by .github/workflows/apps.yml.
set -eu
repo="$1"
if command -v apt-get > /dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq && apt-get install -y -qq curl ca-certificates xvfb x11-utils dbus > /dev/null
  mkdir -p /etc/apt/keyrings
  curl -fsSL "$repo/gpg.asc" > /etc/apt/keyrings/acme-desk.asc
  echo "deb [arch=amd64 signed-by=/etc/apt/keyrings/acme-desk.asc] $repo/apt stable main" > /etc/apt/sources.list.d/acme-desk.list
  apt-get update -qq && apt-get install -y -qq acme-desk > /dev/null
elif command -v dnf > /dev/null; then
  dnf install -y -q xorg-x11-server-Xvfb xwininfo dbus-daemon > /dev/null
  curl -fsSL "$repo/rpm/acme-desk.repo" > /etc/yum.repos.d/acme-desk.repo
  dnf install -y acme-desk
else
  pacman -Syu --noconfirm --needed xorg-server-xvfb xorg-xwininfo dbus > /dev/null
  printf '\n[acme-desk]\nSigLevel = Optional TrustAll\nServer = %s/arch/$arch\n' "$repo" >> /etc/pacman.conf
  pacman -Sy --noconfirm acme-desk
fi
export DISPLAY="${DISPLAY:-:9}"
Xvfb "$DISPLAY" > /dev/null 2>&1 &
sleep 2
dbus-run-session -- acme-desk > start.log 2>&1 &
app=$!
sleep 10
cat start.log
kill -0 $app || { echo "the app exited within 10 seconds of starting"; exit 1; }
# Its own name on the window shows that it found its brand.
xwininfo -root -tree | tee windows.log | grep '"Acme Desk' || { cat windows.log; echo "no Acme Desk window"; exit 1; }
