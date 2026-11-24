#!/bin/sh
# Build the APK (Gradle), install it, start the game and follow its log.
#
#   scripts/install-run.sh [--no-build] [--no-play] [--no-log]
#
# The native library must be built first (scripts/build-native.sh).
# Env: ADB_SERIAL / ANDROID_SERIAL (device, e.g. emulator-5554),
#      VARIANT (debug, default, or release).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
[ -f /f/dev/env.sh ] && . /f/dev/env.sh
# Git Bash: keep device paths as they are.
export MSYS_NO_PATHCONV=1
[ -n "${ADB_SERIAL:-}" ] && export ANDROID_SERIAL="$ADB_SERIAL"
PKG=io.github.stedmana.ssx3rustdroid
VARIANT=${VARIANT:-debug}
build=1 play=1 log=1
for a in "$@"; do
    case "$a" in
    --no-build) build=0 ;;
    --no-play) play=0 ;;
    --no-log) log=0 ;;
    *)
        echo "unknown option $a" >&2
        exit 2
        ;;
    esac
done
task=$(printf '%s' "$VARIANT" | awk '{print toupper(substr($0,1,1)) substr($0,2)}')
cd "$ROOT/android"
if [ $build = 1 ]; then
    ./gradlew --quiet "install$task"
else
    adb install -r "app/build/outputs/apk/$VARIANT/app-$VARIANT.apk"
fi
if [ $play = 1 ]; then
    # End a running game first (a new library needs a new process).
    adb shell am force-stop "$PKG"
    adb logcat -c
    adb shell am start -n "$PKG/.LauncherActivity" --ez play true
fi
if [ $log = 1 ]; then
    # The app's tags: ssx3 (front end), RustStdoutStderr (the engine's
    # eprintln!), ssx3-panic, wgpu, crashes.
    exec adb logcat -v time \
        'ssx3:V' 'ssx3-panic:V' 'RustStdoutStderr:V' 'wgpu_hal:V' 'wgpu_core:V' \
        'AndroidRuntime:E' 'DEBUG:V' 'libc:V' 'ActivityManager:I' '*:S'
fi
