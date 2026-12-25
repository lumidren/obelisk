#!/usr/bin/env bash
# Verify everything this machine can verify. No network, no installs.
#   scripts/check.sh          full run
#   scripts/check.sh --fast   short run (small test sizes)
set -euo pipefail
cd "$(dirname "$0")/.."

FAST=0
for a in "$@"; do
  case "$a" in
    --fast) FAST=1 ;;
    *) echo "unknown option: $a" >&2; exit 2 ;;
  esac
done
export OBELISK_FAST=$FAST

if command -v py >/dev/null 2>&1; then PY="py -3.12"; else PY="python3"; fi

step() { printf '\n== %s\n' "$1"; }

step "documents"
$PY scripts/checkdocs.py

if [ -f Cargo.toml ]; then
  step "rust build and tests"
  cargo test --offline -j 2 --workspace -q
fi

printf '\ncheck.sh: all passed (%s)\n' "$([ $FAST = 1 ] && echo fast || echo full)"
