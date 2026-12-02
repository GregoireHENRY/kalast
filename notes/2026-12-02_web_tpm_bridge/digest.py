#!/usr/bin/env python
"""The thermal package's newer parts, called once each on fixed inputs, their
numbers printed: run on the desktop and in the browser page, the two outputs
are compared by `compare.py`.

    .venv/bin/python notes/2026-12-02_web_tpm_bridge/digest.py > desktop.txt
    node run_in_page.mjs http://127.0.0.1:8777/ digest.py > page.txt
    .venv/bin/python notes/2026-12-02_web_tpm_bridge/compare.py desktop.txt page.txt

A line is `@ key kind | numbers`; an array of more than 40 values is its
count, sum, sum of magnitudes, least, greatest and 24 values across it.
Inputs are simple numbers, so that the two sides are given the same bits.
"""

import os
import sys
import tempfile

import numpy

import kalast  # noqa: F401
from kalast._rs.tpm import emit as rs_emit
from kalast._rs.tpm import nodes as rs_nodes
from kalast._rs.tpm import radiance as rs_radiance
from kalast.tpm import column, core, emit, exchange, explicit, heating, implicit, nonuniform, properties, radiance, roughness, routine
from kalast.util import STEFAN_BOLTZMANN

ONLY = [a for a in sys.argv[1:] if not a.startswith("-")]


def out(key, value):
    if isinstance(value, (tuple, list)) and any(isinstance(v, numpy.ndarray) for v in value):
        for i, v in enumerate(value):
            out(f"{key}[{i}]", v)
        return
    if isinstance(value, str):
        sys.stdout.write(f"@ {key} str | {value}\n")
        return
    if value is None:
        sys.stdout.write(f"@ {key} none |\n")
        return
    a = numpy.asarray(value)
    # An array by its type; Python's own values by theirs, a list or a tuple by those it holds: the type numpy
    # would give a Python int is the machine's, 64 bits on the desktop and 32 in a page.
    if isinstance(value, numpy.ndarray):
        kind = f"ndarray:{a.dtype}"
    elif isinstance(value, (list, tuple)):
        kind = f"{type(value).__name__}[{'+'.join(sorted({type(v).__name__ for v in value}))}]:{'float64' if a.dtype.kind == 'f' else 'whole'}"
    else:
        kind = f"{type(value).__name__}:{'float64' if a.dtype.kind == 'f' else 'whole'}"
    flat = a.astype(numpy.float64).ravel()
    if flat.size > 40:
        at = numpy.linspace(0, flat.size - 1, 24).astype(int)
        numbers = [flat.size, numpy.nansum(flat), numpy.nansum(numpy.abs(flat)), numpy.nanmin(flat), numpy.nanmax(flat)] + [flat[i] for i in at]
        kind = "summary:" + kind
    else:
        numbers = list(flat)
    sys.stdout.write(f"@ {key} {kind}:{list(a.shape)} | " + " ".join(f"{float(x):.17g}" for x in numbers) + "\n")


def raises(key, f):
    try:
        f()
    except BaseException as e:  # noqa: BLE001
        out(key, f"{type(e).__name__}: {e}")
    else:
        out(key, "no error")


def attempt(key, f):
    """What `f` gives, or the error it raises."""
    try:
        value = f()
    except BaseException as e:  # noqa: BLE001
        out(key, f"{type(e).__name__}: {e}")
    else:
        out(key, value)


def section(name):
    return not ONLY or name in ONLY


def sphere(level):
    """A sphere of radius 1 from an octahedron: vertices and facets, the normals outward."""
    v = [(1.0, 0.0, 0.0), (-1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, -1.0, 0.0), (0.0, 0.0, 1.0), (0.0, 0.0, -1.0)]
    f = [(0, 2, 4), (2, 1, 4), (1, 3, 4), (3, 0, 4), (2, 0, 5), (1, 2, 5), (3, 1, 5), (0, 3, 5)]
    for _ in range(level):
        mid, new = {}, []

        def middle(a, b):
            k = (min(a, b), max(a, b))
            if k not in mid:
                m = numpy.array(v[a]) + numpy.array(v[b])
                v.append(tuple(m / numpy.sqrt((m * m).sum())))
                mid[k] = len(v) - 1
            return mid[k]

        for a, b, c in f:
            ab, bc, ca = middle(a, b), middle(b, c), middle(c, a)
            new += [(a, ab, ca), (ab, b, bc), (ca, bc, c), (ab, bc, ca)]
        f = new
    return numpy.array(v, dtype=numpy.float64), numpy.array(f, dtype=numpy.int64)


def wings(n):
    """Two unit squares at a right angle, facing each other's side: one in the plane z = 0 looking up, one in the
    plane x = 0 looking along x. `(2 n n 2, 3, 3)` corners, the first half the first wing."""
    tris = []
    for wing in range(2):
        for i in range(n):
            for j in range(n):
                a, b = i / n, (i + 1) / n
                c, d = j / n, (j + 1) / n
                if wing == 0:  # (x, y, 0), normal +z
                    quad = [(a, c, 0.0), (b, c, 0.0), (b, d, 0.0), (a, d, 0.0)]
                else:  # (0, y, z), normal +x
                    quad = [(0.0, c, a), (0.0, d, a), (0.0, d, b), (0.0, c, b)]
                tris += [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]]
    return numpy.array(tris, dtype=numpy.float32)


# --- the material ------------------------------------------------------------------

PROP = properties.Properties(albedo=0.1, emissivity=0.9, density=2000.0, heat_capacity=600.0, thermal_inertia=200.0)
PROP.compute_conductivity_diffusivity()
MOON = properties.Properties(albedo=0.12, emissivity=0.95, density=1800.0, heat_capacity=600.0, conductivity=3.4e-3)
MOON.compute_thermal_inertia()
MOON.compute_diffusivity()
LAYERS, FACETS, DZ = 24, 5, 2e-3
COSI = numpy.array([1.0, 0.8, 0.5, 0.1, -0.2])
FLUX = numpy.array([1100.0, 800.0, 400.0, 50.0, 0.0])

