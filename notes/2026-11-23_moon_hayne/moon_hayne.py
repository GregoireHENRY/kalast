#!/usr/bin/env python
"""The Moon's regolith of Hayne et al. (2017, table A1) in kalast, against the measurements of their table A2.

    python moon_hayne.py [steps a lunar day] [top layer, mm] [lunar days] [scheme] [figure.png]

Defaults: 2400 steps, 1 mm, 2000 days, Crank-Nicolson, no figure. Prints every number of the note beside it.

One column a latitude. Density rho(z) = rho_d - (rho_d - rho_s) exp(-z / H); conductivity K = K_c (1 + chi (T / 350)^3),
K_c linear in density from K_s to K_d; heat capacity a polynomial of T; albedo growing with the incidence angle; a heat
flow of 0.018 W/m2 at the base; equinox, 1 au. Rust stepper, graded layers (three of the top width, then each 1.2 times
the one above, down past 2 m)."""
import sys
import time

import numpy

from kalast.tpm import core, properties
from kalast.util import STEFAN_BOLTZMANN

S, P, EMISSIVITY, A0, A_A, A_B = 1361.0, 2.55024e6, 0.95, 0.12, 0.06, 0.25
K_S, K_D, CHI, RHO_S, RHO_D, H, Q = 7.4e-4, 3.4e-3, 2.7, 1100.0, 1800.0, 0.06, 0.018
CP = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
LATITUDES = numpy.array([0.0, 20.0, 26.0, 30.0, 60.0])
STEPS = int(sys.argv[1]) if len(sys.argv) > 1 else 2400
DZ = (float(sys.argv[2]) if len(sys.argv) > 2 else 1.0) * 1e-3
DAYS = int(sys.argv[3]) if len(sys.argv) > 3 else 2000
SCHEME = sys.argv[4] if len(sys.argv) > 4 else "crank-nicolson"
FIGURE = sys.argv[5] if len(sys.argv) > 5 else None
DEPTH = 2.0

n = len(LATITUDES)
cp = lambda T: sum(c * T**i for i, c in enumerate(CP))
prop = properties.Properties(albedo=A0, emissivity=EMISSIVITY, density=RHO_D, heat_capacity=float(cp(250.0)),
                             thermal_inertia=float(numpy.sqrt(K_D * RHO_D * cp(250.0))))
prop.compute_conductivity_diffusivity()
ground = core.Ground.graded(prop, n, DZ, DEPTH, 1.2)
layers = ground.layers
width = DZ * prop.conductivity / numpy.asarray(ground.conductivity).reshape(layers, -1)[:, 0]
z = numpy.concatenate([[0.0], numpy.cumsum(0.5 * (width[:-1] + width[1:]))])  # the layers' middles; the surface is row 0
rho = RHO_D - (RHO_D - RHO_S) * numpy.exp(-z / H)
k_c = K_D - (K_D - K_S) * (RHO_D - rho) / (RHO_D - RHO_S)
ground.conductivity = (k_c * DZ / width)[:, None].astype(numpy.float32)
ground.density = (rho * width / DZ)[:, None].astype(numpy.float32)
ground.radiative_conductivity = CHI
ground.heat_capacity_polynomial = CP
dt = P / STEPS
print(f"{layers} layers, top {DZ * 1e3:g} mm, down to {z[-1]:.2f} m; {STEPS} steps a lunar day ({dt:.0f} s), {SCHEME}, {DAYS} days; "
      f"the explicit limit would be {ground.stability_maxdt(DZ, temperatures=(40.0, 400.0)):.0f} s", flush=True)

hour_angle = 2.0 * numpy.pi * numpy.arange(STEPS) / STEPS  # 0 at noon
cos_i = numpy.clip(numpy.cos(numpy.radians(LATITUDES))[None, :] * numpy.cos(hour_angle)[:, None], 0.0, None)
theta = numpy.arccos(numpy.clip(cos_i, 0.0, 1.0))
albedo = A0 + A_A * (theta / (numpy.pi / 4.0)) ** 3 + A_B * (theta / (numpy.pi / 2.0)) ** 8
absorbed = ((1.0 - albedo) * S * cos_i).astype(numpy.float32)

# start: Hayne's (A34) to (A36)
t0 = ((1.0 - A0) * S * numpy.cos(numpy.radians(LATITUDES)) / (EMISSIVITY * STEFAN_BOLTZMANN)) ** 0.25
t = core.columns(layers, n, 0.0)
t[:] = (t0[None, :] / numpy.sqrt(2.0) - (t0[None, :] / numpy.sqrt(2.0) - t0[None, :]) * numpy.exp(-z[:, None] / H)).astype(t.dtype)
stepper = core.Stepper(SCHEME, newton_threshold=1e-4, newton_iterations=30)
started = time.time()
surface = numpy.zeros((STEPS, n))
mean_profile = numpy.zeros((layers, n))
previous = None
for day in range(DAYS):
    mean_profile[:] = 0.0
    for k in range(STEPS):
        surface[k] = t[0]
        mean_profile += t / STEPS
        stepper.step(t, absorbed[k], ground, dt, DZ, bottom_flux=Q)
    if day in (DAYS - 2,):
        previous = (surface.copy(), mean_profile.copy())
    if day % 500 == 499:
        print(f"  day {day + 1}: equator {surface[:, 0].min():.2f} to {surface[:, 0].max():.2f} K, mean at the base {mean_profile[-1, 0]:.2f} K ({time.time() - started:.0f} s)", flush=True)
