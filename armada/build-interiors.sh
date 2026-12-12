#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
    printf 'Usage: %s OUTPUT\n' "$0" >&2
    exit 2
fi

src=$(realpath -- "$(dirname -- "$0")/interiors")
mkdir -p -- "$(dirname -- "$1")"
"${CXX:-c++}" -std=c++17 -O2 -ffp-contract=off -include cstdint \
    -DWC_RECAST_COMMIT='"6dc1667f580357e8a2154c28b7867bea7e8ad3a7"' \
    -I"$src/upstream" -I"$src/recast/Recast/Include" \
    "$src/main.cpp" "$src/upstream/"*.cpp "$src/recast/Recast/Source/"*.cpp -lz -o "$1"
