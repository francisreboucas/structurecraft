"""Run reference TrussPy models and dump model + results as JSON fixtures for the Rust port.

usage: python gen_fixtures.py OUT_DIR
"""

import json
import os
import sys

import numpy as np
import trusspy as tp


def mat(mtype, mprop):
    if mtype == 1:
        return {"type": "elastic", "youngs_modulus": float(mprop[0])}
    return {
        "type": "elasto_plastic_isotropic",
        "youngs_modulus": float(mprop[0]),
        "hardening_modulus": float(mprop[1]),
        "yield_stress": float(mprop[2]),
    }


def per_step(v):
    if isinstance(v, tuple) and len(v) > 0 and isinstance(v[0], (tuple, list)):
        return [list(x) for x in v]
    if isinstance(v, tuple):
        return list(v)
    return v


def export(M, name, out, settings_extra=None):
    S = M.Settings
    nsteps = S.nsteps
    model = {
        "nodes": [
            {"label": int(l), "coord": [float(c) for c in X]}
            for l, X in zip(M.Nodes.labels, M.Nodes.coords)
        ],
        "elements": [
            {
                "label": int(l),
                "conn": [int(c) for c in conn],
                "area": float(g[0]),
                "material": mat(int(mt), mp),
            }
            for l, conn, g, mt, mp in zip(
                M.Elements.labels,
                M.Elements.conns,
                M.Elements.geometric_properties,
                M.Elements.mat_type,
                M.Elements.material_properties,
            )
        ],
        "boundaries": [
            {"node": int(n), "free": [bool(v) for v in vals]}
            for n, vals in zip(M.Boundaries.Unodes, M.Boundaries.Uvalues)
            if not all(vals)
        ],
        "forces": [
            {
                "node": int(n),
                "steps": [
                    [float(x) for x in f[3 * s : 3 * s + 3]] for s in range(nsteps)
                ],
            }
            for n, f in zip(M.ExtForces.nodes, M.ExtForces.forces)
            if np.any(f != 0)
        ],
    }
    settings = {
        "incs": list(S.incs) if isinstance(S.incs, tuple) else int(S.incs),
        "stepcontrol": bool(S.stepcontrol),
        "maxfac": float(S.maxfac),
        "minfac": float(S.minfac),
        "increase": float(S.increase),
        "reduce": float(S.reduce),
        "dxtol": float(S.dxtol),
        "ftol": float(S.ftol),
        "xtol": float(S.xtol),
        "cycl": int(S.cycl),
        "nfev": int(S.nfev),
        "du": float(S.du),
        "dlpf": float(S.dlpf),
        "j_pre": bool(S.j_pre),
        "j_fixed": bool(S.j_fixed),
    }
    if S.j0 is not None:
        settings["j0"] = int(S.j0)
    xl = S.xlimit
    if isinstance(xl[0], tuple):
        settings["xlimit"] = [
            None if np.isinf(x[1]) else {"component": int(x[0]), "max": float(x[1])}
            for x in xl
        ]
    elif not np.isinf(xl[1]):
        settings["xlimit"] = {"component": int(xl[0]), "max": float(xl[1])}
    model["settings"] = settings

    R = M.Results.R
    expected = {
        "step_lpf_end": [float(x) for x in M.Results.step_lpf_end],
        "increments": [
            {
                "lpf": float(r.lpf),
                "u": r.U.tolist(),
                "r": r.r.tolist(),
                "element_force": r.element_force.flatten().tolist(),
                "element_stress": r.element_stress.flatten().tolist(),
                "stretch": r.stretch.flatten().tolist(),
            }
            for r in R
        ],
    }
    with open(os.path.join(out, name + ".json"), "w") as fh:
        json.dump({"model": model, "expected": expected}, fh, separators=(",", ":"))
    print(name, "increments:", len(R) - 1, "final lpf:", R[-1].lpf)


def nta_a():
    M = tp.Model(log=0)
    with M.Nodes as MN:
        MN.add_node(1, coord=(2.5, 0, 0))
        MN.add_node(2, coord=(-1.25, 1.25, 0))
        MN.add_node(3, coord=(1, 2, 0))
        MN.add_node(4, coord=(-0.5, 1.5, 1.5))
        MN.add_node(5, coord=(-2.5, 4.5, 2.5))
    with M.Elements as ME:
        ME.add_element(1, conn=(1, 4), gprop=[0.75])
        ME.add_element(2, conn=(2, 4), gprop=[1])
        ME.add_element(3, conn=(3, 4), gprop=[0.5])
        ME.add_element(4, conn=(3, 5), gprop=[0.75])
        ME.add_element(5, conn=(2, 5), gprop=[1])
        ME.add_element(6, conn=(4, 5), gprop=[1])
        ME.assign_etype("all", 1)
        ME.assign_mtype("all", 1)
        ME.assign_material("all", [1.0])
    with M.Boundaries as MB:
        MB.add_bound_U(1, (0, 0, 0))
        MB.add_bound_U(2, (0, 0, 0))
        MB.add_bound_U(3, (0, 0, 0))
        MB.add_bound_U(5, (1, 0, 1))
    with M.ExtForces as MF:
        MF.add_force(4, (1, 1, -1))
        MF.add_force(5, (-2, 0, -2))
    M.Settings.dlpf = 0.005
    M.Settings.du = 0.05
    M.Settings.incs = 163
    M.Settings.stepcontrol = True
    M.Settings.maxfac = 4
    M.Settings.dxtol = 1.25
    return M


