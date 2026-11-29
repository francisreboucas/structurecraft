"""Converts a manufacturer's section table in PDF into a StructureCraft catalog (format 2).

Usage:
    python -I tools/catalog_from_pdf.py SPEC PDF OUT [--stcad PATH] [--dump]

SPEC is a TOML file describing the table (see tools/catalog_specs/): the page, how the text comes
out of the PDF, the column order, the designation pattern, derived values, which columns go to
the catalog and the cross-checks with their tolerances. PDF is the manufacturer's file (keep it
out of the repository: only the numbers go in). OUT is the catalog to write.

Nothing is written unless every row parses and passes every check: a row that does not close is
listed with the check it fails, so a misread value or a misaligned column is caught instead of
reaching the catalog. Known errors of a table go in the spec's [checks.skip], with a comment.
With --stcad, the written file is also loaded by StructureCraft's own parser
(`stcad catalog --check`), which checks the properties against the dimensions.
With --dump, the extracted text is printed (to write or debug a spec).

Text extraction modes ([extract] mode):
- "columns": the PDF yields the table column by column (all designations, then every value of
  the first column, …), as pypdf does for many manufacturer tables. Robust: rows cannot drift.
- "rows": one line per row, the designation followed by its values.
Options for irregular tables: names = "page" (a table whose names are split in several blocks:
every match on the page is a row, the values start after the first block); values = "top" (the
values come before the names on the page); trailing_values =
"ignore" (a name with a value of another column glued to it, "IPE 600 O 154,5"). Checks:
nominal_mass (a regex on the designation) with nominal_mass_abs (kg/m; 0.5 when the designation
rounds the mass), mass_area (relative), h_mm, w_abs (moduli printed as whole cm3), extra
(expressions) and skip (known errors of the table, per designation).
Scanned PDFs (images) have no text: they need OCR first, and then the checks matter even more.

Requires pypdf (tools/requirements-pdf.txt).
"""
import argparse
import math
import re
import subprocess
import sys
import tomllib

try:
    import pypdf
except ImportError:
    sys.exit("pypdf is missing: pip install -r tools/requirements-pdf.txt")

# catalog columns, in output order, with the unit the catalog expects
CATALOG_FIELDS = ["d", "bf", "tw", "tf", "r", "t", "area", "ix", "iy", "wx", "zx", "j", "iw"]


def page_text(pdf, pages):
    reader = pypdf.PdfReader(pdf)
    out = []
    for p in pages:
        out.append(reader.pages[p - 1].extract_text() or "")
    return "\n".join(out)


def to_number(s, ex):
    s = s.strip()
    if ex.get("thousands"):
        s = s.replace(ex["thousands"], "")
    if ex.get("decimal", ".") != ".":
        s = s.replace(ex["decimal"], ".")
    return float(s)


def number_re(ex):
    th = re.escape(ex.get("thousands", "")) if ex.get("thousands") else ""
    dec = re.escape(ex.get("decimal", "."))
    return re.compile(rf"^-?\d[\d{th}]*({dec}\d+)?$")


