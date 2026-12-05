#!/usr/bin/env bash
set -euo pipefail
if [[ $# != 2 ]]; then
    printf 'Usage: %s ANDROID_CAPTURE_DIR ARMADA_CAPTURE_DIR\n' "$0" >&2
    exit 2
fi
command -v magick >/dev/null || { printf 'ImageMagick 7 is required.\n' >&2; exit 2; }

status=0
for screen in top bottom; do
    reference="$1/$screen.png"
    candidate="$2/$screen.png"
    expected=1920x1080
    if [[ $screen == bottom ]]; then expected=1240x1080; fi
    for shot in "$reference" "$candidate"; do
        [[ -f $shot ]] || { printf 'Missing %s\n' "$shot" >&2; exit 2; }
        actual=$(magick identify -format '%wx%h' -- "$shot")
        [[ $actual == "$expected" ]] || { printf '%s is %s, expected %s\n' "$shot" "$actual" "$expected" >&2; exit 2; }
    done
    result=0
    error=$(magick compare -metric AE -- "$reference" "$candidate" null: 2>&1) || result=$?
    if (( result > 1 )); then printf '%s\n' "$error" >&2; exit "$result"; fi
    pixels=${error%% *}
    printf '%s: %s differing pixels\n' "$screen" "$pixels"
    if [[ $pixels != 0 ]]; then status=1; fi
done
exit "$status"
