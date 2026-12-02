#!/usr/bin/env python
"""Hayne et al.'s public code, heat1d, on the lunar cases of this note.

    <a Python with heat1d's dependencies> heat1d_cases.py <heat1d's python folder> <out folder> [case ...]

Runs in an environment of its own (numpy < 2, astropy, numba, scipy, pyyaml, matplotlib, click), never in kalast's.
Each case is one column; its last day goes to `<out>/heat1d_<case>.npz`: `lt` (hours past noon), `surface` (the surface's
temperature at each step), `mean` (the day's mean at each node), `z` (the nodes' depths), and what the case was. heat1d is used as it is: nothing in its folder is changed."""
import copy
import sys
import time

sys.path.insert(0, sys.argv[1])
OUT = sys.argv[2]
ONLY = sys.argv[3:]

import numpy as np  # noqa: E402
from heat1d import Configurator, Model, planets  # noqa: E402

DAY = planets.Moon.day


def run(name, lat=0.0, albedo=0.12, coef=(0.06, 0.25), H=0.06, ecc=0.0, obliquity=0.0, noon="circular", m=10, n=4, b=20,
        solver="explicit", equil="fourier-matrix", years=0, steps=None, Qb=0.018, emissivity=0.95):
    """One column. `noon`: "circular" (no eccentricity, no obliquity: the equinox at 1 au), "perihelion" (heat1d's
    default with the Earth's orbit) or "1au" (its validation's: where the distance is the semi-major axis)."""
    if ONLY and name not in ONLY:
        return
    planet = copy.copy(planets.Moon)
    planet.H, planet.albedo, planet.albedoCoef, planet.Qb, planet.emissivity = H, albedo, list(coef), Qb, emissivity
    true_anomaly = None
    if noon == "circular":
        planet.eccentricity, planet.obliquity = 0.0, 0.0
    else:
        planet.eccentricity, planet.obliquity = ecc, obliquity
        if noon == "1au":
            true_anomaly = float(np.arccos(-ecc))
    kwargs = dict(solver=solver, equil_solver=equil, NYEARSEQ=years, m=m, n=n, b=b, adaptive_tol=None)
    config = Configurator(**kwargs)
    if steps:
        config.output_interval = DAY / steps
    started = time.time()
    model = Model(planet=planet, lat=np.radians(lat), ndays=1, config=config, true_anomaly=true_anomaly)
    r_noon, dec_noon, dt0 = float(model.r), float(model.dec), float(model.dt)
    model.run()
    lt, T, z = np.asarray(model.lt), np.asarray(model.T), np.asarray(model.profile.z)
    mean = np.trapz(T, lt, axis=0) / (lt[-1] - lt[0])
    s = T[:, 0]
    at = lambda depth: float(np.interp(depth, z, mean)) if z[-1] >= depth - 0.02 else float("nan")  # not below the grid's base
    print(f"{name:34s} lat {lat:4.1f} A {albedo:.2f} {coef} H {H} noon {noon:10s} r {r_noon:.4f} au dec {np.degrees(dec_noon):+.2f} | "
          f"{len(z)} nodes, top {1e3 * (z[1] - z[0]):.2f} mm, to {z[-1]:.2f} m, {solver}, {len(lt)} steps (first {dt0:.0f} s), equil {equil} {years} | "
          f"max {s.max():.2f} midnight {s[np.argmin(abs(lt - 12.0))]:.2f} min {s.min():.2f} mean {mean[0]:.2f}; "
          f"0.13 m {at(0.13):.2f} 0.5 m {at(0.5):.2f} 0.83 m {at(0.83):.2f} 1.30 m {at(1.30):.2f} "
          f"({time.time() - started:.1f} s)", flush=True)
    np.savez_compressed(f"{OUT}/heat1d_{name}.npz", lt=lt, surface=s, z=z, mean=mean, lat=lat, albedo=albedo, coef=np.array(coef), H=H, r_noon=r_noon,
             dec_noon=dec_noon, kc=np.asarray(model.profile.kc), rho=np.asarray(model.profile.rho))


# 1. heat1d as it comes, and with its validation's settings (python/heat1d/validation.py)
run("default", H=0.07, ecc=planets.Moon.eccentricity, obliquity=planets.Moon.obliquity, noon="perihelion")
run("default_H006", H=0.06, ecc=planets.Moon.eccentricity, obliquity=planets.Moon.obliquity, noon="perihelion")
run("validation_equator", H=0.06, ecc=planets.Moon.eccentricity, obliquity=planets.Moon.obliquity, noon="1au")
for site, lat in (("apollo15", 26.0), ("apollo17", 20.0)):
    run(f"validation_{site}", lat=lat, albedo=0.06, coef=(0.03, 0.125), H=0.06, ecc=planets.Moon.eccentricity,
        obliquity=planets.Moon.obliquity, noon="1au", m=20, b=30, years=25)

