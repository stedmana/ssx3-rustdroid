#!/bin/sh
# Build SSX 3 Rustdroid for your own device, from your own SSX 3 (USA) disc.
#
#   scripts/build-apk.sh --iso "path/to/SSX 3 (USA).iso" [options]
#
# One command from a fresh clone to a signed release APK:
#   1. checks the tools (Rust + Android targets, cargo-ndk, JDK, Android SDK
#      and NDK, Python) and says how to get what is missing;
#   2. fetches the ssx3 submodule (ssx3-decomp) if it is not there;
#   3. translates the game from your disc into ssx3/generated/
#      (ssx3/tools/setup.py; skipped when it is already done for this
#      ssx3-decomp commit);
#   4. applies patches/ to the submodule (scripts/apply-patches.sh);
#   5. builds the native library (scripts/build-native.sh);
#   6. builds the release APK, signed with your personal key (made on the
#      first run in ~/.ssx3-rustdroid/; back it up), and checks it: 16 KB
#      page alignment of the native library and of the APK, the signature;
#   7. optionally installs it (--install) and copies the disc image to the
#      device (--push-iso).
#
# The APK lands in dist/ (gitignored). It contains code translated from the
# game: it is for your own devices only. Never share it.
#
# Options:
#   --iso PATH          the disc image (default: $SSX3_ISO). Needed for step 3
#                       and --push-iso only.
#   --abi ABI           arm64-v8a (default; phones and handhelds) and/or
#                       x86_64 (the Android emulator). Repeatable.
#   --install           install the APK with adb.
#   --serial S          the adb device (default: $ANDROID_SERIAL, or the only one).
#   --push-iso          copy the disc image into the app's folder on the device
#                       (instead of picking it in the app; needs --install or an
#                       installed app).
#   --debug             a debug build instead (debug key, keeps symbols).
#   --setup             run ssx3/tools/setup.py even if generated/ looks current.
#   --skip-setup        never run it.
#   --update-submodule  move ssx3/ to the commit this checkout records (takes
#                       the patches out first, puts them back after).
#   --check             only check the tools, then stop.
# Env: per-machine settings in ~/.ssx3-rustdroid/env.sh (scripts/common.sh);
#      CARGO_TARGET_DIR (default target/, about 15 GB per ABI), JOBS.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/common.sh"
KEYDIR=$SSX3_RUSTDROID_HOME

say() { printf '\n==> %s\n' "$*" >&2; }
note() { printf '    %s\n' "$*" >&2; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() {
    printf 'error: %s\n' "$1" >&2
    shift
    for l in "$@"; do printf '       %s\n' "$l" >&2; done
    exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }
# Paths: POSIX form for the shell, native form for Java/Python/adb on Windows.
upath() { if have cygpath; then cygpath -u "$1"; else printf '%s\n' "$1"; fi; }
npath() { if have cygpath; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }

usage() {
    sed -n '2,/^set -eu/p' "$0" | sed '$d; s/^# \{0,1\}//'
    exit "${1:-0}"
}

ISO=${SSX3_ISO:-}
ABIS=""
INSTALL=0 PUSH_ISO=0 SERIAL=${ANDROID_SERIAL:-} VARIANT=release
SETUP=auto UPDATE_SUB=0 CHECK_ONLY=0
while [ $# -gt 0 ]; do
    case "$1" in
    --iso) [ $# -ge 2 ] || usage 2; ISO=$2; shift ;;
    --iso=*) ISO=${1#--iso=} ;;
    --abi) [ $# -ge 2 ] || usage 2; ABIS="$ABIS $2"; shift ;;
    --abi=*) ABIS="$ABIS ${1#--abi=}" ;;
    --install) INSTALL=1 ;;
    --serial) [ $# -ge 2 ] || usage 2; SERIAL=$2; shift ;;
    --serial=*) SERIAL=${1#--serial=} ;;
    --push-iso) PUSH_ISO=1 ;;
    --debug) VARIANT=debug ;;
    --setup) SETUP=force ;;
    --skip-setup) SETUP=skip ;;
    --update-submodule) UPDATE_SUB=1 ;;
    --check) CHECK_ONLY=1 ;;
    -h | --help) usage 0 ;;
    *) echo "unknown option: $1 (--help lists them)" >&2; exit 2 ;;
    esac
    shift
