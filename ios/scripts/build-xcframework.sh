#!/usr/bin/env bash
# Builds talyon-core (features ios-ffi, mt5-native-transport) as a static library
# for device and simulator and packages it as ios/build/TalyonCore.xcframework.
# macOS with Xcode only.
#
#   ios/scripts/build-xcframework.sh            # release
#   PROFILE=debug ios/scripts/build-xcframework.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
workspace="$root"
out="$root/ios/build"
profile="${PROFILE:-release}"
target_dir="${CARGO_TARGET_DIR:-$workspace/target}"
flag=""
[ "$profile" = "release" ] && flag="--release"

targets=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios)
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"

for target in "${targets[@]}"; do
  echo "::group::talyon-core for $target"
  (cd "$workspace" && cargo rustc -p talyon-core --lib --locked $flag --features ios-ffi,mt5-native-transport \
      --target "$target" --crate-type staticlib -- --print native-static-libs)
  echo "::endgroup::"
done

lib() { echo "$target_dir/$1/$profile/libtalyon_core.a"; }

rm -rf "$out/TalyonCore.xcframework" "$out/GDCore.xcframework" "$out/sim" "$out/headers"
mkdir -p "$out/sim" "$out/headers"
lipo -create "$(lib aarch64-apple-ios-sim)" "$(lib x86_64-apple-ios)" -output "$out/sim/libtalyon_core.a"
cp "$workspace/crates/talyon-core/include/talyon_core.h" "$workspace/crates/talyon-core/include/module.modulemap" "$out/headers/"

xcodebuild -create-xcframework \
  -library "$(lib aarch64-apple-ios)" -headers "$out/headers" \
  -library "$out/sim/libtalyon_core.a" -headers "$out/headers" \
  -output "$out/TalyonCore.xcframework"

du -sh "$out/TalyonCore.xcframework"
