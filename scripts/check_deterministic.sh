#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cc >/dev/null || { printf '%s\n' 'A C11 compiler is required.' >&2; exit 1; }
python3 -m unittest discover -s tests -p test_deterministic.py -v
build_dir="$(mktemp -d)"
trap 'rm -rf "$build_dir"' EXIT
cc -std=c11 -O1 -g -Wall -Wextra -Werror -ffp-contract=off -fno-fast-math \
  -fsanitize=address,undefined -fno-omit-frame-pointer \
  crates/talyon-core/native/gd_deterministic.c tests/native_deterministic.c \
  -lm -o "$build_dir/native-tests"
ASAN_OPTIONS=detect_leaks=1 "$build_dir/native-tests"
