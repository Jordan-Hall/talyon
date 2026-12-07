#!/bin/sh
# Puts the computer program in your own home folder and pairs it. No root.
#   curl -fsSL https://your-website/pkg/computer/install.sh | sh -s -- https://your-website
set -eu
main() {
  hub="${1:-}"; hub="${hub%/}"
  case "$hub" in https://?*) ;; *) echo "Copy the whole command from the website." >&2; exit 1 ;; esac
  case "$(uname -s)/$(uname -m)" in
    Linux/x86_64) kind=linux-x64 ;;
    *) echo "There is no version for this computer yet." >&2; exit 1 ;;
  esac
  dir="${XDG_DATA_HOME:-$HOME/.local/share}/gd-computer"
  mkdir -p "$dir"
  new="$dir/gd-computer.new"
  want=$(curl -fsSL "$hub/pkg/computer/sums.json?t=$(date +%s)" | sed -n "s/.*\"$kind\": *\"\([0-9a-f]*\)\".*/\1/p")
  if [ -z "$want" ]; then echo "The download is not available yet." >&2; exit 1; fi
  curl -fsSL -o "$new" "$hub/pkg/computer/gd-computer-$kind?v=$want"
  if [ "$(sha256sum "$new" | cut -d' ' -f1)" != "$want" ]; then rm -f "$new"; echo "The download was damaged. Try again." >&2; exit 1; fi
  chmod 755 "$new"
  mv -f "$new" "$dir/gd-computer"
  "$dir/gd-computer" setup --hub "$hub" </dev/null
}
main "$@"
