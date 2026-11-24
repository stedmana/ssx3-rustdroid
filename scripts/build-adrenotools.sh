#!/bin/sh
# Build libadrenotools (third_party/libadrenotools, a git submodule: BSD-2,
# https://github.com/bylaws/libadrenotools) for arm64-v8a into the Gradle
# project's jniLibs, next to libssx3_rustdroid.so (gitignored):
#
#   libadrenotools.so      adrenotools_open_libvulkan (loaded by the game only
#                          when a custom Vulkan driver is chosen: vkdriver.rs)
#   libhook_impl.so        the hooks the private copy of the Vulkan loader is
#   libmain_hook.so        linked against; they load the custom driver in
#   libfile_redirect_hook.so  place of the system one
#
#   scripts/build-adrenotools.sh
#
# Needs CMake 3.14+ and Ninja: the Android SDK's (`sdkmanager "cmake;3.31.6"`,
# found under $ANDROID_HOME/cmake) or any on PATH, and the NDK
# (ANDROID_NDK_HOME, or the version build.gradle.kts names under
# $ANDROID_HOME/ndk). Per-machine settings: scripts/common.sh.
# Env: ADRENOTOOLS_BUILD (build folder, default $CARGO_TARGET_DIR/adrenotools).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/common.sh"
SRC="$ROOT/third_party/libadrenotools"
if [ ! -f "$SRC/CMakeLists.txt" ] || [ ! -f "$SRC/lib/linkernsbypass/CMakeLists.txt" ]; then
    git -C "$ROOT" submodule update --init --recursive third_party/libadrenotools
fi
upath() { if command -v cygpath >/dev/null 2>&1; then cygpath -u "$1"; else printf '%s\n' "$1"; fi; }
mpath() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }

SDK=$(upath "${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}")
NDK=${ANDROID_NDK_HOME:-}
if [ -z "$NDK" ]; then
    ver=$(sed -n 's/.*ndkVersion *= *"\([^"]*\)".*/\1/p' "$ROOT/android/app/build.gradle.kts")
    NDK="$SDK/ndk/$ver"
fi
NDK=$(upath "$NDK")
[ -f "$NDK/build/cmake/android.toolchain.cmake" ] || {
    echo "no NDK at $NDK (set ANDROID_NDK_HOME)" >&2
    exit 1
}
# CMake and Ninja: PATH first, else the newest under the SDK.
CMAKE=$(command -v cmake || true)
NINJA=$(command -v ninja || true)
if [ -z "$CMAKE" ] || [ -z "$NINJA" ]; then
    d=$(ls -d "$SDK"/cmake/*/bin 2>/dev/null | sort -V | tail -1)
    [ -n "$d" ] || {
        echo "no cmake/ninja on PATH or in $SDK/cmake (sdkmanager \"cmake;3.31.6\")" >&2
        exit 1
    }
    [ -n "$CMAKE" ] || CMAKE="$d/cmake"
    [ -n "$NINJA" ] || NINJA="$d/ninja"
fi
BUILD=$(upath "${ADRENOTOOLS_BUILD:-$CARGO_TARGET_DIR/adrenotools}")
OUT="$ROOT/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$BUILD" "$OUT"
"$CMAKE" -S "$(mpath "$SRC")" -B "$(mpath "$BUILD")" -G Ninja \
    -DCMAKE_MAKE_PROGRAM="$(mpath "$NINJA")" \
    -DCMAKE_TOOLCHAIN_FILE="$(mpath "$NDK/build/cmake/android.toolchain.cmake")" \
    -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=29 \
    -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON >/dev/null
"$CMAKE" --build "$(mpath "$BUILD")" --target adrenotools hook_impl main_hook file_redirect_hook
for lib in libadrenotools.so src/hook/libhook_impl.so src/hook/libmain_hook.so src/hook/libfile_redirect_hook.so; do
    cp "$BUILD/$lib" "$OUT/"
done
ls -l "$OUT"/libadrenotools.so "$OUT"/lib*hook*.so >&2
