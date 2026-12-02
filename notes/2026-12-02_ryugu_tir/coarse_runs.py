"""On a coarser Ryugu (13,643 facets, `coarse.py`): what the whole shape cannot afford.

- `smooth`: the smooth surface, as `tpm.py` on the whole shape, for the difference a coarser shape makes;
- `exchange`: the same with what the facets send to one another (`exchange.ViewFactors.visible`,
  `exchange.absorbed`): the sunlight scattered and the thermal radiation of the facets in view;
- `craters <opening> <share>`: a spherical crater under each facet, its elements columns of their own
  (`roughness.CraterColumns`): roughness with its own thermal history, in place of Kuehrt's ratio.

Each is scored against TIR as `compare.py` scores the whole shape (a line in `compare_coarse.csv`).

    .venv/bin/python coarse_runs.py smooth 225 400
    .venv/bin/python coarse_runs.py exchange 225
    .venv/bin/python coarse_runs.py craters 180 0.917 225 400
"""

import sys
import time

import numpy as np

import coarse
import compare
import ryugu
import tpm
from kalast.tpm import core, exchange, properties, radiance, roughness

CELL = 24.0
STEPS = 240
ROTATIONS = 12
LAYERS_PER_SKIN = 8
RINGS = 3
WAVELENGTHS = np.linspace(8e-6, 12e-6, 9)          # TIR's band, as a top hat (its table's shape within 0.1 %)


class Band:
    """TIR's band as kalast's own: a top hat from 8 to 12 micrometres. `radiance(T)` a black body's, and
    `temperature(L)` back: the two calls `compare.image_of` makes."""

    def __init__(self):
        w = np.linspace(6e-6, 14e-6, 1601)
        self.band = radiance.BandRadiance(w, ((w >= 8e-6) & (w <= 12e-6)).astype(float), emissivity=1.0, t_range=(30.0, 520.0))

    def radiance(self, t):
        return self.band(np.clip(t, 30.0, 520.0))

    def temperature(self, l):
        return self.band.brightness_temperature(np.maximum(l, 0.0))


def simpson(y, x):
    """The integral of the rows of `y` over `x`, equally spaced, an odd number of them."""
    h = x[1] - x[0]
    w = np.ones(len(x))
    w[1:-1:2], w[2:-1:2] = 4.0, 2.0
    return (h / 3.0) * np.tensordot(w, y, axes=(0, 0))


def setup():
    v, idx = coarse.shape(CELL)
    d = tpm.day()
    lit = tpm.lit_shares(v, idx, d, steps=STEPS, name="lit_coarse")
    return v, idx, d, lit


def material(gamma, d):
    prop = properties.Properties(albedo=tpm.ALBEDO, emissivity=tpm.EMISSIVITY, density=tpm.DENSITY, heat_capacity=tpm.HEAT_CAPACITY, thermal_inertia=float(gamma))
    prop.compute_conductivity_diffusivity()
    dz = properties.skin_depth_1(prop.diffusivity, d["period"]) / LAYERS_PER_SKIN
    layers = int(np.ceil(properties.skin_depth_2pi(prop.diffusivity, d["period"]) / dz)) + 1
    return prop, dz, layers


def image_steps(d):
    """For each step of the day, the images taken nearest it."""
    j = np.rint(d["phase"] * STEPS).astype(int) % STEPS
    return {s: np.nonzero(j == s)[0] for s in np.unique(j)}


def run_smooth(gamma, v, idx, d, lit, vf=None):
    """Each facet's surface temperature at each image (images by facets); with `vf`, the facets' exchange in
    each step's flux."""
    n = tpm.normals_of(v, idx).astype(np.float32)
    suns = tpm.sun_directions(d, STEPS).astype(np.float32)
    prop, dz, layers = material(gamma, d)
    dt = d["period"] / STEPS
    facets = len(idx)
    sunlight = lambda j: (1361.0 / d["au"] ** 2) * np.maximum(n @ suns[j], 0.0) * np.asarray(lit[j], dtype=np.float32)
    mean = np.mean([sunlight(j) for j in range(STEPS)], axis=0) * (1.0 - tpm.ALBEDO)
    t = core.columns(layers, facets, np.maximum((mean / (tpm.EMISSIVITY * tpm.SIGMA)) ** 0.25, 30.0).astype(np.float32))
    stepper = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)
    at = image_steps(d)
    out = np.empty((len(d["phase"]), facets), dtype=np.float32)
    for r in range(ROTATIONS):
        for j in range(STEPS):
            k = (j + 1) % STEPS
            if vf is None:
                flux = 0.5 * (core.insolation(d["au"], n @ suns[j], prop, np.asarray(lit[j], dtype=np.float32))
                              + core.insolation(d["au"], n @ suns[k], prop, np.asarray(lit[k], dtype=np.float32)))
            else:
                # What the others send is taken with the surfaces as they stand at the step's start.
                s = 0.5 * (sunlight(j) + sunlight(k))
                scattered, thermal = exchange.absorbed(vf, tpm.ALBEDO, tpm.EMISSIVITY, incident=s.astype(np.float32), temperature=np.asarray(t[0]))
                flux = ((1.0 - tpm.ALBEDO) * s + np.asarray(scattered) + np.asarray(thermal)).astype(np.float32)
            stepper.step(t, flux, prop, dt, dz)
            if r == ROTATIONS - 1 and k in at:
                out[at[k]] = t[0]
    return out


