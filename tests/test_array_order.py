#!/usr/bin/env python
"""Arrays in Fortran order reach the core in their array's order, not their memory's.

rust-numpy's slice of a 2-D array takes a Fortran-ordered one too, in its memory's order, and four bindings read
that as rows: `routine.step_conduction` and `routine.step_surface_newton` stepped such a temperature array in place
with its columns scrambled (found on 8 December 2026 through a DataFrame's `to_numpy()`, which is Fortran-ordered:
the deep nodes of a Deimos run moved by 120 K and its disc fell by a fifth), `Mesh.from_arrays` joined the wrong
vertices, and `view_factor_facets` (like `app.gpu.InstanceInput`) took a matrix's transpose. Each is checked here
against the same array in C order, and the steps also on a strided view, which goes through a copy.
"""
import sys

import numpy

from kalast.mesh import Facet, Mesh, view_factor_facets
from kalast.tpm import routine

failures = []


def check(name, ok, detail=""):
    print(f"{'ok  ' if ok else 'FAIL'} {name}{': ' + detail if detail else ''}")
    if not ok:
        failures.append(name)


rng = numpy.random.default_rng(8)
FACETS, NODES = 6, 9
z = numpy.concatenate([[0.0], numpy.cumsum(0.002 * 1.2 ** numpy.arange(NODES - 1))])
start = 200.0 + 100.0 * rng.random((FACETS, NODES))


def three_ways(step):
    """The same temperatures stepped C-ordered, Fortran-ordered and as a strided view of a wider array."""
    c = start.copy(order="C")                     # ascontiguousarray would hand back `start` itself
    f = numpy.asfortranarray(start)
    wide = numpy.zeros((FACETS, 2 * NODES))
    wide[:, ::2] = start
    strided = wide[:, ::2]
    for t in (c, f, strided):
        step(t)
    return c, f, strided


c, f, s = three_ways(lambda t: routine.step_conduction(t, numpy.array([1e-7]), routine.nonuniform_coefficients(z, 5.0)))
check("test_step_conduction_fortran_order", f.flags.f_contiguous and numpy.array_equal(c, f) and not numpy.array_equal(c, start),
      f"largest difference {numpy.abs(c - f).max():.3g} K")
check("test_step_conduction_strided", numpy.array_equal(c, s), f"largest difference {numpy.abs(c - s).max():.3g} K")

flux = 300.0 + 100.0 * rng.random(FACETS)
c, f, s = three_ways(lambda t: routine.step_surface_newton(t, flux, numpy.array([0.9 * 5.670374419e-8]), numpy.array([0.01]), 2.0 * (z[1] - z[0])))
check("test_step_surface_newton_fortran_order", numpy.array_equal(c, f) and not numpy.array_equal(c[:, 0], start[:, 0]),
      f"largest difference {numpy.abs(c - f).max():.3g} K")
check("test_step_surface_newton_strided", numpy.array_equal(c, s), f"largest difference {numpy.abs(c - s).max():.3g} K")

positions = rng.random((8, 3))
indices = numpy.array([[0, 1, 2], [2, 3, 4], [4, 5, 6], [6, 7, 0]], dtype=numpy.uint32)
a = Mesh.from_arrays(positions, numpy.ascontiguousarray(indices))
b = Mesh.from_arrays(positions, numpy.asfortranarray(indices))
check("test_mesh_from_arrays_fortran_order",
      all(numpy.array_equal(a.get_facet_positions(i), b.get_facet_positions(i)) for i in range(len(indices))))

fa = Facet(pos=[0.0, 0.0, 0.0], normal=[0.0, 0.0, 1.0], area=1.0)
fb = Facet(pos=[0.0, 0.0, 2.0], normal=[0.0, 0.0, -1.0], area=1.0)
m = numpy.eye(4, dtype=fa.normal.dtype)
m[:3, 3] = [0.5, 0.2, 0.0]                       # a translation: its transpose would move nothing
vc = view_factor_facets(fa, fb, numpy.ascontiguousarray(m))
vf = view_factor_facets(fa, fb, numpy.asfortranarray(m))
still = view_factor_facets(fa, fb, numpy.eye(4, dtype=fa.normal.dtype))
check("test_view_factor_facets_fortran_order", vc == vf and vc != still, f"{vc:.6g} and {vf:.6g}, untranslated {still:.6g}")

sys.exit(1 if failures else 0)
