#!/usr/bin/env python
"""The thermal model's GPU loop kept on the GPU: the renderer's shadows written into a stepper, and the exchange
between bodies inside the stepping, nothing read back until a result is asked for.

- `sim.gpu_context()` and `sim.shadows_into(body, stepper)`: each frame the window draws, the body's per-facet lit
  fractions go into the stepper on the GPU. Against the same stepper fed by `sim.facet_shadow` read back and
  `set_lit`, the host's way: the same temperatures, with the shadow maps and, where the GPU traces rays, with the
  ray mode.
- `GpuStepper.insolate`, `GpuExchange.exchange`, `GpuStepper.step_flux`: two plates facing each other, against the
  exchange computed on the CPU between steps.
- `sim.gpu_timings()["facet_shadow"]`: the passes that write the lit fractions into the stepper are timed (they were not
  until 9 December 2026), with the maps and with the rays.

Opens a window in the background.
"""

import sys
from pathlib import Path

import numpy

import kalast
from kalast._rs.tpm.gpu import GpuExchange, GpuStepper
from kalast.tpm import core, exchange, properties
from kalast.util import AU, SOLAR_CONSTANT

failures: list[str] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    if ok:
        print(f"ok   {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"FAIL {name}  {detail}")
        failures.append(name)


MESH = Path(__file__).resolve().parents[1] / "res" / "plane_crater_1024-5000_h=0.437.obj"
prop = properties.Properties(albedo=0.1, emissivity=0.9, density=1500.0, heat_capacity=600.0, thermal_inertia=100.0)
prop.compute_conductivity_diffusivity()

app = kalast.app.App()
app.config.open_in_background = True
app.config.vsync = False
app.config.width = 256
app.config.height = 256
sim = app.simulation
sim.config.debug.gpu_timing = True
sim.load_mesh(path=str(MESH), mat=numpy.eye(4))
sim.camera.pos = numpy.array([0.0, -6.0, 4.0])
sim.camera.dir = -sim.camera.pos / numpy.linalg.norm(sim.camera.pos)
app.step()

ctx = sim.gpu_context()
mesh = sim.bodies[0].mesh
positions = numpy.asarray(mesh.positions, dtype=numpy.float64)
indices = numpy.asarray(mesh.indices).reshape(-1, 3)
tris = positions[indices]
centres = tris.mean(axis=1).astype(numpy.float32)
normals = numpy.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
normals = (normals / numpy.linalg.norm(normals, axis=1)[:, None]).astype(numpy.float32)
n = len(indices)
layers, dz, dt = 24, 0.001, 120.0


def run(method):
    """The two steppers through a turn of the Sun over the crater, the shadows drawn by `method`."""
    sim.config.shadows.method = method
    sim.config.light.sun_as_point = method == "maps"
    sim.config.light.sun_radius = 6.957e8
    fed = GpuStepper(prop, layers, n, dz, scheme="bdf2", context=ctx)
    host = GpuStepper(prop, layers, n, dz, scheme="bdf2", context=ctx)
    for g in (fed, host):
        g.set_geometry(centres, normals)
        g.upload(core.columns(layers, n, 200.0))
    sim.shadows_into(0, fed)
    shaded = 0
    for k in range(40):
        w = 0.25 * numpy.pi + 0.5 * numpy.pi * k / 40
        sun = AU * numpy.array([numpy.cos(w), 0.3, numpy.sin(w)])
        sim.sun.pos = sun
        sim.request_facet_shadow(0)
        app.step()
        hidden = sim.facet_shadow(0)
        if hidden is None:
            continue
        shaded = max(shaded, int(numpy.sum(hidden > 0.01)))
        host.set_lit((1.0 - hidden).astype(numpy.float32))
        fed.step_sun(sun.astype(numpy.float32), AU, dt)
        host.step_sun(sun.astype(numpy.float32), AU, dt)
    timings = sim.gpu_timings()
    sim.shadows_into(0, None)
    return numpy.max(numpy.abs(fed.download() - host.download())), shaded, timings


def timed(timings, what):
    """The facets' passes in the frame's timings: `{}` on a GPU without timestamp queries."""
    if not timings:
        print(f"     (no timestamp queries on this GPU: the {what} facets' timing not checked)")
        return
    ms = timings.get("facet_shadow", 0.0)
    check(f"the {what} facets' passes timed (`facet_shadow`)", ms > 0.0, f"{ms:.3f} ms, the frame's span {timings.get('span', 0.0):.3f}")


diff, shaded, timings = run("maps")
check("the shadow maps written into a stepper on the GPU, against the readback", diff < 1e-3 and shaded > 50, f"{diff:.2e} K at most after 40 frames, up to {shaded} facets shaded")
timed(timings, "maps'")
run("rays")
if sim.rays:
    diff, shaded, timings = run("rays")
    check("the ray mode's shadows written into a stepper on the GPU, against the readback", diff < 1e-3 and shaded > 50, f"{diff:.2e} K at most, up to {shaded} facets shaded")
    timed(timings, "rays'")
else:
    print("     (no ray queries on this GPU: the ray mode not checked)")

# ---- the exchange inside the loop: two plates facing each other
def plate(z, up):
    out = []
    for i in range(3):
        for j in range(3):
            x, y = i * 0.5 - 0.75, j * 0.5 - 0.75
            a, b, c, d = [x, y, z], [x + 0.5, y, z], [x + 0.5, y + 0.5, z], [x, y + 0.5, z]
            out += [[a, b, c], [a, c, d]] if up else [[a, c, b], [a, d, c]]
    return numpy.array(out, dtype=numpy.float32)


lower, upper = plate(0.0, True), plate(1.0, False)
both = numpy.concatenate([lower, upper])
vf = exchange.ViewFactors.exact(both)
ex = GpuExchange(vf, prop.albedo, prop.emissivity, context=ctx)
gpu = [GpuStepper(prop, layers, len(p), dz, scheme="crank-nicolson", context=ctx) for p in (lower, upper)]
cpu = [core.columns(layers, len(p), 150.0) for p in (lower, upper)]
cpu_steppers = [core.Stepper("crank-nicolson") for _ in (lower, upper)]
for g, p in zip(gpu, (lower, upper)):
    c = p.mean(axis=1)
    nn = numpy.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    nn /= numpy.linalg.norm(nn, axis=1)[:, None]
    g.set_geometry(c.astype(numpy.float32), nn.astype(numpy.float32))
    g.upload(core.columns(layers, len(p), 150.0))
sun = numpy.array([0.2, 0.1, 1.0]) * AU
for _ in range(100):
    for g in gpu:
        g.insolate(sun.astype(numpy.float32), AU)
    ex.exchange(gpu)
    for g in gpu:
        g.step_flux(60.0)
    incident = []
    for p in (lower, upper):
        c = p.mean(axis=1)
        nn = numpy.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
        nn /= numpy.linalg.norm(nn, axis=1)[:, None]
        v = sun[None, :] - c
        d = numpy.linalg.norm(v, axis=1)
        incident.append(SOLAR_CONSTANT * numpy.maximum(numpy.sum(nn * v / d[:, None], axis=1), 0.0) / (d / AU) ** 2)
    incident = numpy.concatenate(incident)
    surface = numpy.concatenate([t[0] for t in cpu])
    scattered, thermal = exchange.absorbed(vf, prop.albedo, prop.emissivity, incident=incident, temperature=surface)
    at = 0
    for t, s in zip(cpu, cpu_steppers):
        m = t.shape[1]
        s.step(t, (1 - prop.albedo) * incident[at : at + m] + scattered[at : at + m] + thermal[at : at + m], prop, 60.0, dz)
        at += m
diff = max(numpy.max(numpy.abs(g.download() - t)) for g, t in zip(gpu, cpu))
check("the exchange inside the GPU's loop, against the CPU's between steps", diff < 0.01, f"{diff:.2e} K at most after 100 steps, the plate facing away at {cpu[1][0].min():.1f} K")

sys.exit(1 if failures else 0)
