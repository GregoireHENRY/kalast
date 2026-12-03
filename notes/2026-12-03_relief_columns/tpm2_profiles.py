"""kalast's relief the way TPM2 uses it, against TPM2's own curves: Shimaki et al. (2020)'s figure 1, read off the
figure in notes/2026-12-03_ryugu_models_map (paper-tpm's fig/data/ryugu_shimaki2020_fig1.csv). A facet of Ryugu
at the latitudes 40, 0 and -40 degrees covered by Senshu et al.'s relief (L = D = 2), stepped through 1 August 2018
(the Sun from the kernels, Hayabusa2's direction turned with it), each of the curves' sigma and thermal inertia,
in their physics (one thermal bounce, their view factor, no scattered sunlight) with the albedo of their table 1,
0.045, and as a check with Senshu et al.'s Lommel-Seeliger albedo. Brightness temperatures in TIR's band, an
emissivity of 0.9 (their convention). Writes tpm2_profiles.csv and tpm2_profiles.png.

    PYTHONPATH=<a kalast with the relief> python tpm2_profiles.py [seeds]
"""
import csv
import math
import sys
from pathlib import Path

import numpy as np
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE.parent / "2026-12-02_ryugu_tir"))
import ryugu  # noqa: E402
import tpm  # noqa: E402
from kalast._rs.tpm.radiance import Band  # noqa: E402
from kalast.tpm import properties, roughness  # noqa: E402

PAPER = Path.home() / "projects/paper-tpm/fig/data/ryugu_shimaki2020_fig1.csv"
SEEDS = range(int(sys.argv[1]) if len(sys.argv) > 1 else 1)
STEPS, ROTATIONS = 360, 12
LATS = [-40.0, 0.0, 40.0]
EMISSIVITY, RHO_C = 0.9, 3.0e6
WL = np.linspace(8e-6, 12e-6, 81)
BAND = Band(WL, np.ones_like(WL), emissivity=EMISSIVITY, t_min=30.0, t_max=520.0, n_table=20000)

