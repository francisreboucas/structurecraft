#!/usr/bin/env bash
# End-to-end check of the CLI: builds the example in every workspace, adds a grid, edits it
# (rotation, releases, move, undo/redo), analyzes with every solver, runs the design checks
# with --fail-on-error and writes the HTML report.
#
# Usage: scripts/smoke.sh <path to stcad> <output folder>
set -euo pipefail

STCAD=${1:?path to the stcad binary}
OUT=${2:?output folder}
EXAMPLE="$(dirname "$0")/../examples/mixed-frame.json"
rm -rf "$OUT"
mkdir -p "$OUT"

"$STCAD" workspaces > "$OUT/workspaces.txt"

for ws in br-abnt us eu in; do
  f="$OUT/$ws.stcad"
  "$STCAD" new "$f" --name "Smoke $ws" --workspace "$ws"
  "$STCAD" apply "$f" "$EXAMPLE" --intent "Example frame"
  "$STCAD" grid add "$f" --x "0 5 1" --y "0 8"
  "$STCAD" member rotate "$f" C1 0
  "$STCAD" member rotate "$f" C1 90
  "$STCAD" member release "$f" SB1 pinned
  "$STCAD" member release "$f" SB1 rigid
  "$STCAD" member move "$f" B1 --from 0,8,3 --to 5,8,3
  "$STCAD" undo "$f"
  "$STCAD" redo "$f"
  # wind: a case of its own, a horizontal line load on a column and a joint load
  "$STCAD" load case "$f" W1 --nature wind
  "$STCAD" load add "$f" --element SC1 --case W1 --q 1.5 --dir x
  "$STCAD" load node "$f" --at 0,0,3 --case W1 --fx 5
  "$STCAD" validate "$f"
  "$STCAD" connection ls "$f" | grep -q "steel.base_plate"
  for solver in frame frame-pinned simple; do
    "$STCAD" --solver "$solver" analyze "$f" > "$OUT/$ws-analysis-$solver.txt"
  done
  "$STCAD" --json info "$f" > "$OUT/$ws-info.json"
  "$STCAD" report "$f" --out "$OUT/$ws-report.html"
done

# Brazil is the workspace with design codes: every check must pass on the example.
f="$OUT/br-abnt.stcad"
"$STCAD" check "$f" --code nbr8800 --fail-on-error | tee "$OUT/nbr8800.txt"
"$STCAD" check "$f" --code nbr6118 --fail-on-error | tee "$OUT/nbr6118.txt"
"$STCAD" --lang pt-BR check "$f" --code nbr8800 --explain SC1 > "$OUT/explain-SC1.txt"
grep -q "5.5.1.2" "$OUT/explain-SC1.txt"

# The other workspaces' steel and concrete codes pass on the example too.
"$STCAD" check "$OUT/us.stcad" --code aisc360 --fail-on-error | tee "$OUT/aisc360.txt"
"$STCAD" check "$OUT/eu.stcad" --code ec3 --fail-on-error | tee "$OUT/ec3.txt"
"$STCAD" check "$OUT/us.stcad" --code aci318 --fail-on-error | tee "$OUT/aci318.txt"
"$STCAD" check "$OUT/eu.stcad" --code ec2 --fail-on-error | tee "$OUT/ec2.txt"
"$STCAD" check "$OUT/in.stcad" --code is800 --fail-on-error | tee "$OUT/is800.txt"
"$STCAD" check "$OUT/in.stcad" --code is456 --fail-on-error | tee "$OUT/is456.txt"

# Another region's code is refused, not silently used.
if "$STCAD" check "$OUT/eu.stcad" --code nbr8800 2>/dev/null; then
  echo "error: nbr8800 accepted in the eu workspace" >&2
  exit 1
fi

# The journal keeps every change with its author.
"$STCAD" log "$f" --limit 50 > "$OUT/log.txt"
grep -q "Example frame" "$OUT/log.txt"

echo "smoke test passed"
