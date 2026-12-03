"""Senshu et al. (2022)'s figures 4 and 5 with kalast's relief: a rough patch at 32 N, 0 and 32 S on 1 August 2018
(1.0588 au, the Sun 8.35 degrees south, a day of 7.63 h), thermal inertia 200, sigma 0, 0.2, 0.4 (L = D = 2), seen
from 30 degrees north of the nadir, the nadir and 30 degrees south, as brightness temperatures in TIR's band.
Their physics (one thermal bounce, their view factor, Lommel-Seeliger absorption fitted to Ryugu's reflectance
0.016 at i = 30, e = 0) and kalast's. Writes senshu_fig4_5.csv and .png.

    PYTHONPATH=<a kalast with the relief> python senshu_fig4_5.py [seeds]
"""
import csv
import math
import sys
from pathlib import Path

import numpy as np
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from kalast.tpm import core, properties, radiance, roughness  # noqa: F401

HERE = Path(__file__).parent
SEEDS = range(int(sys.argv[1]) if len(sys.argv) > 1 else 1)
AU, DELTA, PERIOD = 1.05876, math.radians(-8.35155), 7.63 * 3600.0
FLUX = 1361.0 / AU**2
GAMMA, EMISSIVITY = 200.0, 0.9
RHO_C = 3.0e6
STEPS, ROTATIONS = 360, 12

# Lommel-Seeliger: I/J = w/(4 pi) cos i / (cos i + cos e); Ryugu's reflectance 0.016 at i = 30, e = 0 (their
# appendix 1, the reflectance read as I/J) gives w; the albedo at normal incidence is w (1 - ln 2) / 2.
W_FLAT = 0.016 * 4.0 * math.pi / (2.0 * math.sqrt(3.0) - 3.0)


def band():
    wl = np.linspace(8e-6, 12e-6, 81)
    return radiance.Band(wl, np.ones_like(wl), emissivity=EMISSIVITY, t_min=30.0, t_max=500.0, n_table=20000)


BAND = band()


def brightness(l):
    """The temperature whose band radiance (with the band's emissivity) is l."""
    return float(BAND.brightness_temperature([l])[0])


def sun_local(lat, hour):
    """The Sun's direction at latitude `lat` (rad) and hour angle `hour` (rad), east, north, up."""
    cd, sd = math.cos(DELTA), math.sin(DELTA)
    return np.array([-cd * math.sin(hour), math.cos(lat) * sd - math.sin(lat) * cd * math.cos(hour), math.sin(lat) * sd + math.cos(lat) * cd * math.cos(hour)])


def run(sigma, lat_deg, physics, seed, ls_w):
    relief = roughness.Relief(sigma=sigma, level=2, divisions=2, seed=seed, samples=4, azimuths=720)
    relief.compute_views(method="disc" if physics == "senshu" else "rays", rays=1024)
    prop = properties.Properties(albedo=ls_w * (1.0 - math.log(2.0)) / 2.0, emissivity=EMISSIVITY, density=1500.0, heat_capacity=RHO_C / 1500.0, thermal_inertia=GAMMA)
    prop.compute_conductivity_diffusivity()
    prop.albedo_lommel_seeliger = True
    cols = roughness.ReliefColumns([[0.0, 0.0, 1.0]], relief, density=1.0, physics=physics)
    frame = cols.frames[0]  # rows: the facet's x, y, normal in the body's frame
    skin = math.sqrt(prop.diffusivity * PERIOD / math.pi)
    dz, layers = skin / 50.0, int(round(4.0 * 50))
    t = core.columns(layers, cols.columns, 200.0)
    st = core.Stepper("crank-nicolson")
    dt = PERIOD / STEPS
    lat = math.radians(lat_deg)
    obs = {"from N": np.array([0.0, math.sin(math.radians(30)), math.cos(math.radians(30))]),
           "nadir": np.array([0.0, 0.0, 1.0]),
           "from S": np.array([0.0, -math.sin(math.radians(30)), math.cos(math.radians(30))])}
    # The local frame is east, north, up; the facet's frame is the relief's: map one onto the other.
    to_body = lambda v: frame.T @ np.asarray(v)  # noqa: E731 (the relief's frame taken as east, north, up)
    curves = {k: [] for k in obs}
    for turn in range(ROTATIONS):
        for m in range(STEPS):
            hour = 2.0 * math.pi * (m + 0.5) / STEPS - math.pi
            s = sun_local(lat, hour)
            q = cols.absorbed(list(to_body(s)), FLUX, t[0], prop)
            st.step(t, q, prop, dt, dz)
            if turn == ROTATIONS - 1:
                for k, o in obs.items():
                    mu = o[2]
                    seen = cols.radiance(list(to_body(o)), t[0][:1], t[0], prop, band=BAND)[0]
                    curves[k].append(brightness(seen / mu))
    return {k: np.array(v) for k, v in curves.items()}