if section("properties"):
    p = properties.Properties(albedo=0.12, emissivity=0.95, density=1800.0, heat_capacity=600.0, conductivity=3.4e-3)
    p.compute_thermal_inertia()
    p.compute_diffusivity()
    out("props.fields", [p.albedo, p.emissivity, p.density, p.heat_capacity, p.thermal_inertia, p.conductivity, p.diffusivity])
    out("props.repr.plain", repr(p))
    out("props.laws.none", p.radiative_conductivity)
    out("props.poly.none", p.heat_capacity_polynomial)
    out("props.incidence.none", p.albedo_incidence)
    out("props.maxdt.plain", p.stability_maxdt(2e-3))
    p.radiative_conductivity = 2.7
    p.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
    p.albedo_incidence = (0.06, 0.25)
    out("props.laws", [p.radiative_conductivity] + list(p.heat_capacity_polynomial) + list(p.albedo_incidence))
    out("props.laws.types", f"{type(p.radiative_conductivity).__name__} {type(p.heat_capacity_polynomial).__name__} {type(p.albedo_incidence).__name__}")
    out("props.repr.laws", repr(p))
    out("props.maxdt.laws", p.stability_maxdt(2e-3, 0.5, temperatures=(40.0, 400.0)))
    out("props.maxdt.laws.s", p.stability_maxdt(2e-3, s=0.25))
    raises("props.error.radiative", lambda: setattr(p, "radiative_conductivity", -1.0))
    raises("props.error.polynomial", lambda: setattr(p, "heat_capacity_polynomial", [1.0] * 6))
    raises("props.error.incidence", lambda: setattr(p, "albedo_incidence", (-0.1, 0.2)))
    q = properties.Properties(albedo=0.1, emissivity=0.9, density=2000.0, heat_capacity=600.0, thermal_inertia=200.0)
    raises("props.error.maxdt", lambda: q.stability_maxdt(2e-3))
    q.compute_conductivity()
    out("props.compute.conductivity", [q.conductivity, q.diffusivity])
    q.compute_conductivity_diffusivity()
    out("props.compute.both", [q.conductivity, q.diffusivity])
    q.heat_capacity_polynomial = [700.0, 0.5]
    out("props.poly.short", q.heat_capacity_polynomial)
    q.heat_capacity_polynomial = None
    q.albedo_incidence = None
    out("props.poly.cleared", q.heat_capacity_polynomial)
    out("props.repr.cleared", repr(q))
    out("props.presets", [properties.MOON.albedo, properties.MOON.thermal_inertia, properties.DIDYMOS.thermal_inertia, properties.DEIMOS.emissivity])
    out("props.functions", [properties.conductivity(200.0, 2000.0, 600.0), properties.diffusivity(0.03, 2000.0, 600.0),
                            properties.thermal_inertia(0.03, 2000.0, 600.0), properties.skin_depth_1(2.8e-8, 8136.0),
                            properties.skin_depth_2pi(2.8e-8, 8136.0)])

