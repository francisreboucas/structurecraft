"""Example StructureCraft design-code plugin: a simplified allowable stress check of steel beams
(bending stress M/W against 0.60·fy, shear stress V/(d·tw) against 0.40·fy). It shows the
protocol only: it is not a design code.

StructureCraft writes one JSON request per line on stdin and reads one JSON reply per line on
stdout. Request: {"method": "check_member", "element": …, "props": …, "results": [...]}.
Reply: {"checks": [CheckResult, …]} or {"error": "…"}. Units are SI (N, m, Pa).

The same file serves a manifest with `script = "asd.py"` instead of `command`: the embedded
interpreter then calls `check_member(req)` directly and `main()` does not run.
"""
import json
import sys

FY = {"A36": 250e6, "A992": 345e6, "A572-50": 345e6, "S235": 235e6, "S275": 275e6, "S355": 355e6,
      "E250": 250e6, "E350": 350e6, "AR350": 350e6}
CODE = "demo-asd:2024"


def result(element, check, quantity, combination, demand, capacity, steps, notes):
    util = abs(demand) / capacity if capacity > 0 else float("inf")
    return {
        "element": element["id"], "element_label": element.get("name") or element["id"][:8],
        "code": CODE, "clause": "example", "check": check, "combination": combination,
        "quantity": quantity, "demand": demand, "capacity": capacity, "utilization": util,
        "status": "pass" if util <= 1.0 else "fail", "notes": notes, "steps": steps,
    }


def step(symbol, label, formula, value, quantity):
    return {"symbol": symbol, "label": label, "formula": formula, "value": value,
            "unit": {"type": "quantity", "quantity": quantity}}


def fixed(symbol, label, formula, value, factor, unit, decimals):
    return {"symbol": symbol, "label": label, "formula": formula, "value": value,
            "unit": {"type": "fixed", "factor": factor, "unit": unit, "decimals": decimals}}


def check_member(req):
    """The reply to a check_member request: {"checks": [...]}."""
    return {"checks": checks(req)}


def checks(req):
    e, props, results = req["element"], req["props"], req["results"]
    kind = e["kind"]
    if kind.get("category") != "member" or kind.get("kind") != "beam":
        return []
    fy = FY.get(e["material"]["grade"])
    sec = props["section"]
    if fy is None or not sec.get("web_thickness"):
        return []
    uls = [r for r in results if r["limit_state"] == "uls"]
    if not uls:
        return []
    out = []
    r = max(uls, key=lambda r: abs(r["m_max"]))
    w = sec["w_el_major"]
    sigma = abs(r["m_max"]) / w
    out.append(result(e, "check.bending", "stress", r["combination"], sigma, 0.60 * fy, [
        step("M", "step.md", "", abs(r["m_max"]), "moment"),
        fixed("W", "step.w_el", "", w, 1e6, "cm³", 1),
        step("σ", "step.stress", "M / W", sigma, "stress"),
        step("Fb", "step.allowable_stress", "0.60·fy", 0.60 * fy, "stress"),
    ], ["note.demo_plugin"]))
    r = max(uls, key=lambda r: abs(r["v_max"]))
    aw = sec["depth"] * sec["web_thickness"]
    tau = abs(r["v_max"]) / aw
    out.append(result(e, "check.shear", "stress", r["combination"], tau, 0.40 * fy, [
        step("V", "step.v_sd", "", abs(r["v_max"]), "force"),
        step("τ", "step.stress", "V / (d·tw)", tau, "stress"),
        step("Fv", "step.allowable_stress", "0.40·fy", 0.40 * fy, "stress"),
    ], ["note.demo_plugin"]))
    return out


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            if req.get("method") != "check_member":
                reply = {"error": f"unknown method {req.get('method')}"}
            else:
                reply = check_member(req)
        except Exception as ex:  # noqa: BLE001 - report every failure to StructureCraft
            reply = {"error": str(ex)}
        sys.stdout.write(json.dumps(reply) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
