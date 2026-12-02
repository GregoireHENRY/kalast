#!/usr/bin/env python
"""The Moon's regolith of Hayne et al. (2017, table A1) in kalast, one column a latitude, for the comparisons of this note.

    python kalast_moon.py NAME [--lat 0 20 26 30 60] [--albedo 0.12] [--coef 0.06 0.25] [--H 0.06] [--au 1.0]
                          [--dec 0.0] [--top 1.0] [--ratio 1.2] [--depth 2.0] [--steps 2400] [--days 2000]
                          [--scheme crank-nicolson] [--heat-flow 0.018] [--ks 7.4e-4] [--kd 3.4e-3] [--sun start|middle] [--out runs]

The engine's own laws (`albedo_incidence`, `radiative_conductivity`, `heat_capacity_polynomial`, a graded ground by depth, a
heat flow at the base), as `notes/2026-12-02_tpm_open_items/moon.py`. `--au` and `--dec` move the Sun: its distance and its
latitude over the Moon's equator (degrees), held through the day. A step takes one value of the sunlight: `--sun start`
(the notes' runs and the example) takes it where the step begins, `--sun middle` at the step's middle, which is half a
step nearer the truth where the Sun rises and sets (0.5 K there at 2400 steps a day; nothing at night or at noon). The last day goes to `<out>/kalast_NAME.npz`: `lt` (hours
past noon), `surface` (time, latitude), `mean` (the day's mean, layer by latitude), `z` (the layers' depths)."""
import argparse
import time

import numpy

from kalast.tpm import core, properties

p = argparse.ArgumentParser()
p.add_argument("name")
p.add_argument("--lat", type=float, nargs="+", default=[0.0, 20.0, 26.0, 30.0, 60.0])
p.add_argument("--albedo", type=float, default=0.12)
p.add_argument("--coef", type=float, nargs=2, default=[0.06, 0.25])
p.add_argument("--H", type=float, default=0.06)
p.add_argument("--au", type=float, default=1.0)
p.add_argument("--dec", type=float, default=0.0)
p.add_argument("--top", type=float, default=1.0, help="the top layers' thickness (mm)")
p.add_argument("--ratio", type=float, default=1.2)
p.add_argument("--depth", type=float, default=2.0)
p.add_argument("--steps", type=int, default=2400)
p.add_argument("--days", type=int, default=2000)
p.add_argument("--scheme", default="crank-nicolson")
p.add_argument("--heat-flow", type=float, default=0.018)
p.add_argument("--ks", type=float, default=7.4e-4, help="the conductivity at the surface (W/m/K)")
p.add_argument("--kd", type=float, default=3.4e-3, help="the conductivity at depth (W/m/K)")
p.add_argument("--sun", default="start", choices=["start", "middle"])
p.add_argument("--out", default="runs")
a = p.parse_args()

DAY, EMISSIVITY, K_S, K_D, RHO_S, RHO_D = 2.55024e6, 0.95, a.ks, a.kd, 1100.0, 1800.0
latitudes = numpy.radians(a.lat)
n, dz = len(latitudes), a.top * 1e-3

moon = properties.Properties(albedo=a.albedo, emissivity=EMISSIVITY, density=RHO_D, heat_capacity=600.0, conductivity=K_D)
moon.compute_thermal_inertia()
moon.compute_diffusivity()
moon.radiative_conductivity = 2.7
moon.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
moon.albedo_incidence = tuple(a.coef)
z = numpy.asarray(core.Ground.graded_depths(dz, a.depth, a.ratio), dtype=numpy.float64)
rho = RHO_D - (RHO_D - RHO_S) * numpy.exp(-z / a.H)
k_c = K_D - (K_D - K_S) * numpy.exp(-z / a.H)
ground = core.Ground.graded(moon, n, dz, a.depth, a.ratio, conductivity=k_c, density=rho)
layers, dt = ground.layers, DAY / a.steps

hour = 2.0 * numpy.pi * (numpy.arange(a.steps) + (0.5 if a.sun == "middle" else 0.0)) / a.steps  # 0 at noon
dec = numpy.radians(a.dec)
cos_i = numpy.sin(latitudes)[None, :] * numpy.sin(dec) + numpy.cos(latitudes)[None, :] * numpy.cos(dec) * numpy.cos(hour)[:, None]
cos_i = numpy.clip(cos_i, 0.0, 1.0).astype(numpy.float32)
absorbed = numpy.stack([core.insolation(a.au, c, ground) for c in cos_i])

t = core.columns(layers, n, 250.0)
stepper = core.Stepper(a.scheme, newton_threshold=1e-4, newton_iterations=30)
surface, mean = numpy.zeros((a.steps, n)), numpy.zeros((layers, n))
started = time.time()
for day in range(a.days):
    last = day == a.days - 1
    for k in range(a.steps):
        if last:
            surface[k] = t[0]
            mean += t / a.steps
        stepper.step(t, absorbed[k], ground, dt, dz, bottom_flux=a.heat_flow)
at = lambda depth, j: float(numpy.interp(depth, z, mean[:, j]))
print(f"{a.name}: A {a.albedo} {tuple(a.coef)} H {a.H} Ks {a.ks:g} Kd {a.kd:g} Sun at {a.au} au, {a.dec:+.2f} deg | {layers} layers, top {a.top:g} mm x{a.ratio}, to {z[-1]:.2f} m, "
      f"{a.steps} steps a day, {a.days} days, {a.scheme} ({time.time() - started:.0f} s)")
for j, lat in enumerate(a.lat):
    print(f"  lat {lat:4.1f}: max {surface[:, j].max():.2f} midnight {surface[a.steps // 2, j]:.2f} min {surface[:, j].min():.2f} mean {surface[:, j].mean():.2f}; "
          f"0.13 m {at(0.13, j):.2f} 0.5 m {at(0.5, j):.2f} 0.83 m {at(0.83, j):.2f} 1.30 m {at(1.30, j):.2f}")
numpy.savez(f"{a.out}/kalast_{a.name}.npz", lt=24.0 * numpy.arange(a.steps) / a.steps, surface=surface, mean=mean, z=z, lat=numpy.array(a.lat),
            albedo=a.albedo, coef=numpy.array(a.coef), H=a.H, au=a.au, dec=a.dec, ks=a.ks, kd=a.kd)
