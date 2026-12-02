#!/usr/bin/env python
"""The tables of this note, from the runs of `kalast_moon.py` and `heat1d_cases.py` (in `runs/`) and from Diviner.

    python -I compare.py [runs] [heat1d's data folder] > compare.txt

Local time is in hours past noon in the runs (12 is midnight); the tables give it as a clock time."""
import sys
from pathlib import Path

import numpy

RUNS = Path(sys.argv[1] if len(sys.argv) > 1 else "runs")
H1D_DATA = Path(sys.argv[2] if len(sys.argv) > 2 else "/Users/gregoireh/data/heat1d/heat1d/data")
GRID = 24.0 * numpy.arange(9600) / 9600


def kalast(name, lat):
    d = numpy.load(RUNS / f"kalast_{name}.npz")
    j = list(d["lat"]).index(float(lat))
    return dict(lt=d["lt"], s=numpy.interp(GRID, d["lt"], d["surface"][:, j], period=24.0), z=d["z"], mean=d["mean"][:, j])


def heat1d(name):
    path = RUNS / f"heat1d_{name}.npz"
    if not path.exists():
        return None
    d = numpy.load(path)
    lt = d["lt"] % 24.0
    order = numpy.argsort(lt)
    return dict(lt=lt[order], s=numpy.interp(GRID, lt[order], d["surface"][order], period=24.0), z=d["z"], mean=d["mean"])


def numbers(r):
    at = lambda depth: float(numpy.interp(depth, r["z"], r["mean"])) if r["z"][-1] >= depth - 0.02 else float("nan")
    return dict(max=r["s"].max(), midnight=r["s"][4800], min=r["s"].min(), mean=r["s"].mean(), d013=at(0.13), d05=at(0.5), d083=at(0.83), d130=at(1.30))


NIGHT = (GRID > 6.5) & (GRID < 17.5)  # 18:30 to 05:30
EDGES = (numpy.abs(GRID - 6.0) < 1.0) | (numpy.abs(GRID - 18.0) < 1.0)  # within an hour of sunset and of sunrise


def row(label, r, ref=None):
    n = numbers(r)
    text = f"{label:46s} {n['max']:7.2f} {n['midnight']:7.2f} {n['min']:7.2f} {n['mean']:7.2f} | {n['d013']:7.2f} {n['d05']:7.2f} {n['d083']:7.2f} {n['d130']:7.2f}"
    if ref is not None:
        d = r["s"] - ref["s"]
        text += f" | {numpy.sqrt((d[~EDGES] ** 2).mean()):5.2f} {numpy.abs(d[~EDGES]).max():5.2f} {numpy.sqrt((d[NIGHT] ** 2).mean()):5.2f} {d[NIGHT].mean():+5.2f} {numpy.abs(d).max():6.2f} {numpy.sqrt((d ** 2).mean()):6.2f}"
    return text


HEAD = f"{'':46s} {'max':>7s} {'midn.':>7s} {'min':>7s} {'mean':>7s} | {'0.13 m':>7s} {'0.5 m':>7s} {'0.83 m':>7s} {'1.30 m':>7s} | rms   max   night night  all day   rms\n" \
       f"{'':46s} {'':>7s} {'':>7s} {'':>7s} {'':>7s} | {'(the day\'s mean at depth)':>31s} | (less kalast's reference, K: rms and max more than an hour from sunrise and sunset; the night's rms and mean; max and rms of the whole day)"

print("1. THE SAME CASE IN THE TWO CODES: table A1 of Hayne et al. (2017), the equinox at 1 au, the equator\n")
print(HEAD)
ref = kalast("ours_fine_mid38400", 0)
print(row("kalast, top 0.5 mm, x1.1, 38400 steps a day (ref.)", ref))
for name, label in (("ours_fine_mid9600", "kalast, the same, 9600 steps"), ("ours_fine_mid4800", "kalast, the same, 4800 steps"), ("ours_fine_mid", "kalast, the same, 2400 steps"),
                    ("ours_fine", "kalast, the same, 2400 steps, Sun at the step's start"), ("ours_top4", "kalast, top 4 mm, x1.2"), ("ours_top2", "kalast, top 2 mm, x1.2"), ("ours", "kalast, top 1 mm, x1.2 (the notes' grid)"),
                    ("ours_top05", "kalast, top 0.5 mm, x1.2"), ("ours_r11", "kalast, top 1 mm, x1.1"), ("ours_top025_r105", "kalast, top 0.25 mm, x1.05, 4800 steps")):
    if (RUNS / f"kalast_{name}.npz").exists():
        print(row(label, kalast(name, 0), ref))