done
ABIS=$(echo ${ABIS:-arm64-v8a})
for abi in $ABIS; do
    case "$abi" in
    arm64-v8a | x86_64) ;;
    *) die "unknown ABI $abi" "Supported: arm64-v8a (devices), x86_64 (the emulator)." ;;
    esac
done
[ -n "$ISO" ] && ISO=$(upath "$ISO")

case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*) OS=windows EXE=.exe ;;
Darwin) OS=macos EXE= ;;
*) OS=linux EXE= ;;
esac

# --- 1. Tools ----------------------------------------------------------------
say "Checking the tools"
missing=0
need() { # need CONDITION-RESULT "what" "how to get it"...
    if [ "$1" = ok ]; then
        note "ok       $2"
    else
        missing=1
        printf '    MISSING  %s\n' "$2" >&2
        shift 2
        for l in "$@"; do printf '             %s\n' "$l" >&2; done
    fi
}

have git && need ok "git" || need no "git" "Install git (https://git-scm.com)."

PY=""
for p in python3 python; do
    if have "$p" && "$p" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then
        PY=$p
        break
    fi
done
if [ -n "$PY" ]; then need ok "Python ($("$PY" --version 2>&1))"; else
    need no "Python 3.8+" "https://www.python.org/downloads/ (Windows: tick 'Add to PATH'), or your package manager."
fi

if have cargo && have rustup; then
    need ok "Rust ($(rustc --version 2>/dev/null))"
    installed=$(rustup target list --installed 2>/dev/null)
    for abi in $ABIS; do
        case "$abi" in arm64-v8a) t=aarch64-linux-android ;; x86_64) t=x86_64-linux-android ;; esac
        if printf '%s\n' "$installed" | grep -qx "$t"; then need ok "Rust target $t"; else
            need no "Rust target $t" "rustup target add $t"
        fi
    done
    if cargo ndk --version >/dev/null 2>&1; then need ok "$(cargo ndk --version 2>/dev/null | head -n 1)"; else
        need no "cargo-ndk" "cargo install cargo-ndk"
    fi
else
    need no "Rust (rustup, cargo)" "https://rustup.rs, then open a new terminal."
fi

# JDK 17+ (Gradle and the Android build), with keytool.
JAVA=""
if [ -n "${JAVA_HOME:-}" ] && [ -x "$(upath "$JAVA_HOME")/bin/java$EXE" ]; then
    JAVA=$(upath "$JAVA_HOME")/bin/java$EXE
elif have java; then
    JAVA=$(command -v java)
fi
jmajor=0
if [ -n "$JAVA" ]; then
    jver=$("$JAVA" -version 2>&1 | sed -n 's/.*version "\([^"]*\)".*/\1/p' | head -n 1)
    jmajor=${jver%%.*}
    case "$jmajor" in '' | *[!0-9]*) jmajor=0 ;; esac
fi
if [ "$jmajor" -ge 17 ]; then
    need ok "JDK $jver ($JAVA)"
    KEYTOOL=$(dirname "$JAVA")/keytool$EXE
    # Gradle wants JAVA_HOME (or java on PATH): keep the one found.
    JAVA_HOME=$(npath "$(dirname "$(dirname "$JAVA")")")
    export JAVA_HOME
else
    need no "JDK 17 or newer${jver:+ (found $jver)}" \
        "Android Studio's bundled JDK works (JAVA_HOME=<Studio>/jbr), or https://adoptium.net (21 LTS)."
fi

# Android SDK and the NDK version the Gradle build names.
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [ -z "$SDK" ]; then
    case "$OS" in
    windows) SDK=${LOCALAPPDATA:-}/Android/Sdk ;;
    macos) SDK=$HOME/Library/Android/sdk ;;
    linux) SDK=$HOME/Android/Sdk ;;
    esac
