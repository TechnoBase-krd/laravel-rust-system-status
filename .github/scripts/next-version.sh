#!/usr/bin/env bash
# Prints the next version tag (vX.Y.Z) for the commits since the last v* tag, or nothing when
# those commits need no release. Usage: next-version.sh [auto|patch|minor|major]
#
# auto reads the commit subjects:
#   feat!: / fix!: / any "type!:" or a "BREAKING CHANGE" footer  -> major (minor while 0.x)
#   feat:                                                        -> minor
#   fix: / perf: / refactor: / revert:                           -> patch
#   any other message, when the commit changes what is packaged  -> patch
#   docs: / chore: / ci: / style: / test: / build:               -> no release
# Without a tag it is the version in Cargo.toml.
set -euo pipefail

SHIPPED=(src database lang public resources build.rs Cargo.toml)
CONVENTIONAL='^[a-z]+(\([^)]*\))?!?:'

bump="${1:-auto}"
last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)

if [ -z "$last" ]; then
    echo "v$(sed -n -E 's/^version = "(.*)"/\1/p' Cargo.toml | head -n 1)"
    exit 0
fi

IFS=. read -r major minor patch <<<"${last#v}"

if [ "$bump" = "auto" ]; then
    # Tolerate decorations such as **feat: …** at the start of a subject.
    subjects=$(git log "$last..HEAD" --format='%s' | sed -E 's/^[*_`[:space:]]+//')
    bodies=$(git log "$last..HEAD" --format='%b')
    others=$(git log "$last..HEAD" --no-merges --format='%s' -- "${SHIPPED[@]}" |
        sed -E 's/^[*_`[:space:]]+//' | grep -vE "$CONVENTIONAL" || true)

    if grep -qE '^[a-z]+(\([^)]*\))?!:' <<<"$subjects" || grep -q 'BREAKING CHANGE' <<<"$bodies"; then
        # Cargo treats 0.1 and 0.2 as incompatible, so 0.x never becomes 1.0 by itself.
        if [ "$major" = 0 ]; then bump=minor; else bump=major; fi
    elif grep -qE '^feat(\([^)]*\))?:' <<<"$subjects"; then
        bump=minor
    elif [ -n "$others" ] || grep -qE '^(fix|perf|refactor|revert)(\([^)]*\))?:' <<<"$subjects"; then
        bump=patch
    else
        exit 0
    fi
fi

case "$bump" in
    major) major=$((major + 1)); minor=0; patch=0 ;;
    minor) minor=$((minor + 1)); patch=0 ;;
    patch) patch=$((patch + 1)) ;;
    *) echo "Unknown bump: $bump" >&2; exit 1 ;;
esac

echo "v$major.$minor.$patch"
