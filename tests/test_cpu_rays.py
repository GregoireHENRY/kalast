#!/usr/bin/env python
"""What blocks the way, on the CPU, against the GPU: view factors with a third facet in the way, and shadows with the
Sun a disc.

- `exchange.ViewFactors.visible(triangles, points)`: the exact factor between two facets times the share of the rays
  between them that nothing crosses, each ray weighed by the factor's integrand. The GPU's is the hemicube.
- `shadowing.lit_fractions_disc(vertices, indices, sun, radius, samples, probe)`: each facet's corners and centre,
  each seeing the share of the limb-darkened disc its rays reach. The GPU's is the ray mode
  (`config.shadows.method = "rays"`), which traces the same rays.

On `res/plane_crater_1024-5000_h=0.437.obj`, a crater in a plane, 2048 facets. The CPU half runs anywhere; the GPU
half opens a window in the background, and the ray mode needs a GPU with ray queries.
"""

import sys
import time
from pathlib import Path

import numpy

import kalast
from kalast._rs import shadowing
from kalast.tpm import exchange

failures: list[str] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    if ok:
        print(f"ok   {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"FAIL {name}  {detail}")
        failures.append(name)


MESH = Path(__file__).resolve().parents[1] / "res" / "plane_crater_1024-5000_h=0.437.obj"
mesh = kalast.mesh.Mesh.load(str(MESH))
positions = numpy.asarray(mesh.positions, dtype=numpy.float64)
indices = numpy.asarray(mesh.indices, dtype=numpy.uint32).reshape(-1, 3)
tris = positions[indices]
n = len(indices)
normals = numpy.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
area = 0.5 * numpy.linalg.norm(normals, axis=1)
normals /= numpy.linalg.norm(normals, axis=1)[:, None]

# ---- CPU view factors
t0 = time.perf_counter()
vf = exchange.ViewFactors.visible(tris.astype(numpy.float32), points=16)
took = time.perf_counter() - t0
rows = vf.row_sums()
check("view factors of a crater in a plane: a share for each facet, none above 1", bool(numpy.all(rows <= 1.0 + 1e-3)) and rows.max() > 0.05, f"{n} facets in {took:.1f} s, rows up to {rows.max():.3f}")
data, ind, ptr = vf.csr()
m = numpy.zeros((n, n))
for i in range(n):
    m[i, ind[ptr[i] : ptr[i + 1]]] = data[ptr[i] : ptr[i + 1]]
recip = numpy.abs(area[:, None] * m - (area[:, None] * m).T).max() / (area[:, None] * m).max()
check("reciprocity, A_i F_ij = A_j F_ji", recip < 1e-5, f"{recip:.1e}")
flat = numpy.abs(normals[:, 2] - 1.0) < 1e-6
check("the plane's flat facets see nothing of each other", bool(numpy.all(m[numpy.ix_(flat, flat)] == 0.0)))

# ---- CPU shadows, the Sun a disc
sun_dir = numpy.array([0.75, 0.2, 0.35])
sun_dir /= numpy.linalg.norm(sun_dir)
sun = sun_dir * 1.5e11
radius = 6.957e8
t0 = time.perf_counter()
lit = shadowing.lit_fractions_disc(positions, indices, sun, radius, samples=64, probe=16)
took = time.perf_counter() - t0
check("the Sun low over the crater: some of it in shadow, the plane lit", lit.min() == 0.0 and numpy.all(lit[flat] == 1.0), f"{numpy.mean(lit < 1):.1%} of the facets shadowed in part, {took:.2f} s")
penumbra = (lit > 0) & (lit < 1)
check("a penumbra between", penumbra.sum() > 0, f"{penumbra.sum()} facets")
point = shadowing.lit_fractions_disc(positions, indices, sun, 0.0)
exact = shadowing.lit_fractions(positions, indices, sun_dir)
# The clipping says what nothing hides along the direction, whichever way a facet faces; the rays, as the GPU's,
# give nothing to a facet facing away. Compared where the facets face the Sun. A ray from a corner that a
# neighbour shares across a ridge can meet it: the four points then see what the area does not, now and then.
whole = ((exact == 0.0) | (exact == 1.0)) & (normals @ sun_dir > 0)
agree = numpy.mean(point[whole] == exact[whole])
check("a point Sun's rays are the exact clipping where a facet facing the Sun is all lit or all dark", agree > 0.995, f"{agree:.2%} of {whole.sum()} facets")

# ---- against the GPU
app = kalast.app.App()
app.config.open_in_background = True
app.config.vsync = False
app.config.width = 256
app.config.height = 256
sim = app.simulation
sim.load_mesh(path=str(MESH), mat=numpy.eye(4))
sim.camera.pos = numpy.array([0.0, -6.0, 4.0])
sim.camera.dir = -sim.camera.pos / numpy.linalg.norm(sim.camera.pos)

# The hemicube's rows for every facet, a batch a frame.
builder = kalast.tpm.heating.ViewFactorBuilder(body=0, n_facets=n, resolution=128, batch=64, chunk=256)
for i in range(4000):
    if not app.running:
        break
    if i >= 2:
        builder.request(sim)
    app.step()
    if i >= 2 and not builder.done:
        builder.collect(sim, [n])
    if builder.done:
        break
if builder.done:
    hemi = builder.result.matrix.toarray()[:, :n]
    gpu_rows = hemi.sum(axis=1)
    seen = rows > 0.01
    d = numpy.abs(gpu_rows - rows)[seen]
    check("each facet's share sent to the crater, CPU against the hemicube", numpy.median(d) < 0.01 and d.max() < 0.05, f"median {numpy.median(d):.4f}, largest {d.max():.4f}, over {seen.sum()} facets")
    big = m > 1e-3
    rel = numpy.abs(hemi[big] - m[big]) / m[big]
    check("each factor of 1e-3 or more, CPU against the hemicube", numpy.median(rel) < 0.05, f"median {numpy.median(rel):.3f} of the factor, {big.sum()} factors (the hemicube is from each facet's centre)")
else:
    check("the hemicube finished", False)

sim.config.shadows.method = "rays"
sim.config.light.sun_as_point = False
sim.config.light.sun_radius = radius
sim.config.shadows.ray_samples = 64
sim.config.shadows.ray_probe = 16
sim.sun.pos = sun
gpu = None
for i in range(12):
    sim.request_facet_shadow(0)
    app.step()
    got = sim.facet_shadow(0)
    if got is not None and sim.rays:
        gpu = got
if gpu is None:
    print("     (no ray queries on this GPU, or no result: the GPU's shadows not compared)")
else:
    cpu = 1.0 - lit
    d = numpy.abs(gpu - cpu)
    whole = (cpu == 0.0) | (cpu == 1.0)
    check("each facet's shadow, CPU against the GPU's rays, where all lit or all dark", numpy.mean(d[whole] < 1e-6) > 0.99, f"{numpy.mean(d[whole] < 1e-6):.2%} of {whole.sum()} agree")
    check("in the penumbrae, within a few rays", numpy.median(d[~whole]) < 0.05 if (~whole).any() else True, f"median {numpy.median(d[~whole]) if (~whole).any() else 0:.3f}, largest {d.max():.3f}")

sys.exit(1 if failures else 0)
