"""Ryugu, 1 August 2018: kalast's relief by the latitudes of the facets' normals, TPM2's way, against TIR's 120
images on the whole shape (196,608 facets): the scene, the rays and the scores of notes/2026-12-02_ryugu_tir and
notes/2026-12-03_ryugu_models_map, so that the numbers stand beside table 11's. Each (sigma, thermal inertia) given:
the relief of Senshu et al. (L = D = 2) stepped at latitudes -88 to 88 by 4 degrees through the day, then each
image's facets from it, the observer Hayabusa2 where it was for each facet. One line a case in ryugu_tpm2.csv.

    PYTHONPATH=<a kalast with the relief> python ryugu_tpm2.py --sigma 0.41 --gamma 225 [--physics senshu] [--albedo table]
    (home PC) python ryugu_tpm2.py --modules <job folder> --inputs C:/data/ryugu_craters_layers/inputs --scratch ... --out ...
"""
import argparse
import csv
import math
import sys
import time
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ap = argparse.ArgumentParser()
ap.add_argument("--sigma", type=float, nargs="+", default=[0.41])
ap.add_argument("--gamma", type=float, nargs="+", default=[225.0])
ap.add_argument("--physics", default="senshu", choices=["senshu", "kalast"])
ap.add_argument("--albedo", default="table", choices=["table", "lommel-seeliger"], help="0.045 as Shimaki et al.'s table 1, or Senshu et al.'s law")
ap.add_argument("--seed", type=int, default=0)
ap.add_argument("--modules", default=str(HERE.parent / "2026-12-02_ryugu_tir"), help="the folder of ryugu.py, tpm.py, compare.py")
ap.add_argument("--inputs", default=None, help="the home PC's inputs: ryugu.configure(inputs, scratch)")
ap.add_argument("--scratch", default=None)
ap.add_argument("--out", default=str(HERE))
args = ap.parse_args()

sys.path.insert(0, args.modules)
import ryugu  # noqa: E402

if args.inputs:
    ryugu.configure(args.inputs, args.scratch)
import compare  # noqa: E402
import tpm  # noqa: E402
from kalast._rs.tpm.radiance import Band  # noqa: E402
from kalast.tpm import properties, radiance, roughness  # noqa: E402

STEPS, ROTATIONS = 360, 12
LATS = np.arange(-88.0, 88.1, 4.0)
EMISSIVITY, RHO_C = 0.9, 3.0e6


class Table:
    """TIR's band as kalast's own, a top hat from 8 to 12 micrometres, emissivity 1: what the scores read
    brightness temperatures with (notes/2026-12-02_ryugu_tir/coarse_runs.py's)."""

    def __init__(self):
        w = np.linspace(6e-6, 14e-6, 1601)
        self.band = radiance.BandRadiance(w, ((w >= 8e-6) & (w <= 12e-6)).astype(float), emissivity=1.0, t_range=(30.0, 520.0))

    def radiance(self, t):
        return self.band(np.clip(t, 30.0, 520.0))

    def temperature(self, l):
        return self.band.brightness_temperature(np.maximum(l, 0.0))


w = np.linspace(6e-6, 14e-6, 1601)
EMITTED = Band(w, ((w >= 8e-6) & (w <= 12e-6)).astype(float), emissivity=EMISSIVITY, t_min=30.0, t_max=520.0, n_table=20000)
table = Table()
check = float(EMITTED.radiance([300.0])[0]) / (EMISSIVITY * float(table.radiance(np.array([300.0]))[0]))
assert abs(check - 1.0) < 1e-3, f"the two bands disagree: {check}"

d = tpm.day()
suns = tpm.sun_directions(d, STEPS)
flux = 1361.0 / d["au"] ** 2
period = d["period"]
t0 = time.time()
scene = compare.Scene()
print(f"scene: {len(scene.normals)} facets, {len(scene.seq)} images ({time.time() - t0:.0f} s)", flush=True)

for sigma in args.sigma:
    relief = roughness.Relief(sigma=sigma, level=2, divisions=2, seed=args.seed, samples=4, azimuths=720)
    relief.compute_views(method="disc" if args.physics == "senshu" else "rays", rays=1024)
    for gamma in args.gamma:
        t1 = time.time()
        if args.albedo == "table":
            prop = properties.Properties(albedo=0.045, emissivity=EMISSIVITY, density=1500.0, heat_capacity=RHO_C / 1500.0, thermal_inertia=gamma)
        else:
            w_ls = 0.016 * 4.0 * math.pi / (2.0 * math.sqrt(3.0) - 3.0)
            if sigma > 0:
                w_ls /= relief.reflectance_ratio([0.5, 0.0, math.sqrt(0.75)], [0.0, 0.0, 1.0])
            prop = properties.Properties(albedo=w_ls * (1.0 - math.log(2.0)) / 2.0, emissivity=EMISSIVITY, density=1500.0, heat_capacity=RHO_C / 1500.0, thermal_inertia=gamma)
            prop.albedo_lommel_seeliger = True
        prop.compute_conductivity_diffusivity()
        skin = math.sqrt(prop.diffusivity * period / math.pi)
        p = roughness.ReliefProfiles(relief, list(LATS), prop, suns, flux, period, rotations=ROTATIONS, layers=120, dz=skin / 30.0,
                                     scheme="crank-nicolson", physics=args.physics)
        t2 = time.time()

        def radiance_of(k):
            g = scene.seq[k]
            ids = np.unique(scene.view[k][scene.view[k] >= 0])
            to_sc = g["sc"] - scene.centres[ids]
            o = to_sc / np.linalg.norm(to_sc, axis=1)[:, None]
            s = np.asarray(p.radiance(scene.normals[ids], list(g["sun"] / np.linalg.norm(g["sun"])), o, band=EMITTED), dtype=np.float64)
            mu = np.einsum("ij,ij->i", scene.normals[ids], o)
            out = np.zeros(len(scene.normals))
            out[ids] = np.where(mu > 0.02, s / np.maximum(mu, 0.02), 0.0)
            return out

        name = f"relief_{args.physics}_{args.albedo}_s{sigma:g}_ti{gamma:g}"
        row = dict(model=f"relief, {args.physics}", albedo=args.albedo, sigma=sigma, rms_slope_deg=round(relief.rms_slope_deg, 2), thermal_inertia=gamma, seed=args.seed)
        row.update(scene.score(radiance_of, table, save=name))
        row.update(profiles_s=round(t2 - t1, 1), images_s=round(time.time() - t2, 1))
        path = Path(args.out) / "ryugu_tpm2.csv"
        new = not path.exists()
        with open(path, "a", newline="") as f:
            wr = csv.DictWriter(f, fieldnames=list(row))
            if new:
                wr.writeheader()
            wr.writerow(row)
        print(row, flush=True)
