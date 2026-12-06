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
if [[ -n ${APPIMAGE_RUST_BINARY:-} ]]; then
    APPIMAGE_RUST_BINARY=$(realpath -e -- "$APPIMAGE_RUST_BINARY")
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
if [[ -z ${APPIMAGE_RUST_BINARY:-} && -n ${APPIMAGE_LAYER_SHELL:-} ]]; then
    install -Dm644 -t "$app/armada/layer-shell" \
        "$APPIMAGE_LAYER_SHELL"/{libgtk4-layer-shell.so.0,Gtk4LayerShell-1.0.typelib,LICENSE}
fi
cp -a -- armada/assets armada/art "$app/armada/"
cp -a -- armada/notices "$app/"
mkdir -p -- "$app/armada/harvest"
install -m644 armada/harvest/kit.json "$app/armada/harvest/"
install -m644 armada/harvest/LICENSE.CascLib "$app/notices/"
mkdir -p -- "$app/armada/maps" "$app/armada/touch"
install -m644 armada/maps/worldmap.json "$app/armada/maps/"
if [[ -n ${APPIMAGE_RUST_BINARY:-} ]]; then
    LC_ALL=C readelf -h "$APPIMAGE_RUST_BINARY" | grep -qE 'Machine:[[:space:]]+AArch64' || {
        printf 'APPIMAGE_RUST_BINARY must be a native AArch64 executable.\n' >&2
        exit 2
    }
    install -m755 "$APPIMAGE_RUST_BINARY" "$app/armada/ds-forever-armada"
    cargo metadata --locked --format-version 1 --filter-platform aarch64-unknown-linux-gnu \
        --manifest-path armada/Cargo.toml > "$work/cargo-metadata.json"
    python3 - "$work/cargo-metadata.json" "$app/notices/rust" <<'PY'
import json
import shutil
import sys
from pathlib import Path

metadata = json.loads(Path(sys.argv[1]).read_text())
destination = Path(sys.argv[2])
destination.mkdir()
resolve = metadata["resolve"]
resolved = {node["id"] for node in resolve["nodes"]}
notices = []
for package in metadata["packages"]:
    if package["id"] not in resolved or package["id"] == resolve["root"]:
        continue
    name = f'{package["name"]}-{package["version"]}'
    notices.append(f'{name}\t{package["license"] or package["license_file"]}')
    source = Path(package["manifest_path"]).parent
    files = {file for pattern in ("LICENSE*", "LICENCE*", "COPYING*", "NOTICE*")
             for file in source.glob(pattern) if file.is_file()}
    if package["license_file"]:
        files.add(source / package["license_file"])
    if files:
        (destination / name).mkdir()
        for file in files:
            shutil.copyfile(file, destination / name / file.name)
(destination / "crates.txt").write_text("\n".join(sorted(notices)) + "\n")
PY
else
    install -m644 armada/*.css "$app/armada/"
    install -m644 armada/*.py "$app/armada/"
    install -m644 armada/harvest/{harvest,db2,pixels}.py "$app/armada/harvest/"
    install -m644 armada/maps/{__init__,_casc,loose_cache}.py "$app/armada/maps/"
    install -m644 armada/touch/{__init__,controls,session,wine}.py "$app/armada/touch/"
fi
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
