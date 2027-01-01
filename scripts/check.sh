#!/usr/bin/env bash
# Verify everything this machine can verify. No network, no installs.
#   scripts/check.sh          full run: full test sizes, rewrites results/, the
#                             numbers in README.md and docs/architecture.md,
#                             and the figures in docs/img
#   scripts/check.sh --fast   short run: small test sizes, changes no files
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

step "rust build and tests ($([ $FAST = 1 ] && echo fast || echo full))"
LOG="$(mktemp)"
if cargo test --offline -j 2 --workspace >"$LOG" 2>&1; then
  awk '/^test result: ok/ { p += $4; i += $8 } END { printf "rust: ok (%d tests passed, %d ignored)\n", p, i }' "$LOG"
  rm -f "$LOG"
else
  cat "$LOG"
  rm -f "$LOG"
  echo "FAIL rust tests"
  exit 1
fi

step "board"
# Rebuilds every board file from the one source and the stored route into a
# scratch folder, checks the copper, and compares with what is in the repo.
$PY board/tools/build.py --check

step "fpga files"
$PY scripts/fpga.py --check

if [ $FAST = 0 ]; then
  step "numbers"
  $PY scripts/size.py
  $PY scripts/numbers.py
  $PY scripts/figures.py
fi

step "documents"
$PY scripts/checkdocs.py

printf '\ncheck.sh: all passed (%s)\n' "$([ $FAST = 1 ] && echo fast || echo full)"
