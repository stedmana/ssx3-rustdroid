#!/bin/sh
# Install what scripts/build-apk.sh needs, so a fresh PC can build the app.
#
#   scripts/setup-tools.sh [--yes] [--dry-run] [--abi x86_64]
#
# Windows (Git Bash), Linux and macOS. It looks at each tool, lists what is
# missing, and asks before installing anything:
#
#   - Rust (rustup), the Android targets and cargo-ndk       -> ~/.cargo
#   - a JDK 17+ (Eclipse Temurin 21), if you have none        -> ~/.ssx3-rustdroid/tools/jdk
#   - the Android SDK + NDK + CMake (command-line tools)      -> ~/.ssx3-rustdroid/tools/android-sdk
#   - git, Python 3, a C toolchain: through your system's package manager
#     (apt, dnf, pacman, brew, winget). That part needs your approval for
#     administrator rights, and on macOS it opens Apple's installer.
#
# Nothing is installed twice, and nothing you already have is replaced: an
# existing Android SDK, JDK or Rust is used as it is. The paths it chose go
# into ~/.ssx3-rustdroid/env.sh (read by every script here).
#
# Installing the Android SDK means accepting Google's Android SDK licence
# (https://developer.android.com/studio/terms): the script shows this and
# asks, and --yes means you accept it.
#
# Options:
#   --yes       do not ask (also accepts the Android SDK licence).
#   --dry-run   say what would be installed, change nothing.
#   --abi ABI   also set up the emulator target (x86_64). Repeatable; arm64-v8a
#               (phones and handhelds) is always set up.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/common.sh"
HOME_DIR=$SSX3_RUSTDROID_HOME
TOOLS=$HOME_DIR/tools

say() { printf '\n==> %s\n' "$*" >&2; }
note() { printf '    %s\n' "$*" >&2; }
die() {
    printf 'error: %s\n' "$1" >&2
    shift
    for l in "$@"; do printf '       %s\n' "$l" >&2; done
    exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }
upath() { if have cygpath; then cygpath -u "$1"; else printf '%s\n' "$1"; fi; }
npath() { if have cygpath; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }

YES=0 DRY=0 ABIS=""
while [ $# -gt 0 ]; do
    case "$1" in
    --yes | -y) YES=1 ;;
    --dry-run) DRY=1 ;;
    --abi) [ $# -ge 2 ] || die "--abi needs a value"; ABIS="$ABIS $2"; shift ;;
    -h | --help) sed -n '2,/^set -eu/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option: $1 (--help lists them)" ;;
    esac
    shift
done
TARGETS="aarch64-linux-android"
for a in $ABIS; do
    case "$a" in
    x86_64) TARGETS="$TARGETS x86_64-linux-android" ;;
    arm64-v8a) ;;
    *) die "unknown ABI $a" ;;
    esac
done

case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*) OS=windows EXE=.exe ;;
Darwin) OS=macos EXE= ;;
*) OS=linux EXE= ;;
esac
case "$(uname -m)" in
x86_64 | AMD64 | amd64) ARCH=x64 ;;
aarch64 | arm64 | ARM64) ARCH=aarch64 ;;
*) die "unsupported CPU: $(uname -m)" ;;
esac
[ "$OS" = windows ] && [ "$ARCH" != x64 ] && die "Windows on ARM is not supported yet (the build needs an x64 PC)."

ask() { # ask QUESTION: yes with --yes, no on --dry-run
    [ $DRY = 1 ] && return 1
    [ $YES = 1 ] && return 0
    printf '%s [y/N] ' "$1" >&2
    read -r a || a=n
    case "$a" in y | Y | yes | YES) return 0 ;; *) return 1 ;; esac
}
run() { # run COMMAND...: show it, then do it
    printf '    $ %s\n' "$*" >&2
    "$@"
}
download() { # download URL FILE
    have curl || die "curl is needed to download tools."
    run curl -fL --retry 3 -o "$2" "$1"
}
extract() { # extract ARCHIVE DIR: tar.gz or zip (Python reads zips on every OS)
    mkdir -p "$2"
    case "$1" in
    *.zip) "$PY" -m zipfile -e "$(npath "$1")" "$(npath "$2")" ;;
    *) tar -xzf "$1" -C "$2" ;;
    esac
}
# Lines for env.sh, written once at the end.
ENVLINES=""
envline() { ENVLINES="$ENVLINES
$1"; }

# --- What is there -----------------------------------------------------------
say "Looking at this computer ($OS, $ARCH)"
NEED_SYSTEM="" # tools only the system package manager can give

have git || NEED_SYSTEM="$NEED_SYSTEM git"

PY=""
for p in python3 python; do
    if have "$p" && "$p" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then
        PY=$p
        break
    fi
done
[ -n "$PY" ] || NEED_SYSTEM="$NEED_SYSTEM python"
have curl || [ "$OS" = windows ] || NEED_SYSTEM="$NEED_SYSTEM curl"

case "$OS" in
linux)
    # The game's code generator is built for this PC first.
    have cc || have gcc || NEED_SYSTEM="$NEED_SYSTEM compiler"
    have pkg-config || NEED_SYSTEM="$NEED_SYSTEM pkg-config"
    if have pkg-config; then
        pkg-config --exists alsa 2>/dev/null || NEED_SYSTEM="$NEED_SYSTEM libalsa"
        pkg-config --exists libudev 2>/dev/null || NEED_SYSTEM="$NEED_SYSTEM libudev"
    fi
    ;;
