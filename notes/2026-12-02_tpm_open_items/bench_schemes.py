"""One scheme on one side, timed: seconds a step of `facets` columns, the median of five runs after one thrown away.

    python bench_schemes.py cpu|gpu|gpu-sun SCHEME FACETS material|ground

`material`: one material, 32 equal layers. `ground`: graded layers (to 0.5 m), the Moon's laws. The GPU's runs end
with a readback of the surfaces, so that the steps counted are steps done. `gpu-sun`: the sunlight computed on the
GPU (`step_sun`), no array crossing at a step."""
import sys
import time

import numpy

from kalast.tpm import core, properties

side, scheme, facets, kind = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
MOON = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
prop = properties.Properties(albedo=0.1, emissivity=0.9, density=2000.0, heat_capacity=600.0, thermal_inertia=200.0)
prop.compute_conductivity_diffusivity()
dz = 2e-3
if kind == "ground":
    thermal = core.Ground.graded(prop, facets, dz, 0.5, 1.2)
    thermal.radiative_conductivity = 2.7
    thermal.heat_capacity_polynomial = MOON
    layers = thermal.layers
    limit = thermal.stability_maxdt(dz, temperatures=(100.0, 420.0))
else:
    thermal, layers = prop, 32
    limit = core.stability_maxdt(prop.diffusivity, dz * dz)
dt = {"explicit": 0.8, "rkc": 3.0}.get(scheme, 12.0) * limit
flux = numpy.linspace(100.0, 1200.0, facets).astype(numpy.float32)
t = core.columns(layers, facets, 250.0)

if side == "cpu":
    stepper = core.Stepper(scheme, stages=3)

    def steps(n):
        for _ in range(n):
            stepper.step(t, flux, thermal, dt, dz)
else:
    from kalast._rs.tpm.gpu import GpuContext, GpuStepper
    from kalast.util import AU

    gpu = GpuStepper(thermal, layers, facets, dz, scheme=scheme, stages=3, context=GpuContext())
    gpu.upload(t)
    if side == "gpu-sun":
        normals = numpy.zeros((facets, 3), numpy.float32)
        tilt = numpy.linspace(0.0, 1.4, facets)
        normals[:, 0], normals[:, 1] = numpy.cos(tilt), numpy.sin(tilt)
        gpu.set_geometry(numpy.zeros((facets, 3), numpy.float32), normals)
        sun = [float(AU), 0.0, 0.0]

        def steps(n):
            for _ in range(n):
                gpu.step_sun(sun, float(AU), dt)
            gpu.surface()
    else:
        def steps(n):
            for _ in range(n):
                gpu.step(flux, dt)
            gpu.surface()

# As many steps as take about half a second, from a first guess.
steps(3)
n = 4
while True:
    start = time.perf_counter()
    steps(n)
    took = time.perf_counter() - start
    if took > 0.25 or n >= 4096:
        break
    n *= 2
runs = []
for _ in range(6):
    start = time.perf_counter()
    steps(n)
    runs.append((time.perf_counter() - start) / n)
per_step = float(numpy.median(runs[1:]))
print(f"{side},{scheme},{facets},{kind},{layers},{n},{per_step:.6e},{min(runs[1:]):.6e},{max(runs[1:]):.6e}")
