#!/usr/bin/env bash
# Writes a version into Cargo.toml, Cargo.lock and the changelog. The notes become its section when
# the changelog has no "## Unreleased". Usage: set-version.sh 0.2.0 [release-notes.md]
set -euo pipefail

version="$1"
notes="${2:-}"
heading="## $version ($(date -u +%F))"

sed -i -E "0,/^version = \".*\"/s//version = \"$version\"/" Cargo.toml
cargo update --workspace --quiet

if grep -q '^## Unreleased' CHANGELOG.md; then
    sed -i -E "s/^## Unreleased.*/$heading/" CHANGELOG.md
elif [ -n "$notes" ]; then
    { echo '# Changelog'; echo; echo "$heading"; echo; cat "$notes"; tail -n +2 CHANGELOG.md; } > CHANGELOG.new
    mv CHANGELOG.new CHANGELOG.md
fi
