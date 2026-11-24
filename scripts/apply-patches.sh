#!/bin/sh
# Apply patches/*.patch to the ssx3 submodule (ssx3-decomp), in order.
#
#   scripts/apply-patches.sh [--check]
#
# Each patch is applied once: one that is already in the working tree
# (it reverse-applies) is skipped, so this is safe to run before every
# build. A patch that neither applies nor is already there stops the
# script (the submodule moved on: refresh the patch, see patches/README.md).
# --check: only report each patch's state (applied / missing), change nothing.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
check=0
[ "${1:-}" = --check ] && check=1
status=0
for p in "$ROOT"/patches/*.patch; do
    [ -f "$p" ] || continue
    name=$(basename "$p")
    if git -C "$ROOT/ssx3" apply --reverse --check "$p" 2>/dev/null; then
        [ $check = 1 ] && echo "applied  $name"
    elif [ $check = 1 ]; then
        echo "missing  $name"
        status=1
    elif git -C "$ROOT/ssx3" apply --check "$p" 2>/dev/null; then
        git -C "$ROOT/ssx3" apply "$p"
        echo "patched  $name" >&2
    else
        echo "patch $name neither applies nor is applied to ssx3/ (see patches/README.md)" >&2
        exit 1
    fi
done
exit $status
