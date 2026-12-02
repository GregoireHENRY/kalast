"""kalast's thermal model of Ryugu on its shape through the day of 1 August 2018, for a list of thermal inertias.

A column of layers under each of the shape's 196,608 facets (`kalast.tpm.core`, Crank-Nicolson). The Sun goes
round at the latitude and the distance the kernels give for the day, and the shape shadows itself
(`kalast._rs.shadowing.lit_fractions_disc`, the Sun a disc). Each column starts at the temperature that radiates
what its facet absorbs on average and is stepped through `ROTATIONS` days, so that the day kept is a settled one:
the season before is not in it. No heat from one facet to another here.

Keeps, for each thermal inertia, the surface temperature of every facet at the time of each TIR image
(`<SCRATCH>/surface_ti<G>.npy`, images by facets), and a line of numbers in `tpm_runs.csv`.

    .venv/bin/python tpm.py 225 [50 100 ...]
"""

import csv
import os
import sys
import time

import numpy as np

import ryugu
from kalast._rs import shadowing as sh
from kalast.tpm import core, properties

STEPS = 360            # a synodic day
ROTATIONS = 15
LAYERS_PER_SKIN = 10   # in sqrt(kappa P / pi)
ALBEDO = 0.0146        # Bond (Ishiguro et al. 2014), as Shimaki et al. (2020) took for their shape run
EMISSIVITY = 0.9
DENSITY = 1270.0       # kg/m3; with the heat capacity it only sets the depth's scale
HEAT_CAPACITY = 600.0  # J/kg/K
SIGMA = 5.670374419e-8


def day(name="20180801"):
    """The day's geometry from the kernels: the Sun's latitude and distance (means over the images), the synodic
    period, and each image's phase in the day (turns, from the first image's sub-solar longitude)."""
    ryugu.furnish()
    seq = ryugu.sequence(name)
    et = np.array([g["et"] for g in seq])
    lon = np.array([g["sun_lon"] for g in seq])
    lat = float(np.mean([g["sun_lat"] for g in seq]))
    au = float(np.mean([g["sun_au"] for g in seq]))
    close = np.diff(et) < 200.0                                     # the images taken 192 s apart
    rate = np.median(((np.diff(lon) + 180.0) % 360.0 - 180.0)[close] / np.diff(et)[close])   # deg/s, negative
    period = 360.0 / abs(rate)
    phase = ((lon[0] - lon) % 360.0) / 360.0                         # the Sun's longitude goes down with time
    return dict(lat=lat, au=au, period=period, lon0=lon[0], phase=phase, seq=seq)


def sun_directions(d, steps=STEPS):
    """The Sun's direction in the body's frame at each step of the day, from the first image's."""
    lon = np.radians(d["lon0"] - 360.0 * np.arange(steps) / steps)
    lat = np.radians(d["lat"])
    return np.stack([np.cos(lat) * np.cos(lon), np.cos(lat) * np.sin(lon), np.full(steps, np.sin(lat))], axis=1)


def normals_of(v, idx):
    a, b, c = v[idx[:, 0]], v[idx[:, 1]], v[idx[:, 2]]
    n = np.cross(b - a, c - a)
    return n / np.linalg.norm(n, axis=1)[:, None]


def lit_shares(v, idx, d, steps=STEPS, name="lit"):
    """Each facet's lit share at each step (steps by facets, float16), computed once and kept in the scratch folder."""
    path = f"{ryugu.SCRATCH}/{name}_{steps}_{len(idx)}.npy"
    if os.path.exists(path):
        return np.load(path, mmap_mode="r")
    v32 = v.astype(np.float32)
    out = np.empty((steps, len(idx)), dtype=np.float16)
    t0 = time.time()
    for j, s in enumerate(sun_directions(d, steps)):
        out[j] = sh.lit_fractions_disc(v32, idx, (s * d["au"] * ryugu.AU).astype(np.float32), radius=ryugu.R_SUN, samples=16, probe=4)
    print(f"shadows: {steps} steps in {time.time() - t0:.0f} s", flush=True)
    np.save(path, out)
    return out


