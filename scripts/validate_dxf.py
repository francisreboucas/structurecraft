"""Validate a DXF file exported by StructureCraft with ezdxf (CI only).

Checks that the file reads without errors, the line types used by the layers are defined and the
expected layers have entities. Usage: python scripts/validate_dxf.py drawing.dxf [LAYER,LAYER,...]
(default layers: GRID,MEMBERS,TEXT).
"""

import sys

import ezdxf
from ezdxf import recover


def main(path, layers=("GRID", "MEMBERS", "TEXT")):
    doc, auditor = recover.readfile(path)
    errors = [str(e) for e in auditor.errors]
    msp = doc.modelspace()
    kinds = {}
    for e in msp:
        kinds[e.dxftype()] = kinds.get(e.dxftype(), 0) + 1
    for layer in doc.layers:
        if layer.dxf.linetype not in doc.linetypes:
            errors.append(f"layer {layer.dxf.name}: undefined line type {layer.dxf.linetype}")
    used = {e.dxf.layer for e in msp}
    for needed in layers:
        if needed not in used:
            errors.append(f"no entity on layer {needed}")
    print(f"{path}: {doc.dxfversion}, {kinds}")
    for message in errors:
        print("ERROR", message)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], *([tuple(sys.argv[2].split(","))] if len(sys.argv) > 2 else [])))