if section("core"):
    limit = core.stability_maxdt(PROP.diffusivity, DZ * DZ)
    out("core.limit", limit)
    t = core.columns(LAYERS, FACETS, 250.0)
    for _ in range(300):
        core.flux_bc(t, FLUX, PROP, DZ)
        core.heat_conduction(t, PROP, 0.9 * limit, DZ)
        core.bottom_flux(t, 0.018, PROP, DZ)
    out("core.explicit.properties", t)
    out("core.insolation.properties", core.insolation(1.2, COSI, PROP))
    out("core.insolation.lit", core.insolation(1.2, COSI, PROP, lit=numpy.array([1.0, 0.5, 0.0, 1.0, 1.0])))
    moon = properties.Properties(albedo=0.12, emissivity=0.95, density=1800.0, heat_capacity=600.0, conductivity=3.4e-3)
    moon.compute_thermal_inertia()
    moon.compute_diffusivity()
    moon.radiative_conductivity = 2.7
    moon.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
    moon.albedo_incidence = (0.06, 0.25)
    out("core.insolation.law", core.insolation(1.0, COSI, moon))
    raises("core.insolation.error.prop", lambda: core.insolation(1.0, COSI, 3.0))
    raises("core.insolation.error.cosi", lambda: core.insolation(1.0, 0.5, PROP))
    raises("core.flux_bc.error.t", lambda: core.flux_bc(numpy.zeros((LAYERS, FACETS)), FLUX, PROP, DZ))
    raises("core.flux_bc.error.flux", lambda: core.flux_bc(core.columns(LAYERS, FACETS, 250.0), -FLUX - 1.0, PROP, DZ))
    raises("core.flux_bc.error.count", lambda: core.flux_bc(core.columns(LAYERS, FACETS, 250.0), FLUX[:3], PROP, DZ))

    # One material with laws, stepped as the ground of one material that it then is.
    t = core.columns(LAYERS, FACETS, 250.0)
    step = 0.9 * moon.stability_maxdt(DZ, 0.5, temperatures=(40.0, 400.0))
    out("core.law.step", step)
    for _ in range(300):
        core.flux_bc(t, FLUX, moon, DZ)
        core.heat_conduction(t, moon, step, DZ)
        core.bottom_flux(t, 0.018, moon, DZ)
    out("core.explicit.laws", t)

    # The albedo's law where the sunlight is computed from the Sun's height, and a ground made of a material
    # with laws, which takes them.
    t = core.columns(LAYERS, FACETS, 250.0)
    for _ in range(50):
        core.solar_bc(t, 1.0, COSI, moon, DZ)
        core.heat_conduction(t, moon, step, DZ)
        core.bottom_adiabatic(t)
    out("core.solar_bc.laws", t)
    of_moon = core.Ground(moon, LAYERS, FACETS)
    out("core.ground.of_laws", [of_moon.radiative_conductivity] + list(of_moon.heat_capacity_polynomial) + list(of_moon.albedo_incidence))
    t = core.columns(LAYERS, FACETS, 250.0)
    for _ in range(50):
        core.solar_bc(t, 1.0, COSI, of_moon, DZ)
        core.heat_conduction(t, of_moon, step, DZ)
    out("core.solar_bc.ground_laws", t)

    g = core.Ground(PROP, LAYERS, FACETS)
    g.albedo = numpy.linspace(0.05, 0.3, FACETS)
    g.conductivity[:6] = 0.02
    g.density = 1500.0
    out("core.ground.shape", [g.layers, g.facets])
    out("core.ground.albedo", g.albedo)
    out("core.ground.conductivity", g.conductivity)
    out("core.ground.density", numpy.broadcast_to(g.density, (LAYERS, FACETS)))
    out("core.ground.maxdt", g.stability_maxdt(DZ))
    out("core.ground.laws.none", [g.radiative_conductivity])
    out("core.ground.poly.none", g.heat_capacity_polynomial)
    out("core.ground.incidence.none", g.albedo_incidence)
    g.radiative_conductivity = 1.5
    g.heat_capacity_polynomial = [300.0, 1.0]
    g.albedo_incidence = (0.05, 0.2)
    out("core.ground.laws", [g.radiative_conductivity] + list(g.heat_capacity_polynomial) + list(g.albedo_incidence))
    out("core.ground.laws.types", f"{type(g.heat_capacity_polynomial).__name__} {type(g.albedo_incidence).__name__}")
    out("core.ground.maxdt.between", g.stability_maxdt(DZ, 0.5, temperatures=(50.0, 400.0)))
    out("core.ground.repr", repr(g))
    raises("core.ground.error.radiative", lambda: setattr(g, "radiative_conductivity", float("nan")))
    raises("core.ground.error.polynomial", lambda: setattr(g, "heat_capacity_polynomial", []))
    out("core.insolation.ground", core.insolation(1.0, COSI, g))
    t = core.columns(LAYERS, FACETS, 250.0)
    step = 0.9 * g.stability_maxdt(DZ, 0.5, temperatures=(50.0, 400.0))
    for _ in range(300):
        core.flux_bc(t, FLUX, g, DZ)
        core.heat_conduction(t, g, step, DZ)
        core.bottom_flux(t, 0.018, g, DZ)
    out("core.explicit.ground", t)
    g.heat_capacity_polynomial = None
    g.albedo_incidence = None
    out("core.ground.cleared", g.heat_capacity_polynomial)

    # What a ground is assigned is kept at its shape: a number, one a facet, one a layer.
    kept = core.Ground(PROP, LAYERS, FACETS)
    kept.density = 1500.0
    kept.heat_capacity = numpy.linspace(500.0, 800.0, FACETS)
    kept.conductivity = (PROP.conductivity * numpy.arange(1, LAYERS + 1))[:, None]
    kept.emissivity = [0.9, 0.8, 0.7, 0.95, 0.85]
    kept.albedo = 0.2
    out("core.ground.kept.shapes", f"{kept.density.shape} {kept.heat_capacity.shape} {kept.conductivity.shape} {kept.emissivity.shape} {kept.albedo.shape} {kept.emissivity.dtype}")
    out("core.ground.kept.conductivity", kept.conductivity)
    t = core.columns(LAYERS, FACETS, 270.0)
    step = 0.9 * kept.stability_maxdt(DZ)
    for _ in range(100):
        core.solar_bc(t, 1.2, COSI, kept, DZ)
        core.heat_conduction(t, kept, step, DZ)
        core.bottom_adiabatic(t)
    out("core.ground.kept.stepped", t)
    raises("core.ground.error.albedo", lambda: setattr(kept, "albedo", numpy.ones(FACETS + 1)))
    raises("core.ground.error.layer", lambda: setattr(kept, "conductivity", numpy.ones(LAYERS)))
    raises("core.ground.error.shape", lambda: setattr(kept, "density", numpy.ones((LAYERS + 1, FACETS))))
    out("core.effective_temperature", core.effective_temperature(1.2, numpy.array([0.25, 0.3]), 0.1, 0.9))
    out("core.effective_temperature.one", core.effective_temperature(1.0, 0.25, 0.1, 0.9))
    out("core.mean_incidence", core.mean_incidence(numpy.array([-1.2, 0.0, 0.7]), 0.3))
    raises("core.effective_temperature.error", lambda: core.effective_temperature(1.0, numpy.ones(5), numpy.ones(3), 0.9))
    out("core.scalars", [core.stability(PROP.diffusivity, 10.0, DZ * DZ), core.stability_maxdt(PROP.diffusivity, DZ * DZ, 0.25),
                         core.conduction(250.0, 100.0, 0.03, DZ), core.radiation_sun(1.2, 0.5, 0.1), core.radiation_emitted(0.0, 300.0, 0.9)])
    out("core.scalars.types", " ".join(type(v).__name__ for v in (core.stability_maxdt(1e-6, 1e-6, 0.5), core.radiation_sun(1.0, 0.0, 0.1), properties.skin_depth_1(1.0, 3.141592653589793))))

    z = core.Ground.graded_depths(DZ, 2.0)
    out("core.graded.depths", z)
    out("core.graded.depths.ratio", core.Ground.graded_depths(DZ, 2.0, ratio=1.3))
    z64 = z.astype(numpy.float64)
    density = 1800.0 - 700.0 / (1.0 + z64 / 0.06)  # looser toward the surface, without an exponential
    conductivity = 3.4e-3 - (3.4e-3 - 7.4e-4) * (1800.0 - density) / 700.0
    graded = core.Ground.graded(moon, 3, DZ, 2.0, conductivity=conductivity, density=density)
    out("core.graded.shape", [graded.layers, graded.facets])
    out("core.graded.conductivity", graded.conductivity)
    out("core.graded.density", graded.density)
    out("core.graded.heat_capacity", graded.heat_capacity)
    out("core.graded.laws", [graded.radiative_conductivity] + list(graded.heat_capacity_polynomial) + list(graded.albedo_incidence))
    plain = core.Ground.graded(PROP, 2, DZ, 1.0, ratio=1.3)
    out("core.graded.plain.conductivity", plain.conductivity)
    raises("core.graded.error.count", lambda: core.Ground.graded(moon, 3, DZ, 2.0, conductivity=conductivity[:5]))
    raises("core.graded.error.value", lambda: core.Ground.graded(moon, 3, DZ, 2.0, density=-density))
    safe = graded.stability_maxdt(DZ, 0.5, temperatures=(40.0, 400.0))
    out("core.graded.maxdt", safe)

    cos3 = numpy.array([1.0, 0.75, 0.25])
    for scheme, options, factor in (("explicit", {}, 0.9), ("rkc", {"stages": 4}, 3.0), ("backward-euler", {}, 20.0),
                                    ("crank-nicolson", {}, 20.0), ("bdf2", {}, 20.0)):
        stepper = core.Stepper(scheme, **options)
        out(f"core.stepper.{scheme}.repr", repr(stepper))
        out(f"core.stepper.{scheme}.is", f"{stepper.scheme} {stepper.stages} {stepper.newton_iterations}")
        out(f"core.stepper.{scheme}.threshold", stepper.newton_threshold)
        t = core.columns(LAYERS, FACETS, 250.0)
        for i in range(240):
            stepper.step(t, FLUX * (0.5 + 0.5 * ((i % 40) / 40.0)), PROP, factor * limit, DZ, bottom_flux=0.01)
        out(f"core.stepper.{scheme}.properties", t)
        stepper = core.Stepper(scheme, **options)
        t = core.columns(graded.layers, 3, 250.0)
        for i in range(240):
            day = cos3 * (1.0 - ((i % 60) / 60.0))
            stepper.step(t, core.insolation(1.0, day, graded), graded, factor * safe, DZ, bottom_flux=0.018)
        out(f"core.stepper.{scheme}.moon", t)
        stepper = core.Stepper(scheme, **options)
        t = core.columns(LAYERS, FACETS, 250.0)
        for i in range(120):
            stepper.step(t, FLUX, moon, factor * 0.5 * moon.stability_maxdt(DZ, 0.5, temperatures=(40.0, 400.0)), DZ)
        out(f"core.stepper.{scheme}.laws", t)
    stepper = core.Stepper("bdf2", newton_threshold=0.01, newton_iterations=20)
    out("core.stepper.newton", [stepper.newton_threshold, stepper.newton_iterations])
    t = core.columns(LAYERS, FACETS, 250.0)
    for i in range(60):
        stepper.step_surface(t, numpy.array([260.0, 270.0, 280.0, 290.0, 300.0]) + i / 10.0, PROP, 20.0 * limit, DZ)
        if i == 30:
            stepper.reset()
    out("core.stepper.surface", t)
    out("core.stepper.rkc", [core.Stepper.rkc_stability(4), core.Stepper.rkc_stages(10.0)])
    raises("core.stepper.error.scheme", lambda: core.Stepper("nope"))
    raises("core.stepper.error.stages", lambda: core.Stepper("rkc", stages=0))
    raises("core.stepper.error.newton", lambda: core.Stepper("bdf2", newton_threshold=-1.0))
    raises("core.stepper.error.t", lambda: core.Stepper("bdf2").step(numpy.zeros((LAYERS, FACETS)), FLUX, PROP, 1.0, DZ))
    raises("core.stepper.error.count", lambda: core.Stepper("bdf2").step(core.columns(LAYERS, FACETS, 250.0), FLUX[:2], PROP, 1.0, DZ))
    raises("core.stepper.error.unstable", lambda: core.Stepper("explicit").step(core.columns(LAYERS, FACETS, 250.0), FLUX, PROP, 5.0 * limit, DZ))
    raises("core.bottom_flux.error", lambda: core.bottom_flux(core.columns(LAYERS, FACETS, 250.0), float("nan"), PROP, DZ))

    # A long explicit run on a graded ground: its thick layers step by less than a float holds, and the ground
    # carries what is left from one step to the next, for each array it steps by the array. A ground of its own for
    # each run: one that has stepped an array since gone may take the next for it, where the two share an address.
    def fresh():
        return core.Ground.graded(moon, 3, DZ, 2.0, conductivity=conductivity, density=density)

    long = fresh()
    t = core.columns(long.layers, 3, 250.0)
    for _ in range(4000):
        core.flux_bc(t, numpy.array([600.0, 300.0, 0.0]), long, DZ)
        core.heat_conduction(t, long, 0.9 * safe, DZ)
        core.bottom_flux(t, 0.018, long, DZ)
    out("core.remainder.surface", t[0])
    out("core.remainder.all", t.ravel()[::2][:40])
    out("core.remainder.rest", t.ravel()[1::2][:40])
    out("core.remainder.deep", t[20:].ravel())
    # One ground stepping two bodies' temperatures in turn, by the functions and by the explicit stepper.
    for name, steppers in (("functions", None), ("stepper", (core.Stepper("explicit"), core.Stepper("explicit")))):
        shared = fresh()
        a, b = core.columns(shared.layers, 3, 250.0), core.columns(shared.layers, 3, 180.0)
        for _ in range(2000):
            for k, (t, flux) in enumerate(((a, numpy.array([600.0, 300.0, 0.0])), (b, numpy.array([50.0, 900.0, 200.0])))):
                if steppers:
                    steppers[k].step(t, flux, shared, 0.9 * safe, DZ, bottom_flux=0.018)
                else:
                    core.flux_bc(t, flux, shared, DZ)
                    core.heat_conduction(t, shared, 0.9 * safe, DZ)
                    core.bottom_flux(t, 0.018, shared, DZ)
        for which, t in (("a", a), ("b", b)):
            out(f"core.remainder.two.{name}.{which}.top", t[:12].ravel())
            out(f"core.remainder.two.{name}.{which}.middle", t[12:22].ravel())
            out(f"core.remainder.two.{name}.{which}.deep", t[22:].ravel())

