#!/usr/bin/env bash
set -euo pipefail
output=${1:?Provide the output .exe path}
cache=${XDG_CACHE_HOME:-$HOME/.cache}/respec
version=20261104
case $(uname -m) in
    aarch64) sha=595e95bdffabfc62559fe26e30bdfbccf277cbaed4902793555015ee47306b94 ;;
    x86_64) sha=919380403de87dca3c581c2053230cd298af5e891286628ba0613b7fed370926 ;;
    *) echo 'LLVM-MinGW requires an ARM64 or x86-64 host.' >&2; exit 1 ;;
esac
name=llvm-mingw-$version-ucrt-ubuntu-22.04-$(uname -m)
mkdir -p "$cache"
if [[ ! -x $cache/$name/bin/aarch64-w64-mingw32-clang ]]; then
    work=$(mktemp -d "$cache/llvm.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    archive=${LLVM_MINGW_ARCHIVE:-"$work/$name.tar.xz"}
    if [[ -z ${LLVM_MINGW_ARCHIVE:-} ]]; then
        curl -fsSL --retry 3 --proto '=https' -o "$archive" \
            "https://github.com/mstorsjo/llvm-mingw/releases/download/$version/$name.tar.xz"
    fi
    echo "$sha  $archive" | sha256sum -c -
    tar -xJf "$archive" -C "$work"
    mv -T "$work/$name" "$cache/$name"
fi
bash "$(dirname "$0")/bridge/build.sh" "$cache/$name/bin/aarch64-w64-mingw32-clang" "$output"
