#!/usr/bin/env python3
"""No region is written in the code (RFC 0014, after phase 7).

Environments are data: what Brazil, the USA, Europe or India mean is in `environments/`. This
check lists every string literal in `crates/` that names an environment by id ("brazil") or by
the id it had before RFC 0014 ("br-abnt"), outside tests: `tests/` folders, `tests.rs` files
and the `#[cfg(test)]` module at the end of a file. The old ids "us", "eu" and "in" are left
out: they are also plate and bolt series ids and a unit ("in").

    python scripts/check_region_ids.py        # exit 1 and the places, when there are any
"""
import pathlib
import re
import sys

IDS = ["brazil", "br-abnt", "usa", "europe", "india"]
PATTERN = re.compile(r'"(%s)"' % "|".join(re.escape(i) for i in IDS), re.IGNORECASE)


def code_of(text: str) -> str:
    """The file without its test module (the first `#[cfg(test)]` to the end)."""
    i = text.find("#[cfg(test)]")
    return text if i < 0 else text[:i]


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    root = pathlib.Path(__file__).resolve().parent.parent / "crates"
    found = []
    for f in sorted(root.rglob("*.rs")):
        rel = f.relative_to(root.parent)
        if "tests" in f.parts or f.name == "tests.rs":
            continue
        for n, line in enumerate(code_of(f.read_text(encoding="utf-8")).splitlines(), 1):
            if PATTERN.search(line):
                found.append(f"{rel.as_posix()}:{n}: {line.strip()}")
    for x in found:
        print(x)
    if found:
        print(f"{len(found)} region id(s) in the code: they belong in environments/", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
