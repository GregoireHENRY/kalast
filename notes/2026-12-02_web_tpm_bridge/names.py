#!/usr/bin/env python
"""Every public name of `kalast._rs.tpm`'s modules and every public member of
their classes, printed; and two such lists compared, the desktop's and the
page's.

    .venv/bin/python notes/2026-12-02_web_tpm_bridge/names.py > names_desktop.txt
    node run_in_page.mjs http://127.0.0.1:8777/ names.py > names_page.txt
    .venv/bin/python notes/2026-12-02_web_tpm_bridge/names.py --compare names_desktop.txt names_page.txt

The comparison lists, module by module, the desktop's names the page has
(with every member of each class), those it has only as "not in the browser
yet", and those it has not at all. What the page's modules hold besides
(their own imports) is not counted.
"""

import importlib
import sys

MODULES = ("core", "column", "emit", "exchange", "heating", "nodes", "properties", "radiance", "roughness", "gpu")
GPU = ("GpuContext", "GpuCrater", "GpuCraterColumns", "GpuExchange", "GpuObserved", "GpuRadiance", "GpuStepper", "GpuTpm")


def public(obj):
    return sorted(n for n in dir(obj) if not n.startswith("_"))


def is_missing(obj):
    """One of the page's stand-ins, which say "not in the browser yet" when used."""
    return isinstance(obj, type) and getattr(obj.__init__, "__qualname__", "").startswith("missing.<locals>")


def listing():
    for name in MODULES:
        module = importlib.import_module(f"kalast._rs.tpm.{name}")
        # The page makes the GPU module's names as they are asked for: they are asked for.
        names = sorted(set(public(module)) | set(GPU)) if name == "gpu" else public(module)
        for n in names:
            obj = getattr(module, n)
            if type(obj).__name__ == "module":
                continue
            if is_missing(obj):
                sys.stdout.write(f"{name}.{n}: MISSING\n")
            elif isinstance(obj, type):
                sys.stdout.write(f"{name}.{n}: class {' '.join(public(obj))}\n")
            elif callable(obj):
                sys.stdout.write(f"{name}.{n}: function\n")
            else:
                sys.stdout.write(f"{name}.{n}: {type(obj).__name__}\n")


def read(path):
    out = {}
    for line in open(path, encoding="utf-8"):
        if ": " in line and not line.startswith("["):
            key, what = line.rstrip("\n").split(": ", 1)
            out[key] = what
    return out


def compare(a, b):
    desktop, page = read(a), read(b)
    bad = 0
    for module in MODULES:
        names = [k for k in desktop if k.split(".")[0] == module]
        there, standing, absent, short = [], [], [], []
        for k in names:
            if k not in page:
                absent.append(k.split(".", 1)[1])
            elif page[k] == "MISSING":
                standing.append(k.split(".", 1)[1])
            else:
                there.append(k.split(".", 1)[1])
                if desktop[k].startswith("class "):
                    lacking = sorted(set(desktop[k].split()[1:]) - set(page[k].split()[1:]))
                    if lacking:
                        short.append(f"{k.split('.', 1)[1]} lacks {', '.join(lacking)}")
                elif desktop[k] != page[k]:
                    short.append(f"{k.split('.', 1)[1]} is {page[k]}, not {desktop[k]}")
        print(f"{module}: {len(there)} of {len(names)} in the page" + (f"; not in the browser yet: {', '.join(standing)}" if standing else "")
              + (f"; ABSENT: {', '.join(absent)}" if absent else "") + (f"; INCOMPLETE: {'; '.join(short)}" if short else ""))
        if module != "gpu":
            bad += len(standing) + len(absent) + len(short)
    return 1 if bad else 0


if __name__ == "__main__":
    if "--compare" in sys.argv:
        i = sys.argv.index("--compare")
        raise SystemExit(compare(sys.argv[i + 1], sys.argv[i + 2]))
    listing()
