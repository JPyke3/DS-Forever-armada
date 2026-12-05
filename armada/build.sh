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
if [[ -n ${APPIMAGE_CASC_HELPER:-} ]]; then
    APPIMAGE_CASC_HELPER=$(realpath -e -- "$APPIMAGE_CASC_HELPER")
fi
if [[ -n ${APPIMAGE_TOUCH_HELPER:-} ]]; then
    APPIMAGE_TOUCH_HELPER=$(realpath -e -- "$APPIMAGE_TOUCH_HELPER")
fi
if [[ -n ${APPIMAGE_LAYER_SHELL:-} ]]; then
    APPIMAGE_LAYER_SHELL=$(realpath -e -- "$APPIMAGE_LAYER_SHELL")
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
install -m644 armada/*.py armada/*.css "$app/armada/"
if [[ -n ${APPIMAGE_LAYER_SHELL:-} ]]; then
    install -Dm644 -t "$app/armada/layer-shell" \
        "$APPIMAGE_LAYER_SHELL"/{libgtk4-layer-shell.so.0,Gtk4LayerShell-1.0.typelib,LICENSE}
fi
cp -a -- armada/assets armada/art "$app/armada/"
cp -a -- armada/notices "$app/"
mkdir -p -- "$app/armada/harvest"
install -m644 armada/harvest/{harvest,db2,pixels}.py armada/harvest/kit.json "$app/armada/harvest/"
install -m644 armada/harvest/LICENSE.CascLib "$app/notices/"
mkdir -p -- "$app/armada/maps" "$app/armada/touch"
install -m644 armada/maps/{__init__,_casc,loose_cache}.py armada/maps/worldmap.json "$app/armada/maps/"
install -m644 armada/touch/{__init__,controls,session,wine}.py "$app/armada/touch/"
if [[ -n ${APPIMAGE_TOUCH_HELPER:-} ]]; then
    python3 - "$APPIMAGE_TOUCH_HELPER" <<'PY'
import sys
from pathlib import Path

data = Path(sys.argv[1]).read_bytes()
pe = int.from_bytes(data[60:64], "little")
if data[:2] != b"MZ" or data[pe:pe + 6] != b"PE\0\0\x64\xaa" or data[pe + 24:pe + 26] != b"\x0b\x02":
    sys.exit("APPIMAGE_TOUCH_HELPER must be an ARM64 Windows executable.")
PY
    install -m644 "$APPIMAGE_TOUCH_HELPER" "$app/armada/touch/post.exe"
fi
if [[ -n ${APPIMAGE_CASC_HELPER:-} ]]; then
    LC_ALL=C readelf -h "$APPIMAGE_CASC_HELPER" | grep -qE 'Machine:[[:space:]]+AArch64' || {
        printf 'APPIMAGE_CASC_HELPER must be a native AArch64 executable.\n' >&2
        exit 2
    }
    install -m755 "$APPIMAGE_CASC_HELPER" "$app/armada/harvest/dsf-casc-read"
fi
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