for name, label in (("ours_lat00", "heat1d as it comes (m 10, n 4, b 20; top 3 mm, x1.25)"), ("ours_lat00_m10_n5", "heat1d m 10, n 5 (the paper's usual)"),
                    ("ours_lat00_m10_n20", "heat1d m 10, n 20 (the paper's accurate grid)"), ("ours_lat00_m20", "heat1d m 20, n 4"), ("ours_lat00_m40", "heat1d m 40, n 4"),
                    ("ours_lat00_m40_n5_b60", "heat1d m 40, n 5, b 60"), ("ours_lat00_m40_n10_b60", "heat1d m 40, n 10, b 60"), ("ours_lat00_m40_n20_b60", "heat1d m 40, n 20, b 60"),
                    ("ours_lat00_m40_n50_b60", "heat1d m 40, n 50, b 60"), ("ours_lat00_m40_n100_b60", "heat1d m 40, n 100, b 60"),
                    ("ours_lat00_m80_n100_b60", "heat1d m 80, n 100, b 60 (top 0.38 mm, x1.01)"), ("ours_lat00_cn", "heat1d as it comes, Crank-Nicolson"),
                    ("ours_lat00_fourier", "heat1d as it comes, its Fourier solver"), ("ours_lat00_stepped", "heat1d as it comes, stepped 30 years"),
                    ("ours_lat00_m40_b60_stepped", "heat1d m 40, n 4, b 60, stepped 60 years"), ("ours_lat00_m40_n50_b60_stepped", "heat1d m 40, n 50, b 60, stepped 60 years")):
    r = heat1d(name)
    if r:
        print(row(label, r, ref))

print("\n2. THE OTHER LATITUDES, the same case\n")
print(HEAD)
for lat in (20, 26, 30, 60):
    ref = kalast("ours_fine_mid4800", lat)
    print(row(f"lat {lat}: kalast, top 0.5 mm, x1.1, 4800 steps (ref.)", ref))
    print(row(f"lat {lat}: kalast, top 1 mm, x1.2", kalast("ours", lat), ref))
    for name, label in ((f"ours_lat{lat:02d}", "heat1d as it comes"), (f"ours_lat{lat:02d}_m10_n20", "heat1d m 10, n 20"), (f"ours_lat{lat:02d}_m40_n50_b60", "heat1d m 40, n 50, b 60"),
                        (f"ours_lat{lat:02d}_m80_n100_b60", "heat1d m 80, n 100, b 60")):
        r = heat1d(name)
        if r:
            print(row(f"lat {lat}: {label}", r, ref))

print("\n3. HAYNE ET AL.'S FIGURE A4 (the equator: minimum 93, mean 212, maximum 388 K at the surface, 255 K at 0.5 m)\n")
print(f"{'':58s} {'min':>7s} {'mean':>7s} {'max':>7s} {'0.5 m':>7s}")
for label, r in (("kalast, table A1, 1 au (albedo 0.12, H 0.06)", kalast("ours", 0)), ("kalast, the Sun at 0.9833 au (noon at perihelion), H 0.06", kalast("perihelion", 0)),
                 ("kalast, the Sun at 0.9833 au, H 0.07", kalast("perihelion_H007", 0)), ("heat1d as it comes (perihelion, H 0.07, m 10, n 4)", heat1d("default")),
                 ("heat1d, perihelion, H 0.06", heat1d("default_H006")), ("heat1d, perihelion, H 0.07, m 80, n 100, b 60", heat1d("default_m80_n100_b60")),
                 ("heat1d, perihelion, H 0.06, m 80, n 100, b 60", heat1d("default_H006_m80_n100_b60"))):
    if r:
        n = numbers(r)
        print(f"{label:58s} {n['min']:7.2f} {n['mean']:7.2f} {n['max']:7.2f} {n['d05']:7.2f}")

print("\n4. THE APOLLO SITES: the day's mean (Keihm & Langseth 1973; Hayne et al. 2017, table A2: 216 and 256 K at 20 N, surface and 1.30 m; 211 and 252 K at 26 N, surface and 0.83 m; each +-5 K)\n")
print(f"{'':66s} {'A17 surf':>9s} {'A17 1.3m':>9s} {'A15 surf':>9s} {'A15 .83m':>9s}   less Apollo: {'':3s}A17 surf, 1.30 m; A15 surf, 0.83 m")
APOLLO = (216.0, 256.0, 211.0, 252.0)


def sites(label, r17, r15):
    if r17 is None or r15 is None:
        return
    a, b = numbers(r17), numbers(r15)
    v = (a["mean"], a["d130"], b["mean"], b["d083"])
    print(f"{label:66s} " + " ".join(f"{x:9.2f}" for x in v) + "   " + " ".join(f"{x - y:+6.1f}" for x, y in zip(v, APOLLO)))


