#!/usr/bin/env bash
# Build and open the live microscope.  scripts/demo.sh [port]
set -euo pipefail
cd "$(dirname "$0")/.."
PORT="${1:-7432}"
cargo build --offline -j 2 -p microscope
URL="http://127.0.0.1:$PORT/"
# Open the browser once the server has had time to build the controller.
(
  sleep 3
  if command -v cmd.exe >/dev/null 2>&1; then cmd.exe /c start "" "$URL"
  elif command -v open >/dev/null 2>&1; then open "$URL"
  elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$URL"
  fi
) >/dev/null 2>&1 &
exec cargo run --offline -q -p microscope -- "$PORT"