rows = []
results = {}
for physics in ("senshu", "kalast"):
    for lat in (32.0, 0.0, -32.0):
        for sigma in (0.0, 0.2, 0.4):
            # Their w is fitted to the flat surface's reflectance and corrected for the roughness (figure 12).
            r = roughness.Relief(sigma=sigma, level=2, divisions=2, seed=0)
            ratio = r.reflectance_ratio([0.5, 0.0, math.sqrt(0.75)], [0.0, 0.0, 1.0]) if sigma > 0 else 1.0
            w = W_FLAT / ratio
            curves = [run(sigma, lat, physics, seed, w) for seed in SEEDS]
            for k in curves[0]:
                mean = np.mean([c[k] for c in curves], axis=0)
                spread = np.std([c[k] for c in curves], axis=0)
                results[(physics, lat, sigma, k)] = (mean, spread)
                rows.append(dict(physics=physics, latitude=lat, sigma=sigma, view=k, peak=mean.max(), peak_hour=24.0 * (np.argmax(mean) + 0.5) / STEPS,
                                 midnight=mean[0], spread_at_peak=spread[np.argmax(mean)]))
                print(f"{physics:6s} lat {lat:+5.0f} sigma {sigma:.1f} {k:6s}: peak {mean.max():6.1f} K at {24.0 * (np.argmax(mean) + 0.5) / STEPS:5.2f} h, "
                      f"midnight {mean[0]:6.1f} K, seeds' spread at the peak {spread[np.argmax(mean)]:.2f} K", flush=True)

with open(HERE / "senshu_fig4_5.csv", "w", newline="") as f:
    w = csv.DictWriter(f, fieldnames=list(rows[0]))
    w.writeheader()
    for r in rows:
        w.writerow({k: (f"{v:.3f}" if isinstance(v, float) else v) for k, v in r.items()})

plt.rcParams.update({"font.size": 8, "axes.spines.top": False, "axes.spines.right": False})
fig, axes = plt.subplots(3, 3, figsize=(9, 7.5), sharex=True, sharey=True)
hours = 24.0 * (np.arange(STEPS) + 0.5) / STEPS
colors = {0.0: "#56B4E9", 0.2: "#0072B2", 0.4: "#D55E00"}
for i, lat in enumerate((32.0, 0.0, -32.0)):
    for j, k in enumerate(("from S", "nadir", "from N")):
        a = axes[i, j]
        for sigma in (0.0, 0.2, 0.4):
            for physics, ls in (("senshu", "-"), ("kalast", "--")):
                mean, _ = results[(physics, lat, sigma, k)]
                a.plot(hours, mean, ls=ls, color=colors[sigma], lw=1.0, label=f"sigma {sigma}, {physics}" if (i, j) == (0, 0) else None)
        a.set_title(f"{lat:+.0f} deg, seen {k}")
        a.set_ylim(200, 360)
for a in axes[-1]:
    a.set_xlabel("local time (h)")
for a in axes[:, 0]:
    a.set_ylabel("brightness temperature (K)")
axes[0, 0].legend(frameon=False, fontsize=6)
fig.tight_layout()
fig.savefig(HERE / "senshu_fig4_5.png", dpi=150)