if section("nodes"):
    zc = nonuniform.column(0.05)
    out("nodes.column", zc)
    out("nodes.column.options", nonuniform.column(0.05, 8, 4, 12))
    zu = 2e-3 * numpy.arange(30)
    out("nodes.uniform_coefficients", routine.uniform_coefficients(zu, 10.0))
    lo, hi = routine.nonuniform_coefficients(zc, 10.0)
    out("nodes.coefficients.lo", lo)
    out("nodes.coefficients.hi", hi)
    out("nodes.max_dt", routine.nonuniform_max_dt(zc, PROP.diffusivity))
    out("nodes.max_dt.s", routine.nonuniform_max_dt(zc, PROP.diffusivity, 0.25))
    se = STEFAN_BOLTZMANN * 0.9
    flux4 = numpy.array([1100.0, 600.0, 200.0, 0.0])
    step = 0.8 * routine.nonuniform_max_dt(zc, PROP.diffusivity)
    for name, dtype in (("float64", numpy.float64), ("float32", numpy.float32)):
        temperature = numpy.full((4, zc.size), 250.0, dtype=dtype)
        coefficients = routine.nonuniform_coefficients(zc, step)
        for _ in range(200):
            routine.step_surface_newton(temperature, flux4, se, PROP.conductivity, 2.0 * (zc[1] - zc[0]))
            routine.step_conduction(temperature, PROP.diffusivity, coefficients)
        out(f"nodes.routine.{name}", temperature)
    temperature = numpy.full((4, zu.size), 250.0)
    coefficients = (routine.uniform_coefficients(zu, 20.0).astype(numpy.float64),)
    for _ in range(200):
        routine.step_surface_newton(temperature, flux4, se, PROP.conductivity, 2.0 * (zu[1] - zu[0]))
        routine.step_conduction(temperature, PROP.diffusivity, coefficients)
    out("nodes.routine.uniform", temperature)

    for scheme in ("forward-euler", "rkc"):
        dt = step if scheme == "forward-euler" else 12.0 * step
        solver = explicit.Solver(zc, PROP.diffusivity, dt, scheme=scheme)
        out(f"nodes.explicit.{scheme}.is", [solver.spectral_radius, solver.max_dt_forward_euler, solver.stages, solver.beta, solver.speedup])
        out(f"nodes.explicit.{scheme}.a", solver.a)
        out(f"nodes.explicit.{scheme}.c", solver.c)
        temperature = numpy.full((4, zc.size), 250.0)
        for _ in range(150):
            temperature = solver.step_radiative(temperature, flux4, PROP.conductivity, se)
        out(f"nodes.explicit.{scheme}.radiative", temperature)
        one = numpy.full(zc.size, 250.0)
        for i in range(150):
            one = solver.step_dirichlet(one, 250.0 + 0.2 * i)
        out(f"nodes.explicit.{scheme}.dirichlet", one)
    out("nodes.rkc_coefficients", explicit.rkc_coefficients(5))
    out("nodes.rkc_stability_boundary", explicit.rkc_stability_boundary(5))
    out("nodes.stages_for", explicit.stages_for(20.0))
    raises("nodes.explicit.error.unstable", lambda: explicit.Solver(zc, PROP.diffusivity, 5.0 * step, scheme="forward-euler").step_dirichlet(numpy.full(zc.size, 250.0), 260.0))
    raises("nodes.explicit.error.stages", lambda: explicit.Solver(zc, PROP.diffusivity, 500.0 * step, scheme="rkc", stages=2))

    for scheme in ("backward-euler", "crank-nicolson", "bdf2"):
        solver = implicit.Solver(zc, PROP.diffusivity, 40.0 * step, scheme=scheme)
        out(f"nodes.implicit.{scheme}.theta", solver.theta)
        out(f"nodes.implicit.{scheme}.v", solver.v)
        out(f"nodes.implicit.{scheme}.a", solver.a)
        temperature = numpy.full((4, zc.size), 250.0)
        for _ in range(100):
            temperature = solver.step_radiative(temperature, flux4, PROP.conductivity, se)
        out(f"nodes.implicit.{scheme}.radiative", temperature)
        out(f"nodes.implicit.{scheme}.history", solver._prev)
        solver.reset()
        one = numpy.full(zc.size, 250.0)
        for i in range(100):
            one = solver.step_dirichlet(one, 250.0 + 0.2 * i)
        out(f"nodes.implicit.{scheme}.dirichlet", one)
    solver = implicit.Solver(zc, PROP.diffusivity, 40.0 * step, scheme="bdf2")
    solver._prev = numpy.full((4, zc.size), 240.0)
    out("nodes.implicit.set_history", solver.step_radiative(numpy.full((4, zc.size), 250.0), flux4, PROP.conductivity, se))
    banded = implicit.banded_matrix(zc, PROP.diffusivity, 40.0 * step)
    out("nodes.implicit.banded", implicit.step_dirichlet(banded, numpy.full(zc.size, 250.0), 260.0))
    raises("nodes.implicit.error.scheme", lambda: rs_nodes.Implicit(zc, PROP.diffusivity, 1.0, scheme="nope"))
    raises("nodes.implicit.error.flux", lambda: rs_nodes.Implicit(zc, PROP.diffusivity, 1.0).step(numpy.full(zc.size, 250.0)))
    raises("nodes.error.z", lambda: rs_nodes.coefficients(zc.astype(numpy.float32), 1.0))
    raises("nodes.error.shape", lambda: rs_nodes.Implicit(zc, PROP.diffusivity, 1.0).step(numpy.zeros((2, 2, zc.size)), surface=250.0))

    out("nodes.R350", nonuniform.R350())
    out("nodes.transition_layers", nonuniform.transition_layers(1100.0, 1800.0, 0.06, zc))
    out("nodes.conductivity", nonuniform.conductivity(7.4e-4, numpy.array([100.0, 250.0, 390.0])))
    out("nodes.conductivity.one", nonuniform.conductivity(7.4e-4, 250.0))
    out("nodes.heat_capacity", nonuniform.heat_capacity(numpy.array([8.9093e-9, -1.2340e-5, 2.3616e-3, 2.7431, -3.6125]), numpy.array([100.0, 250.0, 390.0])))
    n = zc.size
    profile = 250.0 + 40.0 / (1.0 + numpy.arange(n))
    out("nodes.conduction_1d", nonuniform.conduction_1d(profile, 1500.0, 600.0, numpy.full(n - 2, 1e-3), numpy.full(n - 2, 2e-3), 5.0))
    out("nodes.newton_method_fn", nonuniform.newton_method_fn(numpy.array([200.0, 300.0]), 500.0, 0.95, 1e-3, numpy.array([250.0, 240.0]), nonuniform.R350(), 2e-3))
    out("nodes.newton_method_dfn", nonuniform.newton_method_dfn(numpy.array([200.0, 300.0]), 0.95, 1e-3, numpy.array([250.0, 240.0]), nonuniform.R350(), 2e-3))
    raises("nodes.error.common", lambda: rs_nodes.transition_layers(numpy.array([1.0, 2.0]), 2.0, 3.0, numpy.array([1.0, 2.0, 3.0])))