def run(gamma, v, idx, d, lit, steps=STEPS, rotations=ROTATIONS, tag=""):
    n = normals_of(v, idx).astype(np.float32)
    suns = sun_directions(d, steps).astype(np.float32)
    prop = properties.Properties(albedo=ALBEDO, emissivity=EMISSIVITY, density=DENSITY, heat_capacity=HEAT_CAPACITY, thermal_inertia=float(gamma))
    prop.compute_conductivity_diffusivity()
    dt = d["period"] / steps
    skin = properties.skin_depth_1(prop.diffusivity, d["period"])
    dz = skin / LAYERS_PER_SKIN
    depth = properties.skin_depth_2pi(prop.diffusivity, d["period"])
    layers = int(np.ceil(depth / dz)) + 1
    facets = len(idx)

    # Where the columns start: the temperature that radiates the day's mean of what each facet absorbs.
    mean = np.zeros(facets)
    for j in range(steps):
        mean += core.insolation(d["au"], n @ suns[j], prop, np.asarray(lit[j], dtype=np.float32))
    mean /= steps
    t = core.columns(layers, facets, np.maximum((mean / (EMISSIVITY * SIGMA)) ** 0.25, 30.0).astype(np.float32))

    stepper = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)
    last = np.empty((steps, facets), dtype=np.float32)
    before = None
    t0 = time.time()
    drift = []
    for r in range(rotations):
        for j in range(steps):
            # The step from j to j + 1 takes the flux at its middle: the mean of the two ends'.
            k = (j + 1) % steps
            flux = 0.5 * (core.insolation(d["au"], n @ suns[j], prop, np.asarray(lit[j], dtype=np.float32))
                          + core.insolation(d["au"], n @ suns[k], prop, np.asarray(lit[k], dtype=np.float32)))
            stepper.step(t, flux, prop, dt, dz)
            if r == rotations - 1:
                last[k] = t[0]
        if before is not None:
            drift.append(float(np.abs(t[0] - before).max()))
        before = t[0].copy()
    seconds = time.time() - t0

    # Each image's surface temperatures, between the two steps about its time.
    x = d["phase"] * steps
    j0 = np.floor(x).astype(int) % steps
    w = (x - np.floor(x)).astype(np.float32)
    out = np.empty((len(x), facets), dtype=np.float32)
    for i in range(len(x)):
        out[i] = (1.0 - w[i]) * last[j0[i]] + w[i] * last[(j0[i] + 1) % steps]
    np.save(f"{ryugu.SCRATCH}/surface{tag}_ti{int(gamma)}.npy", out)
    np.save(f"{ryugu.SCRATCH}/bottom{tag}_ti{int(gamma)}.npy", np.asarray(t[-1], dtype=np.float32))
    row = dict(thermal_inertia=gamma, facets=facets, layers=layers, dz_mm=round(dz * 1e3, 3), depth_l2pi_mm=round(depth * 1e3, 1), steps=steps, dt_s=round(dt, 2),
               rotations=rotations, last_change_K=round(drift[-1], 4), change_before_K=round(drift[-2], 4), surface_max_K=round(float(last.max()), 2),
               surface_min_K=round(float(last.min()), 2), seconds=round(seconds, 1))
    print(row, flush=True)
    return row


def main(gammas, tag=""):
    v, idx = ryugu.shape()
    d = day()
    print(f"the Sun at latitude {d['lat']:.3f} deg, {d['au']:.5f} au; synodic day {d['period']:.1f} s ({d['period'] / 3600:.4f} h)", flush=True)
    lit = lit_shares(v, idx, d)
    name = os.path.join(os.path.dirname(__file__) or ".", f"tpm_runs{tag}.csv")
    for g in gammas:
        row = run(g, v, idx, d, lit, tag=tag)
        new = not os.path.exists(name)
        with open(name, "a", newline="") as f:
            w = csv.DictWriter(f, fieldnames=list(row))
            if new:
                w.writeheader()
            w.writerow(row)


if __name__ == "__main__":
    main([float(a) for a in sys.argv[1:]] or [225.0])
