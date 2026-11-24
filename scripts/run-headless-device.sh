#!/bin/sh
# Run the M0/M1 reference race with ssx3-headless-android on an Android device
# or emulator over adb, pull EE RAM back and compare it with the desktop's.
#
#   [SERIAL=emulator-5554] [ABI=x86_64] [FRAMES=3600] [SHOT_EVERY=600]
#   [BENCH=1000:3600] [NATIVE_LENSFX=1] [EXTRA_ENV="K=V ..."] [REF=sha|file]
#   scripts/run-headless-device.sh LABEL
#
# - SERIAL: adb serial (default $ANDROID_SERIAL, else the only device).
# - ABI: picks the binary (default: the device's ro.product.cpu.abi); BIN
#   overrides the binary's host path (default: what build-headless.sh builds).
# - ISO: the disc image on the host (default $SSX3_ISO); pushed to
#   $DEV_DIR/ssx3.iso once (again only when the size differs).
# - The race is the desktop reference recipe (docs/m0-baseline.md):
#   SSX3_EVENT=BRA2, SSX3_RIDER=moby, SSX3_INPUT from INPUT_FILE (default
#   scripts/bra2_input.txt), FRAMES frames, SSX3_DEBUG_LENSFX_VIS=1 unless
#   NATIVE_LENSFX=1, a fresh memory card, the RAM dump at exit.
# - Outputs: $OUT (default F:/dev/work/m1/runs/LABEL): ram.bin, ram.sha256,
#   log.txt, env.txt, shots/. REF (a sha256, or a file whose first word is
#   one; default the desktop refA's ram.sha256) is compared at the end; the
#   exit status is 0 only on a match (or when there is no REF).
set -eu
LABEL=${1:?usage: run-headless-device.sh LABEL}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
[ -f /f/dev/env.sh ] && . /f/dev/env.sh
DEV_DIR=${DEV_DIR:-/data/local/tmp/ssx3}
FRAMES=${FRAMES:-3600}
INPUT_FILE=${INPUT_FILE:-$ROOT/scripts/bra2_input.txt}
OUT=${OUT:-/f/dev/work/m1/runs/$LABEL}
ISO=${ISO:-${SSX3_ISO:-}}
REF=${REF:-/f/dev/work/m0/runs/refA/ram.sha256}

# Host paths for adb.exe on Windows (Git Bash); as-is elsewhere.
hostpath() { cygpath -w "$1" 2>/dev/null || echo "$1"; }
SERIAL=${SERIAL:-${ANDROID_SERIAL:-$(adb devices | awk 'NR > 1 && $2 == "device" { print $1; exit }')}}
[ -n "$SERIAL" ] || { echo "no device" >&2; exit 2; }
adbs() { MSYS_NO_PATHCONV=1 adb -s "$SERIAL" "$@"; }
ABI=${ABI:-$(adbs shell getprop ro.product.cpu.abi | tr -d '\r')}
if [ -z "${BIN:-}" ]; then
    case "$ABI" in
    arm64-v8a) triple=aarch64-linux-android ;;
    x86_64) triple=x86_64-linux-android ;;
    *) echo "unsupported ABI $ABI" >&2; exit 2 ;;
    esac
    T=$(cygpath -u "${CARGO_TARGET_DIR:-F:\dev\build\android}" 2>/dev/null || echo "${CARGO_TARGET_DIR:-/f/dev/build/android}")
    BIN=$T/$triple/${PROFILE:-game}/ssx3-headless-android
fi
[ -f "$BIN" ] || { echo "no binary at $BIN (scripts/build-headless.sh $ABI)" >&2; exit 2; }
echo "device $SERIAL ($ABI, $(adbs shell getprop ro.product.model | tr -d '\r'), API $(adbs shell getprop ro.build.version.sdk | tr -d '\r'))"

# Binary and disc image.
adbs shell mkdir -p "$DEV_DIR/runs"
adbs push "$(hostpath "$BIN")" "$DEV_DIR/ssx3-headless-android" >/dev/null
adbs shell chmod 755 "$DEV_DIR/ssx3-headless-android"
dev_size=$(adbs shell "stat -c %s $DEV_DIR/ssx3.iso 2>/dev/null || echo 0" | tr -d '\r')
if [ -n "$ISO" ] && [ "$dev_size" != "$(stat -c %s "$ISO")" ]; then
    echo "pushing $ISO (slow)..."
    adbs push "$(hostpath "$ISO")" "$DEV_DIR/ssx3.iso"