sites("kalast, table A1 as it is (albedo 0.12)", kalast("ours", 20), kalast("ours", 26))
sites("kalast, albedo 0.07", kalast("apollo_A007", 20), kalast("apollo_A007", 26))
sites("kalast, albedo 0.06", kalast("apollo_A006", 20), kalast("apollo_A006", 26))
sites("kalast, albedo 0.07, its growth with incidence scaled by 0.07/0.12", kalast("apollo_A007_scaled", 20), kalast("apollo_A007_scaled", 26))
sites("kalast, albedo 0.06, growth scaled by 0.06/0.12", kalast("apollo_A006_scaled", 20), kalast("apollo_A006_scaled", 26))
sites("kalast, the same with the Sun 1.54 deg north", kalast("apollo_A006_scaled_north", 20), kalast("apollo_A006_scaled_north", 26))
sites("heat1d m 40, n 50, b 60: albedo 0.07", heat1d("apollo17_A007_fine"), heat1d("apollo15_A007_fine"))
sites("heat1d m 40, n 50, b 60: albedo 0.06, growth scaled", heat1d("apollo17_A006_scaled_fine"), heat1d("apollo15_A006_scaled_fine"))
sites("heat1d m 40, n 50, b 60: the same, noon at 1 au (Sun 1.54 deg north)", heat1d("apollo17_A006_scaled_1au_fine"), heat1d("apollo15_A006_scaled_1au_fine"))
sites("heat1d's own validation run (m 20, n 4, b 30)", heat1d("validation_apollo17"), heat1d("validation_apollo15"))
for site in ("apollo17", "apollo15"):
    r = heat1d(f"validation_{site}")
    if r:
        n = numbers(r)
        print(f"   heat1d's validation, {site}: surface {n['mean']:.2f}; at 0.13 m {n['d013']:.2f}, 0.83 m {n['d083']:.2f}, 1.02 m (its base) {float(r['mean'][-1]):.2f}")

print("\n5. THE NIGHT AGAINST DIVINER'S REGOLITH TEMPERATURES (the points of Hayne et al.'s figure A2, as heat1d ships them)\n")
points = {lat: numpy.loadtxt(H1D_DATA / f"diviner_regtemp_lat{lat:02d}.csv", delimiter=",", skiprows=1) for lat in (0, 30, 60)}
clock = lambda h: f"{int((h + 12) % 24):02d}:{int(round(((h + 12) % 24 % 1) * 60)):02d}"
for lat in (0, 30, 60):
    d = points[lat]
    print(f"latitude {lat}: local time   " + " ".join(f"{clock(h):>6s}" for h in d[:, 0]) + "    mean    rms")
    print(f"  Diviner, regolith         " + " ".join(f"{v:6.1f}" for v in d[:, 1]))
    models = [("kalast, table A1 (H 0.06)", kalast("ours_fine", lat)), ("kalast, H 0.07", kalast("H007", lat)), ("kalast, H 0.05", kalast("H005", lat)), ("kalast, H 0.08", kalast("H008", lat)),
              ("kalast, Ks -20 %", kalast("ks_low", lat)), ("kalast, Ks +20 %", kalast("ks_high", lat)), ("kalast, Kd -20 %", kalast("kd_low", lat)), ("kalast, Kd +20 %", kalast("kd_high", lat)),
              ("heat1d as it comes", heat1d(f"ours_lat{lat:02d}")), ("heat1d m 10, n 20", heat1d(f"ours_lat{lat:02d}_m10_n20")), ("heat1d m 80, n 100", heat1d(f"ours_lat{lat:02d}_m80_n100_b60"))]
    for label, r in models:
        if r is None:
            continue
        m = numpy.interp(d[:, 0], GRID, r["s"])
        print(f"  {label:25s} " + " ".join(f"{v:+6.1f}" for v in m - d[:, 1]) + f"  {(m - d[:, 1]).mean():+6.2f} {numpy.sqrt(((m - d[:, 1]) ** 2).mean()):6.2f}")
    h6, h7 = (numpy.interp(d[:, 0], GRID, kalast(n, lat)["s"]) for n in ("ours_fine", "H007"))
    best = 0.06 + 0.01 * ((h6 - d[:, 1]).mean() / (h6 - h7).mean())
    print(f"  the scale height at which kalast's mean difference is nought, between the two runs: {best:.3f} m")

