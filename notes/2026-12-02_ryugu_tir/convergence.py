"""How far the runs' numbers are from settled ones: on the coarse shape, the smooth model with more days, more
steps a day, thinner layers and a deeper column, each against the run as the comparison uses it. The numbers are
the surface temperatures at the 120 images' times, over the facets the Sun reaches. Writes `convergence.csv`.

    .venv/bin/python convergence.py
"""

import csv

import numpy as np

import coarse_runs as cr
import tpm
from kalast.tpm import core, properties


def run(gamma, v, idx, d, steps, rotations, per_skin, depths):
    n = tpm.normals_of(v, idx).astype(np.float32)
    suns = tpm.sun_directions(d, steps).astype(np.float32)
    lit = tpm.lit_shares(v, idx, d, steps=steps, name="lit_coarse")
    prop = properties.Properties(albedo=tpm.ALBEDO, emissivity=tpm.EMISSIVITY, density=tpm.DENSITY, heat_capacity=tpm.HEAT_CAPACITY, thermal_inertia=float(gamma))
    prop.compute_conductivity_diffusivity()
    dz = properties.skin_depth_1(prop.diffusivity, d["period"]) / per_skin
    layers = int(np.ceil(depths * properties.skin_depth_2pi(prop.diffusivity, d["period"]) / dz)) + 1
    dt = d["period"] / steps
    flux = [core.insolation(d["au"], n @ suns[j], prop, np.asarray(lit[j], dtype=np.float32)) for j in range(steps)]
    mean = np.mean(flux, axis=0)
    t = core.columns(layers, len(idx), np.maximum((mean / (tpm.EMISSIVITY * tpm.SIGMA)) ** 0.25, 30.0).astype(np.float32))
    stepper = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)
    last = np.empty((steps, len(idx)), dtype=np.float32)
    for r in range(rotations):
        for j in range(steps):
            k = (j + 1) % steps
            stepper.step(t, 0.5 * (flux[j] + flux[k]), prop, dt, dz)
            if r == rotations - 1:
                last[k] = t[0]
    x = d["phase"] * steps
    j0 = np.floor(x).astype(int) % steps
    w = (x - np.floor(x))[:, None]
    return (1.0 - w) * last[j0] + w * last[(j0 + 1) % steps], mean > 1.0


def main():
    v, idx, d, _ = cr.setup()
    rows = []
    for gamma in (225.0, 800.0):
        ref, sunlit = run(gamma, v, idx, d, 360, 15, 10, 1.0)          # as tpm.py runs the whole shape
        for name, args in (("as the coarse runs (240 steps, 12 days, 8 layers a skin depth)", (240, 12, 8, 1.0)),
                           ("40 days", (360, 40, 10, 1.0)), ("720 steps a day", (720, 15, 10, 1.0)), ("1440 steps a day", (1440, 15, 10, 1.0)),
                           ("20 layers a skin depth", (360, 15, 20, 1.0)), ("twice as deep", (360, 15, 10, 2.0))):
            t, _ = run(gamma, v, idx, d, *args)
            diff = (t - ref)[:, sunlit]
            rows.append(dict(thermal_inertia=gamma, change=name, mean_K=round(float(diff.mean()), 3), rms_K=round(float(np.sqrt((diff ** 2).mean())), 3),
                             p99_K=round(float(np.percentile(np.abs(diff), 99)), 3), max_K=round(float(np.abs(diff).max()), 2)))
            print(rows[-1], flush=True)
    with open("convergence.csv", "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)


if __name__ == "__main__":
    main()
