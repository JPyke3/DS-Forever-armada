#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 2 ]]; then
    echo 'usage: bash build-native.sh /path/to/local/CascLib /path/to/respec-casc-read' >&2
    exit 2
fi
here=$(cd -- "$(dirname -- "$0")" && pwd)
revision=38a34665624b8775bb875274b36191b21c38d97b
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
# Use the pinned Git object rather than the user's current checkout. No network.
git -C "$1" archive "$revision" src | tar -x -C "$scratch"
src=$scratch/src
python3 "$here/patch-casclib.py" "$src"
flags=(-O2 -DNDEBUG -DCASC_USE_SYSTEM_ZLIB -DCASCLIB_NO_AUTO_LINK_LIBRARY -DCASCLIB_NODEBUG "-I$src")
files=(common/{Common,Directory,Csv,FileStream,FileTree,ListFile,Mime,RootHandler,Sockets}
       hashes/{md5,sha1} overwatch/{apm,cmf,aes}
       Casc{Decompress,Decrypt,DumpData,Files,FindFile,IndexFiles,OpenFile,OpenStorage,ReadFile}
       CascRootFile_{Diablo3,Install,MNDX,Text,TVFS,OW,WoW})
inputs=()
for file in "${files[@]}"; do inputs+=("$src/$file.cpp"); done
"${CC:-cc}" "${flags[@]}" -c "$src/jenkins/lookup3.c" -o "$scratch/lookup3.o"
"${CXX:-c++}" "${flags[@]}" '-DLPDWORD=DWORD*' -std=c++17 \
    "${inputs[@]}" "$here/casc-read.cpp" "$scratch/lookup3.o" -lz -pthread -o "$scratch/respec-casc-read"
install -m 0755 -- "$scratch/respec-casc-read" "$2"
sha256sum -- "$2"