def adv_a():
    M = tp.Model(log=0)
    with M.Nodes as MN:
        MN.add_node(1, coord=(-1.697, -1, 0))
        MN.add_node(2, coord=(0.000, -1, 0))
        MN.add_node(3, coord=(1.697, -1, 0))
        MN.add_node(4, coord=(-1.697, 1, 0))
        MN.add_node(5, coord=(0.000, 1, 0))
        MN.add_node(6, coord=(1.697, 1, 0))
        MN.add_node(7, coord=(-1.414, 0, 1))
        MN.add_node(8, coord=(0.000, 0, 1))
        MN.add_node(9, coord=(1.414, 0, 1))
    with M.Elements as ME:
        for i, c in enumerate(
            [(1, 7), (4, 7), (2, 8), (5, 8), (3, 9), (6, 9), (7, 8), (8, 9),
             (1, 8), (4, 8), (3, 8), (6, 8)]
        ):
            ME.add_element(i + 1, conn=c, gprop=[1.0])
        ME.assign_material("all", [1.0])
    with M.Boundaries as MB:
        for n in range(1, 7):
            MB.add_bound_U(n, (0, 0, 0))
    with M.ExtForces as MF:
        MF.add_force(7, (0, 0, -1.5))
        MF.add_force(8, (0, 0, -1.0))
        MF.add_force(9, (0, 0, -1.5))
    M.Settings.dlpf = 0.05
    M.Settings.du = 0.05
    M.Settings.incs = 132
    return M


def e10x():
    M = tp.Model(log=0)
    M.Settings.du = 0.05
    M.Settings.dlpf = 0.05
    M.Settings.incs = (40, 40, 40, 40)
    M.Settings.xlimit = (1, 1)
    M.Settings.nsteps = 4
    nodes = [tp.Node(i + 1, (0, 0, -i)) for i in range(6)]
    elems = [
        tp.Element(i + 1, [i + 1, i + 2], material_properties=[1, 0.1, 0.1],
                   geometric_properties=[1], mat_type=2)
        for i in range(5)
    ]
    bounds = [tp.BoundaryU(1, (0, 0, 0))] + [
        tp.BoundaryU(i, (0, 0, 1)) for i in range(2, 7)
    ]
    forces = [
        tp.ExternalForce(i + 1, (0, 0, -i, 0, 0, i, 0, 0, -i, 0, 0, i))
        for i in range(6)
    ]
    M.Nodes.add_nodes(nodes)
    M.Elements.add_elements(elems)
    M.Boundaries.add_bounds_U(bounds)
    M.ExtForces.add_forces(forces)
    return M


def von_mises():
    """Shallow two-bar truss (von Mises truss): snap-through, needs path following."""
    M = tp.Model(log=0)
    with M.Nodes as MN:
        MN.add_node(1, coord=(0, 0, 0))
        MN.add_node(2, coord=(1, 0, 0.25))
        MN.add_node(3, coord=(2, 0, 0))
    with M.Elements as ME:
        ME.add_element(1, conn=(1, 2), gprop=[1])
        ME.add_element(2, conn=(2, 3), gprop=[1])
        ME.assign_material("all", [1])
    with M.Boundaries as MB:
        MB.add_bound_U(1, (0, 0, 0))
        MB.add_bound_U(2, (0, 0, 1))
        MB.add_bound_U(3, (0, 0, 0))
    with M.ExtForces as MF:
        MF.add_force(2, (0, 0, -1))
    M.Settings.incs = 60
    M.Settings.du = 0.02
    M.Settings.dlpf = 0.002
    M.Settings.stepcontrol = True
    M.Settings.xlimit = (1, 0.6)
    return M


def von_mises_plastic():
    """Von Mises truss with elastic-plastic bars, fixed control component (displacement)."""
    M = tp.Model(log=0)
    with M.Nodes as MN:
        MN.add_node(1, coord=(0, 0, 0))
        MN.add_node(2, coord=(1, 0, 0.5))
        MN.add_node(3, coord=(2, 0, 0))
    with M.Elements as ME:
        ME.add_element(1, conn=(1, 2), gprop=[1])
        ME.add_element(2, conn=(2, 3), gprop=[1])
        ME.assign_material("all", [1, 0.1, 0.02], mtype=2)
    with M.Boundaries as MB:
        MB.add_bound_U(1, (0, 0, 0))
        MB.add_bound_U(2, (0, 0, 1))
        MB.add_bound_U(3, (0, 0, 0))
    with M.ExtForces as MF:
        MF.add_force(2, (0, 0, -1))
    M.Settings.incs = 40
    M.Settings.du = 0.025
    M.Settings.dlpf = 0.01
    M.Settings.j0 = -1
    M.Settings.j_fixed = True
    return M


def stiffness_example():
    M = tp.Model(log=0)
    with M.Nodes as MN:
        MN.add_node(1, coord=(0, 0, 0))
        MN.add_node(2, coord=(1, 0, 1))
        MN.add_node(3, coord=(2, 0, 0))
    with M.Elements as ME:
        ME.add_element(1, conn=(1, 2), gprop=[1])
        ME.add_element(2, conn=(2, 3), gprop=[1])
        ME.assign_material("all", [1])
    with M.Boundaries as MB:
        MB.add_bound_U(1, (0, 0, 0))
        MB.add_bound_U(2, (0, 0, 1))
        MB.add_bound_U(3, (0, 0, 0))
    with M.ExtForces as MF:
        MF.add_force(2, (0, 0, -1))
    M.Elements.assign_geometries("all", [2, 3])
    M.Settings.incs = 1
    return M


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for name, build in [
        ("nta_a", nta_a),
        ("adv_a", adv_a),
        ("e10x", e10x),
        ("von_mises", von_mises),
        ("von_mises_plastic", von_mises_plastic),
        ("stiffness_example", stiffness_example),
    ]:
        M = build()
        M.build()
        M.run()
        export(M, name, out)
