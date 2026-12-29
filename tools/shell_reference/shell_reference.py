#!/usr/bin/env python3
"""Shell finite element reference for lipped channels in uniform compression (RFC 0020, 3.3).

Two models, both in CalculiX (https://www.calculix.de, command `ccx`), with S8R elements on the
mid-line of the section, its real corners (inner radius = t) and E = 200 GPa, nu = 0.3:

  buckling   linear buckling of a bar as long as one half-wave, its ends held in their plane and
             free to warp, as in the finite strip method. Every mode is resolved into half-sine
             waves along the bar. The lowest one with a single half-wave is the critical load.
  collapse   largest load of a bar with imperfections, large displacements and yielding.

  shell_reference.py buckling H B D T LENGTH [--refine 2]
  shell_reference.py collapse H B D T LENGTH LOCAL_LENGTH --level 50 --local-sign 1
  shell_reference.py table DATA.csv        runs every section of the table again (hours)

Units: mm, N and MPa; loads are printed in kN.
"""

import argparse
import csv
import math
import os
import re
import subprocess
import tempfile
import time
from pathlib import Path

import numpy as np

E, NU = 200_000.0, 0.3
FY = 300.0
# Amplitudes over t of the local and distortional imperfections that are not exceeded in 50 %, 75 %
# and 95 % of the sections measured. Source: Zeinoddini and Schafer (2012), Table 1.
IMPERFECTIONS = {50: (0.31, 0.75), 75: (0.54, 1.14), 95: (1.02, 3.06)}


def midline(h, b, d, t, refine=1):
    """Nodes of the mid-line, from one lip to the other, two per quadratic element."""
    r = 1.5 * t  # radius of the mid-line, the inner one being t
    c = 2.0 * t  # where the flat parts start, from the outer face
    o = t / 2.0
    points = []

    def line(p, q, elements):
        for i in range(2 * elements):
            f = i / (2 * elements)
            points.append((p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f))

    def corner(x, y, start, end):
        elements = 2 * refine
        for i in range(2 * elements):
            a = math.radians(start + (end - start) * i / (2 * elements))
            points.append((x + r * math.cos(a), y + r * math.sin(a)))

    lip, flange, web = 2 * refine, 6 * refine, 14 * refine
    line((b - o, d), (b - o, c), lip)
    corner(b - c, c, 0, -90)
    line((b - c, o), (c, o), flange)
    corner(c, c, -90, -180)
    line((o, c), (o, h - c), web)
    corner(c, h - c, 180, 90)
    line((c, h - o), (b - c, h - o), flange)
    corner(b - c, h - c, 90, 0)
    line((b - o, h - c), (b - o, h - d), lip)
    points.append((b - o, h - d))
    return np.array(points)


class Mesh:
    """S8R elements over a mid-line, `rows` of them along the bar."""

    def __init__(self, across, rows, position):
        """`position(i, s)` gives x, y, z of node i of the mid-line at the fraction s of the bar."""
        self.across, self.rows = across, rows
        self.id = {}
        self.lines = ["*NODE"]
        for j in range(2 * rows + 1):
            for i in range(across):
                if i % 2 and j % 2:
                    continue  # the middle of an element has no node
                self.id[i, j] = len(self.id) + 1
                x, y, z = position(i, j / (2 * rows))
                self.lines.append(f"{self.id[i, j]},{x:.8f},{y:.8f},{z:.8f}")
        self.lines.append("*ELEMENT,TYPE=S8R,ELSET=S")
        ring = [(0, 0), (2, 0), (2, 2), (0, 2), (1, 0), (2, 1), (1, 2), (0, 1)]
        number = 0
        for j in range(0, 2 * rows, 2):
            for i in range(0, across - 1, 2):
                number += 1
                nodes = ",".join(str(self.id[i + a, j + c]) for a, c in ring)
                self.lines.append(f"{number},{nodes}")

    def row(self, j):
        return [self.id[i, j] for i in range(self.across)]


def even(n):
    return n - n % 2


