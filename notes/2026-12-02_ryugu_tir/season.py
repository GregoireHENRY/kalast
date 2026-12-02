"""What the months before leave in the day of 1 August 2018.

`tpm.py` settles each column on the day alone: the Sun at one latitude and one distance, day after day. Ryugu
passed its perihelion (0.963 au) fifty days before the images and was at 1.06 au on the day: the ground at depth
remembers a closer Sun. Here: smooth ground at a few latitudes, stepped through four orbits with the Sun's
latitude and distance as the kernels have them, against the same ground settled on the day alone. The
difference of the two days' surface temperatures is what `tpm.py` leaves out. Writes `season.csv`.

    .venv/bin/python season.py
"""

import csv

import numpy as np
import spiceypy as sp

import ryugu
import tpm
from kalast.tpm import core, properties

LATITUDES = np.array([-60.0, -40.0, -20.0, 0.0, 20.0, 40.0, 60.0])
STEPS = 144                      # a day
ORBITS = 4
GAMMAS = (100.0, 225.0, 400.0, 800.0)


def sun_over_time(et0, et1, n=4000):
    """The Sun's latitude on Ryugu (rad) and its distance (au) between two times, to read between. The kernels
    hold Ryugu's place from 2018 only: before, its orbit of the day carried back as an ellipse about the Sun,
    and its pole as the kernels have it."""
    mu = 1.32712440018e11                       # km3/s2
    state, _ = sp.spkezr("RYUGU", et1, "J2000", "NONE", "SUN")
    elements = sp.oscelt(state, et1, mu)
    et = np.linspace(et0, et1, n)
    ra, dec = sp.bodvrd("2162173", "POLE_RA", 3)[1][0], sp.bodvrd("2162173", "POLE_DEC", 3)[1][0]
    pole = sp.radrec(1.0, np.radians(ra), np.radians(dec))
    lat, au = np.empty(n), np.empty(n)
    for i, t in enumerate(et):
        s = -np.array(sp.conics(elements, t)[:3])          # from Ryugu to the Sun
        r = np.linalg.norm(s)
        lat[i] = np.arcsin(np.dot(s, pole) / r)
        au[i] = r * 1e3 / ryugu.AU
    return et, lat, au


def run(gamma, d, et, lat, au, seasons):
    prop = properties.Properties(albedo=tpm.ALBEDO, emissivity=tpm.EMISSIVITY, density=tpm.DENSITY, heat_capacity=tpm.HEAT_CAPACITY, thermal_inertia=gamma)
    prop.compute_conductivity_diffusivity()
    period = d["period"]
    dt = period / STEPS
    dz = properties.skin_depth_1(prop.diffusivity, period) / tpm.LAYERS_PER_SKIN
    year = et[-1] - et[0]
    depth = (1.5 * properties.skin_depth_2pi(prop.diffusivity, year / ORBITS)) if seasons else (2.0 * properties.skin_depth_2pi(prop.diffusivity, period))
    ground = core.Ground.graded(prop, len(LATITUDES), dz, depth)
    phi = np.radians(LATITUDES)
    stepper = core.Stepper("crank-nicolson", newton_threshold=0.01, newton_iterations=20)

    def cosi(delta, h):
        return (np.sin(phi) * np.sin(delta) + np.cos(phi) * np.cos(delta) * np.cos(h)).astype(np.float32)

    if seasons:
        n_days = int(round(year / period))
        t_of = lambda k: et[0] + (k / STEPS) * period
    else:
        n_days = 60
        t_of = lambda k: et[-1]
    # A start near the year's mean: the temperature that radiates the mean of what a turning sphere absorbs.
    delta0, au0 = (np.mean(lat), np.mean(au)) if seasons else (lat[-1], au[-1])
    hs = 2.0 * np.pi * np.arange(STEPS) / STEPS
    mean = np.mean([core.insolation(float(au0), cosi(delta0, h), prop) for h in hs], axis=0)
    t = core.columns(ground.layers, len(LATITUDES), ((mean / (tpm.EMISSIVITY * tpm.SIGMA)) ** 0.25).astype(np.float32))
    last = []
    total = n_days * STEPS
    for k in range(total):
        ta, tb = t_of(k), t_of(k + 1)
        fa = core.insolation(float(np.interp(ta, et, au)), cosi(np.interp(ta, et, lat), hs[k % STEPS]), prop)
        fb = core.insolation(float(np.interp(tb, et, au)), cosi(np.interp(tb, et, lat), hs[(k + 1) % STEPS]), prop)
        stepper.step(t, 0.5 * (fa + fb), ground, dt, dz)
        if k >= total - STEPS:
            last.append(np.array(t[0]))
    return np.array(last), ground.layers


def main():
    d = tpm.day()
    et1 = d["seq"][60]["et"]
    year = 2.0 * np.pi * np.sqrt((1.1896 * ryugu.AU) ** 3 / 1.32712440018e20)      # Ryugu's orbit, a = 1.1896 au
    et, lat, au = sun_over_time(et1 - ORBITS * year, et1)
    print(f"orbit {year / 86400:.1f} d; the Sun on the day: latitude {np.degrees(lat[-1]):.2f} deg, {au[-1]:.4f} au; over the orbit: latitude {np.degrees(lat.min()):.1f} to {np.degrees(lat.max()):.1f}, {au.min():.3f} to {au.max():.3f} au")
    rows = []
    for gamma in GAMMAS:
        season, layers_s = run(gamma, d, et, lat, au, True)
        alone, layers_a = run(gamma, d, et, lat, au, False)
        diff = season - alone                       # steps by latitudes; step k is hour angle 360 (k + 1) / STEPS past noon
        lst = (12.0 + 24.0 * (np.arange(STEPS) + 1) / STEPS) % 24.0
        for j, la in enumerate(LATITUDES):
            day = (lst >= 8.6) & (lst <= 16.6)
            rows.append(dict(thermal_inertia=gamma, latitude=la, layers_season=layers_s, layers_day=layers_a,
                             noon_K=round(float(alone[np.argmin(np.abs(lst - 12.0)), j]), 2),
                             diff_noon_K=round(float(diff[np.argmin(np.abs(lst - 12.0)), j]), 3),
                             diff_day_mean_K=round(float(diff[day, j].mean()), 3), diff_day_max_K=round(float(np.abs(diff[day, j]).max()), 3),
                             diff_night_mean_K=round(float(diff[(lst < 5.0) | (lst > 19.0), j].mean()), 3),
                             diff_max_K=round(float(np.abs(diff[:, j]).max()), 3)))
            print(rows[-1], flush=True)
    with open("season.csv", "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)


if __name__ == "__main__":
    main()
