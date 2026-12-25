#!/usr/bin/env bash
# Prints the version of the workspace, or with `notes` what CHANGELOG.md says about it.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
if [ "${1:-}" != notes ]; then
  echo "$version"
  exit
fi
notes=$(awk -v head="## $version" '/^## /{own = $0 == head; next} own' CHANGELOG.md)
[ -n "${notes//[[:space:]]/}" ] || { echo "CHANGELOG.md has no section \"## $version\"" >&2; exit 1; }
echo "$notes"