drift_s = numpy.abs(surface - previous[0]).max()
drift_b = numpy.abs(mean_profile - previous[1]).max()
emitted = EMISSIVITY * STEFAN_BOLTZMANN * (surface**4).mean(axis=0)
print(f"last day against the one before: surface within {drift_s:.4f} K, the day's mean at any depth within {drift_b:.4f} K; "
      f"day's balance absorbed + heat flow - emitted: {', '.join(f'{v:+.4f}' for v in absorbed.mean(axis=0) + Q - emitted)} W/m2")
noon, midnight = 0, STEPS // 2
at = lambda depth, j: float(numpy.interp(depth, z, mean_profile[:, j]))
for j, lat in enumerate(LATITUDES):
    print(f"latitude {lat:4.0f}: noon {surface[noon, j]:6.1f} K, max {surface[:, j].max():6.1f}, midnight {surface[midnight, j]:6.1f}, min {surface[:, j].min():6.1f}; "
          f"day mean at the surface {surface[:, j].mean():6.1f}, at 0.5 m {at(0.5, j):6.1f}, at 0.83 m {at(0.83, j):6.1f}, at 1.30 m {at(1.30, j):6.1f} K")
hours = (12.0 + 24.0 * numpy.arange(STEPS) / STEPS) % 24.0
for lt in (20, 22, 0, 2, 4):
    k = int(numpy.argmin(numpy.abs(hours - lt)))
    print(f"  local time {lt:02d}:00: " + ", ".join(f"{lat:.0f} deg {surface[k, j]:.1f} K" for j, lat in enumerate(LATITUDES) if lat in (0.0, 30.0, 60.0)))

if FIGURE:
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    plt.rcParams.update({"font.size": 9})
    fig, (a, b, c) = plt.subplots(1, 3, figsize=(11.0, 3.4))
    order = numpy.argsort(hours)
    a.plot(hours[order], surface[order, 0], color="C0", lw=1.4, label="kalast, equator")
    for when, value, name in ((12.0, 385.0, "noon"), (0.0, 101.0, "midnight"), (5.6, 95.0, "minimum")):
        a.plot([when], [value], "o", color="k", ms=4, mfc="none")
        a.annotate(f"{name} {value:.0f} K", (when, value), textcoords="offset points", xytext=(6, 6 if when else -2), fontsize=7.5)
    a.plot([], [], "o", color="k", ms=4, mfc="none", label="Diviner (Vasavada et al. 2012)")
    a.set_xlim(0.0, 24.0)
    a.set_ylim(70.0, 425.0)
    a.set_xticks(range(0, 25, 6))
    a.set_xlabel("local time (h)")
    a.set_ylabel("surface temperature (K)")
    a.legend(frameon=False, fontsize=7.5, loc="upper left")
    night = (hours[order] >= 18.0) | (hours[order] <= 6.0)
    x = numpy.where(hours[order] >= 18.0, hours[order] - 24.0, hours[order])
    for j, lat in enumerate(LATITUDES):
        if lat in (0.0, 30.0, 60.0):
            keep = numpy.argsort(x[night])
            b.plot(x[night][keep], surface[order, j][night][keep], lw=1.3, label=f"latitude {lat:.0f}")
    b.set_ylim(78.0, 125.0)
    b.set_xticks([-6, -4, -2, 0, 2, 4, 6])
    b.set_xticklabels(["18", "20", "22", "00", "02", "04", "06"])
    b.set_xlabel("local time (h)")
    b.set_ylabel("surface temperature at night (K)")
    b.legend(frameon=False, fontsize=7.5)
    for j, lat, colour, site, points in ((1, 20.0, "C3", "Apollo 17", ((0.0, 216.0), (1.30, 256.0))), (2, 26.0, "C2", "Apollo 15", ((0.0, 211.0), (0.83, 252.0)))):
        c.plot(mean_profile[:, j], z, color=colour, lw=1.3, label=f"kalast, latitude {lat:.0f}")
        c.errorbar([p[1] for p in points], [p[0] for p in points], xerr=5.0, fmt="s", color=colour, ms=4, mfc="none", capsize=2, label=f"{site} (Keihm & Langseth 1973)")
    c.set_ylim(1.5, -0.05)
    c.set_xlabel("temperature, mean over a lunar day (K)")
    c.set_ylabel("depth (m)")
    c.legend(frameon=False, fontsize=7.5, loc="lower left")
    for ax, tag in ((a, "(a)"), (b, "(b)"), (c, "(c)")):
        ax.text(0.97, 0.96, tag, transform=ax.transAxes, ha="right", va="top")
    fig.tight_layout()
    fig.savefig(FIGURE, dpi=200)
    print("wrote", FIGURE)