elif [ "$dev_size" = 0 ]; then
    echo "no disc image on the device and ISO/SSX3_ISO unset" >&2
    exit 2
fi

# The run's environment (the desktop reference's, with device paths) and a
# small script that runs it: SSX3_INPUT is too long for a command line.
RUN=$DEV_DIR/runs/$LABEL
rm -rf "$OUT"
mkdir -p "$OUT/shots"
{
    echo "export SSX3_EVENT='BRA2'"
    echo "export SSX3_RIDER='moby'"
    echo "export SSX3_INPUT='$(tr -d '\r\n' < "$INPUT_FILE")'"
    echo "export SSX3_ISO='$DEV_DIR/ssx3.iso'"
    echo "export SSX3_MEMCARD='$RUN/card.ps2'"
    echo "export SSX3_RAM_DUMP='$RUN/ram.bin'"
    echo "export SSX3_SHOTS='$RUN/shots'"
    if [ "${NATIVE_LENSFX:-}" = 1 ]; then
        echo "unset SSX3_DEBUG_LENSFX_VIS"
    else
        echo "export SSX3_DEBUG_LENSFX_VIS='1'"
    fi
    [ -n "${BENCH:-}" ] && echo "export SSX3_BENCH='$BENCH'"
    for kv in ${EXTRA_ENV:-}; do echo "export ${kv%%=*}='${kv#*=}'"; done
    echo "FRAMES='$FRAMES'"
    echo "SHOT_EVERY='${SHOT_EVERY:-}'"
} > "$OUT/env.sh"
grep -v SSX3_INPUT "$OUT/env.sh" > "$OUT/env.txt"
cat > "$OUT/run.sh" <<'DEV'
#!/system/bin/sh
# On the device: run.sh RUN_DIR (holding env.sh).
cd "$1" || exit 2
. ./env.sh
mkdir -p shots
start=$(date +%s.%N)
../../ssx3-headless-android "$FRAMES" ${SHOT_EVERY:+--shot-every "$SHOT_EVERY"} > log.txt 2>&1
rc=$?
end=$(date +%s.%N)
echo "rc=$rc wall=$(awk "BEGIN { print $end - $start }")s" >> log.txt
sha256sum ram.bin > ram.sha256 2>/dev/null
exit $rc
DEV
adbs shell rm -rf "$RUN"
adbs shell mkdir -p "$RUN"
adbs push "$(hostpath "$OUT/env.sh")" "$RUN/env.sh" >/dev/null
adbs push "$(hostpath "$OUT/run.sh")" "$RUN/run.sh" >/dev/null

echo "running $LABEL: $FRAMES frames..."
set +e
adbs shell sh "$RUN/run.sh" "$RUN"
rc=$?
set -e
adbs pull "$RUN/log.txt" "$(hostpath "$OUT/log.txt")" >/dev/null
adbs pull "$RUN/shots/." "$(hostpath "$OUT/shots")" >/dev/null 2>&1 || true
adbs pull "$RUN/ram.bin" "$(hostpath "$OUT/ram.bin")" >/dev/null 2>&1 || true
tail -n 1 "$OUT/log.txt"
grep -E '^\[(adapter|bench|headless-android)\]|^halted:|GPU backend|panicked' "$OUT/log.txt" || true
[ -f "$OUT/ram.bin" ] || { echo "no RAM dump (rc=$rc)" >&2; exit 1; }
(cd "$OUT" && sha256sum ram.bin > ram.sha256)
got=$(cut -d' ' -f1 "$OUT/ram.sha256")
dev=$(adbs shell cat "$RUN/ram.sha256" | cut -d' ' -f1)
[ "$got" = "$dev" ] || echo "warning: pulled RAM $got != on-device $dev" >&2
echo "ram.sha256 $got"
if [ -n "$REF" ]; then
    want=$( [ -f "$REF" ] && cut -d' ' -f1 "$REF" | head -n 1 || echo "$REF")
    if [ "$got" = "$want" ]; then
        echo "MATCH: identical to the reference ($want)"
    else
        echo "DIFFERENT: reference $want"
        exit 1
    fi
fi
