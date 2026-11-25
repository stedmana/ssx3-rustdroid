#!/bin/sh
# Fail if git tracks anything that must never be in this repository: the
# disc or files from it, code translated from the game (ssx3/generated is in
# the submodule, but a copy here would be just as bad), built libraries and
# APKs (they contain that code), memory cards, RAM dumps, signing keys,
# screenshots, or any other large binary.
#
#   scripts/check-no-game-material.sh
#
# Run by CI (.github/workflows/ci.yml) on every push; checks the index, so it
# also catches files that are staged but not yet committed.
set -eu
cd "$(dirname "$0")/.."

# Our own images (no game material in them). Add a path here only for an
# image that shows nothing of the game.
ALLOWED_IMAGES='
docs/ui-rework/before/01-launcher.png
docs/ui-rework/before/02-settings-top.png
docs/ui-rework/before/03-settings-driver-path.png
docs/ui-rework/before/04-gpu-driver.png
docs/ui-rework/after/02-verified.png
'
# Largest tracked file allowed, in bytes (the Gradle wrapper jar is ~45 KB,
# Cargo.lock ~55 KB).
MAX_SIZE=$((512 * 1024))

fail=0
report() { # report MESSAGE LINES (nothing to report when LINES is empty)
    [ -n "$2" ] || return 0
    echo "::error::$1"
    printf '%s\n' "$2" | sed 's/^/    /'
    fail=1
}

files=$(git ls-files)

# The disc, its files, translated code, dumps and builds.
bad=$(printf '%s\n' "$files" | grep -Ei \
    -e '\.(iso|bin|cue|img|mdf|mds|nrg|cso|zso|chd|7z|rar|ps2|mcd|mc2|pack|big|elf|irx|so|a|dll|dylib|apk|aab|wasm)$' \
    -e '(^|/)(orig|generated|dumps|saves|dist)/' \
    -e 'SLUS_207\.72|SYSTEM\.CNF' \
    -e '(^|/)(ram|vram)[^/]*\.(bin|raw)$' || true)
report "Game material or build output must not be committed:" "$bad"

# Signing keys and their passwords.
bad=$(printf '%s\n' "$files" | grep -Ei -e '\.(keystore|jks|p12|pfx|pem|key)$' -e '(^|/)signing\.properties$' || true)
report "Signing keys must not be committed:" "$bad"

# Screenshots and videos (ssx3-decomp: no screenshots of large parts of the game).
bad=$(printf '%s\n' "$files" | grep -Ei '\.(png|jpe?g|webp|gif|bmp|tga|dds|mp4|webm|mkv|mov|avi)$' |
    while read -r f; do
        printf '%s\n' "$ALLOWED_IMAGES" | grep -qxF "$f" || printf '%s\n' "$f"
    done)
report "Images and videos are not allowed (no game screenshots; own UI images go in ALLOWED_IMAGES in $0):" "$bad"

# Anything large. `git ls-files -s`: "MODE OBJECT STAGE<tab>PATH"; gitlinks
# (mode 160000, the ssx3 submodule) have no blob here.
tab=$(printf '\t')
bad=$(git ls-files -s | awk -F "$tab" '{ split($1, m, " "); if (m[1] != "160000") print m[2], $2 }' |
    git cat-file --batch-check='%(objectsize) %(rest)' | awk -v max="$MAX_SIZE" '$1 > max')
report "Files over $MAX_SIZE bytes (size, path):" "$bad"

if [ $fail = 0 ]; then
    echo "No game material, keys, screenshots or large files are tracked ($(printf '%s\n' "$files" | wc -l | tr -d ' ') files)."
fi
exit $fail
