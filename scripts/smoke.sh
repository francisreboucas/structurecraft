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

# To look for a text in what stcad prints, write it to a file first ($OUT/last.txt) and grep the
# file. In `stcad ... | grep -q`, grep leaves at the first match, and stcad fails if it is still
# writing: with pipefail the script stops for nothing, or an `if` misses what it looks for.

"$STCAD" workspaces > "$OUT/workspaces.txt"

# The examples are written with Brazilian sections and materials. A project uses only what its
# environment offers (RFC 0014), so each workspace gets a copy with its own equivalents.
localize() { # localize <example> <workspace> <copy>
  case "$2" in
    us) map='s|"C30"|"C28"|g' ;;
    eu) map='s|"A572-50"|"S355"|g; s|"A36"|"S275"|g; s|"C30"|"C30/37"|g; s|"W250x25.3"|"IPE240"|g; s|"W200x46.1"|"HEB200"|g' ;;
    in) map='s|"A572-50"|"E350"|g; s|"A36"|"E250"|g; s|"C30"|"M30"|g' ;;
    *) map='' ;;
  esac
  sed -e "$map" "$1" > "$3"
}

for ws in br-abnt us eu in; do
  f="$OUT/$ws.stcad"
  "$STCAD" new "$f" --name "Smoke $ws" --workspace "$ws"
  localize "$EXAMPLE" "$ws" "$OUT/example-$ws.json"
  "$STCAD" apply "$f" "$OUT/example-$ws.json" --intent "Example frame"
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
  # member loads of RFC 0008: a point load, a partial load and a moment, listed by id
  "$STCAD" load add "$f" --element SB1 --case Q --kind point --q 10 --a 2
  "$STCAD" load add "$f" --element SB1 --case G --kind trapezoidal --q 0 --q2 4 --a 1 --b 5
  "$STCAD" load add "$f" --element SB1 --case Q --kind moment --q 5 --a 3 --dir local-z
  "$STCAD" load ls "$f" --element SB1 > "$OUT/$ws-loads.txt"
  test "$(grep -cE ' (point|moment|trapezoidal) ' "$OUT/$ws-loads.txt")" -eq 3
  "$STCAD" analyze "$f" > "$OUT/$ws-analysis-member-loads.txt"
  "$STCAD" buckling "$f" > "$OUT/$ws-buckling.txt"
  grep -q "^Critical: " "$OUT/$ws-buckling.txt"
  "$STCAD" --solver simple analyze "$f" > "$OUT/$ws-analysis-member-loads-simple.txt"
  # the example's checks must still pass: take them away again by their ids
  for id in $(awk '/ (point|moment|trapezoidal) / {print $1}' "$OUT/$ws-loads.txt"); do
    "$STCAD" load rm "$f" "$id"
  done
  test "$("$STCAD" load ls "$f" --element SB1 | grep -cE ' (point|moment|trapezoidal) ')" -eq 0
  # temperature and a support settlement (RFC 0008, phase 2), analysed and taken away again
  "$STCAD" load case "$f" T --nature variable
  "$STCAD" load case "$f" R --nature permanent
  "$STCAD" load temp "$f" --element SB1 --case T --dt 15 --dt-y -10
  "$STCAD" load settle "$f" --at 0,0,0 --case R --uz -5 --ry 1
  "$STCAD" load ls "$f" > "$OUT/$ws-loads-indirect.txt"
  grep -q "SC1 base" "$OUT/$ws-loads-indirect.txt"
  test "$(grep -cE ' (temperature|displacement) ' "$OUT/$ws-loads-indirect.txt")" -eq 2
  "$STCAD" analyze "$f" > "$OUT/$ws-analysis-indirect.txt"
  "$STCAD" --solver simple analyze "$f" > "$OUT/$ws-analysis-indirect-simple.txt"
  grep -q "temperature loads ignored" "$OUT/$ws-analysis-indirect-simple.txt"
  for id in $(awk '/ (temperature|displacement) / {print $1}' "$OUT/$ws-loads-indirect.txt"); do
    "$STCAD" load rm "$f" "$id"
  done
  "$STCAD" validate "$f"
  "$STCAD" connection ls "$f" > "$OUT/last.txt"
  grep -q "steel.base_plate" "$OUT/last.txt"
  for solver in frame frame-pinned simple; do
    "$STCAD" --solver "$solver" analyze "$f" > "$OUT/$ws-analysis-$solver.txt"
  done
  "$STCAD" --json info "$f" > "$OUT/$ws-info.json"
  "$STCAD" report "$f" --out "$OUT/$ws-report.html"
  "$STCAD" report "$f" --verify "$OUT/$ws-report.html"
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