def extract(text, spec):
    """Rows as (raw designation, {column: value}) from the PDF text."""
    ex = spec["extract"]
    columns = ex["columns"]
    des_re = re.compile(ex["designation"])
    num = number_re(ex)
    lines = [l.strip() for l in text.split("\n")]
    if ex["mode"] == "columns":

        def name_of(line):
            """The designation on a line, or None. With trailing_values = "ignore", a line such
            as "IPE 600 O 154,5" (a value of another column glued to the name) gives the name."""
            if des_re.match(line):
                return line
            if ex.get("trailing_values") == "ignore":
                words = line.split()
                for k in range(len(words) - 1, 0, -1):
                    head, tail = " ".join(words[:k]), words[k:]
                    if des_re.match(head) and all(num.match(w) for w in tail):
                        return head
            return None

        start = next((i for i, l in enumerate(lines) if name_of(l)), None)
        if start is None:
            sys.exit("no designation matches [extract].designation")
        names = []
        i = start
        while i < len(lines) and name_of(lines[i]):
            names.append(name_of(lines[i]))
            i += 1
        # the values start after the first run of names; with names = "page", names found
        # further down the page (a table split in two blocks) are rows of the same columns
        if ex.get("names") == "page":
            names += [n for n in (name_of(l) for l in lines[i:]) if n]
        # with values = "top", the values come before the names: read them from the page start
        if ex.get("values") == "top":
            i = 0
        cols = []
        while len(cols) < len(columns):
            while i < len(lines) and not num.match(lines[i]):
                i += 1
            col = []
            while len(col) < len(names):
                if i >= len(lines) or not num.match(lines[i]):
                    sys.exit(
                        f"column {columns[len(cols)]!r}: expected {len(names)} values, found "
                        f"{len(col)} (line {i}: {lines[i] if i < len(lines) else 'end'!r})"
                    )
                col.append(to_number(lines[i], ex))
                i += 1
            cols.append(col)
        return [(n, {c: cols[j][k] for j, c in enumerate(columns)}) for k, n in enumerate(names)]
    if ex["mode"] == "rows":
        # a row: the first words match the designation, the rest is one value per column
        rows, bad = [], []
        for l in lines:
            words = l.split()
            starts = [k for k in range(1, len(words)) if des_re.match(" ".join(words[:k]))]
            if not starts:
                continue
            fit = [k for k in starts if len(words) - k == len(columns)]
            vals = words[fit[0]:] if fit else []
            if not fit or not all(num.match(v) for v in vals):
                bad.append(l)
                continue
            d = " ".join(words[: fit[0]])
            rows.append((d, {c: to_number(v, ex) for c, v in zip(columns, vals)}))
        if bad:
            sys.exit("rows that do not have one value per column:\n  " + "\n  ".join(bad))
        return rows
    sys.exit(f"unknown [extract].mode {ex['mode']!r}")


def designation(raw, spec):
    ex = spec["extract"]
    m = re.match(ex["designation"], raw)
    g = {k: (v or "") for k, v in m.groupdict().items()}
    for k in g:
        g[k] = g[k].replace(ex.get("decimal", "."), ".") if k in ex.get("decimal_groups", []) else g[k]
        if k in ex.get("decimal_groups", []) and g[k].endswith(".0"):
            g[k] = g[k][:-2]
    return ex.get("format", "{designation}").format(designation=raw, **g)


def derive(values, spec):
    """Adds the [derive] expressions (arithmetic over the columns, e.g. r = "(h - dp) / 2")."""
    for name, expr in spec.get("derive", {}).items():
        env = {"__builtins__": {}, "sqrt": math.sqrt, "pi": math.pi, "max": max, "min": min, "abs": abs, "round": round}
        values[name] = eval(expr, env, dict(values))
    return values


def checks(d, values, spec):
    """Cross-checks that apply to the columns present: (name, ok)."""
    c = spec.get("checks", {})
    v = values
    has = lambda *k: all(x in v for x in k)  # noqa: E731
    rel = lambda a, b, tol: abs(a - b) <= tol * abs(b)  # noqa: E731
    out = []
    if c.get("nominal_mass") and "mass" in v:
        m = re.search(c["nominal_mass"], d)
        # the designation's mass may be rounded (NBR 5884: to the kg/m): nominal_mass_abs
        tol = c.get("nominal_mass_abs", 0.05)
        out.append(("nominal mass", m is not None and abs(float(m.group(1)) - v["mass"]) <= tol))
    if has("mass", "area"):
        out.append(("mass ~ area x density", rel(v["area"] * 1e-4 * 7850, v["mass"], c.get("mass_area", 0.02))))
    if has("d", "tf", "h"):
        out.append(("h = d - 2tf", abs(v["d"] - 2 * v["tf"] - v["h"]) <= c.get("h_mm", 1.0)))
    if has("bf", "tf", "bf2tf"):
        out.append(("bf/2tf", rel(v["bf"] / (2 * v["tf"]), v["bf2tf"], 0.02)))
    if has("dp", "tw", "dptw"):
        out.append(("d'/tw", rel(v["dp"] / v["tw"], v["dptw"], 0.02)))
    # moduli printed as whole cm3 (w_abs = 0.5) are checked to half a unit as well
    w_ok = lambda a, b: rel(a, b, 0.01) or abs(a - b) <= c.get("w_abs", 0.0)  # noqa: E731
    if has("ix", "d", "wx"):
        out.append(("Wx = 2Ix/d", w_ok(2 * v["ix"] / (v["d"] / 10), v["wx"])))
    if has("iy", "bf", "wy"):
        out.append(("Wy = 2Iy/bf", w_ok(2 * v["iy"] / (v["bf"] / 10), v["wy"])))
    if has("ix", "area", "rx"):
        out.append(("rx", rel(math.sqrt(v["ix"] / v["area"]), v["rx"], 0.01)))
    if has("iy", "area", "ry"):
        out.append(("ry", rel(math.sqrt(v["iy"] / v["area"]), v["ry"], 0.01)))
    for name, expr in c.get("extra", {}).items():
        out.append((name, bool(eval(expr, {"__builtins__": {}, "abs": abs, "sqrt": math.sqrt}, dict(v)))))
    skip = c.get("skip", {}).get(d, [])
    return [(n, ok) for n, ok in out if n not in skip]


