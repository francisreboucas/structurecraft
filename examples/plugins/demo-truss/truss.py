"""Example StructureCraft plugin package: a Warren truss component, a portal frame generator
and a CSV member list exporter. It shows the protocol (RFC 0009); the members are not
designed.

StructureCraft writes one JSON request per line on stdin and reads one JSON reply per line on
stdout. Every request has "protocol" and "method"; the reply is the method's result or
{"error": "..."}. Commands are the same JSON as `stcad apply` takes, in SI units (m).
"""
import csv
import io
import json
import math
import sys


def section(designation):
    return {"type": "catalog", "designation": designation}


def member(kind, name, a, b, sec, material, pinned=False):
    c = {"op": "create_member", "kind": kind, "start": a, "end": b,
         "section": section(sec), "material": material, "name": name}
    if pinned:
        c["releases"] = {"start": {"major": True, "minor": True},
                         "end": {"major": True, "minor": True}}
    return c


def lerp(a, b, t):
    return [a[i] + (b[i] - a[i]) * t for i in range(3)]


def expand_component(req):
    if req["component"] != "warren":
        raise ValueError(f"unknown component {req['component']}")
    p = req["params"]
    points = req["picks"]["points"]
    if len(points) < 2:
        raise ValueError("pick the two ends of the bottom chord")
    a, b = points[0], points[1]
    n, depth, name = p["panels"], p["depth"], req["name"]
    bottom = [lerp(a, b, i / n) for i in range(n + 1)]
    top = [[x, y, z + depth] for x, y, z in bottom]
    cmds = []
    for i in range(n):
        cmds.append(member("beam", f"{name}-BC{i + 1}", bottom[i], bottom[i + 1],
                           p["chord"], p["material"]))
        cmds.append(member("beam", f"{name}-TC{i + 1}", top[i], top[i + 1],
                           p["chord"], p["material"]))
        # diagonals alternate, so that they meet the chords in a zigzag
        lo, hi = (bottom[i], top[i + 1]) if i % 2 == 0 else (top[i], bottom[i + 1])
        cmds.append(member("brace", f"{name}-D{i + 1}", lo, hi, p["web"], p["material"],
                           pinned=True))
    for k, i in enumerate([0, n]):
        cmds.append(member("brace", f"{name}-V{k + 1}", bottom[i], top[i], p["web"],
                           p["material"], pinned=True))
    return {"commands": cmds, "parts": [c["name"] for c in cmds], "non_structural": []}


def free_prefix(model, base):
    """The first `base<k>` that no element's name starts with."""
    names = [e.get("name") or "" for e in model["elements"].values()]
    k = 1
    while any(n.startswith(f"{base}{k}-") for n in names):
        k += 1
    return f"{base}{k}"


def generate(req):
    if req["generator"] != "portal":
        raise ValueError(f"unknown generator {req['generator']}")
    p = req["params"]
    pre = free_prefix(req["model"], "PRT")
    span, h, mat = p["span"], p["height"], p["material"]
    cmds = []
    for j in range(p["bays"] + 1):
        y = j * p["spacing"]
        cmds.append(member("column", f"{pre}-C{j}A", [0, y, 0], [0, y, h], p["column"], mat))
        cmds.append(member("column", f"{pre}-C{j}B", [span, y, 0], [span, y, h], p["column"], mat))
        cmds.append(member("beam", f"{pre}-B{j}", [0, y, h], [span, y, h], p["beam"], mat))
        if j > 0:
            y0 = y - p["spacing"]
            for side, x in (("A", 0), ("B", span)):
                cmds.append(member("beam", f"{pre}-T{j}{side}", [x, y0, h], [x, y, h],
                                   p["beam"], mat, pinned=True))
    return {"commands": cmds}


def xyz(p):
    return [p["x"], p["y"], p["z"]] if isinstance(p, dict) else list(p)


def export(req):
    """The members as CSV: mark, kind, section, material, length and the largest utilization
    of the checks StructureCraft sent (the manifest asks for them with needs = ["checks"])."""
    if req["exporter"] != "csv":
        raise ValueError(f"unknown exporter {req['exporter']}")
    worst = {}
    for c in req.get("checks") or []:
        if c.get("status") != "not_applicable":
            worst[c["element"]] = max(worst.get(c["element"], 0.0), c["utilization"])
    rows = []
    for e in req["model"]["elements"].values():
        k = e["kind"]
        if k.get("category") != "member":
            continue
        a, b = xyz(k["axis"]["start"]), xyz(k["axis"]["end"])
        sec = k["section"]
        u = worst.get(e["id"])
        rows.append([e.get("name") or e["id"][:8], k["kind"],
                     sec.get("designation") or sec.get("type"), e["material"]["grade"],
                     f"{math.dist(a, b):.3f}", "" if u is None else f"{u:.3f}"])
    rows.sort(key=lambda r: r[0])
    out = io.StringIO()
    w = csv.writer(out, lineterminator="\n")
    w.writerow(["mark", "kind", "section", "material", "length_m", "utilization"])
    w.writerows(rows)
    return {"text": out.getvalue()}


METHODS = {"expand_component": expand_component, "generate": generate, "export": export}


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            method = METHODS.get(req.get("method"))
            if method is None:
                reply = {"error": f"unknown method {req.get('method')}"}
            else:
                reply = method(req)
        except Exception as ex:  # noqa: BLE001 - report every failure to StructureCraft
            reply = {"error": f"{type(ex).__name__}: {ex}"}
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
