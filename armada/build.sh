#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 1 || $1 != *.AppImage ]]; then
    printf 'Usage: %s OUTPUT.AppImage\n' "$0" >&2
    exit 2
fi
output=$(realpath -m -- "$1")
if [[ -n ${APPIMAGE_RUNTIME_AARCH64:-} ]]; then
    APPIMAGE_RUNTIME_AARCH64=$(realpath -e -- "$APPIMAGE_RUNTIME_AARCH64")
fi
cd -- "$(dirname -- "$0")/.."
mkdir -p -- "$(dirname -- "$output")"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/AppDir"
id=io.github.JPyke3.DSForeverArmada
mkdir -p -- "$app/armada"
install -m755 armada/AppRun "$app/AppRun"
install -m644 "armada/$id.desktop" "armada/$id.png" LICENSE THIRD_PARTY_NOTICES "$app/"
ln -s "$id.png" "$app/.DirIcon"
install -m644 armada/{addons,client_install,companion,launch,launcher}.py "$app/armada/"
cp -a -- armada/assets "$app/armada/"
cp -a -- armada/notices "$app/"
if [[ -n ${APPIMAGE_RUNTIME_AARCH64:-} ]]; then
    runtime=$APPIMAGE_RUNTIME_AARCH64
else
    runtime="$work/runtime-aarch64"
    curl --fail --silent --show-error --location --retry 3 --proto '=https' --output "$runtime" \
        'https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-aarch64'
    curl --fail --silent --show-error --location --retry 3 --proto '=https' --output "$runtime.LICENSE" \
        'https://raw.githubusercontent.com/AppImage/type2-runtime/dd6cebedcbddde9c82f89b011e8e1d40b6e43868/LICENSE'
fi
armada/build-appimage.sh "$app" "$output" "$runtime"
