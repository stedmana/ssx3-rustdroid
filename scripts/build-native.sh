#!/bin/sh
# Build the app's native library (crates/ssx3-rustdroid) into the Gradle
# project's jniLibs (android/app/src/main/jniLibs/<abi>/libssx3_rustdroid.so,
# gitignored).
#
#   scripts/build-native.sh [ABI...] [-- extra cargo args...]
#
# ABI: x86_64 (the emulator) and/or arm64-v8a (phones); default both.
# Per-machine settings: scripts/common.sh.
# Env: CARGO_TARGET_DIR (default target/), JOBS (default: cargo's),
#      PROFILE (default game), API (minimum Android API, default 29),
#      NO_ADRENOTOOLS=1 (skip libadrenotools: no custom GPU drivers).
#
# For arm64-v8a it also builds libadrenotools (scripts/build-adrenotools.sh),
# which loads a custom Vulkan driver (Mesa Turnip) when one is chosen.
#
# The library keeps its symbol table (no debug info in the `game` profile).
# Debug APKs keep it too (android/app/build.gradle.kts), so panics log
# readable backtraces; release APKs are stripped (scripts/build-apk.sh keeps
# the unstripped copy in dist/). ndk-stack can use the file for tombstones:
#   adb logcat | ndk-stack -sym android/app/src/main/jniLibs/x86_64
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/common.sh"
# Our engine patches (patches/README.md) go in first.
"$ROOT/scripts/apply-patches.sh"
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
    build --profile "$PROFILE" -p ssx3-rustdroid ${JOBS:+-j "$JOBS"} "$@"
echo "built$ABIS in $(($(date +%s) - start))s" >&2
ls -l android/app/src/main/jniLibs/*/libssx3_rustdroid.so >&2
case "$ABIS" in
*arm64-v8a*)
    if [ "${NO_ADRENOTOOLS:-0}" != 1 ]; then
        "$ROOT/scripts/build-adrenotools.sh" ||
            echo "warning: libadrenotools did not build: custom GPU drivers will fall back to the system driver" >&2
    fi
    ;;
esac
