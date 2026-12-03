"""StructureCraft from Python (RFC 0009): the command API seen from Python.

Values are dicts, lists and numbers in SI units (m, N, Pa), the same JSON as `stcad apply`
and the MCP tools. Changes are transactions of origin "script": they show in the History and
undo like any other.

    import structurecraft as sc
    for e in sc.elements("beam"):
        print(e["name"], e["section"])
    with sc.batch("raise the roof"):
        sc.run("move_level", level="Roof", elevation=7.5)
"""
import json as _json
import sys as _sys

import _host

__all__ = [
    "Error", "CommandError", "model", "elements", "element", "run", "execute", "batch",
    "undo", "redo", "analyze", "check", "validate", "summary", "workspace", "section",
    "plugins", "args",
]


class Error(Exception):
    """A request StructureCraft refused."""


class CommandError(Error):
    """A command that could not be applied; nothing of its transaction was."""


def _call(method, error=Error, **args):
    reply = _json.loads(_host.call(method, _json.dumps(args)))
    if "error" in reply:
        raise error(reply["error"])
    return reply["ok"]


#: The script's arguments (`stcad script run project.stcad script.py -- a b`).
args = list(_sys.argv[1:])


def model():
    """The model as a dict (the project file's `model`)."""
    return _call("model")


def elements(kind=None):
    """The elements (id, name, category, section, material, length, level); `kind` keeps one
    category: "beam", "column", "brace", "slab", "footing"..."""
    return _call("elements", kind=kind)


def element(ref):
    """One element of the model, by name, id or id prefix."""
    return _call("element", ref=ref)


_batches = []


def execute(commands, intent=None):
    """Applies a list of command dicts as one transaction; returns its revision and diff."""
    return _call("execute", CommandError, commands=list(commands), intent=intent)


def run(op, **fields):
    """One command, e.g. run("create_member", kind="beam", start=[0, 0, 3], ...). Inside a
    `batch` it is applied with the others when the batch ends (and returns None)."""
    cmd = dict(fields, op=op)
    if _batches:
        _batches[-1].commands.append(cmd)
        return None
    return execute([cmd])


class batch:
    """Every `run` inside the block becomes one transaction at its end; nothing is applied if
    the block raises."""

    def __init__(self, intent=None):
        self.intent = intent
        self.commands = []
        self.result = None

    def __enter__(self):
        _batches.append(self)
        return self

    def __exit__(self, kind, value, tb):
        _batches.pop()
        if kind is None and self.commands:
            self.result = execute(self.commands, self.intent)
        return False


def undo():
    """Undoes the last transaction; returns its intent."""
    return _call("undo")


def redo():
    """Redoes the last undone transaction; returns its intent."""
    return _call("redo")


def analyze():
    """Runs the analysis; returns the results per member and combination."""
    return _call("analyze")


def check(code=None):
    """Runs a design code ("nbr8800:2008"), or every active one; returns the checks."""
    return _call("check", code=code)


def validate():
    """The model's issues."""
    return _call("validate")


def summary():
    """Counts, levels, grids, load cases and revision."""
    return _call("summary")


def workspace():
    """The project's workspace: id, units, codes, steel grades, concrete classes."""
    return _call("workspace")


def section(designation):
    """Properties (SI) of a catalog section, e.g. section("W250x25.3")["area"]."""
    return _call("section", designation=designation)


def plugins():
    """The plugin packages, as `stcad plugin list --json`."""
    return _call("plugins")
