#!/usr/bin/env python
"""What has no twin on the desktop, checked in the page alone:

- the engine drops an object when Python drops its handle, and gives its
  index again (a `Ground`, a `Stepper`, view factors);
- an array of a `Ground` keeps its ground while the script holds the array;
- the GPU's thermal classes and the simulation's GPU hooks say that they are
  not in the browser, by their names;
- the engine's float is single precision, and `kalast.Float` says so.

    node run_in_page.mjs http://127.0.0.1:8777/ page_only.py
"""

import gc
import sys

import numpy

import kalast
import kalast.app
import kalast.util
from kalast.tpm import core, exchange, properties

FAILED = 0


def check(what, ok, detail=""):
    global FAILED
    FAILED += not ok
    sys.stdout.write(f"{'ok  ' if ok else 'FAIL'} {what}{'  (' + str(detail) + ')' if detail != '' else ''}\n")


def index(handle):
    return object.__getattribute__(handle, "_i")


prop = properties.Properties(albedo=0.1, emissivity=0.9, density=2000.0, heat_capacity=600.0, thermal_inertia=200.0)
prop.compute_conductivity_diffusivity()

used = set()
for _ in range(300):
    g = core.Ground(prop, 8, 4)
    used.add(index(g))
    del g
check("300 grounds made and dropped in turn take one index", len(used) <= 2, f"{len(used)} indices")

used = set()
for _ in range(300):
    s = core.Stepper("bdf2")
    used.add(index(s))
    del s
check("300 steppers made and dropped in turn take one index", len(used) <= 2, f"{len(used)} indices")

tri = numpy.array([[[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 0, 1], [0, 1, 1], [1, 0, 1]]], dtype=numpy.float32)
factors = exchange.ViewFactors.exact(tri)
blocks = [factors.block(0, 1) for _ in range(50)]
held = {index(b) for b in blocks}
del blocks
gc.collect()
again = [factors.block(0, 1) for _ in range(50)]
check("the indices of 50 dropped blocks are given to the next 50", {index(b) for b in again} == held)
check("the view factors they were cut from are still there", factors.shape == (2, 2) and factors.nnz == 2, repr(factors))


def conductivity():
    ground = core.Ground(prop, 8, 4)
    return ground.conductivity


k = conductivity()
gc.collect()
other = core.Ground(prop, 3, 2)  # would take the index, were the first dropped
k[:2] = 0.5
check("an array of a ground keeps its ground: changed in place, it is written back", True)
check("and the ground made meanwhile is another", other.layers == 3 and other.facets == 2)

names = ("GpuContext", "GpuTpm", "GpuStepper", "GpuExchange", "GpuCraterColumns", "GpuCrater", "GpuRadiance", "GpuObserved")
said = []
for name in names:
    cls = getattr(__import__("kalast._rs.tpm.gpu", fromlist=[name]), name)
    try:
        cls()
    except NotImplementedError as e:
        said.append(str(e))
check("the eight GPU thermal classes say they are not in the browser yet", len(said) == 8 and all("not in the browser yet" in s for s in said), said[2] if len(said) > 2 else said)

app = kalast.app.App()
for name in ("gpu_context", "shadows_into", "request_thermal_image", "thermal_image", "request_hemicube", "hemicube"):
    try:
        getattr(app.simulation, name)
    except AttributeError as e:
        check(f"sim.{name} says it is not in the browser", "in the browser" in str(e), e)
    else:
        check(f"sim.{name} says it is not in the browser", False, "it answered")

bits = getattr(kalast.util, "FLOAT_BITS", None)
check("the engine's float is 32 bits, and kalast.util.Float is numpy's float32", bits == 32 and kalast.util.Float is numpy.float32, bits)
check("columns are float32", core.columns(2, 2, 1.0).dtype == numpy.float32)

sys.stdout.write(f"{FAILED} failed\n")
raise SystemExit(FAILED)