fi
SDK=$(upath "$SDK")
NDK_VERSION=$(sed -n 's/^ *ndkVersion *= *"\([^"]*\)".*/\1/p' "$ROOT/android/app/build.gradle.kts")
COMPILE_SDK=$(sed -n 's/^ *compileSdk *= *\([0-9]*\).*/\1/p' "$ROOT/android/app/build.gradle.kts")
BUILD_TOOLS=$(sed -n 's/^ *buildToolsVersion *= *"\([^"]*\)".*/\1/p' "$ROOT/android/app/build.gradle.kts")
sdkmanager_hint="sdkmanager \"platforms;android-$COMPILE_SDK\" \"build-tools;$BUILD_TOOLS\" \"ndk;$NDK_VERSION\" \"platform-tools\""
if [ -d "$SDK/platforms" ] || [ -d "$SDK/build-tools" ]; then
    need ok "Android SDK ($SDK)"
    ANDROID_HOME=$(npath "$SDK")
    export ANDROID_HOME
    [ -d "$SDK/platforms/android-$COMPILE_SDK" ] && need ok "SDK platform android-$COMPILE_SDK" ||
        need no "SDK platform android-$COMPILE_SDK" "$sdkmanager_hint" "(or Android Studio > SDK Manager)"
    [ -d "$SDK/build-tools/$BUILD_TOOLS" ] && need ok "SDK build-tools $BUILD_TOOLS" ||
        need no "SDK build-tools $BUILD_TOOLS" "$sdkmanager_hint"
else
    need no "Android SDK (looked in ${SDK:-nowhere})" \
        "Install Android Studio (or the command-line tools) and set ANDROID_HOME to the SDK," \
        "then: $sdkmanager_hint"
fi
NDK=""
for d in "${ANDROID_NDK_HOME:+$(upath "$ANDROID_NDK_HOME")}" "$SDK/ndk/$NDK_VERSION"; do
    [ -n "$d" ] && [ -f "$d/source.properties" ] || continue
    if grep -q "Pkg.Revision *= *$NDK_VERSION" "$d/source.properties"; then NDK=$d; break; fi
