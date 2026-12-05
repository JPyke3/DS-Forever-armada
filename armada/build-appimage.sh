#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

runtime_sha256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
license_sha256=aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1
notice=AppImage-runtime-LICENSE

usage() {
    printf 'Usage: %s APPDIR OUTPUT.AppImage RUNTIME_AARCH64\n' "${0##*/}"
    cat <<'EOF'

Build offline on Linux with Bash, GNU coreutils and squashfs-tools 4.6+.
APPDIR must contain executable AppRun, one root .desktop file and a root icon
(.png, .svg, .xpm or .DirIcon). The AppDir is not changed. Supply an existing
output directory outside APPDIR. A successful build replaces OUTPUT.AppImage.

Use the official AppImage/type2-runtime release 20251108 asset and its license:
  https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-aarch64
  https://raw.githubusercontent.com/AppImage/type2-runtime/dd6cebedcbddde9c82f89b011e8e1d40b6e43868/LICENSE
Store the license alongside the runtime as RUNTIME_AARCH64.LICENSE. Both
files must match the pinned SHA-256 hashes. AppImage-runtime-LICENSE in the
image includes the upstream MIT license and links to the statically linked
libraries' terms. Check those terms before redistributing the AppImage.

Set SOURCE_DATE_EPOCH to override the default timestamp of 0. Use the same
squashfs-tools build for byte-identical output. The static AArch64 runtime
needs no host libfuse. On a system without usable FUSE, run the resulting
AppImage with APPIMAGE_EXTRACT_AND_RUN=1 and a writable, executable TMPDIR.
EOF
}

die() {
    printf 'build-appimage: %s\n' "$*" >&2
    exit 1
}

check_sha256() {
    local actual
    actual=$(sha256sum < "$1")
    [[ ${actual%% *} == "$2" ]] || die "$3 SHA-256 mismatch (expected $2)"
}

if [[ $# == 1 && $1 == --help ]]; then
    usage
    exit 0
fi
if [[ $# != 3 ]]; then
    usage >&2
    exit 2
fi

command -v mksquashfs >/dev/null || die 'mksquashfs is required (squashfs-tools 4.6+)'
appdir=$(realpath -e -- "$1") || die "AppDir not found: $1"
[[ -d $appdir ]] || die "not a directory: $appdir"
[[ -f $appdir/AppRun && -x $appdir/AppRun ]] || die 'AppDir needs an executable AppRun'
shopt -s nullglob
desktops=("$appdir"/*.desktop)
[[ ${#desktops[@]} == 1 && -f ${desktops[0]} ]] || die 'AppDir needs exactly one root .desktop file'
for icon in "$appdir"/*.{png,svg,xpm} "$appdir"/.DirIcon; do
    [[ ! -f $icon ]] || break
done
[[ -f ${icon:-} ]] || die 'AppDir needs a root icon (.png, .svg, .xpm or .DirIcon)'
[[ ! -e $appdir/$notice && ! -L $appdir/$notice ]] || die "AppDir already contains reserved $notice"

[[ $2 == *.AppImage ]] || die 'output filename must end in .AppImage'
output_dir=$(realpath -e -- "$(dirname -- "$2")") || die 'output directory must already exist'
[[ -d $output_dir ]] || die "not an output directory: $output_dir"
[[ $output_dir/ != "${appdir%/}/"* ]] || die 'output must be outside AppDir'
output=${output_dir%/}/${2##*/}
[[ ! -L $output && ( ! -e $output || -f $output ) ]] || die "output is not a regular file: $output"

runtime=$3
[[ -f $runtime && -r $runtime ]] || die "cannot read runtime: $runtime"
[[ -f $runtime.LICENSE && -r $runtime.LICENSE ]] || die "cannot read runtime license: $runtime.LICENSE"
[[ ! $output -ef $runtime && ! $output -ef $runtime.LICENSE ]] || die 'output must not replace a runtime input'
epoch=${SOURCE_DATE_EPOCH-0}
[[ $epoch =~ ^[0-9]{1,10}$ ]] && (( 10#$epoch <= 4294967295 )) || die 'SOURCE_DATE_EPOCH must be an unsigned 32-bit Unix timestamp'

work=$(mktemp -d -- "$output_dir/.appimage.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cp -- "$runtime" "$work/runtime"
cp -- "$runtime.LICENSE" "$work/$notice"
check_sha256 "$work/runtime" "$runtime_sha256" 'AArch64 runtime'
check_sha256 "$work/$notice" "$license_sha256" 'runtime license'
chmod 0644 -- "$work/$notice"
offset=$(stat -c %s -- "$work/runtime")

# Multiple sources land at the SquashFS root. Include dotfiles such as .DirIcon.
shopt -s dotglob
unset SOURCE_DATE_EPOCH
mksquashfs "$appdir"/* "$work/$notice" "$work/image" \
    -offset "$offset" -noappend -exit-on-error -comp gzip -processors 2 \
    -root-mode 0755 -all-root -no-xattrs -mkfs-time "$epoch" -all-time "$epoch" -no-progress -quiet
dd if="$work/runtime" of="$work/image" bs=1M conv=notrunc status=none
chmod 0755 -- "$work/image"
mv -fT -- "$work/image" "$output"
printf '%s\n' "$output"