def ccx(job, threads=1):
    env = dict(os.environ, OMP_NUM_THREADS=str(threads))
    return subprocess.Popen(
        ["ccx", "-i", job.name],
        cwd=job.parent,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def buckling_modes(h, b, d, t, length, refine=1, modes=30):
    """(load in kN, half-waves along the bar, purity, shape of the section) of each mode."""
    section = midline(h, b, d, t, refine)
    across = len(section)
    rows = 2 * math.ceil(length * refine / 32.0)
    mesh = Mesh(across, rows, lambda i, s: (*section[i], length * s))

    # Consistent nodal forces of a uniform stress, 1 kN in total.
    share = np.zeros(across)
    area, centroid = 0.0, np.zeros(2)
    for i in range(0, across - 1, 2):
        p = section[i : i + 3]
        side = np.linalg.norm(p[1] - p[0]) + np.linalg.norm(p[2] - p[1])
        w = np.array([1.0, 4.0, 1.0]) / 6.0 * side * t
        share[i : i + 3] += w
        area += side * t
        centroid += w @ p
    centroid /= area
    stress = 1000.0 / area

    ends = [(0, 1.0), (2 * rows, -1.0)]
    deck = mesh.lines + [
        "*MATERIAL,NAME=STEEL",
        "*ELASTIC",
        f"{E},{NU}",
        "*SHELL SECTION,ELSET=S,MATERIAL=STEEL",
        f"{t}",
        "*NSET,NSET=ALL,GENERATE",
        f"1,{len(mesh.id)}",
        "*BOUNDARY",
    ]
    deck += [f"{n},1,2" for j, _ in ends for n in mesh.row(j)]
    # One node, only against the rigid body motion along the bar.
    deck.append(f"{mesh.id[even((across - 1) // 2), even(rows)]},3,3")
    deck += ["*STEP", "*BUCKLE", f"{modes},1e-4", "*CLOAD"]
    for j, sign in ends:
        deck += [f"{n},3,{sign * stress * f:.10g}" for n, f in zip(mesh.row(j), share)]
    # The ends follow the transverse expansion of the uniform stress, and so do not disturb it.
    deck.append("*BOUNDARY")
    for j, _ in ends:
        for i, n in enumerate(mesh.row(j)):
            for k in (0, 1):
                u = NU * stress / E * (section[i][k] - centroid[k])
                deck.append(f"{n},{k + 1},{k + 1},{u:.10g}")
    deck += ["*NODE PRINT,NSET=ALL", "U", "*END STEP"]

    with tempfile.TemporaryDirectory() as folder:
        job = Path(folder) / "buckling"
        job.with_suffix(".inp").write_text("\n".join(deck) + "\n")
        ccx(job).wait()
        text = job.with_suffix(".dat").read_text()

    table = re.search(r"FACTOR.*?\n\s*\n(.*?)\n\s*\n", text + "\n\n", re.S).group(1)
    loads = [float(x.split()[1]) for x in table.splitlines() if len(x.split()) == 2]
    shapes = []
    for block in re.split(r"displacements[^\n]*\n", text)[1:]:
        u = np.zeros((len(mesh.id) + 1, 3))
        for line in block.splitlines():
            v = line.split()
            if len(v) == 4 and v[0].isdigit():
                u[int(v[0])] = [float(x) for x in v[1:]]
        shapes.append(u)

    # Resolve each mode into sin(m·pi·z/L), at the rows of corner nodes. These cannot tell more
    # half-waves than rows.
    nodes = np.array([mesh.row(j) for j in range(0, 2 * rows + 1, 2)])
    z = np.arange(rows + 1) / rows
    result = []
    for load, u in zip(loads, shapes[-len(loads) :]):
        moved = u[nodes][:, :, :2]
        waves = [np.tensordot(np.sin(m * np.pi * z), moved, 1) for m in range(1, min(rows, 40))]
        weight = np.array([(w**2).sum() for w in waves])
        m = int(weight.argmax())
        result.append((load, m + 1, weight[m] / weight.sum(), waves[m]))
    return result


def critical_load(*section, refine=1):
    """The lowest load with one half-wave along the bar, in kN."""
    return min(m[0] for m in buckling_modes(*section, refine=refine) if m[1] == 1)


def symmetric_shape(h, b, d, t, length):
    """Shape of the section in the first mode with one half-wave, largest displacement = 1."""
    modes = buckling_modes(h, b, d, t, length)
    shape = next(m[3] for m in modes if m[1] == 1 and m[2] > 0.85)
    shape = (shape + shape[::-1] * np.array([1.0, -1.0])) / 2.0
    return shape / np.sqrt((shape**2).sum(1)).max()


def collapse_load(h, b, d, t, length, local_length, level, local_sign, layers=2):
    """Largest load, in kN, of a long bar without global buckling.

    The model is one distortional half-wave between two crests and half of the section. Both ends
    are planes of symmetry with a uniform shortening, so that no end fixture disturbs the wave.
    The flanges open at one end and close at the other, whatever the sign of the distortional
    imperfection. What changes the case is how the local waves of the web meet them, and so
    `local_sign` (1 or -1) is the one to vary.
    """
    local, distortional = (a * t for a in IMPERFECTIONS[level])
    section = midline(h, b, d, t)
    middle = even((len(section) - 1) // 2)
    d_shape = symmetric_shape(h, b, d, t, length)[middle:]
    l_shape = symmetric_shape(h, b, d, t, local_length)[middle:]
    section = section[middle:]
    # Fixed senses: the tip of the flange outwards, the middle of the web towards +x.
    d_shape = d_shape * np.sign(d_shape[-1][1])
    l_shape = l_shape * np.sign(l_shape[0][0])
    waves = max(1, round(length / local_length))
    rows = max(2 * math.ceil(length / 36.0), 6 * waves)

    def position(i, s):
        x, y = (
            section[i]
            + distortional * d_shape[i] * math.cos(math.pi * s)
            + local_sign * local * l_shape[i] * math.cos(waves * math.pi * s)
        )
        return x, y, length * s

    mesh = Mesh(len(section), rows, position)
    bottom, top = mesh.row(0), mesh.row(2 * rows)
    web = [mesh.id[0, j] for j in range(2 * rows + 1)]
    corners = (bottom[0], top[0])
    shortening = 2.0 * FY / E * length

    deck = mesh.lines + [
        "*MATERIAL,NAME=STEEL",
        "*ELASTIC",
        f"{E},{NU}",
        "*PLASTIC",
        f"{FY},0.",
        f"{FY + 2.0},0.1",
        "*SHELL SECTION,ELSET=S,COMPOSITE",
    ]
    deck += [f"{t / layers:.10g},,STEEL"] * layers
    deck += ["*NSET,NSET=TOP"] + [f"{n}," for n in top]
    deck += ["*NSET,NSET=BOTTOM"] + [f"{n}," for n in bottom]
    deck += ["*BOUNDARY"] + [f"{n},2,2" for n in web]
    deck += [f"{n},{k},{k}" for n in web if n not in corners for k in (4, 6)]
    deck += ["BOTTOM,3,3", "BOTTOM,4,5", "TOP,4,5"] + [f"{n},6,6" for n in corners]
    deck += [f"{mesh.id[0, even(rows)]},1,1"]
    deck += ["*STEP,NLGEOM,INC=300", "*STATIC", "0.05,1.,1e-5,0.05"]
    deck += ["*BOUNDARY", f"TOP,3,3,{-shortening:.8g}"]
    deck += ["*NODE PRINT,NSET=BOTTOM,TOTALS=ONLY", "RF", "*END STEP"]

    with tempfile.TemporaryDirectory() as folder:
        job = Path(folder) / "collapse"
        job.with_suffix(".inp").write_text("\n".join(deck) + "\n")
        output = job.with_suffix(".dat")

        def loads():
            text = output.read_text() if output.exists() else ""
            found = re.findall(r"total force.*?\n\s*\n\s*\S+\s+\S+\s+(\S+)\n", text)
            return [2.0 * float(f) / 1000.0 for f in found]  # half of the section

        run = ccx(job)
        while run.poll() is None:  # stop once the load has clearly dropped
            time.sleep(1.0)
            history = loads()
            if len(history) > 3 and history[-1] < 0.96 * max(history):
                run.kill()
                run.wait()
        history = loads()
    if len(history) < 2 or history[-1] >= max(history):
        raise RuntimeError("the load did not reach a maximum")
    return max(history)


def table(path):
    """Runs the sections of the table again and prints them with the new values."""
    with open(path, newline="") as file:
        rows = list(csv.DictReader(r for r in file if not r.startswith("#")))
    print(",".join(rows[0]))
    for row in rows:
        section = [float(row[k]) for k in ("h_mm", "b_mm", "lip_mm", "t_mm", "half_wavelength_mm")]
        row["shell_kN"] = f"{critical_load(*section, refine=2):.1f}"
        for level in (50, 95):
            local_length = float(row["local_half_wavelength_mm"])
            loads = [collapse_load(*section, local_length, level, sign) for sign in (1, -1)]
            row[f"collapse_{level}_kN"] = f"{min(loads):.1f}"
        print(",".join(row.values()), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("buckling", "collapse"):
        command = commands.add_parser(name)
        for argument in ("h", "b", "d", "t", "length"):
            command.add_argument(argument, type=float)
    commands.choices["buckling"].add_argument("--refine", type=int, default=2)
    command.add_argument("local_length", type=float)
    command.add_argument("--level", type=int, choices=IMPERFECTIONS, default=50)
    command.add_argument("--local-sign", type=int, choices=(1, -1), default=1)
    commands.add_parser("table").add_argument("data")
    a = parser.parse_args()
    if a.command == "table":
        table(a.data)
        return
    section = (a.h, a.b, a.d, a.t, a.length)
    if a.command == "buckling":
        print(f"{critical_load(*section, refine=a.refine):.2f} kN")
    else:
        print(f"{collapse_load(*section, a.local_length, a.level, a.local_sign):.1f} kN")


if __name__ == "__main__":
    main()
