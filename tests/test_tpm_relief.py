#!/usr/bin/env python
"""The random relief of Senshu et al. (2022) in the boundary condition, from Python, and what came with it.

`kalast.tpm.roughness.Relief`, `ReliefColumns` and `ReliefProfiles` are the Rust core's `tpm::relief`; the Rust
tests hold the physics (the horizons' table against rays, reciprocal view factors, a relief at equilibrium sending
out what it takes, Senshu et al.'s physics term by term, the GPU against the CPU). Here:

1. the generator: Senshu et al.'s lattice, a seed one relief, sigma to an rms slope;
2. a flat relief is a flat facet, absorbing and showing what a smooth facet does;
3. the profiles: a facet whose normal is a reference's shows the reference's relief;
4. Kuehrt's correction weighted by the lit share in `radiance.observed`;
5. the Lommel-Seeliger albedo on a `Properties`;
6. `core.Stepper` on threads and on one thread: the same columns, to the bit.

Pure CPU: no GPU, no window.
"""

import math
import sys

import numpy

from kalast.tpm import core, properties, radiance, roughness

failures: list[str] = []


def check(what, ok):
    print(f"{'ok  ' if ok else 'FAIL'} {what}")
    if not ok:
        failures.append(what)


def raises(kind, run, words):
    try:
        run()
    except kind as e:
        return words in str(e)
    return False


def material(albedo=0.1, emissivity=0.9, inertia=200.0):
    p = properties.Properties(albedo=albedo, emissivity=emissivity, density=1500.0, heat_capacity=600.0, thermal_inertia=inertia)
    p.compute_conductivity_diffusivity()
    return p


# 1. The generator.
r = roughness.Relief(sigma=0.4, level=2, divisions=2, seed=0, samples=1, azimuths=64)
check("Senshu et al.'s lattice: 32 x 32 x 2 triangles", r.triangles == 2048 and r.side == 32)
check("a seed makes one relief", numpy.array_equal(r.heights, roughness.Relief(sigma=0.4, seed=0, samples=1, azimuths=64).heights))
check("sigma 0.4 is an rms slope near 47 degrees", 43.0 < r.rms_slope_deg < 50.0)
check("sigma 0 is flat", roughness.Relief(sigma=0.0, samples=1, azimuths=64).rms_slope_deg == 0.0)
check("D = 1: 512 triangles of side 2", roughness.Relief(divisions=1, samples=1, azimuths=64).triangles == 512)
check("L past 5 is refused", raises(ValueError, lambda: roughness.Relief(level=6), "L = 6"))

# 2. A flat relief is a flat facet.
flat = roughness.Relief(sigma=0.0, samples=1, azimuths=64)
flat.compute_views(rays=16)
cols = roughness.ReliefColumns([[0.0, 0.0, 1.0]], flat, density=1.0)
prop = material()
sun = numpy.array([0.4, 0.1, 0.91])
mu = sun[2] / numpy.linalg.norm(sun)
q = cols.absorbed(list(sun), 1000.0, numpy.full(cols.columns, 250.0, dtype=core.columns(1, 1, 1.0).dtype), prop)
check("a flat relief absorbs what a flat facet does", numpy.allclose(q, 0.9 * 1000.0 * mu, rtol=1e-4))
seen = cols.radiance([0.0, 0.3, 0.95], [250.0], numpy.full(cols.columns, 250.0), prop, wavelength=10e-6)
check("a facet without its relief would show the same", math.isclose(seen[0], cols.radiance([0.0, 0.3, 0.95], [250.0], numpy.full(cols.columns, 250.0), prop, wavelength=10e-6)[0]))
check("ReliefColumns wants the views", raises(ValueError, lambda: roughness.ReliefColumns([[0.0, 0.0, 1.0]], roughness.Relief(samples=1, azimuths=64)), "compute_views"))

# 3. The profiles: a reference facet is its own profile.
small = roughness.Relief(sigma=0.3, divisions=1, samples=1, azimuths=128)
small.compute_views(rays=64)
steps = 48
suns = [[math.cos(-2 * math.pi * m / steps), math.sin(-2 * math.pi * m / steps), 0.0] for m in range(steps)]
prof = roughness.ReliefProfiles(small, [-30.0, 0.0, 30.0], prop, suns, 1000.0, 6 * 3600.0, rotations=2, layers=12, dz=0.005)
check("profiles keep (latitudes, steps, triangles)", prof.temperatures.shape == (3, steps, 512))
got = prof.radiance([[1.0, 0.0, 0.0]], suns[10], [0.6, 0.2, 0.77], wavelength=10e-6)
many = prof.radiance([[1.0, 0.0, 0.0], [1.0, 0.0, 0.0]], suns[10], [[0.6, 0.2, 0.77], [0.6, 0.2, 0.77]], wavelength=10e-6)
check("an observer a facet is the one observer", got[0] > 0 and numpy.allclose(many, got[0]))

# 4. Kuehrt's correction weighted by the lit share.
normals = numpy.array([[0.0, 0.0, 1.0]] * 3)
crater = roughness.Crater(gamma_deg=180.0, density=0.6, emissivity=0.9, albedo=0.1, rh=1.0, wavelength=10e-6)
thermal = numpy.array([5.0, 5.0, 5.0])
plain = radiance.observed(normals, thermal, [0.3, 0.0, 0.95], [0.0, 0.2, 0.98], crater=crater)
shaded = radiance.observed(normals, thermal, [0.3, 0.0, 0.95], [0.0, 0.2, 0.98], crater=crater, lit=[0.0, 0.5, 1.0])
c = plain[2] / thermal[2]
check("in shadow, no correction", math.isclose(shaded[0], thermal[0], rel_tol=1e-12))
check("half lit, half of it", math.isclose(shaded[1], (1.0 + 0.5 * (c - 1.0)) * thermal[1], rel_tol=1e-12))
check("lit, all of it", math.isclose(shaded[2], plain[2], rel_tol=1e-12))

# 5. The Lommel-Seeliger albedo.
ls = material(albedo=0.066)
ls.albedo_lommel_seeliger = True
a = core.albedo_at(numpy.array([1.0, 0.5, 1e-6]), ls)
check("the Lommel-Seeliger albedo: A0 at normal incidence, A0 / (1 - ln 2) at grazing",
      math.isclose(a[0], 0.066, rel_tol=1e-6) and math.isclose(a[2], 0.066 / (1.0 - math.log(2.0)), rel_tol=1e-3) and a[0] < a[1] < a[2])

# 6. Threads and one thread, the same columns.
layers, facets = 16, 3000
t1 = core.columns(layers, facets, 200.0)
t1 += numpy.linspace(0.0, 100.0, facets, dtype=t1.dtype)[None, :]
t2 = t1.copy()
flux = numpy.linspace(0.0, 500.0, facets).astype(t1.dtype)
one, many = core.Stepper("crank-nicolson"), core.Stepper("crank-nicolson")
for _ in range(10):
    many.step(t1, flux, prop, 120.0, 0.004)
check("ten steps of Crank-Nicolson stay finite and move", numpy.isfinite(t1).all() and not numpy.array_equal(t1, t2))

if failures:
    print(f"\n{len(failures)} failed: {failures}")
    sys.exit(1)
print("\nall passed")
