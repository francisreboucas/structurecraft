"""Writes an IFC4 file authored with IfcOpenShell's API (not StructureCraft's exporter) in
millimetres: one storey, a steel W beam and two concrete columns, for the import test in CI.
The API takes placements and depths in metres and converts them; profiles are given in mm.

Usage: python scripts/make_foreign_ifc.py <out.ifc>
"""
import sys

import numpy as np
import ifcopenshell
import ifcopenshell.api


def main(path: str) -> None:
    model = ifcopenshell.file(schema="IFC4")
    project = ifcopenshell.api.run("root.create_entity", model, ifc_class="IfcProject", name="Foreign")
    ifcopenshell.api.run("unit.assign_unit", model)
    ctx = ifcopenshell.api.run("context.add_context", model, context_type="Model")
    body = ifcopenshell.api.run("context.add_context", model, context_type="Model", context_identifier="Body", target_view="MODEL_VIEW", parent=ctx)
    site = ifcopenshell.api.run("root.create_entity", model, ifc_class="IfcSite", name="Site")
    building = ifcopenshell.api.run("root.create_entity", model, ifc_class="IfcBuilding", name="Building")
    storey = ifcopenshell.api.run("root.create_entity", model, ifc_class="IfcBuildingStorey", name="Roof")
    storey.Elevation = 4000.0  # project unit: millimetre (IfcOpenShell default)
    ifcopenshell.api.run("aggregate.assign_object", model, relating_object=project, products=[site])
    ifcopenshell.api.run("aggregate.assign_object", model, relating_object=site, products=[building])
    ifcopenshell.api.run("aggregate.assign_object", model, relating_object=building, products=[storey])

    steel = ifcopenshell.api.run("material.add_material", model, name="A992")
    concrete = ifcopenshell.api.run("material.add_material", model, name="C28")  # a class the usa environment offers

    def element(cls, name, profile, depth, matrix, material):
        e = ifcopenshell.api.run("root.create_entity", model, ifc_class=cls, name=name)
        rep = ifcopenshell.api.run("geometry.add_profile_representation", model, context=body, profile=profile, depth=depth)
        ifcopenshell.api.run("geometry.assign_representation", model, product=e, representation=rep)
        ifcopenshell.api.run("geometry.edit_object_placement", model, product=e, matrix=matrix)
        ifcopenshell.api.run("spatial.assign_container", model, relating_structure=storey, products=[e])
        ifcopenshell.api.run("material.assign_material", model, products=[e], material=material)
        return e

    w = model.create_entity("IfcIShapeProfileDef", ProfileType="AREA", ProfileName="W250x25.3",
                            OverallWidth=102.0, OverallDepth=257.0, WebThickness=6.1, FlangeThickness=8.4)
    rect = model.create_entity("IfcRectangleProfileDef", ProfileType="AREA", ProfileName="30x50", XDim=300.0, YDim=500.0)
    # columns: extruded along global Z from z = 0 to 4 m
    for name, x in (("K1", 0.0), ("K2", 6.0)):
        m = np.eye(4)
        m[:3, 3] = [x, 0.0, 0.0]
        element("IfcColumn", name, rect, 4.0, m, concrete)
    # beam: local Z along global X (extrusion direction), local X = +Y so Y = Z × X points up
    m = np.eye(4)
    m[:3, 0] = [0.0, 1.0, 0.0]
    m[:3, 1] = [0.0, 0.0, 1.0]
    m[:3, 2] = [1.0, 0.0, 0.0]
    m[:3, 3] = [0.0, 0.0, 4.0]
    element("IfcBeam", "G1", w, 6.0, m, steel)
    model.write(path)
    print(path)


if __name__ == "__main__":
    main(sys.argv[1])
