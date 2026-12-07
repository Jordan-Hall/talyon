#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
bash scripts/check_deterministic.sh
python3 -m unittest discover -s tests -p 'test_supervision_sql.py' -v
python3 -m unittest discover -s tests -p 'test_apk_verifier.py' -v
command -v cargo >/dev/null || { printf '%s\n' 'Rust/Cargo is required for native validation.' >&2; exit 1; }
command -v java >/dev/null || { printf '%s\n' 'Java 17+ is required for Android validation.' >&2; exit 1; }
(cd transports/rust && cargo test --workspace --locked)
(cd android && bash ./gradlew --no-daemon testDebugUnitTest lintDebug assembleDebug)
python3 scripts/verify_apk.py android/app/build/outputs/apk/debug/app-debug.apk
: "${ANDROID_HOME:?Set ANDROID_HOME to the installed Android SDK}"
"$ANDROID_HOME/build-tools/35.0.0/apksigner" verify --verbose --print-certs android/app/build/outputs/apk/debug/app-debug.apk
"$ANDROID_HOME/build-tools/35.0.0/zipalign" -c -P 16 -v 4 android/app/build/outputs/apk/debug/app-debug.apk