def run_craters(gamma, opening, share, v, idx, d, lit):
    """Each facet's radiance in TIR's band toward the spacecraft at each image, as a pixel sees it (images by
    facets, W/m2/sr): the flat part and the crater's elements, each with its own column."""
    n = tpm.normals_of(v, idx)
    n32 = n.astype(np.float32)
    suns = tpm.sun_directions(d, STEPS)
    prop, dz, layers = material(gamma, d)
    dt = d["period"] / STEPS
    facets = len(idx)
    craters = roughness.CraterColumns(n32, gamma_deg=float(opening), density=float(share), rings=RINGS)
    flux_au = 1361.0 / d["au"] ** 2
    mean = np.mean([core.insolation(d["au"], n32 @ suns[j].astype(np.float32), prop, np.asarray(lit[j], dtype=np.float32)) for j in range(0, STEPS, 4)], axis=0)
    t0 = np.maximum((mean / (tpm.EMISSIVITY * tpm.SIGMA)) ** 0.25, 30.0).astype(np.float32)
    t = core.columns(layers, facets, t0)
    tc = core.columns(layers, craters.columns, np.repeat(t0, craters.elements))
    stepper = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)
    stepper_c = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)
    at = image_steps(d)
    out = np.zeros((len(d["phase"]), facets))
    for r in range(ROTATIONS):
        for j in range(STEPS):
            k = (j + 1) % STEPS
            # The Sun at the step's middle, for the flat parts and the craters alike.
            s = suns[j] + suns[k]
            s /= np.linalg.norm(s)
            l = 0.5 * (np.asarray(lit[j], dtype=np.float32) + np.asarray(lit[k], dtype=np.float32))
            stepper.step(t, core.insolation(d["au"], n32 @ s.astype(np.float32), prop, l), prop, dt, dz)
            stepper_c.step(tc, craters.absorbed(s, flux_au, np.asarray(tc[0]), prop, lit=l), prop, dt, dz)
            if r == ROTATIONS - 1 and k in at:
                for i in at[k]:
                    g = d["seq"][i]
                    o = g["sc"] / np.linalg.norm(g["sc"])
                    seen = np.array([craters.radiance(o, np.asarray(t[0]), np.asarray(tc[0]), prop, wavelength=float(w)) for w in WAVELENGTHS])
                    cose = n @ o
                    out[i] = np.where(cose > 0.02, simpson(seen, WAVELENGTHS) / np.maximum(cose, 0.02), 0.0)
    return out


def main(args):
    kind = args[0]
    v, idx, d, lit = setup()
    scene = compare.Scene(v, idx, name="_coarse")
    band = Band()
    if kind == "craters":
        opening, share = float(args[1]), float(args[2])
        gammas = [float(a) for a in args[3:]]
    else:
        gammas = [float(a) for a in args[1:]]
    vf = None
    if kind == "exchange":
        t0 = time.time()
        vf = exchange.ViewFactors.visible(v[idx].astype(np.float32), points=4)
        sums = np.asarray(vf.row_sums())
        print(f"view factors: {vf.nnz} pairs in {time.time() - t0:.0f} s; a facet sends {np.median(sums):.4f} of its radiation to others at the median, {np.percentile(sums, 90):.3f} at the 90th percentile, {sums.max():.3f} at most", flush=True)
    for gamma in gammas:
        t0 = time.time()
        if kind == "craters":
            seen = run_craters(gamma, opening, share, v, idx, d, lit)
            radiance_of = lambda k: seen[k]
            row = dict(model="craters", thermal_inertia=gamma, opening_deg=opening, craters_share=share, rms_slope_deg=round(roughness.rms_slope_deg(share, opening), 1))
            name = f"coarse_craters{int(opening)}_{share}_ti{int(gamma)}"
            np.save(f"{ryugu.SCRATCH}/seen_{name}.npy", seen.astype(np.float32))
        else:
            surface = run_smooth(gamma, v, idx, d, lit, vf)
            np.save(f"{ryugu.SCRATCH}/surface_coarse_{kind}_ti{int(gamma)}.npy", surface)
            radiance_of = lambda k: tpm.EMISSIVITY * band.radiance(np.asarray(surface[k], dtype=np.float64))
            row = dict(model=kind, thermal_inertia=gamma, opening_deg=0.0, craters_share=0.0, rms_slope_deg=0.0)
            name = f"coarse_{kind}_ti{int(gamma)}"
        seconds = time.time() - t0
        row.update(scene.score(radiance_of, band, save=name))
        row["run_s"] = round(seconds)
        print(row, flush=True)
        compare.record(row, "compare_coarse.csv")


if __name__ == "__main__":
    main(sys.argv[1:])
