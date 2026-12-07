#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
command -v kotlinc >/dev/null || { echo 'Kotlin compiler required (or run the Gradle unit tests).' >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
kotlinc android/shared/src/main/java/com/golddesk/mobile/trading/TradeMath.kt \
  tests/kotlin/TradeMathContract.kt -include-runtime -d "$work/trade-contract.jar"
java -jar "$work/trade-contract.jar"
