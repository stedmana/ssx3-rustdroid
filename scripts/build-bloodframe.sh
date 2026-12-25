#!/usr/bin/env bash
# Build libbloodframe.so (frame generation: MAKO-FG, docs/m10-frame-generation.md)
# for arm64-v8a into the Gradle project's jniLibs, with the C++ runtime it needs
# (libc++_shared.so). Linux only (WSL works): Bloodframe's build needs a Linux
# NDK, cmake, ninja and a host glslangValidator.
#
#   scripts/build-bloodframe.sh [--ndk PATH] [--work DIR]
#
# Bloodframe (MIT, https://github.com/ducvd89/bloodframe) is fetched at a
# pinned commit into --work (default ~/.ssx3-rustdroid/bloodframe) and its
# header must match third_party/bloodframe/bb_lsfg.h: bumping the pin means
# copying the new header over that one and reviewing framegen.rs.
# The MAKO-FG model files are not part of this: the app downloads them.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
COMMIT=f4ac713aef58d9403a136e179b3b0d163d85eb66
REPO=https://github.com/ducvd89/bloodframe.git
ndk=${ANDROID_NDK_HOME:-}
work=${SSX3_RUSTDROID_HOME:-$HOME/.ssx3-rustdroid}/bloodframe
while (($#)); do
    case $1 in
        --ndk) ndk=$2; shift 2 ;;
        --work) work=$2; shift 2 ;;
        *) echo "usage: $0 [--ndk PATH] [--work DIR]" >&2; exit 2 ;;
    esac
done
[[ -f $ndk/build/cmake/android.toolchain.cmake ]] ||
    { echo "no Linux NDK at '$ndk': pass --ndk or set ANDROID_NDK_HOME" >&2; exit 1; }
for t in git cmake ninja glslangValidator; do
    command -v "$t" >/dev/null || { echo "missing tool: $t" >&2; exit 1; }
done
mkdir -p "$work"
src=$work/src
[[ -d $src/.git ]] || git clone -q "$REPO" "$src"
git -C "$src" cat-file -e "$COMMIT^{commit}" 2>/dev/null || git -C "$src" fetch -q origin
git -C "$src" -c advice.detachedHead=false checkout -q "$COMMIT"
cmp -s "$src/android/bb_lsfg.h" "$ROOT/third_party/bloodframe/bb_lsfg.h" ||
    { echo "third_party/bloodframe/bb_lsfg.h differs from the header of $COMMIT" >&2; exit 1; }
"$src/build-android.sh" --ndk "$ndk" --api 30 --out "$work/out" --build-dir "$work/build" --jobs "$(nproc)"
dest=$ROOT/android/app/src/main/jniLibs/arm64-v8a
mkdir -p "$dest"
cp "$work/out/lib/libbloodframe.so" "$dest/"
strip=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip
cp "$ndk/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$dest/"
"$strip" --strip-unneeded "$dest/libc++_shared.so"
cp "$work"/out/licenses/* "$ROOT/third_party/bloodframe/" 2>/dev/null || true
ls -l "$dest/libbloodframe.so" "$dest/libc++_shared.so"
