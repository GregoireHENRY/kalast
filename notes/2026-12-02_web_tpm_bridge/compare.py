#!/usr/bin/env python
"""Compare two outputs of `digest.py`, the desktop's and the page's.

    python compare.py desktop.txt page.txt [--all]

Per module (the key's first word): how many values were compared, how many
are the same to the bit, the largest relative difference of the rest, and
the lines that fail. A value fails when its kind (type, dtype, shape) is not
the same on both sides, or when it differs by more than the tolerance of its
precision: 2e-5 for single-precision results, 1e-9 for double-precision
ones, relative to the larger of the two (absolute under 1e-30). An error
fails when the two exceptions are not of the same type; a message that
differs is listed, not failed. `--all` lists every line that is not the
same to the bit.
"""

import re
import sys

import numpy

TOLERANCE = {"float32": 2e-5, "float64": 1e-9}
# Lines known to differ, and why.
KNOWN = {}
# `emit.radiance` on a desktop module built before `math::simpson_1_3` was mended (2 December 2026) panics, where
# the page, built after, integrates: known for as long as the desktop's line says PanicException.
PANIC = ("emit.radiance", "emit.radiance.lengths", "emit.radiance.is_simpson")


def read(path):
    lines = {}
    for line in open(path, encoding="utf-8"):
        # The kind may hold spaces (a shape of two axes): up to the first bar.
        m = re.match(r"@ (\S+) ([^|]*?) \|\s?(.*)$", line.rstrip("\n"))
        if m:
            if m.group(1) in lines:
                raise SystemExit(f"{path}: {m.group(1)} twice")
            lines[m.group(1)] = (m.group(2), m.group(3))
        elif line.startswith("@ "):
            raise SystemExit(f"{path}: a line that cannot be read: {line[:80]!r}")
    return lines


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    show_all = "--all" in sys.argv
    a, b = read(args[0]), read(args[1])
    modules = {}
    failures, notes = [], []
    for key in a:
        module = key.split(".")[0]
        m = modules.setdefault(module, {"lines": 0, "values": 0, "same": 0, "worst32": 0.0, "worst64": 0.0, "fail": 0, "known": 0})
        m["lines"] += 1
        if key not in b:
            failures.append(f"{key}: not in the second file")
            m["fail"] += 1
            continue
        (ka, va), (kb, vb) = a[key], b[key]
        if key in KNOWN or (key in PANIC and va.startswith("PanicException")):
            m["known"] += 1
            why = KNOWN.get(key, "the desktop's module predates the mend of math::simpson_1_3")
            notes.append(f"{key}: known difference ({why}):\n      desktop: {va}\n      page:    {vb}")
            continue
        if ka != kb:
            failures.append(f"{key}: kind {ka} against {kb}")
            m["fail"] += 1
            continue
        if ka in ("str", "none"):
            if va == vb:
                m["same"] += 1
                m["values"] += 1
                continue
            ta, tb = va.split(":")[0], vb.split(":")[0]
            if re.fullmatch(r"\w+(Error|Exception)", ta) and ta == tb:
                notes.append(f"{key}: same {ta}, another message:\n      desktop: {va}\n      page:    {vb}")
                m["values"] += 1
                continue
            failures.append(f"{key}: {va!r} against {vb!r}")
            m["fail"] += 1
            continue
        x = numpy.array([float(v) for v in va.split()])
        y = numpy.array([float(v) for v in vb.split()])
        if x.shape != y.shape:
            failures.append(f"{key}: {x.size} numbers against {y.size}")
            m["fail"] += 1
            continue
        dtype = "float32" if "float32" in ka else "float64"
        both_nan = numpy.isnan(x) & numpy.isnan(y)
        scale = numpy.maximum(numpy.maximum(numpy.abs(x), numpy.abs(y)), 1e-30)
        with numpy.errstate(invalid="ignore"):
            rel = numpy.where(both_nan | (x == y), 0.0, numpy.abs(x - y) / scale)
        rel = numpy.nan_to_num(rel, nan=numpy.inf)
        worst = float(rel.max()) if rel.size else 0.0
        m["values"] += x.size
        m["same"] += int((rel == 0.0).sum())
        which = "worst32" if dtype == "float32" else "worst64"
        m[which] = max(m[which], worst)
        if worst > TOLERANCE[dtype]:
            failures.append(f"{key}: {dtype} differs by {worst:.2e} relative (tolerance {TOLERANCE[dtype]:.0e})")
            m["fail"] += 1
        elif show_all and worst > 0.0:
            notes.append(f"{key}: {dtype} differs by {worst:.2e} relative")
    for key in b:
        if key not in a:
            failures.append(f"{key}: only in the second file")

    print(f"{'module':<12} {'lines':>5} {'values':>7} {'same bits':>9} {'worst single':>13} {'worst double':>13} {'known':>5} {'fail':>4}")
    for module, m in modules.items():
        print(f"{module:<12} {m['lines']:>5} {m['values']:>7} {m['same']:>9} {m['worst32']:>13.1e} {m['worst64']:>13.1e} {m['known']:>5} {m['fail']:>4}")
    if notes:
        print("\nnotes:")
        for n in notes:
            print("  " + n)
    if failures:
        print("\nFAIL:")
        for f in failures:
            print("  " + f)
    print(f"\n{len(a)} lines, {len(failures)} failing")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
