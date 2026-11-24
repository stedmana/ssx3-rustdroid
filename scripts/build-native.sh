#!/bin/sh
# Build the app's native library (crates/ssx3-rustdroid) into the Gradle
# project's jniLibs (android/app/src/main/jniLibs/<abi>/libssx3_rustdroid.so,
# gitignored).
#
#   scripts/build-native.sh [ABI...] [-- extra cargo args...]
#
# ABI: x86_64 (the emulator) and/or arm64-v8a (phones); default both.
# Env: CARGO_TARGET_DIR (default F:\dev\build\android), JOBS (default 24),
#      PROFILE (default game), API (minimum Android API, default 29).
#
# The library keeps its symbol table (no debug info in the `game` profile),
# and the APK keeps it too (android/app/build.gradle.kts), so panics log
# readable backtraces; ndk-stack can use the same file for tombstones:
#   adb logcat | ndk-stack -sym android/app/src/main/jniLibs/x86_64
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
[ -f /f/dev/env.sh ] && . /f/dev/env.sh
# Our engine patches (patches/README.md) go in first.
"$ROOT/scripts/apply-patches.sh"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-F:\dev\build\android}"
JOBS=${JOBS:-24}
PROFILE=${PROFILE:-game}
API=${API:-29}
ABIS=""
while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    ABIS="$ABIS $1"
    shift
done
[ $# -gt 0 ] && shift
[ -n "$ABIS" ] || ABIS="x86_64 arm64-v8a"
targets=""
for abi in $ABIS; do
    case "$abi" in
    arm64-v8a | x86_64) targets="$targets -t $abi" ;;
    *)
        echo "unknown ABI $abi (arm64-v8a, x86_64)" >&2
        exit 2
        ;;
    esac
done
cd "$ROOT"
start=$(date +%s)
# shellcheck disable=SC2086
cargo ndk $targets -P "$API" -o android/app/src/main/jniLibs \
    build --profile "$PROFILE" -p ssx3-rustdroid -j "$JOBS" "$@"
echo "built$ABIS in $(($(date +%s) - start))s" >&2
ls -l android/app/src/main/jniLibs/*/libssx3_rustdroid.so >&2
