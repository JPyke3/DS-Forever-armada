#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
    printf 'Usage: %s OUTPUT_DIRECTORY\n' "$0" >&2
    exit 2
fi

out=$(realpath -m -- "$1")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
version=1.3.0
archive="$work/gtk4-layer-shell.tar.gz"
curl --fail --silent --show-error --location --retry 3 --proto '=https' --output "$archive" \
    "https://codeload.github.com/wmww/gtk4-layer-shell/tar.gz/refs/tags/v$version"
printf '%s  %s\n' 1ebb01ab14e98afd1727f68f64981c37bd23305b1f131f5667c02b94cf593192 "$archive" | sha256sum --check
tar -xzf "$archive" -C "$work"
source="$work/gtk4-layer-shell-$version"
meson setup "$work/build" "$source" -Dvapi=false -Dsmoke-tests=false
meson compile -C "$work/build"
install -Dm644 -t "$out" "$work/build/src/libgtk4-layer-shell.so.0" \
    "$work/build/src/Gtk4LayerShell-1.0.typelib" "$source/LICENSE"
