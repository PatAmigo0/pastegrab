#!/usr/bin/env bash
# build.sh [OUT_DIR]: assembles ready-to-load Chromium MV3 and Firefox extension folders.
# needs: bash cp mkdir cat
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-"$root/target/extension"}
ext=$root/extension

build_target() {
    local name=$1
    local manifest=$2
    local adapter=$3
    local dir="$out/$name"
    rm -rf "$dir"
    mkdir -p "$dir/icons"
    cp "$ext/manifests/$manifest" "$dir/manifest.json"
    cp "$ext/icons/icon16.png" "$ext/icons/icon48.png" "$ext/icons/icon128.png" "$dir/icons/"
    cat "$ext/core/api.js" "$ext/adapters/$adapter" "$ext/core/fetcher.js" "$ext/core/bridge.js" \
        >"$dir/background.js"
}

build_target chromium chromium-mv3.json chromium.js
build_target firefox firefox.json firefox.js
echo "built extensions in $out/chromium and $out/firefox"