d = tpm.day()
suns = tpm.sun_directions(d, STEPS)
flux = 1361.0 / d["au"] ** 2
period = d["period"]
seq = d["seq"]
g = seq[len(seq) // 2]
o0 = g["sc"] / np.linalg.norm(g["sc"])
h0 = math.atan2(g["sun"][1], g["sun"][0])


def observer(m):
    """Hayabusa2's direction in the body's frame at step m: the middle image's, turned with the Sun."""
    dh = math.atan2(suns[m][1], suns[m][0]) - h0
    c, s = math.cos(dh), math.sin(dh)
    return np.array([c * o0[0] - s * o0[1], s * o0[0] + c * o0[1], o0[2]])


def local_time(m):
    """The local time at the longitude 0 at step m (h)."""
    lon_sun = math.degrees(math.atan2(suns[m][1], suns[m][0]))
    return (12.0 + ((0.0 - lon_sun + 180.0) % 360.0 - 180.0) / 15.0) % 24.0


def profiles(sigma, gamma, seed, law):
    relief = roughness.Relief(sigma=sigma, level=2, divisions=2, seed=seed, samples=4, azimuths=720)
    relief.compute_views(method="disc")
    if law == "table":
        prop = properties.Properties(albedo=0.045, emissivity=EMISSIVITY, density=1500.0, heat_capacity=RHO_C / 1500.0, thermal_inertia=gamma)
    else:
        # Senshu et al.: Lommel-Seeliger, w from Ryugu's reflectance 0.016 at (30, 0), corrected for the roughness.
        w = 0.016 * 4.0 * math.pi / (2.0 * math.sqrt(3.0) - 3.0)
        if sigma > 0:
            w /= relief.reflectance_ratio([0.5, 0.0, math.sqrt(0.75)], [0.0, 0.0, 1.0])
        prop = properties.Properties(albedo=w * (1.0 - math.log(2.0)) / 2.0, emissivity=EMISSIVITY, density=1500.0, heat_capacity=RHO_C / 1500.0, thermal_inertia=gamma)
        prop.albedo_lommel_seeliger = True
    prop.compute_conductivity_diffusivity()
    skin = math.sqrt(prop.diffusivity * period / math.pi)
    p = roughness.ReliefProfiles(relief, LATS, prop, suns, flux, period, rotations=ROTATIONS, layers=120, dz=skin / 30.0, scheme="crank-nicolson", physics="senshu")
    out = {}
    for lat in LATS:
        n = [math.cos(math.radians(lat)), 0.0, math.sin(math.radians(lat))]
        tb = []
        for m in range(STEPS):
            o = observer(m)
            mu = float(np.dot(n, o))
            s = p.radiance([n], suns[m], o, band=BAND)[0]
            tb.append(float(BAND.brightness_temperature([s / mu])[0]) if mu > 0.02 else np.nan)
        out[lat] = np.array(tb)
    return out


lt = np.array([local_time(m) for m in range(STEPS)])
order = np.argsort(lt)
_lines = [l for l in PAPER.read_text().splitlines() if l and not l.startswith("#")]
_rows = list(csv.DictReader(_lines))
paper = {k: np.array([float(r[k]) for r in _rows]) for k in ("local_time_h", "latitude_deg", "sigma", "thermal_inertia", "temperature_K", "fit_rms_K")}
cases = sorted({(float(a), float(b)) for a, b in zip(paper["sigma"], paper["thermal_inertia"])})
rows, curves = [], {}
for law in ("table", "lommel-seeliger"):
    for sigma, gamma in cases:
        if law != "table" and (sigma, gamma) not in {(0.25, 200.0), (0.5, 200.0), (0.5, 300.0)}:
            continue
        runs = [profiles(sigma, gamma, seed, law) for seed in SEEDS]
        for lat in LATS:
            mean = np.nanmean([r[lat] for r in runs], axis=0)
            sel = (paper["sigma"] == sigma) & (paper["thermal_inertia"] == gamma) & (paper["latitude_deg"] == lat)
            if not sel.any():
                continue
            t_paper = paper["temperature_K"][sel]
            lt_paper = paper["local_time_h"][sel]
            ours = np.interp(lt_paper, lt[order], mean[order])
            diff = ours - t_paper
            curves[(law, sigma, gamma, lat)] = (lt[order], mean[order], lt_paper, t_paper)
            rows.append(dict(albedo=law, sigma=sigma, thermal_inertia=gamma, latitude=lat, mean_K=float(diff.mean()), rms_K=float(np.sqrt((diff ** 2).mean())),
                             largest_K=float(np.abs(diff).max()), peak_ours=float(ours.max()), peak_tpm2=float(t_paper.max()),
                             fit_rms_K=float(paper["fit_rms_K"][sel][0])))
            print(f"{law:15s} sigma {sigma:.2f} {gamma:5.0f} tiu lat {lat:+4.0f}: kalast - TPM2 {diff.mean():+6.2f} K mean, {np.sqrt((diff ** 2).mean()):5.2f} K rms, "
                  f"{np.abs(diff).max():5.2f} K at most; peaks {ours.max():6.1f} and {t_paper.max():6.1f} K", flush=True)

with open(HERE / "tpm2_profiles.csv", "w", newline="") as f:
    w = csv.DictWriter(f, fieldnames=list(rows[0]))
    w.writeheader()
    for r in rows:
        w.writerow({k: (f"{v:.3f}" if isinstance(v, float) else v) for k, v in r.items()})

plt.rcParams.update({"font.size": 8, "axes.spines.top": False, "axes.spines.right": False})
sigmas = sorted({c[0] for c in cases})
fig, axes = plt.subplots(len(sigmas), 3, figsize=(9, 2.6 * len(sigmas)), sharex=True, sharey=True, squeeze=False)
palette = ["#0072B2", "#E69F00", "#009E73", "#D55E00", "#CC79A7", "#56B4E9", "#000000"]
gammas = sorted({c[1] for c in cases})
for i, sigma in enumerate(sigmas):
    for j, lat in enumerate((40.0, 0.0, -40.0)):
        a = axes[i, j]
        for k, gamma in enumerate(gammas):
            key = ("table", sigma, gamma, lat)
            if key not in curves:
                continue
            x, y, xp, yp = curves[key]
            a.plot(xp, yp, color=palette[k % len(palette)], lw=2.2, alpha=0.35)
            a.plot(x, y, color=palette[k % len(palette)], lw=0.9, label=f"{gamma:.0f} tiu")
        a.set_xlim(8, 17)
        a.set_title(f"sigma {sigma}, {lat:+.0f} deg")
    axes[i, 0].set_ylabel("brightness temperature (K)")
for a in axes[-1]:
    a.set_xlabel("local time (h)")
axes[0, 0].legend(frameon=False, fontsize=6, title="thin: kalast; wide: TPM2 read", title_fontsize=6)
fig.tight_layout()
fig.savefig(HERE / "tpm2_profiles.png", dpi=150)
