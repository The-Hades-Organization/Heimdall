#!/usr/bin/env bash
# Turns this copy of the repository into the prototype: an app of its own, with its own
# folders, that may be on the same phone as Heimdall. Not to be committed.
set -euo pipefail
cd "$(dirname "$0")"
jq '.name = "Heimdall NSH" | .id += ".nsh"' nsh.json > nsh.json.new
mv nsh.json.new nsh.json
sed -i 's/^\[features\]$/&\ndefault = ["prototype"]/' Cargo.toml
grep -qx 'default = \["prototype"\]' Cargo.toml
