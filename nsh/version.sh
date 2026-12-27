#!/usr/bin/env bash
# Prints the version of the app, which is the one in `nsh.json`, after checking the places
# that repeat it. Android refuses an update whose `build` is not larger.
set -euo pipefail
cd "$(dirname "$0")"
version=$(jq -r .version nsh.json)
build=$(jq -r .build nsh.json)
IFS=. read -r major minor patch <<< "$version"
expected=$((major * 1000000 + minor * 1000 + patch))
fail() { echo "$1" >&2; exit 1; }
[ "$build" = "$expected" ] || fail "nsh.json: build is $build, and $version asks for $expected"
for file in Cargo.toml host/Cargo.toml; do
  found=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$file" | head -1)
  [ "$found" = "$version" ] || fail "nsh/$file: version is $found, and nsh.json has $version"
done
echo "$version $build"
