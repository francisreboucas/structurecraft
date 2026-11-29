"""Validate an IFC file exported by StructureCraft with IfcOpenShell.

Used in CI only: IfcOpenShell is an independent, open-source reference, never a build or
runtime dependency of StructureCraft.

Checks: schema and EXPRESS rules; every beam, column and member is contained in a storey, has
a material and the StructureCraft property set; its body geometry builds and its volume equals
the profile area times its length (within 0.5 %).

Usage: python scripts/validate_ifc.py model.ifc
"""

import sys

import ifcopenshell
import ifcopenshell.geom
import ifcopenshell.util.element
import ifcopenshell.util.shape
import ifcopenshell.validate

ELEMENTS = ("IfcBeam", "IfcColumn", "IfcMember", "IfcSlab", "IfcFooting")


def profile_area(profile):
    if profile.is_a("IfcRectangleProfileDef"):
        return profile.XDim * profile.YDim
    if profile.is_a("IfcIShapeProfileDef"):
        b, d, tw, tf = profile.OverallWidth, profile.OverallDepth, profile.WebThickness, profile.FlangeThickness
        return 2 * b * tf + (d - 2 * tf) * tw
    return None


def main(path):
    errors = []
    model = ifcopenshell.open(path)
    print(f"{path}: schema {model.schema}, {len(list(model))} instances")
    logger = ifcopenshell.validate.json_logger()
    ifcopenshell.validate.validate(model, logger, express_rules=True)
    for statement in logger.statements:
        errors.append(f"validation: {statement.get('message', statement)}")

    settings = ifcopenshell.geom.settings()
    elements = [e for t in ELEMENTS for e in model.by_type(t)]
    if not elements:
        errors.append("no structural elements")
    for e in elements:
        name = f"{e.is_a()} {e.Name}"
        container = ifcopenshell.util.element.get_container(e)
        if container is None or not container.is_a("IfcBuildingStorey"):
            errors.append(f"{name}: not contained in a storey")
        if ifcopenshell.util.element.get_material(e) is None:
            errors.append(f"{name}: no material")
        if "StructureCraft" not in ifcopenshell.util.element.get_psets(e):
            errors.append(f"{name}: no StructureCraft property set")
        try:
            shape = ifcopenshell.geom.create_shape(settings, e)
        except Exception as ex:  # noqa: BLE001 - report every failure
            errors.append(f"{name}: geometry failed ({ex})")
            continue
        volume = ifcopenshell.util.shape.get_volume(shape.geometry)
        solid = [i for r in e.Representation.Representations for i in r.Items if i.is_a("IfcExtrudedAreaSolid")]
        if solid:
            area = profile_area(solid[0].SweptArea)
            if area:
                expected = area * solid[0].Depth
                if abs(volume - expected) > 0.005 * expected:
                    errors.append(f"{name}: volume {volume:.6f} m3, expected {expected:.6f}")
    for message in errors:
        print("ERROR", message)
    print(f"{len(elements)} elements, {len(errors)} errors")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