# 2. our case (the equinox at 1 au, table A1 of Hayne et al. 2017), with heat1d's numbers as they come and refined
for lat in (0.0, 20.0, 26.0, 30.0, 60.0):
    run(f"ours_lat{lat:02.0f}", lat=lat)
run("ours_lat00_m20", m=20)
run("ours_lat00_m40", m=40)
run("ours_lat00_m40_b60", m=40, b=60)
run("ours_lat00_m40_n5_b60", m=40, n=5, b=60)
run("ours_lat00_m40_b60_stepped", m=40, b=60, equil="explicit", years=60)
run("ours_lat00_stepped", equil="explicit", years=30)
run("ours_lat00_cn", solver="crank-nicolson")
run("ours_lat00_m40_b60_cn", m=40, b=60, solver="crank-nicolson")
run("ours_lat00_fourier", solver="fourier-matrix", steps=2400)
for lat in (20.0, 26.0, 30.0, 60.0):
    run(f"ours_lat{lat:02.0f}_m40_b60", lat=lat, m=40, b=60)

# 3. the Apollo sites, one change at a time (the equinox at 1 au unless said)
for site, lat in (("apollo15", 26.0), ("apollo17", 20.0)):
    run(f"{site}_A007", lat=lat, albedo=0.07, m=40, b=60)
    run(f"{site}_A006", lat=lat, albedo=0.06, m=40, b=60)
    run(f"{site}_A006_scaled", lat=lat, albedo=0.06, coef=(0.03, 0.125), m=40, b=60)
    run(f"{site}_A007_scaled", lat=lat, albedo=0.07, coef=(0.035, 0.1458), m=40, b=60)
    run(f"{site}_A006_scaled_1au", lat=lat, albedo=0.06, coef=(0.03, 0.125), ecc=planets.Moon.eccentricity,
        obliquity=planets.Moon.obliquity, noon="1au", m=40, b=60)

# 4. the grid's growth: heat1d's surface gradient (-3 T0 + 4 T1 - T2) / (2 dz0) is exact for equal layers only
run("ours_lat00_m10_n20", m=10, n=20)  # the paper's choice "for improved accuracy" (its section A2.2)
run("ours_lat00_m10_n5", m=10, n=5)  # the paper's "optimal values for most modeling work"
run("ours_lat00_m40_n10_b60", m=40, n=10, b=60)
run("ours_lat00_m40_n20_b60", m=40, n=20, b=60)
run("ours_lat00_m40_n50_b60", m=40, n=50, b=60)
run("ours_lat00_m40_n100_b60", m=40, n=100, b=60)
run("ours_lat00_m80_n100_b60", m=80, n=100, b=60)
for lat in (20.0, 26.0, 30.0, 60.0):
    run(f"ours_lat{lat:02.0f}_m40_n50_b60", lat=lat, m=40, n=50, b=60)
for site, lat in (("apollo15", 26.0), ("apollo17", 20.0)):
    run(f"{site}_A007_fine", lat=lat, albedo=0.07, m=40, n=50, b=60)
    run(f"{site}_A006_scaled_fine", lat=lat, albedo=0.06, coef=(0.03, 0.125), m=40, n=50, b=60)
    run(f"{site}_A006_scaled_1au_fine", lat=lat, albedo=0.06, coef=(0.03, 0.125), ecc=planets.Moon.eccentricity,
        obliquity=planets.Moon.obliquity, noon="1au", m=40, n=50, b=60)

# 5. the paper's grid at the latitudes of its figure A2, the finest grid at every latitude, and heat1d stepped to its own
#    periodic state on a fine grid (its default start is the Fourier solver's state and three days)
for lat in (30.0, 60.0):
    run(f"ours_lat{lat:02.0f}_m10_n20", lat=lat, m=10, n=20)
for lat in (20.0, 26.0, 30.0, 60.0):
    run(f"ours_lat{lat:02.0f}_m80_n100_b60", lat=lat, m=80, n=100, b=60)
run("default_m80_n100_b60", H=0.07, ecc=planets.Moon.eccentricity, obliquity=planets.Moon.obliquity, noon="perihelion", m=80, n=100, b=60)
run("default_H006_m80_n100_b60", H=0.06, ecc=planets.Moon.eccentricity, obliquity=planets.Moon.obliquity, noon="perihelion", m=80, n=100, b=60)
run("ours_lat00_m40_n50_b60_stepped", m=40, n=50, b=60, equil="explicit", years=60)
