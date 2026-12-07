#!/usr/bin/env bash
# Build the brand websites into web/dist, the folder gd-hub's `[web] dir`
# points at. One build serves every brand: the domain picks the brand.
#
#   bash deploy/web/build.sh            # install exactly the locked packages, test, build
#   bash deploy/web/build.sh --no-test  # skip the tests (not for a release)
#
# Needs Node 20.19+ or 22.12+. The built files are not committed.
set -euo pipefail

here="$(cd "$(dirname "$0")/../../web" && pwd)"
cd "$here"

npm ci --no-fund --no-audit
npx tsc -b
if [[ "${1:-}" != "--no-test" ]]; then
    npx vitest run
fi
npx vite build

# The hub sends a policy that allows no inline script: refuse a build that has one.
if grep -qiE '<script>|<script [^>]*>[^<]' dist/index.html; then
    echo "dist/index.html has an inline script; the hub's security policy would block it" >&2
    exit 1
fi
echo "built $(du -sh dist | cut -f1) into $here/dist"
