#!/usr/bin/env bash
# Writes a version into Cargo.toml, Cargo.lock and the changelog. Usage: set-version.sh 0.2.0
set -euo pipefail

version="$1"
sed -i -E "0,/^version = \".*\"/s//version = \"$version\"/" Cargo.toml
cargo update --workspace --quiet
sed -i -E "s/^## Unreleased.*/## $version ($(date -u +%F))/" CHANGELOG.md