# A floor with a slab (grillage) passes the concrete code of every workspace.
SLAB="$(dirname "$0")/../examples/slab-floor.json"
for pair in br-abnt:nbr6118 us:aci318 eu:ec2 in:is456; do
  ws=${pair%%:*}
  code=${pair##*:}
  sf="$OUT/slab-$ws.stcad"
  "$STCAD" new "$sf" --name "Slab $ws" --workspace "$ws"
  localize "$SLAB" "$ws" "$OUT/slab-$ws.json"
  "$STCAD" apply "$sf" "$OUT/slab-$ws.json" --intent "Slab floor"
  "$STCAD" check "$sf" --code "$code" --fail-on-error | tee "$OUT/slab-$code.txt"
  grep -q "S1" "$OUT/slab-$code.txt"
  # the same floor with shell elements (RFC 0023)
  "$STCAD" --slabs shell check "$sf" --code "$code" --fail-on-error > "$OUT/slab-shell-$code.txt"
  grep -q "S1" "$OUT/slab-shell-$code.txt"
  # a flat slab on columns (no beams): punching at every column
  ff="$OUT/flat-$ws.stcad"
  "$STCAD" new "$ff" --name "Flat $ws" --workspace "$ws"
  localize "$(dirname "$0")/../examples/flat-slab.json" "$ws" "$OUT/flat-$ws.json"
  "$STCAD" apply "$ff" "$OUT/flat-$ws.json" --intent "Flat slab"
  "$STCAD" check "$ff" --code "$code" --fail-on-error | tee "$OUT/flat-$code.txt"
  grep -q "punching" "$OUT/flat-$code.txt"
done
sf="$OUT/slab-cli.stcad"
"$STCAD" new "$sf" --name "Slab CLI"
"$STCAD" level add "$sf" --name "Level 1" --elevation 3
"$STCAD" slab add "$sf" --level "Level 1" --outline "0,0 4,0 4,3 0,3" --thickness 0.10 --material C25 --name S9 --loads "G=1 Q=2"
"$STCAD" member add "$sf" --kind column --from 0,0,0 --to 0,0,3 --material C25 --section 20x30 --name P9
"$STCAD" footing add "$sf" --column P9 --b 1.0 --l 1.0 --h 0.4 --material C25 --soil 200 --name F9
"$STCAD" validate "$sf"
# panel loads of RFC 0008 on the slab and on a wall: listed in words, analysed, deleted by id
"$STCAD" wall add "$sf" --from 6,0 --to 10,0 --base 0 --top 3 --t 0.2 --material C25 --name PAR9
"$STCAD" load case "$sf" H --nature variable
"$STCAD" load panel "$sf" --element S9 --case Q --kind point --at 2,1.5 --q 10
"$STCAD" load panel "$sf" --element S9 --case Q --kind line --polygon "0,1 4,1" --q 3 --q2 1
"$STCAD" load panel "$sf" --element S9 --case Q --polygon "0,0 2,0 2,1.5 0,1.5" --q 2.5
"$STCAD" load panel "$sf" --element PAR9 --case H --kind hydrostatic --gamma 10 --z0 3
"$STCAD" load panel "$sf" --element S9 --case Q --kind temperature --dt 10 --dt-t 5
if "$STCAD" load panel "$sf" --element S9 --case Q --kind point --at 9,9 --q 1 2>/dev/null; then
  echo "error: a point load outside the slab was accepted" >&2
  exit 1
fi
"$STCAD" load ls "$sf" > "$OUT/panel-loads.txt"
test "$(grep -cE ' (point|line|pressure|hydrostatic|temperature) ' "$OUT/panel-loads.txt")" -eq 5
grep -q "kN/m³" "$OUT/panel-loads.txt"
"$STCAD" analyze "$sf" > "$OUT/panel-analysis.txt"
for id in $(awk '/ (point|line|hydrostatic) / {print $1}' "$OUT/panel-loads.txt"); do
  "$STCAD" load rm "$sf" "$id"
done
test "$("$STCAD" load ls "$sf" | grep -cE ' (point|line|hydrostatic) ')" -eq 0
# sliding of a footing (RFC 0022): 100 kN down and 10 kN sideways on a cantilever column, over a
# footing of 32 kN. Friction holds the first column's footing; the second one's lets it slide.
fr="$OUT/friction.stcad"
"$STCAD" new "$fr" --name "Friction"
"$STCAD" member add "$fr" --kind column --from 0,0,0 --to 0,0,3 --material C25 --section 40x40 --name P1
"$STCAD" footing add "$fr" --column P1 --b 1.6 --l 1.6 --h 0.5 --material C25 --soil 200 --friction 0.5 --name FA
"$STCAD" load node "$fr" --at 0,0,3 --case G --fz=-100
"$STCAD" load node "$fr" --at 0,0,3 --case Q --fx 10
"$STCAD" check "$fr" --code nbr6118 --fail-on-error > "$OUT/friction.txt"
grep -qE '^FA .*Footing sliding .* OK ' "$OUT/friction.txt"
"$STCAD" member add "$fr" --kind column --from 6,0,0 --to 6,0,3 --material C25 --section 40x40 --name P2
"$STCAD" footing add "$fr" --column P2 --b 1.6 --l 1.6 --h 0.5 --material C25 --soil 200 --friction 0.05 --name FB
"$STCAD" load node "$fr" --at 6,0,3 --case G --fz=-100
"$STCAD" load node "$fr" --at 6,0,3 --case Q --fx 10
if "$STCAD" check "$fr" --code nbr6118 --fail-on-error > "$OUT/friction-slides.txt"; then
  echo "error: a footing that slides passed" >&2
  exit 1
fi
grep -qE '^FA .*Footing sliding .* OK ' "$OUT/friction-slides.txt"
grep -qE '^FB .*Footing sliding .* FAIL ' "$OUT/friction-slides.txt"
# automatic reinforcement design from scratch, then every check passes
"$STCAD" design "$OUT/flat-us.stcad" --code aci318
"$STCAD" check "$OUT/flat-us.stcad" --code aci318 --fail-on-error > "$OUT/flat-designed.txt"
"$STCAD" schedule "$OUT/slab-br-abnt.stcad" | tee "$OUT/schedule.txt"
grep -q "stirrups" "$OUT/schedule.txt"
for el in B1 C1 S1 F1; do
  "$STCAD" drawing "$OUT/slab-br-abnt.stcad" "$el" --out "$OUT/detail-$el.dxf"
  grep -q "REBAR" "$OUT/detail-$el.dxf"
done
for el in SB1 CN1 BP1; do
  "$STCAD" drawing "$OUT/br-abnt.stcad" "$el" --out "$OUT/shop-$el.dxf"
  grep -q "HOLES" "$OUT/shop-$el.dxf"
done
"$STCAD" bom "$OUT/slab-br-abnt.stcad" | tee "$OUT/bom.txt"
grep -q "kg/m³" "$OUT/bom.txt"
grep -q "m²/m³" "$OUT/bom.txt"
"$STCAD" --json bom "$OUT/br-abnt.stcad" > "$OUT/bom.json"
grep -q '"plates"' "$OUT/bom.json"
"$STCAD" clash "$OUT/slab-br-abnt.stcad" --fail-on-error

# Another region's code is refused, not silently used.
if "$STCAD" check "$OUT/eu.stcad" --code nbr8800 2>/dev/null; then
  echo "error: nbr8800 accepted in the eu workspace" >&2
  exit 1
fi

# IFC round trip: export the example and import it into an empty project.
"$STCAD" export "$OUT/br-abnt.stcad" "$OUT/roundtrip.ifc"
"$STCAD" new "$OUT/roundtrip.stcad" --name "Round trip"
"$STCAD" import "$OUT/roundtrip.stcad" "$OUT/roundtrip.ifc"
"$STCAD" ls "$OUT/roundtrip.stcad" > "$OUT/last.txt"
grep -q "W250x25.3" "$OUT/last.txt"
"$STCAD" ls "$OUT/roundtrip.stcad" > "$OUT/last.txt"
grep -q "25x40" "$OUT/last.txt"

# The journal keeps every change with its author.
"$STCAD" log "$f" --limit 50 > "$OUT/log.txt"
grep -q "Example frame" "$OUT/log.txt"

# An external design code (plugin) is used where an environment names it (RFC 0014, phase 7):
# an office environment based on usa that names demo-asd. Without the plugin it is still
# served, with ENV_MODULE_MISSING; with it, it checks the US frame when Python is available.
ENVS="$OUT/envs"
"$STCAD" env new usa-asd --from usa --dir "$ENVS"
sed -i.bak 's/^steel = .*/steel = "demo-asd:2024"/' "$ENVS/usa-asd/environment.toml"
rm -f "$ENVS/usa-asd/environment.toml.bak"
STCAD_ENVIRONMENTS="$ENVS" "$STCAD" env validate usa-asd 2> "$OUT/module.txt"
grep -q "ENV_MODULE_MISSING" "$OUT/module.txt"
if "$STCAD" check "$OUT/us.stcad" --code demo-asd 2>/dev/null; then
  echo "a code no environment of the project names was used" >&2; exit 1
fi
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then
  export STCAD_ENVIRONMENTS="$ENVS"
  cp "$OUT/us.stcad" "$OUT/us-asd.stcad"
  "$STCAD" project env update "$OUT/us-asd.stcad" --to usa-asd
  STCAD_PLUGINS="$(cd "$(dirname "$0")/../examples/plugins/demo-asd" && pwd)" \
    "$STCAD" check "$OUT/us-asd.stcad" --code demo-asd | tee "$OUT/plugin.txt"
  grep -q "SB1" "$OUT/plugin.txt"
  unset STCAD_ENVIRONMENTS
fi

# Plugin packages (RFC 0009) in a throwaway home: install, list, switch off, and a package's
# sections offered by the environment it extends, and by no other.
export STCAD_HOME="$OUT/home"
PKG="$OUT/pkg-shapes"
mkdir -p "$PKG/catalogs"
printf 'format = 2\nid = "smoke-shapes"\nversion = "1.0.0"\nname = "Smoke shapes"\ncatalogs = ["catalogs"]\n[[extends]]\nenvironment = "usa"\nlibraries = ["catalogs"]\n' > "$PKG/plugin.toml"
printf 'format = 2\nname = "Smoke"\nsource = "smoke"\nstatus = "illustrative"\n[[shape]]\ndesignation = "SMK100"\nd = 100.0\nbf = 50.0\ntw = 5.0\ntf = 8.0\n' > "$PKG/catalogs/smoke.toml"
"$STCAD" plugin check "$PKG"
"$STCAD" plugin install "$PKG"
"$STCAD" plugin list > "$OUT/last.txt"
grep -q "smoke-shapes.*enabled" "$OUT/last.txt"
"$STCAD" catalog --env usa > "$OUT/last.txt"
grep -q "SMK100" "$OUT/last.txt"
"$STCAD" catalog --env europe > "$OUT/last.txt"
if grep -q "SMK100" "$OUT/last.txt"; then echo "a plugin's sections are offered by an environment it does not extend" >&2; exit 1; fi
"$STCAD" plugin disable smoke-shapes
"$STCAD" plugin list > "$OUT/last.txt"
grep -q "smoke-shapes.*disabled" "$OUT/last.txt"
"$STCAD" catalog --env usa > "$OUT/last.txt"
if grep -q "SMK100" "$OUT/last.txt"; then echo "a disabled plugin's catalog is loaded" >&2; exit 1; fi
"$STCAD" plugin remove smoke-shapes
"$STCAD" plugin list --json > "$OUT/last.txt"
grep -q '"packages": \[\]' "$OUT/last.txt"

# A plugin's generator and component (Python): one transaction each; the project then opens
# and analyses without the plugin.
if command -v python3 >/dev/null 2>&1 || command -v python >/dev/null 2>&1; then
  "$STCAD" plugin install "$(cd "$(dirname "$0")/../examples/plugins/demo-truss" && pwd)"
  "$STCAD" new "$OUT/gen.stcad" --name "Generated"
  "$STCAD" plugin run "$OUT/gen.stcad" demo-truss:portal --param span=15 --param bays=2
  "$STCAD" ls "$OUT/gen.stcad" > "$OUT/last.txt"
  grep -q "PRT1-B2" "$OUT/last.txt"
  # a plugin exporter, chosen by the extension, with the checks it asks for (the portal
  # alone: the truss added next floats free, so nothing would be checked)
  "$STCAD" export "$OUT/gen.stcad" "$OUT/members.csv"
  grep -q "^PRT1-C0A,column,W200x46.1,A572-50,6.000,0\." "$OUT/members.csv"
  printf '[{"op":"create_component","spec":{"component":"plugin","plugin":"demo-truss","id":"warren","points":[[0,20,6],[15,20,6]],"params":{"panels":4}}}]' > "$OUT/truss.json"
  "$STCAD" apply "$OUT/gen.stcad" "$OUT/truss.json"
  "$STCAD" ls "$OUT/gen.stcad" > "$OUT/last.txt"
  grep -q "TRW1-D4" "$OUT/last.txt"
  "$STCAD" plugin remove demo-truss
  "$STCAD" analyze "$OUT/gen.stcad" > /dev/null
fi
unset STCAD_HOME

# Python scripts with the embedded interpreter: a dry run changes nothing, a run is one
# transaction per batch, and an error exits with 1 and its traceback.
"$STCAD" new "$OUT/script.stcad" --name "Scripted"
"$STCAD" apply "$OUT/script.stcad" "$(dirname "$0")/../examples/mixed-frame.json" > /dev/null
"$STCAD" script run "$OUT/script.stcad" "$(dirname "$0")/../examples/scripts/add_storey.py" --dry-run -- 3.2 > "$OUT/last.txt"
grep -q "Level 2 at 6.20 m with 4 columns" "$OUT/last.txt"
test "$("$STCAD" script eval "$OUT/script.stcad" "len(sc.elements('column'))")" = "4"
"$STCAD" script run "$OUT/script.stcad" "$(dirname "$0")/../examples/scripts/add_storey.py"
test "$("$STCAD" script eval "$OUT/script.stcad" "len(sc.elements('column'))")" = "8"
"$STCAD" script run "$OUT/script.stcad" "$(dirname "$0")/../examples/scripts/utilization.py" -- 0.5 > "$OUT/last.txt"
grep -q "members checked" "$OUT/last.txt"
printf 'import structurecraft as sc\nsc.element("nope")\n' > "$OUT/bad.py"
if "$STCAD" script run "$OUT/script.stcad" "$OUT/bad.py" 2> "$OUT/bad.txt"; then exit 1; fi
grep -q "no element matches 'nope'" "$OUT/bad.txt"

# Two people work on copies; merging brings the other's transactions in, once.
cp "$f" "$OUT/copy.stcad"
"$STCAD" level add "$OUT/copy.stcad" --name "Roof" --elevation 6
"$STCAD" level add "$f" --name "Mezzanine" --elevation 1.5
"$STCAD" merge "$f" "$OUT/copy.stcad" | tee "$OUT/merge.txt"
grep -q "1 transaction" "$OUT/merge.txt"
"$STCAD" info "$f" > "$OUT/last.txt"
grep -q "Roof" "$OUT/last.txt"
"$STCAD" merge "$f" "$OUT/copy.stcad" > "$OUT/last.txt"
grep -q "0 transaction" "$OUT/last.txt"

# Load case categories and combination settings (RFC 0007): stored, edited and listed, and the
# NBR 8681 combinations use them (steel self-weight 1.25 with the separated approach); cases
# without a category get a note.
cf="$OUT/combinations.stcad"
cp "$f" "$cf"
"$STCAD" combinations "$cf" > "$OUT/combinations-before.txt"
"$STCAD" --json combinations "$cf" > "$OUT/last.txt"
grep -q '"key": "note.nbr8681_uncategorized"' "$OUT/last.txt"
"$STCAD" load case "$cf" G --update --category self_weight_steel
"$STCAD" load case "$cf" E1 --category storage --psi2 0.8 --reverses-permanent
"$STCAD" load case "$cf" E1 --update --category commercial --clear psi2
if "$STCAD" load case "$cf" G2 --nature permanent --category residential 2>/dev/null; then
  echo "error: a variable category accepted on a permanent case" >&2
  exit 1
fi
"$STCAD" combinations "$cf" --approach grouped --exceptional-companions fire | tee "$OUT/combinations.txt"
grep -q "approach grouped · favourable twins auto · special false · special companions psi0 · exceptional companions fire" "$OUT/combinations.txt"
grep -q "case E1: variable, commercial, reverses permanent" "$OUT/combinations.txt"
grep -q "ELU1: 1.35G" "$OUT/combinations.txt"
"$STCAD" --json combinations "$cf" > "$OUT/combinations.json"
grep -q '"approach": "grouped"' "$OUT/combinations.json"
"$STCAD" --json info "$cf" > "$OUT/last.txt"
grep -q '"category": "self_weight_steel"' "$OUT/last.txt"
"$STCAD" undo "$cf"
"$STCAD" combinations "$cf" > "$OUT/last.txt"
grep -q "approach separated" "$OUT/last.txt"

echo "smoke test passed"