def num(v):
    s = f"{v:.4f}".rstrip("0").rstrip(".")
    return s if "." in s else s + ".0"


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def write_catalog(rows, spec, out):
    head = spec["catalog"]
    lines = [f"# {l}" if l else "#" for l in head.get("comment", "").strip().split("\n")]
    lines.append("")
    lines.append("format = 2")
    if head.get("kind") == "plate_series":
        lines += ['kind = "plate_series"', f"id = {toml_str(head['id'])}"]
    for k in ["name", "source", "status", "family"]:
        if k in head:
            lines.append(f"{k} = {toml_str(head[k])}")
    if "flange_slope" in head:
        lines.append(f"flange_slope = {num(head['flange_slope'])}")
    for k in ["fabrication", "shape_class"]:
        if k in head:
            lines.append(f"{k} = {toml_str(head[k])}")
    if head.get("kind") == "plate_series":
        col = spec["output"]["thickness"]
        ts = sorted({r[2][col] for r in rows})
        lines.append("thicknesses = [" + ", ".join(num(t) for t in ts) + "]")
    else:
        fields = spec["output"]["fields"]
        unknown = set(fields) - set(CATALOG_FIELDS)
        if unknown:
            sys.exit(f"[output].fields: unknown catalog columns {sorted(unknown)}")
        for d, raw, v in rows:
            tags = [label for pat, label in spec.get("flags", {}).items() if re.search(pat, raw)]
            lines.append("")
            lines.append("[[shape]]" + (f"  # {', '.join(tags)}" if tags else ""))
            lines.append(f"designation = {toml_str(d)}")
            for k in CATALOG_FIELDS:
                if k in fields:
                    lines.append(f"{k} = {num(v[fields[k]] * spec.get('scale', {}).get(k, 1.0))}")
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("spec")
    ap.add_argument("pdf")
    ap.add_argument("out", nargs="?")
    ap.add_argument("--stcad", help="stcad executable: load the result with `stcad catalog --check`")
    ap.add_argument("--dump", action="store_true", help="print the extracted text and stop")
    a = ap.parse_args()
    with open(a.spec, "rb") as f:
        spec = tomllib.load(f)
    text = page_text(a.pdf, spec["extract"].get("pages", [spec["extract"].get("page", 1)]))
    if a.dump:
        print(text)
        return
    if not a.out:
        sys.exit("OUT is required (or use --dump)")
    rows = []
    failures = []
    for raw, values in extract(text, spec):
        d = designation(raw, spec)
        v = derive(values, spec)
        for name, ok in checks(d, v, spec):
            if not ok:
                failures.append(f"{d}: {name}")
        rows.append((d, raw, v))
    names = [r[0] for r in rows]
    dup = sorted({n for n in names if names.count(n) > 1})
    if dup:
        failures.append(f"duplicate designations: {', '.join(dup)}")
    if failures:
        print(f"{len(rows)} rows, {len(failures)} failing checks (nothing written):")
        for f_ in failures:
            print("  " + f_)
        sys.exit(1)
    write_catalog(rows, spec, a.out)
    print(f"{len(rows)} rows, every check passed: {a.out}")
    if a.stcad:
        r = subprocess.run([a.stcad, "catalog", "--check", a.out], capture_output=True, text=True)
        print((r.stdout + r.stderr).strip())
        if r.returncode != 0:
            sys.exit(1)


if __name__ == "__main__":
    main()
