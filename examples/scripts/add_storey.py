"""Adds a storey on top of the building: a level and a column above each column that reaches
the top level, with the same section and material. One transaction, so one undo.

    stcad script run project.stcad examples/scripts/add_storey.py -- 3.2

The argument is the storey height in m (3.0 when omitted).
"""
import structurecraft as sc

height = float(sc.args[0]) if sc.args else 3.0

model = sc.model()
levels = sorted(model["levels"].values(), key=lambda l: l["elevation"])
if not levels:
    raise SystemExit("the model has no levels")
top = levels[-1]["elevation"]
new_top = top + height
name = f"Level {len(levels)}"


def xyz(p):
    return [p["x"], p["y"], p["z"]]


with sc.batch(f"add storey {name}"):
    sc.run("create_level", name=name, elevation=new_top)
    n = 0
    for e in model["elements"].values():
        k = e["kind"]
        if k.get("category") != "member" or k["kind"] != "column":
            continue
        a, b = xyz(k["axis"]["start"]), xyz(k["axis"]["end"])
        foot, head = (a, b) if a[2] < b[2] else (b, a)
        if abs(head[2] - top) > 1e-6:
            continue
        n += 1
        sc.run("create_member", kind="column", start=head, end=head[:2] + [new_top],
               material=e["material"]["grade"], section=k["section"], level=name,
               rotation=k.get("rotation", 0.0), name=f"{e.get('name') or 'C'}-{len(levels)}")

print(f"{name} at {new_top:.2f} m with {n} columns")
