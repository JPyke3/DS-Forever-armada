#!/usr/bin/env bash
set -euo pipefail

src=$(cd -- "$(dirname -- "$0")" && pwd)
out=${1:?usage: bash armada/touch/build-post.sh OUTPUT.exe}
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT

import_lib() {
    local dll=$1
    shift
    printf '%s\n' "LIBRARY $dll.dll" EXPORTS "$@" > "$scratch/$dll.def"
    llvm-dlltool -m arm64 -d "$scratch/$dll.def" -l "$scratch/$dll.lib"
}

import_lib kernel32 GetStdHandle GetCommandLineW CreateFileW ReadFile WriteFile ExitProcess GetSystemTimeAsFileTime OpenProcess CloseHandle \
    QueryFullProcessImageNameW GetProcessTimes CompareStringOrdinal Sleep
import_lib user32 SetProcessDpiAwarenessContext IsWindowVisible IsWindowEnabled IsIconic GetWindow \
    GetWindowThreadProcessId EnumWindows GetClientRect PostMessageW

clang --target=aarch64-pc-windows-msvc -std=c11 -O2 -Wall -Wextra -Werror -ffreestanding \
    -c "$src/post.c" -o "$scratch/post.obj"
lld-link /machine:arm64 /entry:entry /subsystem:console /nodefaultlib "/out:$out" \
    "$scratch/post.obj" "$scratch/kernel32.lib" "$scratch/user32.lib"
