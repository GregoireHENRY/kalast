"""Senshu et al. (2022)'s relief as kalast generates it, against their figures 10 and 12: the slopes' histogram
for D = 0, 1, 2 and the bulk reflectance against sigma, for both readings of "variance sigma times the side";
and the rms slope against sigma (Shimaki et al.'s sigma 0.41). Writes generator.csv, generator.png.

    PYTHONPATH=<a kalast with the relief> python generator.py
"""
import csv
import math
from pathlib import Path

import numpy as np
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from kalast.tpm import roughness

HERE = Path(__file__).parent
SEEDS = range(4)
SIGMAS = [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.3, 0.35, 0.4, 0.41, 0.45, 0.5]
SUN, OBS = [math.sin(math.radians(30)), 0.0, math.cos(math.radians(30))], [0.0, 0.0, 1.0]

rows = []
hist = {}
for spread in ("deviation", "variance"):
    for d in (0, 1, 2):
        for sigma in SIGMAS:
            rms, ratio, cosine = [], [], []
            for seed in SEEDS:
                r = roughness.Relief(sigma=sigma, level=2, divisions=d, seed=seed, spread=spread, samples=4, azimuths=360)
                rms.append(r.rms_slope_deg)
                if sigma > 0:
                    ratio.append(r.reflectance_ratio(SUN, OBS))
                if abs(sigma - 0.4) < 1e-9:
                    cosine.append(r.normals[:, 2])
            rows.append(dict(spread=spread, D=d, sigma=sigma, rms_slope_deg=np.mean(rms), rms_spread=np.std(rms),
                             reflectance_ratio=np.mean(ratio) if ratio else 1.0, ratio_spread=np.std(ratio) if ratio else 0.0))
            if cosine:
                hist[(spread, d)] = np.concatenate(cosine)

with open(HERE / "generator.csv", "w", newline="") as f:
    w = csv.DictWriter(f, fieldnames=list(rows[0]))
    w.writeheader()
    for r in rows:
        w.writerow({k: (f"{v:.5f}" if isinstance(v, float) else v) for k, v in r.items()})

# Their figure 10: cos(slope) for D = 0, 1, 2 at sigma 0.4; peak and width of each.
print("slopes at sigma 0.4 (Senshu et al.'s figure 10: for D = 2 the peak near cos 0.56, FWHM about 0.55)")
for key, c in sorted(hist.items()):
    counts, edges = np.histogram(c, bins=50, range=(0.0, 1.0))
    centres = 0.5 * (edges[1:] + edges[:-1])
    k = np.argmax(np.convolve(counts, np.ones(5) / 5, mode="same"))
    half = counts.max() / 2
    above = centres[counts >= half]
    print(f"  {key[0]:9s} D={key[1]}: peak at cos {centres[k]:.2f}, FWHM {above.max() - above.min() + 0.02:.2f}, mean slope {np.degrees(np.arccos(c)).mean():.1f} deg")
print("bulk reflectance at i = 30, e = 0, over a flat surface's (their figure 12, at sigma 0.5: about 0.955, 0.925, 0.89 for D = 0, 1, 2)")
for r in rows:
    if r["sigma"] in (0.2, 0.4, 0.5):
        print(f"  {r['spread']:9s} D={r['D']} sigma {r['sigma']:.2f}: {r['reflectance_ratio']:.4f} +- {r['ratio_spread']:.4f}; rms slope {r['rms_slope_deg']:.1f} +- {r['rms_spread']:.1f} deg")

plt.rcParams.update({"font.size": 9, "axes.spines.top": False, "axes.spines.right": False})
fig, ax = plt.subplots(1, 3, figsize=(10.5, 3.2))
colors = {0: "#0072B2", 1: "#E69F00", 2: "#009E73"}
for (spread, d), c in sorted(hist.items()):
    ax[0].hist(c, bins=50, range=(0, 1), histtype="step", color=colors[d], ls="-" if spread == "deviation" else "--", label=f"D = {d}, {spread}")
ax[0].invert_xaxis()
ax[0].set(xlabel="cos(slope)", ylabel="triangles (8 seeds)", title="slopes at sigma 0.4")
ax[0].legend(frameon=False, fontsize=7)
for spread, ls in (("deviation", "-"), ("variance", "--")):
    for d in (0, 1, 2):
        sel = [r for r in rows if r["spread"] == spread and r["D"] == d]
        ax[1].plot([r["sigma"] for r in sel], [r["reflectance_ratio"] for r in sel], ls=ls, color=colors[d], marker="o", ms=2.5)
        ax[2].plot([r["sigma"] for r in sel], [r["rms_slope_deg"] for r in sel], ls=ls, color=colors[d], marker="o", ms=2.5, label=f"D = {d}, {spread}")
ax[1].set(xlabel="sigma", ylabel="bulk reflectance / flat", title="i = 30, e = 0 (their fig. 12)")
ax[2].set(xlabel="sigma", ylabel="rms slope (deg)", title="kalast's rms slope")
ax[2].legend(frameon=False, fontsize=7)
fig.tight_layout()
fig.savefig(HERE / "generator.png", dpi=150)
