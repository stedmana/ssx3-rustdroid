#!/bin/sh
# Apply patches/*.patch to the ssx3 submodule (ssx3-decomp), in order.
#
#   scripts/apply-patches.sh [--check | --revert]
#
# Each patch is applied once: one that is already in the working tree
# (it reverse-applies) is skipped, so this is safe to run before every
# build. A patch that neither applies nor is already there stops the
# script (the submodule moved on: refresh the patch, see patches/README.md).
# --check: only report each patch's state (applied / missing), change nothing.
# A patch counts as applied when it reverse-applies with no context required
# (-C0): a later patch may change the lines around its hunks.
# --revert: take the applied patches out again, in reverse order (before
# moving the submodule to another commit; other changes in ssx3/ stay).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mode=apply
case "${1:-}" in
--check) mode=check ;;
--revert) mode=revert ;;
"") ;;
*)
    echo "usage: scripts/apply-patches.sh [--check | --revert]" >&2
    exit 2
    ;;
esac
if [ $mode = revert ]; then
    set -- # the patches, last first
    for p in "$ROOT"/patches/*.patch; do
        [ -f "$p" ] && set -- "$p" "$@"
    done
    for p in "$@"; do
        if git -C "$ROOT/ssx3" apply --reverse --check -C0 "$p" 2>/dev/null; then
            git -C "$ROOT/ssx3" apply --reverse -C0 "$p"
            echo "reverted $(basename "$p")" >&2
        fi
    done
    exit 0
fi
status=0
for p in "$ROOT"/patches/*.patch; do
    [ -f "$p" ] || continue
    name=$(basename "$p")
    if git -C "$ROOT/ssx3" apply --reverse --check -C0 "$p" 2>/dev/null; then
        [ $mode = check ] && echo "applied  $name"
    elif [ $mode = check ]; then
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
