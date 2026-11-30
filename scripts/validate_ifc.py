"""Validate an IFC file exported by StructureCraft with IfcOpenShell.

Used in CI only: IfcOpenShell is an independent, open-source reference, never a build or
runtime dependency of StructureCraft.

Checks: schema and EXPRESS rules; every beam, column and member is contained in a storey, has
a material and the StructureCraft property set; its body geometry builds and its volume equals
the profile area times its length (within 0.5 %). Every reinforcing bar is aggregated to a
concrete element, has a material, a mark in Tag and a positive diameter and length, and its
swept-disk geometry builds with the volume of its cross-section along its centreline (within 1 %).

Usage: python scripts/validate_ifc.py model.ifc
"""

import math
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


def curve_length(curve):
    """Length of a polyline or of an indexed poly curve of lines and three-point arcs."""
    if curve.is_a("IfcPolyline"):
        pts = [p.Coordinates for p in curve.Points]
        return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))
    pts = curve.Points.CoordList
    if not curve.Segments:
        return sum(math.dist(a, b) for a, b in zip(pts, pts[1:]))
    total = 0.0
    for seg in curve.Segments:
        ix = [pts[i - 1] for i in seg.wrappedValue]
        if seg.is_a("IfcArcIndex"):
            a, m, b = ix
            sa, sb, sc = math.dist(a, m), math.dist(m, b), math.dist(a, b)
            s = (sa + sb + sc) / 2
            area = math.sqrt(max(s * (s - sa) * (s - sb) * (s - sc), 0.0))
            radius = sa * sb * sc / (4 * area)
            # each half of the arc subtends 2·asin(chord / 2R)
            total += radius * 2 * (math.asin(min(sa / (2 * radius), 1)) + math.asin(min(sb / (2 * radius), 1)))
        else:
            total += sum(math.dist(p, q) for p, q in zip(ix, ix[1:]))
    return total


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
    # bars are thin: the default mesh's polygonal cross-section loses about 1 % of their volume
    fine = ifcopenshell.geom.settings()
    fine.set("mesher-linear-deflection", 1e-5)
    fine.set("mesher-angular-deflection", 0.05)
    bars = model.by_type("IfcReinforcingBar")
    for bar in bars:
        name = f"IfcReinforcingBar {bar.Name}"
        host = ifcopenshell.util.element.get_aggregate(bar)
        if host is None or host.is_a() not in ELEMENTS:
            errors.append(f"{name}: not aggregated to a concrete element")
        if ifcopenshell.util.element.get_material(bar) is None:
            errors.append(f"{name}: no material")
        if not bar.Tag:
            errors.append(f"{name}: no mark in Tag")
        if not (bar.NominalDiameter or 0) > 0 or not (bar.BarLength or 0) > 0:
            errors.append(f"{name}: no diameter or length")
            continue
        try:
            shape = ifcopenshell.geom.create_shape(fine, bar)
        except Exception as ex:  # noqa: BLE001 - report every failure
            errors.append(f"{name}: geometry failed ({ex})")
            continue
        volume = ifcopenshell.util.shape.get_volume(shape.geometry)
        disk = [i for r in bar.Representation.Representations for i in r.Items if i.is_a("IfcSweptDiskSolid")]
        if disk:
            length = curve_length(disk[0].Directrix)
            expected = math.pi * disk[0].Radius ** 2 * length
            if abs(volume - expected) > 0.01 * expected:
                errors.append(f"{name}: volume {volume:.3e} m3, expected {expected:.3e}")
    for message in errors:
        print("ERROR", message)
    print(f"{len(elements)} elements, {len(bars)} bars, {len(errors)} errors")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
