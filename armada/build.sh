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
if [[ -n ${APPIMAGE_SESSION_HELPER:-} ]]; then
    APPIMAGE_SESSION_HELPER=$(realpath -e -- "$APPIMAGE_SESSION_HELPER")
fi
if [[ -n ${APPIMAGE_RUST_BINARY:-} ]]; then
    APPIMAGE_RUST_BINARY=$(realpath -m -- "$APPIMAGE_RUST_BINARY")
fi
cd -- "$(dirname -- "$0")/.."
rust_binary=${APPIMAGE_RUST_BINARY:-armada/target/release/respec}
if [[ ! -f $rust_binary ]]; then
    printf 'Build the Rust executable with cargo build --locked --release --manifest-path armada/Cargo.toml, or set APPIMAGE_RUST_BINARY.\n' >&2
    exit 2
fi
LC_ALL=C readelf -h "$rust_binary" | grep -qE 'Machine:[[:space:]]+AArch64' || {
    printf 'The Respec binary must be a native AArch64 executable.\n' >&2
    exit 2
}
mkdir -p -- "$(dirname -- "$output")"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/AppDir"
id=io.github.JPyke3.Respec
mkdir -p -- "$app/armada"
install -m755 armada/AppRun "$app/AppRun"
install -m644 "armada/$id.desktop" "armada/$id.png" LICENSE THIRD_PARTY_NOTICES "$app/"
if [[ -n ${APPIMAGE_RELEASE_TAG:-} ]]; then
    [[ $APPIMAGE_RELEASE_TAG =~ ^v[0-9][0-9A-Za-z.+-]*$ ]] || {
        printf 'APPIMAGE_RELEASE_TAG must be a v-prefixed SemVer tag.\n' >&2
        exit 2
    }
    printf '%s\n' "$APPIMAGE_RELEASE_TAG" > "$app/armada/release-tag"
fi
ln -s "$id.png" "$app/.DirIcon"
cp -a -- armada/assets "$app/armada/"
cp -a -- armada/notices "$app/"
install -Dm644 armada/art/loading_fields.zip "$app/armada/art/loading_fields.zip"
install -Dm644 armada/harvest/kit.json "$app/armada/harvest/kit.json"
# Both data-only dungeon recipes are compiled into the executable.
for map in city-of-dalaran excavation-site-wetlands hall-of-thanes ruins-of-lordaeron; do
    install -Dm644 "armada/thirdparty/sreyes/$map.jpg" "$app/armada/thirdparty/sreyes/$map.jpg"
done
install -m644 armada/harvest/LICENSE.CascLib "$app/notices/"
install -m755 "$rust_binary" "$app/armada/respec"
cargo metadata --locked --format-version 1 --filter-platform aarch64-unknown-linux-gnu \
    --manifest-path armada/Cargo.toml > "$work/cargo-metadata.json"
python3 - "$work/cargo-metadata.json" "$app/notices/rust" <<'PYTHON'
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
PYTHON
check_windows_arm64() {
    python3 - "$1" <<'PY'
import sys
from pathlib import Path

data = Path(sys.argv[1]).read_bytes()
pe = int.from_bytes(data[60:64], "little")
if data[:2] != b"MZ" or data[pe:pe + 6] != b"PE\0\0\x64\xaa" or data[pe + 24:pe + 26] != b"\x0b\x02":
    sys.exit("Expected an ARM64 Windows executable.")
PY
}
if [[ -n ${APPIMAGE_SESSION_HELPER:-} ]]; then
    check_windows_arm64 "$APPIMAGE_SESSION_HELPER"
    install -Dm644 "$APPIMAGE_SESSION_HELPER" "$app/armada/battlenet/wow-session-bridge.exe"
    install -m644 armada/battlenet/{signin,browser,bgs,urls,wire}.py "$app/armada/battlenet/"
    install -m644 armada/battlenet/bridge/LICENSE.scuffle "$app/notices/"
fi
if [[ -n ${APPIMAGE_TOUCH_HELPER:-} ]]; then
    check_windows_arm64 "$APPIMAGE_TOUCH_HELPER"
    install -Dm644 "$APPIMAGE_TOUCH_HELPER" "$app/armada/touch/post.exe"
fi
if [[ -n ${APPIMAGE_CASC_HELPER:-} ]]; then
    LC_ALL=C readelf -h "$APPIMAGE_CASC_HELPER" | grep -qE 'Machine:[[:space:]]+AArch64' || {
        printf 'APPIMAGE_CASC_HELPER must be a native AArch64 executable.\n' >&2
        exit 2
    }
    install -m755 "$APPIMAGE_CASC_HELPER" "$app/armada/harvest/respec-casc-read"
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