done
if [ -n "$NDK" ]; then
    need ok "NDK $NDK_VERSION"
    ANDROID_NDK_HOME=$(npath "$NDK")
    export ANDROID_NDK_HOME
    READELF=$(ls "$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-readelf$EXE 2>/dev/null | head -n 1)
else
    need no "NDK $NDK_VERSION" "$sdkmanager_hint"
fi
# CMake + Ninja for libadrenotools (custom GPU drivers; scripts/build-adrenotools.sh).
if command -v cmake >/dev/null 2>&1 && command -v ninja >/dev/null 2>&1 ||
    ls -d "$SDK"/cmake/*/bin >/dev/null 2>&1; then
    need ok "CMake and Ninja"
else
    need no "CMake and Ninja (for libadrenotools)" "sdkmanager \"cmake;3.31.6\""
fi

if [ $missing = 1 ]; then
    die "some tools are missing (above)." \
        "scripts/setup-tools.sh installs most of them for you (it asks first)." \
        "Or install them yourself, open a new terminal, and run this again." \
        "Per-machine paths can go in $KEYDIR/env.sh (see scripts/common.sh)."
fi
[ $CHECK_ONLY = 1 ] && { say "All tools found."; exit 0; }

ADB=$SDK/platform-tools/adb$EXE
[ -x "$ADB" ] || ADB=$(command -v adb 2>/dev/null || true)
adb_() {
    [ -n "$ADB" ] || die "adb not found" "sdkmanager platform-tools"
    if [ -n "$SERIAL" ]; then MSYS_NO_PATHCONV=1 "$ADB" -s "$SERIAL" "$@"; else MSYS_NO_PATHCONV=1 "$ADB" "$@"; fi
}

# --- 2. The submodule --------------------------------------------------------
say "ssx3-decomp (ssx3/)"
if [ ! -f "$ROOT/ssx3/Cargo.toml" ]; then
    note "fetching the submodule..."
    git -C "$ROOT" submodule update --init ssx3
fi
want=$(git -C "$ROOT" ls-tree HEAD ssx3 | awk '{ print $3 }')
have_commit=$(git -C "$ROOT/ssx3" rev-parse HEAD)
if [ -n "$want" ] && [ "$want" != "$have_commit" ]; then
    if [ $UPDATE_SUB = 1 ]; then
        note "moving ssx3/ from $have_commit to $want"
        "$ROOT/scripts/apply-patches.sh" --revert
        git -C "$ROOT" submodule update --init ssx3
        have_commit=$want
    else
        warn "ssx3/ is at $have_commit but this checkout expects $want."
        note "Run again with --update-submodule to move it (then the game is translated again)."
    fi
fi
note "at $have_commit"

# --- 3. Translate the game from the disc --------------------------------------
# State of ssx3/generated: ready (from a disc), or missing / stubs / skeleton
# (no game code: the CI shapes) / partial.
gen_state=$(cd "$ROOT/ssx3" && "$PY" -c '
import os
lib = "generated/ee/game/src/lib.rs"
vu = "generated/vu/mod.rs"
if not os.path.isfile(lib):
    print("missing")
else:
    s = open(lib, encoding="utf-8", errors="replace").read()
    if "Skeleton of the generated EE code" in s:
        print("skeleton")
    elif "FnEntry; 0]" in s:
        print("stubs")
    elif not os.path.isfile(vu) or open(vu, encoding="utf-8", errors="replace").read().startswith("//! Placeholder"):
        print("partial")
    else:
        print("ready")
' | tr -d '\r')
STAMP=$ROOT/.ssx3-setup-commit
stamp=$(cat "$STAMP" 2>/dev/null || true)
run_setup=0
case "$SETUP" in
force) run_setup=1 ;;
skip) [ "$gen_state" = ready ] || warn "ssx3/generated is '$gen_state', not a translated game: the build will fail." ;;
auto)
    if [ "$gen_state" != ready ]; then
        run_setup=1
    elif [ -z "$stamp" ]; then
        # Translated before this script tracked it: trust it, once.
        note "generated/ is there (made before this script recorded its commit); keeping it."
        note "Use --setup to translate the game again."
        echo "$have_commit" >"$STAMP"
    elif [ "$stamp" != "$have_commit" ]; then
        note "generated/ was made for ssx3-decomp $stamp; the submodule is now at $have_commit."
        run_setup=1
    fi
    ;;
esac
if [ $run_setup = 1 ]; then
    say "Translating the game from your disc (ssx3/tools/setup.py, a few minutes)"
    [ -n "$ISO" ] || die "no disc image: pass --iso PATH (or set SSX3_ISO)." \
        "It must be SSX 3 (USA), SLUS-20772, from a disc you own."
    [ -f "$ISO" ] || die "disc image not found: $ISO"
    (cd "$ROOT/ssx3" && "$PY" tools/setup.py --iso "$(npath "$ISO")")
    echo "$have_commit" >"$STAMP"
else
    note "generated/ is current ($gen_state, ssx3-decomp $have_commit)"
fi

# --- 4 and 5. Patches and the native library -----------------------------------
say "Building the native library ($ABIS) into $CARGO_TARGET_DIR"
note "The first build compiles about 55 MB of generated Rust: 5-20 minutes."
# shellcheck disable=SC2086
"$ROOT/scripts/build-native.sh" $ABIS

# --- 6. The APK ---------------------------------------------------------------
PROPS=$KEYDIR/signing.properties
KEYSTORE=$KEYDIR/release.keystore
if [ $VARIANT = release ] && [ ! -f "$PROPS" ]; then
    [ -f "$KEYSTORE" ] && die "$KEYSTORE exists but $PROPS does not." \
        "Restore signing.properties from your backup (it holds the key's password)."
    say "Creating your personal signing key in $KEYDIR"
    mkdir -p "$KEYDIR"
    chmod 700 "$KEYDIR" 2>/dev/null || true
    pass=$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 32)
    [ ${#pass} -eq 32 ] || die "could not make a random password"
    SSX3_KS_PASS=$pass "$KEYTOOL" -genkeypair -keystore "$(npath "$KEYSTORE")" -storetype PKCS12 \
        -alias ssx3-rustdroid -keyalg RSA -keysize 4096 -validity 36500 \
        -dname "CN=SSX 3 Rustdroid personal build" \
        -storepass:env SSX3_KS_PASS -keypass:env SSX3_KS_PASS >/dev/null 2>&1 ||
        die "keytool could not create $KEYSTORE"
    umask 077
    {
        echo "# The key that signs your SSX 3 Rustdroid builds (scripts/build-apk.sh)."
        echo "# Back up this folder. Keep it private."
        echo "storeFile=release.keystore"
        echo "storePassword=$pass"
        echo "keyAlias=ssx3-rustdroid"
        echo "keyPassword=$pass"
    } >"$PROPS"
    chmod 600 "$PROPS" "$KEYSTORE" 2>/dev/null || true
    cat >&2 <<EOF

    *************************************************************************
    A new signing key: $KEYSTORE
    (password in $PROPS).

    BACK UP THAT FOLDER NOW ($KEYDIR).
    Android only installs an update signed with the same key. Without it,
    the next build cannot replace the installed app: you would have to
    uninstall it, and uninstalling deletes your saves unless you export
    them first (in-game menu > Saves > Export saves...).
    *************************************************************************
EOF
fi

# Your own launcher icon (optional): a square picture at $KEYDIR/icon.png. It
# stays on your machine (art from the game must not go in the repository);
# without it the app keeps its generic icon.
PERSONAL_RES=$ROOT/android/app/personal-res
rm -rf "$PERSONAL_RES"
if [ -f "$KEYDIR/icon.png" ]; then
    if have ffmpeg; then
        say "Using your icon ($KEYDIR/icon.png)"
        mkdir -p "$PERSONAL_RES/drawable-nodpi" "$PERSONAL_RES/mipmap-anydpi-v26"
        ffmpeg -v error -y -i "$(npath "$KEYDIR/icon.png")" -vf "scale=432:432:flags=lanczos" \
            "$(npath "$PERSONAL_RES/drawable-nodpi/ic_launcher_personal.png")"
        cat > "$PERSONAL_RES/mipmap-anydpi-v26/ic_launcher.xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@android:color/white" />
    <foreground>
        <inset android:drawable="@drawable/ic_launcher_personal" android:inset="16.67%" />
    </foreground>
</adaptive-icon>
XML
    else
        warn "$KEYDIR/icon.png is there but ffmpeg is not: using the generic icon."
    fi
fi

say "Building the $VARIANT APK"
abilist=$(echo $ABIS | tr ' ' ,)
task=assembleRelease
[ $VARIANT = debug ] && task=assembleDebug
(cd "$ROOT/android" && ./gradlew --console=plain -q "$task" -Pabis="$abilist" -Pssx3.signing="$(npath "$PROPS")")
OUTDIR=$ROOT/android/app/build/outputs/apk/$VARIANT
APK=$OUTDIR/app-$VARIANT.apk
[ -f "$APK" ] || die "Gradle finished but $APK is missing"
version=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1]))["elements"][0]["versionName"])' \
    "$(npath "$OUTDIR/output-metadata.json")" 2>/dev/null | tr -d '\r')
[ -n "$version" ] || version=unknown

say "Checking the APK"
BT=$SDK/build-tools/$BUILD_TOOLS
# Every native library: ELF LOAD segments aligned to 16 KB (Android 15+ devices
# with 16 KB pages refuse anything less).
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"$PY" -c '
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for n in z.namelist():
    if n.startswith("lib/") and n.endswith(".so"):
        print(n)
        z.extract(n, sys.argv[2])
' "$(npath "$APK")" "$(npath "$tmp")" | tr -d '\r' >"$tmp/libs.txt"
[ -s "$tmp/libs.txt" ] || die "the APK has no native library"
while read -r lib; do
    aligns=$("$READELF" -lW "$(npath "$tmp/$lib")" | awk '$1 == "LOAD" { print $NF }' | sort -u | tr '\n' ' ')
    [ -n "$aligns" ] || die "$lib: llvm-readelf found no LOAD segment"
    for a in $aligns; do
        [ $((a)) -ge 16384 ] || die "$lib: LOAD segment aligned to $a, not 16 KB (0x4000)" \
            "Rebuild with NDK r28+ or -C link-arg=-Wl,-z,max-page-size=16384."
    done
    note "ok  $lib: LOAD align $aligns"
done <"$tmp/libs.txt"
# The APK: uncompressed libraries at 16 KB offsets, everything else at 4.
if "$BT/zipalign$EXE" -c -P 16 -v 4 "$(npath "$APK")" >"$tmp/zipalign.txt" 2>&1; then
    note "ok  zipalign -c -P 16 4: $(tail -n 1 "$tmp/zipalign.txt")"
else
    cat "$tmp/zipalign.txt" >&2
    die "the APK is not 16 KB aligned (zipalign -c -P 16 -v 4 failed)"
fi
signer=$("$JAVA" -jar "$(npath "$BT/lib/apksigner.jar")" verify --print-certs "$(npath "$APK")" 2>&1) ||
    { printf '%s\n' "$signer" >&2; die "apksigner verify failed"; }
note "ok  signed by $(printf '%s\n' "$signer" | sed -n 's/^Signer #1 certificate DN: //p' | head -n 1)"

mkdir -p "$ROOT/dist"
out=$ROOT/dist/ssx3-rustdroid-$version-$(echo $ABIS | tr ' ' '+')
[ $VARIANT = debug ] && out=$out-debug
cp "$APK" "$out.apk"
# The unstripped libraries, for symbolizing a crash: ndk-stack -sym <dir>/<abi>.
if [ $VARIANT = release ]; then
    rm -rf "$out-symbols"
    for abi in $ABIS; do
        mkdir -p "$out-symbols/$abi"
        cp "$ROOT/android/app/src/main/jniLibs/$abi/libssx3_rustdroid.so" "$out-symbols/$abi/"
    done
fi
size=$(wc -c <"$out.apk" | tr -d ' ')
say "Done: $out.apk ($((size / 1048576)) MB, version $version)"
note "For your own devices only: it contains code translated from the game. Never share it."
[ $VARIANT = release ] && note "Unstripped libraries (for ndk-stack): $out-symbols/"

# --- 7. Install --------------------------------------------------------------
if [ $INSTALL = 1 ]; then
    say "Installing on ${SERIAL:-the connected device}"
    if res=$(adb_ install -r "$(npath "$out.apk")" 2>&1); then
        note "$(printf '%s\n' "$res" | tail -n 1)"
    else
        printf '%s\n' "$res" >&2
        case "$res" in
        *UPDATE_INCOMPATIBLE* | *signatures*)
            die "the installed app is signed with another key (a debug build, or a lost key)." \
                "Export your saves first (in-game menu > Saves > Export saves...), then:" \
                "  adb uninstall io.github.stedmana.ssx3rustdroid" \
                "and run this again; import the saves afterwards." ;;
        *) die "adb install failed" ;;
        esac
    fi
fi
if [ $PUSH_ISO = 1 ]; then
    [ -n "$ISO" ] && [ -f "$ISO" ] || die "--push-iso needs the disc image (--iso PATH or SSX3_ISO)"
    say "Copying the disc image to the device"
    [ -n "$SERIAL" ] && export ANDROID_SERIAL="$SERIAL"
    PATH=$(dirname "$ADB"):$PATH "$ROOT/scripts/push-iso.sh" "$(npath "$ISO")"
fi
