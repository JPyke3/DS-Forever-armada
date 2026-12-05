#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 1 ]]; then
    printf 'Usage: %s OUTPUT.tar.gz\n' "$0" >&2
    exit 2
fi
output=$(realpath -m -- "$1")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd -- "$work"
fetch() {
    curl --fail --silent --show-error --location --retry 3 --proto '=https' --output "$1" "$2"
    printf '%s  %s\n' "$3" "$1" | sha256sum -c -
}
fetch type2-runtime-dd6cebe.tar.gz \
    'https://codeload.github.com/AppImage/type2-runtime/tar.gz/dd6cebedcbddde9c82f89b011e8e1d40b6e43868' \
    f5fec23be76e50e2445ed2d018bac49b367490fc483c62c4637e99ec705d27ba
fetch fuse-3.15.0.tar.xz \
    'https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz' \
    70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0
fetch squashfuse-0.5.2.tar.gz \
    'https://codeload.github.com/vasi/squashfuse/tar.gz/0.5.2' \
    db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3
printf '%s\n' 'Extract type2-runtime-dd6cebe.tar.gz and follow its BUILD.md. Its dependency script uses the included fuse and squashfuse versions, and applies its libfuse patch before linking.' > README.txt
mkdir -p -- "$(dirname -- "$output")"
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -czf "$output" .