macos)
    xcode-select -p >/dev/null 2>&1 || NEED_SYSTEM="$NEED_SYSTEM xcode"
    ;;
windows)
    VSWHERE="/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe"
    vs=""
    if [ -x "$VSWHERE" ]; then
        vs=$("$VSWHERE" -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>/dev/null | head -n 1 || true)
    fi
    [ -n "$vs" ] || NEED_SYSTEM="$NEED_SYSTEM msvc"
    ;;
esac

NEED_RUST=0 NEED_TARGETS="" NEED_NDKCRATE=0
if have cargo && have rustup; then
    inst=$(rustup target list --installed 2>/dev/null || true)
    for t in $TARGETS; do printf '%s\n' "$inst" | grep -qx "$t" || NEED_TARGETS="$NEED_TARGETS $t"; done
    cargo ndk --version >/dev/null 2>&1 || NEED_NDKCRATE=1
else
    NEED_RUST=1
    NEED_TARGETS=$TARGETS
    NEED_NDKCRATE=1
fi

# JDK 17+.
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
NEED_JDK=0
[ "$jmajor" -ge 17 ] || NEED_JDK=1
[ -x "$TOOLS/jdk/bin/java$EXE" ] && NEED_JDK=0

# Android SDK: an existing one, else ours.
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [ -z "$SDK" ]; then
    for d in "${LOCALAPPDATA:+$(upath "$LOCALAPPDATA")/Android/Sdk}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" "$TOOLS/android-sdk"; do
        [ -n "$d" ] || continue
        if [ -d "$d/platforms" ] || [ -d "$d/build-tools" ] || [ -d "$d/cmdline-tools" ]; then SDK=$d; break; fi
    done
