#!/usr/bin/env python
"""The Moon's regolith of Hayne et al. (2017, table A1) with the engine's own laws, on the CPU or on the GPU.

    python moon.py [cpu|gpu] [steps a lunar day] [top layer, mm] [lunar days] [albedo at normal incidence] [out.npz]

Defaults: cpu, 2400 steps, 1 mm, 2000 days, 0.12. `notes/2026-11-23_moon_hayne/moon_hayne.py` made the albedo's law
and the ground's change with depth in numpy; here they are the engine's: `albedo_incidence`, read by
`core.insolation` on the CPU and by `GpuStepper.step_sun` on the GPU, and `Ground.graded(conductivity=, density=)`.
Prints what that script prints; `out.npz` keeps the last day's surfaces and mean profile, for a comparison."""
import sys
import time

import numpy

from kalast.tpm import core, properties
from kalast.util import AU, STEFAN_BOLTZMANN

SIDE = sys.argv[1] if len(sys.argv) > 1 else "cpu"
STEPS = int(sys.argv[2]) if len(sys.argv) > 2 else 2400
DZ = (float(sys.argv[3]) if len(sys.argv) > 3 else 1.0) * 1e-3
DAYS = int(sys.argv[4]) if len(sys.argv) > 4 else 2000
A0 = float(sys.argv[5]) if len(sys.argv) > 5 else 0.12
OUT = sys.argv[6] if len(sys.argv) > 6 else None
P, EMISSIVITY, K_S, K_D, RHO_S, RHO_D, H, Q, DEPTH = 2.55024e6, 0.95, 7.4e-4, 3.4e-3, 1100.0, 1800.0, 0.06, 0.018, 2.0
LATITUDES = numpy.array([0.0, 20.0, 26.0, 30.0, 60.0])
n = len(LATITUDES)

moon = properties.Properties(albedo=A0, emissivity=EMISSIVITY, density=RHO_D, heat_capacity=600.0, conductivity=K_D)
moon.compute_thermal_inertia()
moon.compute_diffusivity()
moon.radiative_conductivity = 2.7
moon.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
moon.albedo_incidence = (0.06, 0.25)
z = numpy.asarray(core.Ground.graded_depths(DZ, DEPTH), dtype=numpy.float64)
rho = RHO_D - (RHO_D - RHO_S) * numpy.exp(-z / H)
k_c = K_D - (K_D - K_S) * (RHO_D - rho) / (RHO_D - RHO_S)
ground = core.Ground.graded(moon, n, DZ, DEPTH, conductivity=k_c, density=rho)
layers = ground.layers
dt = P / STEPS
print(f"{SIDE}: {layers} layers, top {DZ * 1e3:g} mm, down to {z[-1]:.2f} m; {STEPS} steps a lunar day ({dt:.0f} s), {DAYS} days, albedo {A0}; "
      f"the explicit limit would be {ground.stability_maxdt(DZ, temperatures=(40.0, 400.0)):.0f} s", flush=True)

lat = numpy.radians(LATITUDES)
normals = numpy.stack([numpy.cos(lat), 0.0 * lat, numpy.sin(lat)], axis=1).astype(numpy.float32)
t0 = ((1.0 - A0) * 1361.0 * numpy.cos(lat) / (EMISSIVITY * STEFAN_BOLTZMANN)) ** 0.25
t = core.columns(layers, n, 0.0)
t[:] = (t0[None, :] / numpy.sqrt(2.0) - (t0[None, :] / numpy.sqrt(2.0) - t0[None, :]) * numpy.exp(-z[:, None] / H)).astype(t.dtype)
if SIDE == "gpu":
    from kalast._rs.tpm.gpu import GpuStepper

    stepper = GpuStepper(ground, layers, n, DZ, scheme="crank-nicolson", newton_threshold=1e-4, newton_iterations=30)
    stepper.set_geometry(numpy.zeros_like(normals), normals)
    stepper.set_bottom_flux(Q)
    stepper.upload(t)
else:
    stepper = core.Stepper("crank-nicolson", newton_threshold=1e-4, newton_iterations=30)

suns = [numpy.array([numpy.cos(h), numpy.sin(h), 0.0]) for h in 2.0 * numpy.pi * numpy.arange(STEPS) / STEPS]
absorbed = numpy.stack([core.insolation(1.0, normals @ s, ground) for s in suns])
started = time.time()
surface = numpy.zeros((STEPS, n))
mean_profile = numpy.zeros((layers, n))
for day in range(DAYS):
    last = day == DAYS - 1
    for k in range(STEPS):
        if SIDE == "gpu":
            if last:
                now = stepper.download()
                surface[k] = now[0]
                mean_profile += now / STEPS
            stepper.step_sun((AU * suns[k]).tolist(), float(AU), dt)
        else:
            if last:
                surface[k] = t[0]
                mean_profile += t / STEPS
            stepper.step(t, absorbed[k], ground, dt, DZ, bottom_flux=Q)
    if day % 500 == 499:
        print(f"  day {day + 1} ({time.time() - started:.0f} s)", flush=True)
print(f"{time.time() - started:.1f} s for {DAYS * STEPS} steps")
emitted = EMISSIVITY * STEFAN_BOLTZMANN * (surface**4).mean(axis=0)
print("day's balance absorbed + heat flow - emitted: " + ", ".join(f"{v:+.4f}" for v in absorbed.mean(axis=0) + Q - emitted) + " W/m2")
at = lambda depth, j: float(numpy.interp(depth, z, mean_profile[:, j]))
for j, latitude in enumerate(LATITUDES):
    print(f"latitude {latitude:4.0f}: noon {surface[0, j]:6.1f} K, max {surface[:, j].max():6.1f}, midnight {surface[STEPS // 2, j]:6.1f}, min {surface[:, j].min():6.1f}; "
          f"day mean at the surface {surface[:, j].mean():6.1f}, at 0.5 m {at(0.5, j):6.1f}, at 0.83 m {at(0.83, j):6.1f}, at 1.30 m {at(1.30, j):6.1f} K")
if OUT:
    numpy.savez(OUT, surface=surface, mean_profile=mean_profile, z=z, latitudes=LATITUDES)
