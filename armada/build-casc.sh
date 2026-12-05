#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 1 ]]; then
    printf 'Usage: %s OUTPUT\n' "$0" >&2
    exit 2
fi
output=$(realpath -m -- "$1")
here=$(cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p -- "$(dirname -- "$output")"
git -C "$work" init -q
git -C "$work" fetch --quiet --depth=1 https://github.com/ladislav-zezula/CascLib.git 38a34665624b8775bb875274b36191b21c38d97b
bash "$here/harvest/build-native.sh" "$work" "$output"
