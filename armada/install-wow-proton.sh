#!/usr/bin/env bash
set -euo pipefail

tool=proton-11.0-2e-arm64-fix
url=https://github.com/aanze/wow-arm64-armada/releases/download/proton-11.0-2e-arm64-fix-1/proton-11.0-2e-arm64-fix.tar.xz
sha256=45590c527ca96d3a9725146dee5947aeea6756aaeaf2219b22b1a6c56f023f34
dlls=(
    dxvk/aarch64-windows/{d3d8,d3d9,d3d10core,d3d11,dxgi}.dll
    vkd3d-proton/aarch64-windows/{d3d12,d3d12core}.dll
)

die() {
    printf 'install-wow-proton: %s\n' "$*" >&2
    exit 1
}

check_dlls() {
    python3 -I - "$1/files/lib/wine" "${dlls[@]}" <<'PY'
from pathlib import Path
import sys

wine = Path(sys.argv[1])
arm64_pe = b"PE\0\0" + (0xAA64).to_bytes(2, "little")
for name in sys.argv[2:]:
    path = wine / name
    try:
        with path.open("rb") as dll:
            header = dll.read(64)
            offset = int.from_bytes(header[60:64], "little")
            if len(header) == 64 and header[:2] == b"MZ" and offset >= 64:
                dll.seek(offset)
                if dll.read(6) == arm64_pe:
                    continue
    except OSError as error:
        sys.exit(f"Could not read {path}: {error.strerror}")
    sys.exit(f"Expected a pure ARM64 PE DLL: {path}")
PY
}

check_tool() {
    [[ -f $1/proton && -x $1/proton ]] && check_dlls "$1"
}

already_installed() {
    check_tool "$target" || die "Existing tool is incomplete or incompatible: $target"
    printf 'Already installed at %s\n' "$target"
}

[[ $# == 0 ]] || die "Usage: ${0##*/}"
steam=$HOME/.local/share/Steam
[[ -d $steam ]] || steam=$HOME/.steam/steam
[[ -d $steam ]] || die 'Open Steam on Armada once, then run this script again.'

common=$steam/steamapps/common
runner=$common/SteamLinuxRuntime_4-arm64/run
[[ -f $runner && -x $runner ]] || die 'Install Steam Linux Runtime 4 (ARM64) in the default Steam library.'

tools=$steam/compatibilitytools.d
target=$tools/$tool
if [[ -e $target || -L $target ]]; then
    already_installed
    exit 0
fi

experimental=$common/'Proton Experimental (ARM64)'
check_tool "$experimental" || die 'Install or update Proton Experimental (ARM64) in the default Steam library.'

mkdir -p -- "$tools"
work=$(mktemp -d -- "$tools/.wow-proton.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

printf 'Downloading %s\n' "$tool"
curl --fail --progress-bar --show-error --location --retry 3 --proto '=https' --output "$work/proton.tar.xz" "$url"
printf 'Verifying and unpacking %s\n' "$tool"
actual=$(sha256sum < "$work/proton.tar.xz")
[[ ${actual%% *} == "$sha256" ]] || die 'Proton archive SHA-256 mismatch.'
tar --extract --xz --file "$work/proton.tar.xz" --directory "$work" --no-same-owner --no-same-permissions

staged=$work/$tool
for dll in "${dlls[@]}"; do
    cp -T --remove-destination -- "$experimental/files/lib/wine/$dll" "$staged/files/lib/wine/$dll"
done
check_tool "$staged" || die 'The staged Proton tool is incomplete or incompatible.'

# Linux renameat2 publishes the directory atomically and refuses any existing destination.
if python3 -I - "$staged" "$target" <<'PY'
import ctypes
import errno
import os
import sys

source, target = sys.argv[1:]
at_fdcwd, rename_noreplace = -100, 1
libc = ctypes.CDLL(None, use_errno=True)
if libc.renameat2(at_fdcwd, os.fsencode(source), at_fdcwd, os.fsencode(target), rename_noreplace) != 0:
    error = ctypes.get_errno()
    if error == errno.EEXIST:
        sys.exit(3)
    sys.exit(f"Could not install {target}: {os.strerror(error)}")
PY
then
    printf 'Installed at %s\n' "$target"
elif [[ $? == 3 ]]; then
    already_installed
else
    exit 1
fi
