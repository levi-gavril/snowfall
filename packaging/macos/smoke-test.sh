#!/usr/bin/env bash
# Starts a Snowfall binary in benchmark mode, waits for it to quit on its
# own and checks that it rendered frames. Usage: smoke-test.sh <binary> [seconds]
set -uo pipefail
BIN="$1"
SECS="${2:-5}"
REPORT="$HOME/Library/Application Support/Snowfall/bench.txt"
OUT="$(mktemp)"
rm -f "$REPORT"

"$BIN" --bench "$SECS" --fresh --no-tray --ignore-fullscreen >"$OUT" 2>&1 &
PID=$!
for _ in $(seq 1 $((SECS + 60))); do
  kill -0 "$PID" 2>/dev/null || break
  sleep 1
done
if kill -0 "$PID" 2>/dev/null; then
  kill -9 "$PID"
  cat "$OUT"
  echo "FAIL: Snowfall did not exit after ${SECS}s of benchmarking" >&2
  exit 1
fi
wait "$PID"
CODE=$?
cat "$OUT"
if [ "$CODE" -ne 0 ]; then
  echo "FAIL: Snowfall exited with code $CODE" >&2
  exit 1
fi
if ! grep -q "fps=" "$REPORT" 2>/dev/null; then
  echo "FAIL: no benchmark samples in $REPORT" >&2
  exit 1
fi
if ! awk 'match($0, /render= *[0-9.]+ms/) { if (substr($0, RSTART + 7, RLENGTH - 9) + 0 > 0) found = 1 } END { exit !found }' "$REPORT"; then
  echo "FAIL: Snowfall ran but drew nothing (render time 0 in every sample)" >&2
  exit 1
fi
echo "OK: Snowfall ran, rendered and quit cleanly"
