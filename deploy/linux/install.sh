#!/usr/bin/env sh
# Talyon — Self-Hosted Universal Linux Installer
# Supports Debian/Ubuntu/Mint/Pop!_OS (APT), Fedora/RHEL/Rocky/Alma (DNF/YUM),
# openSUSE (Zypper), Arch/Manjaro/EndeavourOS (Pacman), and Universal AppImage.
#
# Usage:
#   curl -fsSL https://api.talyon.example/pkg/install.sh | sh
set -eu

REPO_BASE="${TFG_REPO_BASE:-https://api.talyon.example/pkg}"
PKG_NAME="trading-field-guide"

# Says what was installed: on a system too old for the app, its icon opens the website.
finish() {
  if LC_ALL=C ldd /usr/lib/trading-field-guide/tfg-desktop 2>&1 | grep -q "not found"; then
    echo "==> Installed, but this system is too old to run the app, so its icon opens the website instead."
    echo "    The app needs Ubuntu 24.04, Debian 13, Fedora 42, or an up-to-date Arch or openSUSE."
  else
    echo "==> Installed! Updates now arrive automatically via 'sudo $1'."
  fi
}

SUDO=""
if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
  SUDO="sudo"
fi

echo "==> Installing Talyon from self-hosted repository ($REPO_BASE)"

if command -v apt-get >/dev/null 2>&1; then
  echo "==> Detected APT (Debian / Ubuntu family)"
  $SUDO mkdir -p /etc/apt/keyrings
  curl -fsSL "$REPO_BASE/gpg.asc" | $SUDO tee /etc/apt/keyrings/trading-field-guide.asc >/dev/null
  $SUDO chmod a+r /etc/apt/keyrings/trading-field-guide.asc
  echo "deb [arch=amd64 signed-by=/etc/apt/keyrings/trading-field-guide.asc] $REPO_BASE/apt stable main" \
    | $SUDO tee /etc/apt/sources.list.d/trading-field-guide.list >/dev/null
  $SUDO apt-get update -qq
  if ! $SUDO apt-get install -y "$PKG_NAME"; then
    echo "==> The app needs Ubuntu 24.04, Debian 13 or newer. On this system use the website: https://talyon.example"
    exit 1
  fi
  finish "apt upgrade"
  exit 0
fi

if command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
  MGR="dnf"
  command -v dnf >/dev/null 2>&1 || MGR="yum"
  echo "==> Detected $MGR (Fedora / RHEL / Rocky / Alma)"
  curl -fsSL "$REPO_BASE/rpm/trading-field-guide.repo" \
    | $SUDO tee /etc/yum.repos.d/trading-field-guide.repo >/dev/null
  $SUDO "$MGR" install -y "$PKG_NAME"
  finish "$MGR upgrade"
  exit 0
fi

if command -v zypper >/dev/null 2>&1; then
  echo "==> Detected Zypper (openSUSE)"
  $SUDO rpm --import "$REPO_BASE/gpg.asc" || true
  $SUDO zypper --non-interactive ar -f "$REPO_BASE/rpm/" trading-field-guide || true
  $SUDO zypper --non-interactive refresh trading-field-guide
  $SUDO zypper --non-interactive install -y --recommends "$PKG_NAME"
  finish "zypper up"
  exit 0
fi

if command -v pacman >/dev/null 2>&1; then
  echo "==> Detected Pacman (Arch / Manjaro / EndeavourOS)"
  if ! grep -q '^\[trading-field-guide\]' /etc/pacman.conf; then
    printf '\n[trading-field-guide]\nSigLevel = Optional TrustAll\nServer = %s/arch/$arch\n' "$REPO_BASE" \
      | $SUDO tee -a /etc/pacman.conf >/dev/null
  fi
  $SUDO pacman -Sy --noconfirm "$PKG_NAME"
  finish "pacman -Syu"
  exit 0
fi

echo "==> Installing Universal Linux bundle to ~/.local/bin/trading-field-guide"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
curl -fsSL "$REPO_BASE/appimage/Talyon-x86_64.AppImage" -o "$HOME/.local/bin/trading-field-guide"
chmod +x "$HOME/.local/bin/trading-field-guide"
echo "==> Done! Launch with: ~/.local/bin/trading-field-guide"
