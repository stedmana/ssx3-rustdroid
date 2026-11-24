#!/bin/sh
# Put your SSX 3 (USA) disc image where the app looks for it:
# /sdcard/Android/data/io.github.stedmana.ssx3rustdroid/files/SSX 3 (USA).iso
#
#   scripts/push-iso.sh [ISO]
#
# ISO: the image on this computer (default: $SSX3_ISO). The app must be
# installed: it is started once first, so that it creates its folder itself
# (Android 15 refuses folders under Android/data that adb created).
#
# If the device already has a copy in /data/local/tmp/ssx3/ (the headless
# runner's: `SSX 3 (USA).iso` or `ssx3.iso`) and the image is the same size,
# that copy is used instead (`cp` on the device is much faster than pushing
# 3 GB again). FROM_HOST=1 always pushes.
# Env: ADB_SERIAL / ANDROID_SERIAL (device).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/common.sh"
export MSYS_NO_PATHCONV=1
[ -n "${ADB_SERIAL:-}" ] && export ANDROID_SERIAL="$ADB_SERIAL"
PKG=io.github.stedmana.ssx3rustdroid
ISO=${1:-${SSX3_ISO:-}}
NAME="SSX 3 (USA).iso"
DIR="/sdcard/Android/data/$PKG/files"

# 1. Let the app create its external files folder.
if ! adb shell "test -d '$DIR'"; then
    adb shell am start -W -n "$PKG/.LauncherActivity" >/dev/null
    i=0
    until adb shell "test -d '$DIR'"; do
        i=$((i + 1))
        [ $i -gt 20 ] && { echo "the app did not create $DIR" >&2; exit 1; }
        sleep 0.5
    done
fi

size_of() { adb shell "stat -c %s '$1' 2>/dev/null" | tr -d '\r'; }

host_size=""
if [ -n "$ISO" ] && [ -f "$ISO" ]; then
    host_size=$(wc -c <"$ISO" | tr -d ' ')
fi
have=$(size_of "$DIR/$NAME")
if [ -n "$have" ] && { [ -z "$host_size" ] || [ "$have" = "$host_size" ]; }; then
    echo "already there: $DIR/$NAME ($have bytes)"
    exit 0
fi

# 2. A copy already on the device?
if [ "${FROM_HOST:-0}" != 1 ]; then
    for src in "/data/local/tmp/ssx3/$NAME" /data/local/tmp/ssx3/ssx3.iso; do
        s=$(size_of "$src")
        if [ -n "$s" ] && { [ -z "$host_size" ] || [ "$s" = "$host_size" ]; }; then
            echo "copying $src on the device ($s bytes)..."
            adb shell "cp '$src' '$DIR/$NAME.partial' && mv '$DIR/$NAME.partial' '$DIR/$NAME'"
            echo "done: $DIR/$NAME"
            exit 0
        fi
    done
fi

# 3. Push from this computer.
if [ -z "$host_size" ]; then
    echo "usage: scripts/push-iso.sh 'path/to/SSX 3 (USA).iso' (or set SSX3_ISO)" >&2
    exit 2
fi
echo "pushing $ISO ($host_size bytes)..."
adb push "$ISO" "$DIR/$NAME.partial"
adb shell "mv '$DIR/$NAME.partial' '$DIR/$NAME'"
echo "done: $DIR/$NAME"
