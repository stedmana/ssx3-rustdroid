# shellcheck shell=sh
# Sourced by the scripts in scripts/ (the caller sets ROOT, the repo root).
#
# Per-machine settings live outside the repository, in
# ~/.ssx3-rustdroid/env.sh (or $SSX3_RUSTDROID_HOME/env.sh), sourced here
# when it exists. It is a plain sh file, for example:
#
#   export ANDROID_HOME="$HOME/Android/Sdk"
#   export SSX3_ISO="$HOME/Games/SSX 3 (USA).iso"
#   : "${CARGO_TARGET_DIR:=/mnt/fast/ssx3-target}"   # keep a value set by the caller
#
# The same folder holds the release signing key (scripts/build-apk.sh).

SSX3_RUSTDROID_HOME=${SSX3_RUSTDROID_HOME:-${HOME:-.}/.ssx3-rustdroid}
# shellcheck disable=SC1091
[ -f "$SSX3_RUSTDROID_HOME/env.sh" ] && . "$SSX3_RUSTDROID_HOME/env.sh"

# Cargo's output: about 15 GB per Android ABI for the generated game code.
CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
# Windows (Git Bash): cargo.exe wants a Windows path.
if command -v cygpath >/dev/null 2>&1; then
    CARGO_TARGET_DIR=$(cygpath -w "$CARGO_TARGET_DIR")
fi
export CARGO_TARGET_DIR
