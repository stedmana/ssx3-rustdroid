#!/bin/sh
# Build ssx3-headless-android (crates/ssx3-headless-android).
#
#   scripts/build-headless.sh [ABI] [extra cargo args...]
#
# ABI: arm64-v8a (default), x86_64 (the emulator), or host (this machine's
# own target, to check the runner against the desktop ssx3-headless).
# Env: CARGO_TARGET_DIR (default F:\dev\build\android), JOBS (default 24),
#      PROFILE (default game), API (minimum Android API, default 29).
# Prints the path of the built binary on the last line.
set -eu
ABI=${1:-arm64-v8a}
[ $# -gt 0 ] && shift
ROOT=$(cd "$(dirname "$0")/.." && pwd)
[ -f /f/dev/env.sh ] && . /f/dev/env.sh
# Our engine patches (patches/README.md) go in first.
"$ROOT/scripts/apply-patches.sh"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-F:\dev\build\android}"
JOBS=${JOBS:-24}
PROFILE=${PROFILE:-game}
API=${API:-29}
cd "$ROOT"
start=$(date +%s)
case "$ABI" in
host)
    cargo build --profile "$PROFILE" -p ssx3-headless-android -j "$JOBS" "$@"
    triple=""
    ;;
arm64-v8a | x86_64 | armeabi-v7a | x86)
    cargo ndk -t "$ABI" -P "$API" build --profile "$PROFILE" -p ssx3-headless-android -j "$JOBS" "$@"
    case "$ABI" in
    arm64-v8a) triple=aarch64-linux-android ;;
    x86_64) triple=x86_64-linux-android ;;
    armeabi-v7a) triple=armv7-linux-androideabi ;;
    x86) triple=i686-linux-android ;;
    esac
    ;;
*)
    echo "unknown ABI $ABI (arm64-v8a, x86_64, host)" >&2
    exit 2
    ;;
esac
echo "built in $(($(date +%s) - start))s" >&2
dir=$(cygpath -u "$CARGO_TARGET_DIR" 2>/dev/null || echo "$CARGO_TARGET_DIR")
if [ -n "$triple" ]; then
    echo "$dir/$triple/$PROFILE/ssx3-headless-android"
elif [ -f "$dir/$PROFILE/ssx3-headless-android.exe" ]; then
    echo "$dir/$PROFILE/ssx3-headless-android.exe"
else
    echo "$dir/$PROFILE/ssx3-headless-android"
fi