if section("exchange"):
    tri = wings(2)
    out("exchange.triangles", tri)
    vf = exchange.ViewFactors.exact(tri)
    out("exchange.exact.repr", repr(vf))
    out("exchange.exact.shape", f"{vf.shape} {vf.nnz} {type(vf.shape).__name__}")
    out("exchange.exact.row_sums", vf.row_sums())
    data, indices, indptr = vf.csr()
    out("exchange.exact.csr.data", data)
    out("exchange.exact.csr.indices", indices)
    out("exchange.exact.csr.indptr", indptr)
    n = vf.shape[0]
    visible = exchange.ViewFactors.visible(tri, points=4)
    out("exchange.visible.row_sums", visible.row_sums())
    out("exchange.visible.nnz", visible.nnz)
    # A plate standing between the two wings hides part of each from the other.
    plate = numpy.array([[[0.25, 0.2, 0.25], [0.25, 0.8, 0.25], [0.6, 0.8, 0.6]], [[0.25, 0.2, 0.25], [0.6, 0.8, 0.6], [0.6, 0.2, 0.6]]], dtype=numpy.float32)
    blocked = exchange.ViewFactors.visible(numpy.concatenate([tri, plate]), points=16, threshold=1e-6, probe=False)
    out("exchange.blocked.row_sums", blocked.row_sums())
    dense = numpy.zeros((n, n), dtype=numpy.float32)
    for i in range(n):
        dense[i, indices[indptr[i]:indptr[i + 1]]] = data[indptr[i]:indptr[i + 1]]
    again = exchange.ViewFactors.from_dense(dense, 1e-7)
    out("exchange.from_dense", [again.nnz] + list(again.row_sums()))
    out("exchange.from_dense.threshold", exchange.ViewFactors.from_dense(dense.astype(numpy.float64), 0.05).nnz)
    rows = exchange.ViewFactors.from_csr(data, indices, indptr, n)
    out("exchange.from_csr", [rows.nnz] + list(rows.row_sums()))
    left, right = vf.block(0, n // 2), vf.block(n // 2, n // 2)
    out("exchange.block", f"{left.shape} {left.nnz} {right.shape} {right.nnz}")
    side = exchange.ViewFactors.hstack([left, right])
    out("exchange.hstack", [side.nnz] + list(side.row_sums()))
    under = exchange.ViewFactors.vstack([vf, visible])
    out("exchange.vstack", f"{under.shape} {under.nnz}")
    x = 1.0 + numpy.arange(n) / 4.0
    out("exchange.dot", vf.dot(x))
    incident = 1361.0 * numpy.where(numpy.arange(n) < n // 2, 0.8, 0.3)
    temperature = 280.0 + 5.0 * numpy.arange(n)
    for bounces in (1, 3, 0):
        scattered, thermal = exchange.absorbed(vf, 0.1, 0.9, incident=incident, temperature=temperature, bounces=bounces)
        out(f"exchange.absorbed.{bounces}.scattered", scattered)
        out(f"exchange.absorbed.{bounces}.thermal", thermal)
    scattered, thermal = exchange.absorbed(vf, numpy.linspace(0.05, 0.3, n), numpy.linspace(0.85, 0.95, n), temperature=temperature, tolerance=1e-9)
    out("exchange.absorbed.thermal_only", thermal)
    out("exchange.absorbed.no_sunlight", scattered)
    raises("exchange.error.triangles", lambda: exchange.ViewFactors.exact(numpy.zeros((4, 3, 2), dtype=numpy.float32)))
    raises("exchange.error.dtype", lambda: exchange.ViewFactors.exact(numpy.zeros((4, 3, 3))))
    raises("exchange.error.csr", lambda: exchange.ViewFactors.from_csr(data, indices, indptr[:-1], n))
    raises("exchange.error.indices", lambda: exchange.ViewFactors.from_csr(data, indices.astype(numpy.float64) + 0.5, indptr, n))
    raises("exchange.error.dot", lambda: vf.dot(x[:3]))
    raises("exchange.error.block", lambda: vf.block(n, 4))
    raises("exchange.error.new", lambda: exchange.ViewFactors())
    raises("exchange.error.absorbed", lambda: exchange.absorbed(vf, 1.5, 0.9, incident=incident))

if section("heating"):
    tri = wings(2)
    n = len(tri)
    half = n // 2
    rows = exchange.ViewFactors.exact(tri)
    vf = heating.ViewFactors(rows, offsets=[0, half], n_facets=[half, half])
    out("heating.shape", f"{vf.shape} {vf.nnz} {vf.n_bodies}")
    out("heating.row_sums", vf.row_sums())
    out("heating.row_sums.body", vf.row_sums(1))
    x = 1.0 + numpy.arange(n) / 4.0
    out("heating.dot", vf.dot(x))
    temperature = 280.0 + 5.0 * numpy.arange(n)
    emitted = heating.emitted(temperature, 0.9)
    out("heating.emitted", emitted)
    out("heating.emitted.each", heating.emitted(temperature.reshape(2, half), numpy.linspace(0.85, 0.95, n).reshape(2, half)))
    out("heating.emitted.one", heating.emitted(300.0, 0.9))
    reflected = 0.1 * 1361.0 * numpy.where(numpy.arange(n) < half, 0.8, 0.3)
    out("heating.stack", vf.stack([emitted[:half], None]))
    for bounces in (1, 4):
        attempt(f"heating.absorbed.{bounces}", lambda: heating.absorbed(vf, vf.stack([emitted[:half], emitted[half:]]), reflected, 0.9, 0.1, bounces=bounces))
    out("heating.absorbed.emitted_only", heating.absorbed(vf, emitted, None, numpy.linspace(0.85, 0.95, n), 0.1))
    attempt("heating.absorbed.body", lambda: heating.absorbed(vf, emitted, reflected, 0.9, 0.1, bounces=3, body=0))
    square = heating.ViewFactors(rows, offsets=[0], n_facets=[n])
    out("heating.absorbed.own", heating.absorbed(square, emitted, reflected, 0.9, 0.1, bounces=3, body=0))
    out("heating.radiosity", heating.radiosity(rows, emitted, 0.1, 5))
    out("heating.radiosity.one", heating.radiosity(vf, emitted, numpy.full(n, 0.1), 1))
    out("heating.delta_t_estimate", heating.delta_t_estimate(numpy.array([1.0, 5.0, 10.0]), numpy.array([150.0, 250.0, 350.0]), 0.9))
    out("heating.delta_t_estimate.one", heating.delta_t_estimate(5.0, 250.0, 0.9))
    out("heating.synodic_period", heating.synodic_period([8136.0, 42930.0]))
    raises("heating.error.synodic", lambda: heating.synodic_period([100.0, 100.0]))
    out("heating.pathological", heating.pathological_facets(vf, 0, threshold=0.1).astype(numpy.int64))
    vertices, facets = sphere(2)
    centres = vertices[facets].mean(axis=1)
    coarse_vertices, coarse_facets = sphere(1)
    proxies = coarse_vertices[coarse_facets].mean(axis=1)
    pairing = heating.FacetMap(centres, proxies)
    out("heating.facet_map.index", pairing.index)
    out("heating.facet_map.n_proxy", pairing.n_proxy)
    out("heating.facet_map.counts", pairing.counts())
    out("heating.facet_map.aggregate", pairing.aggregate(250.0 + 40.0 * centres[:, 0], numpy.full(len(centres), 0.5)))
    path = os.path.join(tempfile.mkdtemp(), "vf.npz")
    vf.save(path)
    loaded = heating.ViewFactors.load(path)
    out("heating.load", [loaded.nnz] + list(loaded.row_sums()))
    raises("heating.error.dot", lambda: vf.dot(x[:3]))
    raises("heating.error.rows", lambda: heating.radiosity(vf, emitted[:3], 0.1, 3))

if section("emit"):
    out("emit.scalars", [emit.planck(300.0, 10e-6), emit.planck_photon_count(300.0, 10e-6), emit.spectral_radiance(1e7, 0.9, 0.5, 1.1),
                         emit.steradian(2.0, 1e3), emit.irradiance(5.0, 1e-6), emit.reflectance(10e-6, 0.1, 2.0, 0.5, 1e3, 1.5e11)])
    w = numpy.linspace(7e-6, 14e-6, 15).astype(numpy.float32)
    r = (1.0 - numpy.abs(numpy.linspace(-1.0, 1.0, 15))).astype(numpy.float32)
    # `math::simpson_1_3` read past its arrays until 2 December 2026 (a panic): a module built before its mend
    # says so here, one built after gives Simpson's rule over the seven panels, checked against numpy's.
    attempt("emit.radiance", lambda: emit.radiance(1e7, r, w))
    attempt("emit.radiance.lengths", lambda: emit.radiance(1e7, r[:9].copy(), w))
    y = (numpy.float32(1e7) * r).astype(numpy.float64)
    x = w.astype(numpy.float64)
    simpson = sum((y[i] + 4.0 * y[i + 1] + y[i + 2]) * (x[i + 2] - x[i]) / 6.0 for i in range(0, 14, 2))

    def against_simpson():
        return bool(abs(emit.radiance(1e7, r, w) / simpson - 1.0) < 1e-5)

    attempt("emit.radiance.is_simpson", against_simpson)
    t = numpy.linspace(100.0, 400.0, 15).astype(numpy.float32)
    out("emit.planck_array", rs_emit.planck_array(t, w))
    out("emit.planck", radiance.planck(numpy.array([[200.0], [300.0]]), numpy.linspace(8e-6, 12e-6, 5)))
    raises("emit.error.count", lambda: rs_emit.planck_array(t[:3], w))
    raises("emit.error.dtype", lambda: rs_emit.planck_array(t.astype(numpy.float64), w))

if section("radiance"):
    wavelength = numpy.linspace(7e-6, 14e-6, 71)
    response = 1.0 - numpy.abs(numpy.linspace(-1.0, 1.0, 71)) ** 2
    band = radiance.BandRadiance(wavelength, response, emissivity=0.9, t_range=(30.0, 500.0), n_table=4000)
    temperatures = numpy.linspace(60.0, 480.0, 9)
    out("radiance.band.call", band(temperatures))
    out("radiance.band.exact", band.exact(temperatures))
    out("radiance.band.averaged", band.band_averaged(temperatures.reshape(3, 3)))
    out("radiance.band.brightness", band.brightness_temperature(band(temperatures)))
    out("radiance.band.is", [band.norm, band.bandwidth, band.effective_wavelength])
    out("radiance.band.table", band.l_table)
    out("radiance.band.solar", [band.solar_irradiance(1.2), band.solar_irradiance(1.0, 5000.0)])
    out("radiance.band.error", band.max_interpolation_error(97))
    raw = rs_radiance.Band(wavelength, response)
    out("radiance.raw.is", [raw.norm, raw.effective_wavelength, raw.emissivity] + list(raw.range))
    out("radiance.raw.range.type", type(raw.range).__name__)
    out("radiance.raw.table", raw.table)
    raises("radiance.error.band", lambda: rs_radiance.Band(wavelength[::-1].copy(), response))
    # Arrays of either float type, and lists, where a band, the image and the corrections take numbers.
    single = rs_radiance.Band(wavelength.astype(numpy.float32), list(response))
    out("radiance.single.is", [single.norm, single.effective_wavelength])
    out("radiance.single.radiance", single.radiance(numpy.array([150.0, 300.0], dtype=numpy.float32)))
    out("radiance.single.exact", single.exact([150.0, 300.0]))
    raises("radiance.error.axes", lambda: rs_radiance.Band(wavelength.reshape(1, -1), response))
    raises("radiance.error.one", lambda: raw.radiance(200.0))
    raises("radiance.error.text", lambda: raw.radiance("abc"))
    raises("radiance.error.range", lambda: band(numpy.array([600.0])))

    vertices, facets = sphere(2)
    corners = vertices[facets]
    normals = numpy.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    normals /= numpy.sqrt((normals * normals).sum(axis=1))[:, None]
    sun = numpy.array([0.8, 0.6, 0.0])
    det = numpy.array([0.6, -0.48, 0.64])
    mu0 = numpy.clip(normals @ sun, 0.0, 1.0)
    surface = 120.0 + 250.0 * mu0 ** 0.25
    thermal = band(surface)
    out("radiance.observed.plain", radiance.observed(normals, thermal, sun, det))
    crater = roughness.Crater(gamma_deg=150.0, density=0.4, emissivity=0.9, albedo=0.1, ntheta=12, nphi=12)
    out("radiance.observed.rough", radiance.observed(normals, thermal, sun, det, crater=crater))
    lit = numpy.where(numpy.arange(len(normals)) % 5 == 0, 0.0, 1.0)
    irradiance = band.solar_irradiance(1.2)
    out("radiance.observed.sunlight", radiance.observed(normals, thermal, sun, det, crater=crater, irradiance=irradiance, reflectance=0.1, lit=lit))
    out("radiance.observed.each", radiance.observed(normals.astype(numpy.float32), thermal, sun, det, irradiance=irradiance,
                                                    reflectance=numpy.linspace(0.05, 0.15, len(normals)), max_emission_deg=60.0, max_incidence_deg=80.0))
    out("radiance.observed.single", radiance.observed(normals, thermal.astype(numpy.float32), list(sun), tuple(det), irradiance=irradiance,
                                                      reflectance=0.1, lit=[float(x) for x in lit]))
    raises("radiance.observed.error.reflectance", lambda: radiance.observed(normals, thermal, sun, det, irradiance=1.0))
    raises("radiance.observed.error.sun", lambda: radiance.observed(normals, thermal, [0.0, 1.0], det))
    raises("radiance.observed.error.det", lambda: radiance.observed(normals, thermal, sun, "abc"))
    raises("radiance.observed.error.axes", lambda: radiance.observed(normals, thermal.reshape(-1, 1), sun, det))
    raises("radiance.observed.error.count", lambda: radiance.observed(normals, thermal[:5], sun, det))
    raises("radiance.observed.error.normals", lambda: radiance.observed(normals[:, :2], thermal, sun, det))
    seen = radiance.observed(normals, thermal, sun, det)
    image, which, flux = radiance.thermal_image(vertices, facets, seen, [5.0 * det[0], 5.0 * det[1], 5.0 * det[2]], list(-det), [0.0, 0.0, 1.0], 48, 32, fovy=0.5)
    out("radiance.image.perspective", image)
    out("radiance.image.perspective.facets", which)
    out("radiance.image.perspective.flux", flux)
    image, which, flux = radiance.thermal_image(vertices.astype(numpy.float32), facets.astype(numpy.int32), seen, 5.0 * det, -det, (0.0, 0.0, 1.0), 40, 40, half_height=1.2, distance=5.0)
    out("radiance.image.orthographic", image)
    out("radiance.image.orthographic.facets", which)
    out("radiance.image.orthographic.flux", flux)
    out("radiance.disc_flux", [radiance.disc_flux(vertices, facets, thermal, 1000.0 * det), radiance.disc_flux(vertices, facets, seen, 1000.0 * det, lambert=False)])
    raises("radiance.image.error.projection", lambda: radiance.thermal_image(vertices, facets, seen, 5.0 * det, -det, [0.0, 0.0, 1.0], 8, 8))
    raises("radiance.image.error.index", lambda: radiance.thermal_image(vertices, facets + 1000, seen, 5.0 * det, -det, [0.0, 0.0, 1.0], 8, 8, fovy=0.5))
    raises("radiance.disc_flux.error", lambda: radiance.disc_flux(vertices, facets, thermal[:4], 1000.0 * det))

if section("roughness"):
    crater = roughness.Crater(gamma_deg=160.0, density=0.5, emissivity=0.9, albedo=0.1, ntheta=16, nphi=16)
    out("roughness.correction", crater.correction(0.5, 0.3, 1.0))
    out("roughness.correction.type", type(crater.correction(0.5, 0.3, 1.0)).__name__)
    angles = numpy.array([0.1, 0.5, 0.9, 1.3])
    out("roughness.correction_many", crater.correction_many(angles, angles[::-1].copy(), numpy.array([0.0, 1.0, 2.0, 3.0])))
    vertices, facets = sphere(1)
    corners = vertices[facets]
    normals = numpy.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0])
    normals /= numpy.sqrt((normals * normals).sum(axis=1))[:, None]
    sun = [0.8, 0.6, 0.0]
    det = [0.6, -0.48, 0.64]
    out("roughness.corrections", crater.corrections(normals, sun, det))
    out("roughness.angles", roughness.Crater.angles([0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 0.6, 0.8]))
    out("roughness.table", crater.table(numpy.array([10.0, 40.0, 70.0]), numpy.array([0.0, 30.0]), numpy.array([0.0, 90.0, 180.0])))
    out("roughness.rms_slope", [roughness.rms_slope_deg(0.5, 160.0), roughness.coverage_for_rms_slope_deg(30.0, 160.0)])
    out("roughness.coverage.none", roughness.coverage_for_rms_slope_deg(89.0, 20.0))
    raises("roughness.error.many", lambda: crater.correction_many(angles, angles[:2].copy(), angles))
    out("roughness.correction_many.lists", crater.correction_many([0.1, 0.5], (0.9, 0.5), numpy.array([0.0, 1.0], dtype=numpy.float32)))
    out("roughness.table.single", crater.table(numpy.array([10.0, 40.0], dtype=numpy.float32), [0.0, 30.0], [90.0]))
    out("roughness.default", roughness.Crater().correction(0.4, 0.2, 0.5))

    some = normals[:6]
    craters = roughness.CraterColumns(some, gamma_deg=140.0, density=0.6, rings=2)
    out("craters.repr", repr(craters))
    out("craters.is", [craters.gamma_deg, craters.density, craters.rings, craters.elements, craters.facets, craters.columns, craters.self_view])
    out("craters.centres", craters.centres)
    out("craters.frames", craters.frames)
    out("craters.seen", craters.seen(sun))
    flux = 1361.0 / 1.2 ** 2
    flat, elements = craters.equilibrium(sun, flux, PROP)
    out("craters.equilibrium.flat", flat)
    out("craters.equilibrium.elements", elements)
    lit = numpy.array([1.0, 0.5, 1.0, 0.0, 1.0, 1.0])
    scattered = numpy.linspace(0.0, 10.0, 6)
    thermal = numpy.linspace(5.0, 30.0, 6)
    flat2, elements2 = craters.equilibrium(sun, flux, PROP, lit=lit, scattered=scattered, thermal=thermal)
    out("craters.equilibrium.lit.flat", flat2)
    out("craters.equilibrium.lit.elements", elements2)
    out("craters.absorbed", craters.absorbed(sun, flux, elements, PROP))
    out("craters.absorbed.lit", craters.absorbed(sun, flux, elements, PROP, lit=lit, thermal=thermal))
    out("craters.radiance", craters.radiance(det, flat, elements, PROP))
    out("craters.radiance.wavelength", craters.radiance(det, flat, elements, PROP, wavelength=10e-6))
    ground = core.Ground(PROP, 12, 6)
    ground.albedo = numpy.linspace(0.05, 0.3, 6)
    ground.conductivity[:4] = 0.01
    under = craters.ground(ground)
    out("craters.ground.shape", [under.layers, under.facets])
    out("craters.ground.albedo", under.albedo)
    out("craters.ground.conductivity", numpy.broadcast_to(under.conductivity, (under.layers, under.facets)))
    out("craters.ground.same", craters.ground(PROP) is PROP)
    out("craters.equilibrium.ground", craters.equilibrium(sun, flux, ground)[1])
    t = core.columns(12, craters.columns, 250.0)
    stepper = core.Stepper("crank-nicolson")
    limit = core.stability_maxdt(PROP.diffusivity, DZ * DZ)
    for _ in range(60):
        stepper.step(t, craters.absorbed(sun, flux, t[0], ground), under, 10.0 * limit, DZ)
    out("craters.stepped", t)
    craters.density = 0.3
    out("craters.density", craters.density)
    raises("craters.error.density", lambda: setattr(craters, "density", 1.5))
    raises("craters.error.gamma", lambda: roughness.CraterColumns(some, gamma_deg=0.0))
    raises("craters.error.direction", lambda: craters.seen([1.0, 0.0]))
    raises("craters.error.count", lambda: craters.absorbed(sun, flux, elements[:5], PROP))
    raises("craters.error.prop", lambda: craters.ground(3.0))
    raises("craters.error.normals", lambda: roughness.CraterColumns([[0.0, 0.0]], rings=2))

if section("column"):
    col = column.Column(numpy.linspace(0.0, 0.1, 6).astype(numpy.float32), PROP, 250.0)
    out("column.z", col.z)
    out("column.t", col.t)
    out("column.d", col.d)
    col.t[2] = 300.0
    other = col.clone()
    other.t[0] = 10.0
    out("column.changed", col.t)
    out("column.clone", other.t)
    out("column.repr", repr(col))
    raises("column.error.z", lambda: column.Column(numpy.linspace(0.0, 0.1, 6), PROP, 250.0))
    raises("column.error.set", lambda: setattr(col, "t", numpy.zeros(6)))

sys.stdout.write("@ end str | reached\n")