fi
[ -n "$SDK" ] || SDK=$TOOLS/android-sdk
SDK=$(upath "$SDK")
G=$ROOT/android/app/build.gradle.kts
NDK_VERSION=$(sed -n 's/^ *ndkVersion *= *"\([^"]*\)".*/\1/p' "$G")
COMPILE_SDK=$(sed -n 's/^ *compileSdk *= *\([0-9]*\).*/\1/p' "$G")
BUILD_TOOLS=$(sed -n 's/^ *buildToolsVersion *= *"\([^"]*\)".*/\1/p' "$G")
SDK_PACKAGES=""
[ -d "$SDK/platforms/android-$COMPILE_SDK" ] || SDK_PACKAGES="$SDK_PACKAGES platforms;android-$COMPILE_SDK"
[ -d "$SDK/build-tools/$BUILD_TOOLS" ] || SDK_PACKAGES="$SDK_PACKAGES build-tools;$BUILD_TOOLS"
[ -d "$SDK/ndk/$NDK_VERSION" ] || SDK_PACKAGES="$SDK_PACKAGES ndk;$NDK_VERSION"
[ -d "$SDK/platform-tools" ] || SDK_PACKAGES="$SDK_PACKAGES platform-tools"
if ! (have cmake && have ninja) && ! ls -d "$SDK"/cmake/*/bin >/dev/null 2>&1; then
    SDK_PACKAGES="$SDK_PACKAGES cmake;3.31.6"
fi
SDKMANAGER=""
for f in "$SDK/cmdline-tools/latest/bin/sdkmanager" "$SDK/cmdline-tools/latest/bin/sdkmanager.bat" "$SDK/tools/bin/sdkmanager" "$SDK/tools/bin/sdkmanager.bat"; do
    [ -f "$f" ] && SDKMANAGER=$f && break
done
NEED_CMDLINE=0
[ -n "$SDKMANAGER" ] || NEED_CMDLINE=1

# --- The plan ----------------------------------------------------------------
nothing=1
plan() { nothing=0; printf '    will install: %s\n' "$*" >&2; }
[ -z "$NEED_SYSTEM" ] || plan "from your system's package manager:$NEED_SYSTEM"
[ $NEED_RUST = 0 ] || plan "Rust (rustup, minimal profile) in ~/.cargo"
[ -z "$NEED_TARGETS" ] || plan "Rust targets:$NEED_TARGETS"
[ $NEED_NDKCRATE = 0 ] || plan "cargo-ndk (built with cargo, a few minutes)"
[ $NEED_JDK = 0 ] || plan "JDK 21 (Eclipse Temurin, about 200 MB) in $TOOLS/jdk"
[ $NEED_CMDLINE = 0 ] || plan "the Android command-line tools in $SDK"
[ -z "$SDK_PACKAGES" ] || plan "Android SDK packages:$SDK_PACKAGES (about 2 GB, mostly the NDK)"
if [ $nothing = 1 ]; then
    say "Everything is installed."
    note "Next: scripts/build-apk.sh --iso \"/path/to/SSX 3 (USA).iso\""
    exit 0
fi
if [ $DRY = 1 ]; then
    say "Dry run: nothing was changed."
    exit 0
fi
printf '\n' >&2
ask "Install these now?" || die "nothing installed." "Run again and say y, or install them yourself (README.md, Building)."

# --- 1. System packages ------------------------------------------------------
if [ -n "$NEED_SYSTEM" ]; then
    say "System packages"
    case "$OS" in
    linux)
        if have apt-get; then
            run sudo apt-get update
            run sudo apt-get install -y git python3 curl build-essential pkg-config libasound2-dev libudev-dev unzip
        elif have dnf; then
            run sudo dnf install -y git python3 curl gcc gcc-c++ make pkgconf-pkg-config alsa-lib-devel systemd-devel unzip
        elif have pacman; then
            run sudo pacman -S --needed --noconfirm git python curl base-devel pkgconf alsa-lib systemd-libs unzip
        elif have zypper; then
            run sudo zypper install -y git python3 curl gcc gcc-c++ make pkg-config alsa-devel systemd-devel unzip
        else
            die "unknown package manager." "Install: git, Python 3, curl, a C compiler, pkg-config, ALSA and udev development files."
        fi
        ;;
    macos)
        case "$NEED_SYSTEM" in *xcode*)
            note "Apple's installer opens; finish it, then run this script again."
            xcode-select --install || true
            exit 1
            ;;
        esac
        have brew || die "Homebrew is needed for the rest ($NEED_SYSTEM)." "https://brew.sh, then run this again."
        for p in $NEED_SYSTEM; do
            case "$p" in git) run brew install git ;; python) run brew install python ;; curl) run brew install curl ;; esac
        done
        ;;
    windows)
        have winget || die "winget is needed to install$NEED_SYSTEM." \
            "It comes with Windows 11 and current Windows 10 (App Installer in the Store)." \
            "Or install by hand: git-scm.com, python.org, and Visual Studio Build Tools (C++)."
        for p in $NEED_SYSTEM; do
            case "$p" in
            git) run winget install -e --id Git.Git --accept-package-agreements --accept-source-agreements ;;
            python) run winget install -e --id Python.Python.3.12 --accept-package-agreements --accept-source-agreements ;;
            msvc)
                note "Visual Studio Build Tools (C++): several GB, asks for administrator rights."
                run winget install -e --id Microsoft.VisualStudio.2022.BuildTools --accept-package-agreements --accept-source-agreements \
                    --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
                ;;
            esac
        done
        ;;
    esac
    # New programs may not be on this shell's PATH yet.
    PY=""
    for p in python3 python; do
        if have "$p" && "$p" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then PY=$p; break; fi
    done
    if [ -z "$PY" ] || ! have git; then
        die "installed, but this window cannot see the new programs yet." "Open a new terminal and run this script again."
    fi
fi

mkdir -p "$TOOLS"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# --- 2. Rust -----------------------------------------------------------------
if [ $NEED_RUST = 1 ]; then
    say "Rust"
    if [ "$OS" = windows ]; then
        download "https://win.rustup.rs/x86_64" "$TMP/rustup-init.exe"
        run "$TMP/rustup-init.exe" -y --profile minimal
    else
        download "https://sh.rustup.rs" "$TMP/rustup.sh"
        run sh "$TMP/rustup.sh" -y --profile minimal
    fi
    CARGO_BIN=${CARGO_HOME:-$HOME/.cargo}/bin
    PATH=$CARGO_BIN:$PATH
    export PATH
    envline "case \":\$PATH:\" in *\":$CARGO_BIN:\"*) ;; *) export PATH=\"$CARGO_BIN:\$PATH\" ;; esac"
fi
if [ -n "$NEED_TARGETS" ]; then
    say "Rust targets"
    # shellcheck disable=SC2086
    run rustup target add $NEED_TARGETS
fi
if [ $NEED_NDKCRATE = 1 ]; then
    say "cargo-ndk"
    run cargo install cargo-ndk --locked
fi

# --- 3. JDK ------------------------------------------------------------------
if [ $NEED_JDK = 1 ]; then
    say "JDK 21 (Eclipse Temurin)"
    case "$OS" in linux) o=linux ;; macos) o=mac ;; windows) o=windows ;; esac
    ext=tar.gz
    [ "$OS" = windows ] && ext=zip
    download "https://api.adoptium.net/v3/binary/latest/21/ga/$o/$ARCH/jdk/hotspot/normal/eclipse" "$TMP/jdk.$ext"
    extract "$TMP/jdk.$ext" "$TMP/jdk"
    top=$(ls "$TMP/jdk" | head -n 1)
    rm -rf "$TOOLS/jdk"
    if [ "$OS" = macos ]; then mv "$TMP/jdk/$top/Contents/Home" "$TOOLS/jdk"; else mv "$TMP/jdk/$top" "$TOOLS/jdk"; fi
    [ -x "$TOOLS/jdk/bin/java$EXE" ] || die "the JDK did not unpack as expected ($TOOLS/jdk)."
fi
if [ -x "$TOOLS/jdk/bin/java$EXE" ] && { [ $NEED_JDK = 1 ] || [ "$jmajor" -lt 17 ]; }; then
    JAVA_HOME=$(npath "$TOOLS/jdk")
    export JAVA_HOME
    envline "export JAVA_HOME=\"$JAVA_HOME\""
elif [ -n "$JAVA" ] && [ -z "${JAVA_HOME:-}" ]; then
    JAVA_HOME=$(npath "$(dirname "$(dirname "$JAVA")")")
    export JAVA_HOME
fi

# --- 4. Android SDK ----------------------------------------------------------
if [ $NEED_CMDLINE = 1 ] || [ -n "$SDK_PACKAGES" ]; then
    say "Android SDK"
    note "This accepts Google's Android SDK licence: https://developer.android.com/studio/terms"
    if [ $YES = 0 ]; then
        printf 'Accept it and continue? [y/N] ' >&2
        read -r a || a=n
        case "$a" in y | Y | yes | YES) ;; *) die "the SDK licence was not accepted: stopping." ;; esac
    fi
fi
if [ $NEED_CMDLINE = 1 ]; then
    case "$OS" in linux) o=linux ;; macos) o=mac ;; windows) o=win ;; esac
    # Google's "command line tools only" download; its number changes with
    # releases, an older one still works (it updates itself below).
    download "https://dl.google.com/android/repository/commandlinetools-$o-11076708_latest.zip" "$TMP/cmdline.zip"
    extract "$TMP/cmdline.zip" "$TMP/cmdline"
    mkdir -p "$SDK/cmdline-tools"
    rm -rf "$SDK/cmdline-tools/latest"
    mv "$TMP/cmdline/cmdline-tools" "$SDK/cmdline-tools/latest"
    chmod +x "$SDK"/cmdline-tools/latest/bin/* 2>/dev/null || true
    SDKMANAGER=$SDK/cmdline-tools/latest/bin/sdkmanager
    [ "$OS" = windows ] && SDKMANAGER=$SDKMANAGER.bat
fi
if [ -n "$SDK_PACKAGES" ]; then
    [ -n "${JAVA_HOME:-}" ] || die "no JDK found for sdkmanager (JAVA_HOME)."
    SDKROOT=$(npath "$SDK")
    # shellcheck disable=SC2086
    yes | "$SDKMANAGER" --sdk_root="$SDKROOT" --licenses >/dev/null 2>&1 || true
    # shellcheck disable=SC2086
    run "$SDKMANAGER" --sdk_root="$SDKROOT" $SDK_PACKAGES
fi
if [ "$SDK" != "$(upath "${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/nonexistent}}")" ]; then
    envline "export ANDROID_HOME=\"$(npath "$SDK")\""
fi

# --- 5. Remember the paths ---------------------------------------------------
if [ -n "$ENVLINES" ]; then
    mkdir -p "$HOME_DIR"
    {
        printf '\n# Added by scripts/setup-tools.sh (%s)' "$(date +%Y-%m-%d)"
        printf '%s\n' "$ENVLINES"
    } >>"$HOME_DIR/env.sh"
    say "Paths saved in $HOME_DIR/env.sh"
fi

say "Checking"
exec "$ROOT/scripts/build-apk.sh" --check