gcp = RUNS / "diviner_gcp.npz"
if gcp.exists():
    g = numpy.load(gcp)
    print("\n6. THE NIGHT AND THE DAY AGAINST DIVINER'S CUMULATIVE PRODUCT (Williams et al. 2017: the median over longitude of the tiles within 1 deg of each latitude)\n")
    for lat in (0, 30, 60):
        if f"lt_{lat}" not in g:
            continue
        lt = (g[f"lt_{lat}"] - 12.0) % 24.0  # hours past noon
        r, r7 = kalast("ours_fine", lat), kalast("H007", lat)
        model, model7 = numpy.interp(lt, GRID, r["s"]), numpy.interp(lt, GRID, r7["s"])
        night = (lt > 7.0) & (lt < 17.0)
        print(f"latitude {lat}: {numpy.nanmedian(g[f'tbol_{lat}'][4]):.0f} tiles a quarter of an hour (median)")
        for key, label in (("tbol", "bolometric"), ("t6", "channel 6 (13 to 23 um)"), ("t7", "channel 7 (25 to 41 um)"), ("t8", "channel 8 (50 to 100 um)"), ("t9", "channel 9 (100 to 400 um)")):
            v = g[f"{key}_{lat}"][0]
            ok = night & numpy.isfinite(v)
            print(f"  night 19:00 to 05:00, {label:26s}: Diviner {numpy.nanmean(v[ok]):6.2f} K on average; kalast less Diviner {numpy.mean(model[ok] - v[ok]):+5.2f} (rms {numpy.sqrt(numpy.mean((model[ok] - v[ok]) ** 2)):.2f}), "
                  f"with H 0.07 {numpy.mean(model7[ok] - v[ok]):+5.2f}; the tiles' 16th to 84th percentile {numpy.nanmean(g[f'{key}_{lat}'][3][ok] - g[f'{key}_{lat}'][2][ok]):.1f} K wide")
        v = g[f"tbol_{lat}"][0]
        for name, sel in (("midnight (23:45 to 00:15)", numpy.abs(lt - 12.0) < 0.26), ("04:30 to 05:30", (lt > 16.5) & (lt < 17.5)), ("noon (11:45 to 12:15)", (lt < 0.26) | (lt > 23.74)),
                          ("09:00", numpy.abs(lt - 21.0) < 0.26), ("15:00", numpy.abs(lt - 3.0) < 0.26)):
            ok = sel & numpy.isfinite(v)
            if ok.any():
                print(f"  {name:26s}: Diviner bolometric {v[ok].mean():6.2f}, kalast {model[ok].mean():6.2f} ({(model[ok] - v[ok]).mean():+5.2f})")
        ok = numpy.isfinite(v)
        print(f"  the day's maximum: Diviner bolometric {numpy.nanmax(v):.2f} K, kalast {r['s'].max():.2f} K")

print("\n7. WHICH TEMPERATURE IS COMPARED. Above, kalast's surface temperature is set beside Diviner's as it is, as Hayne et al. (2017) and heat1d do.\n"
      "   Diviner's are brightness temperatures: a grey surface of emissivity 0.95 at temperature T has the bolometric brightness temperature 0.95**0.25 T = 0.9873 T.\n")
factor = 0.95 ** 0.25
for lat in (0, 30, 60):
    d = points[lat]
    text = f"latitude {lat}: regolith points, kalast less Diviner"
    for label, name in (("table A1", "ours_fine"), ("H 0.05", "H005"), ("H 0.07", "H007")):
        m = numpy.interp(d[:, 0], GRID, kalast(name, lat)["s"])
        text += f"; {label}: as it is {(m - d[:, 1]).mean():+.2f}, as a brightness temperature {(factor * m - d[:, 1]).mean():+.2f}"
    h5, h6 = (factor * numpy.interp(d[:, 0], GRID, kalast(n, lat)["s"]) for n in ("H005", "ours_fine"))
    text += f"; the H of no mean difference, as a brightness temperature: {0.06 - 0.01 * ((h6 - d[:, 1]).mean() / (h6 - h5).mean()):.3f} m"
    print(text)
    if gcp.exists() and f"lt_{lat}" in g:
        lt = (g[f"lt_{lat}"] - 12.0) % 24.0
        model = numpy.interp(lt, GRID, kalast("ours_fine", lat)["s"])
        v = g[f"tbol_{lat}"][0]
        night = (lt > 7.0) & (lt < 17.0) & numpy.isfinite(v)
        noon = ((lt < 0.26) | (lt > 23.74)) & numpy.isfinite(v)
        print(f"   bolometric, 19:00 to 05:00: as it is {(model[night] - v[night]).mean():+.2f}, as a brightness temperature {(factor * model[night] - v[night]).mean():+.2f}; "
              f"noon: as it is {(model[noon] - v[noon]).mean():+.2f}, as a brightness temperature {(factor * model[noon] - v[noon]).mean():+.2f} "
              f"(kalast {model[noon].mean():.1f} K, as a brightness temperature {factor * model[noon].mean():.1f}, Diviner {v[noon].mean():.1f})")
