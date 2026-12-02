#!/usr/bin/env python
"""kalast's two ways of modelling roughness from Python, each on the CPU and on the GPU.

- `roughness.Crater` (Kuehrt): the ratio by which a crater at instantaneous equilibrium changes what a flat facet
  sends toward a detector. `GpuCrater` is its GPU twin.
- `roughness.CraterColumns`: a crater under each facet whose elements each have a column of layers, the roughness
  in the boundary condition. `GpuCraterColumns` is its GPU twin.

Checked here through the bindings: the crater takes exactly the sunlight through its opening; at equilibrium it
sends out what came in; without conduction the columns give Kuehrt's correction; a turn on the GPU is the CPU's;
the two corrections agree on the GPU and the CPU. Rust tests the same in `tpm::craters`, `tpm::gpu_craters` and
`tpm::gpu_roughness`.

Without a GPU the GPU half says so and checks nothing.
"""

import sys

import numpy

from kalast.tpm import core, properties, roughness
from kalast.util import STEFAN_BOLTZMANN

failures: list[str] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    if ok:
        print(f"ok   {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"FAIL {name}  {detail}")
        failures.append(name)


def raises(kind, call, *words):
    try:
        call()
    except kind as e:
        return all(w in str(e) for w in words)
    return False


def sphere(n):
    """Normals spread evenly over a sphere: every facet sees the Sun at its own height and azimuth."""
    i = numpy.arange(n) + 0.5
    z = 1.0 - 2.0 * i / n
    r = numpy.sqrt(1.0 - z * z)
    phi = numpy.arange(n) * numpy.pi * (3.0 - numpy.sqrt(5.0))
    return numpy.stack([r * numpy.cos(phi), r * numpy.sin(phi), z], axis=1)


def regolith(albedo, emissivity, inertia):
    prop = properties.Properties(albedo=albedo, emissivity=emissivity, density=1500.0, heat_capacity=600.0, thermal_inertia=inertia)
    prop.compute_conductivity_diffusivity()
    return prop


# ---- the crater
up = numpy.array([[0.0, 0.0, 1.0]])
c = roughness.CraterColumns(up, gamma_deg=180.0, density=1.0, rings=4)
check("4 rings are 64 elements of a hemisphere, which takes back half of what each radiates", c.elements == 64 and c.columns == 64 and abs(c.self_view - 0.5) < 1e-12)
check("the elements' centres lie in the crater, under its rim", bool(numpy.all(c.centres[:, 2] <= 1e-12)) and c.centres.shape == (64, 3))

worst = 0.0
for gamma in (60.0, 120.0, 180.0):
    cc = roughness.CraterColumns(up, gamma_deg=gamma, density=1.0, rings=3)
    for inc in (0.0, 30.0, 60.0, 80.0, 89.0):
        i = numpy.radians(inc)
        d = numpy.array([numpy.sin(i), 0.2 * numpy.sin(i), numpy.cos(i)])
        d /= numpy.linalg.norm(d)
        share = cc.seen(d)
        want = d[2] * (1.0 - cc.self_view)
        worst = max(worst, abs(share.mean() - want) / want)
check("the elements take exactly the sunlight through the opening, mu0 (1 - S)", worst < 1e-7, f"{worst:.1e}")

# ---- at equilibrium
prop = regolith(0.1, 0.9, 200.0)
c = roughness.CraterColumns(up, gamma_deg=180.0, density=1.0, rings=6)
sun = numpy.array([numpy.sin(0.8), 0.3, numpy.cos(0.8)])
sun /= numpy.linalg.norm(sun)
flat, el = c.equilibrium(sun, 1000.0, prop)
dbar = c.seen(sun).mean()
s, a, e = c.self_view, 0.1, 0.9
emitted = numpy.mean(e * STEFAN_BOLTZMANN * el.astype(numpy.float64) ** 4)
out = (1.0 - s) * (a * 1000.0 * dbar / (1.0 - a * s) + emitted / (1.0 - (1.0 - e) * s))
check("at equilibrium the crater sends out through its opening what came in", abs(out / (1000.0 * dbar) - 1.0) < 2e-5, f"out / in = {out / (1000.0 * dbar):.7f}")
check("a flat part at equilibrium radiates what it absorbs", abs(e * STEFAN_BOLTZMANN * float(flat[0]) ** 4 - (1 - a) * 1000.0 * sun[2]) < 1e-3 * 1000.0)

# ---- without conduction, Kuehrt's correction
kuehrt = roughness.Crater(gamma_deg=180.0, density=0.5, emissivity=0.95, albedo=0.05, rh=1.3, wavelength=10e-6, ntheta=256, nphi=256)
c = roughness.CraterColumns(up, gamma_deg=180.0, density=0.5, rings=24)
p = regolith(0.05, 0.95, 200.0)
worst = 0.0
for inc, det, psi in ((0.0, 0.0, 0.0), (30.0, 30.0, 0.0), (60.0, 20.0, 30.0), (45.0, 60.0, 150.0)):
    i, d_, ps = numpy.radians([inc, det, psi])
    want = kuehrt.correction(i, d_, ps)[0]
    sun = [numpy.sin(i), 0.0, numpy.cos(i)]
    obs = [numpy.sin(d_) * numpy.cos(ps), numpy.sin(d_) * numpy.sin(ps), numpy.cos(d_)]
    # The frame of a facet facing z starts its azimuths along x: the Sun's and the observer's as Crater has them.
    flat, el = c.equilibrium(sun, 1361.0 / 1.3**2, p)
    seen = c.radiance(obs, flat, el, p, wavelength=10e-6)
    planck = 1.191e-16 * (10e-6) ** -5 / numpy.expm1(1.438769e-2 / (10e-6 * float(flat[0])))
    ours = float(seen[0]) / (0.95 * planck * numpy.cos(d_))
    worst = max(worst, abs(ours - want) / want)
check("without conduction the columns give Kuehrt's correction, 24 rings", worst < 2e-3, f"{worst:.1e}")

# ---- the ground of the elements
ground = core.Ground(prop, 6, 3)
ground.albedo = numpy.array([0.05, 0.1, 0.2])
c3 = roughness.CraterColumns(sphere(3), gamma_deg=150.0, density=0.4, rings=2)
gc = c3.ground(ground)
check("the elements' ground repeats each facet's column", gc.facets == 3 * c3.elements and gc.layers == 6 and numpy.allclose(gc.albedo, numpy.repeat([0.05, 0.1, 0.2], c3.elements)))
check("one Properties serves the elements as it is", c3.ground(prop) is prop)
check(
    "what makes no sense is refused",
    raises(ValueError, lambda: roughness.CraterColumns(up, gamma_deg=0.0)) and raises(ValueError, lambda: roughness.CraterColumns(up, density=1.5)) and raises(ValueError, lambda: c3.absorbed([0, 0, 1], -1.0, numpy.full(c3.columns, 200.0), prop)),
)

# ---- the GPU
try:
    from kalast._rs.tpm.gpu import GpuContext, GpuCrater, GpuCraterColumns, GpuStepper

    ctx = GpuContext()
except RuntimeError as err:
    print(f"     (no GPU here, the GPU half is not checked: {err})")
    sys.exit(1 if failures else 0)

craters = roughness.CraterColumns(sphere(200), gamma_deg=140.0, density=0.6, rings=4)
prop = regolith(0.12, 0.9, 150.0)
layers, dz = 30, 0.002
gpu = GpuCraterColumns(craters, prop, layers, dz, scheme="crank-nicolson", newton_threshold=1e-4, context=ctx)
t = core.columns(layers, craters.columns, 200.0)
rng = numpy.random.default_rng(3)
t[0] = 150.0 + 200.0 * rng.random(craters.columns)
gpu.upload(t)
sun = numpy.array([0.4, -0.3, 0.86])
sun /= numpy.linalg.norm(sun)
want = craters.absorbed(sun, 900.0, t[0], prop)
got = gpu.absorbed(sun.astype(numpy.float32), 900.0)
check("what the elements absorb, GPU against CPU", numpy.max(numpy.abs(got - want)) < 1e-4 * want.max(), f"{numpy.max(numpy.abs(got - want)) / want.max():.1e} of the largest")

t = core.columns(layers, craters.columns, 220.0)
gpu.upload(t)
cpu = core.Stepper("crank-nicolson", newton_threshold=1e-4)
period, steps = 6 * 3600.0, 200
dt = period / steps
for k in range(steps):
    w = 2 * numpy.pi * (k + 0.5) / steps
    sun = [numpy.sin(w), 0.3, numpy.cos(w)]
    cpu.step(t, craters.absorbed(sun, 1361.0, t[0], prop), prop, dt, dz)
    gpu.step_sun(numpy.asarray(sun, dtype=numpy.float32) / numpy.linalg.norm(sun), 1361.0, dt)
diff = numpy.max(numpy.abs(gpu.download() - t))
check("a turn of the craters' columns, GPU against CPU", diff < 0.02, f"{diff:.4f} K at most")

flat = GpuStepper(prop, layers, craters.facets, dz, scheme="crank-nicolson", context=ctx)
tf = core.columns(layers, craters.facets, 250.0)
flat.upload(tf)
obs = numpy.array([0.3, 0.2, 0.93])
want = craters.radiance(obs, tf[0], t[0], prop, wavelength=10e-6)
got = gpu.radiance(obs.astype(numpy.float32), flat, wavelength=10e-6)
check("what an observer sees, GPU against CPU", numpy.max(numpy.abs(got - want)) < 1e-4 * want.max(), f"{numpy.max(numpy.abs(got - want)) / want.max():.1e} of the largest")

k = roughness.Crater(gamma_deg=180.0, density=0.5, wavelength=10.27e-6)
gk = GpuCrater(k, context=ctx)
sun_a, det_a, psi_a = numpy.meshgrid(numpy.radians(numpy.arange(0, 86, 5)), numpy.radians(numpy.arange(0, 76, 5)), numpy.radians(numpy.arange(0, 181, 30)))
want = k.correction_many(sun_a.ravel(), det_a.ravel(), psi_a.ravel())
got = gk.correction_many(sun_a.ravel(), det_a.ravel(), psi_a.ravel())
# A node of the quadrature that lies on the rim's shadow to within the rounding is lit on one side and dark on the
# other: one node's share of the integral, a thousandth at 32 by 32 nodes, at most.
check("Kuehrt's correction, GPU against CPU", numpy.max(numpy.abs(got - want) / want) < 1e-3, f"{numpy.max(numpy.abs(got - want) / want):.1e}")
normals = sphere(300)
s_, d_ = [0.6, 0.2, 0.77], [0.1, 0.7, 0.7]
want = k.corrections(normals, s_, d_)
got = gk.corrections(normals.astype(numpy.float32), s_, d_)
keep = numpy.array([max(roughness.Crater.angles(n, s_, d_)[:2]) < numpy.radians(89.0) for n in normals])
rel = numpy.abs(got - want)[keep] / want[keep]
check("Kuehrt's correction of facets, GPU against CPU", rel.max() < 1e-3, f"{rel.max():.1e} at most, {numpy.median(rel):.1e} the median")

sys.exit(1 if failures else 0)
