"""The members whose largest utilization is above a limit, worst first.

    stcad script run project.stcad examples/scripts/utilization.py -- 0.8

It only reads the project: it runs the analysis and every design code of the workspace.
"""
import structurecraft as sc

limit = float(sc.args[0]) if sc.args else 0.9

worst = {}
for c in sc.check():
    if c["status"] == "not_applicable":
        continue
    best = worst.get(c["element"])
    if best is None or c["utilization"] > best["utilization"]:
        worst[c["element"]] = c

over = sorted((c for c in worst.values() if c["utilization"] > limit),
              key=lambda c: -c["utilization"])
print(f"{len(worst)} members checked, {len(over)} above {limit:.2f}")
for c in over:
    print(f"  {c['element_label']:<10} {c['utilization']:6.2f}  {c['code']} {c['clause']}")
