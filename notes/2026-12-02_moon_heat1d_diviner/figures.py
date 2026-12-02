#!/usr/bin/env python
"""The figures of this note, from `runs/` (kalast_moon.py, heat1d_cases.py, diviner_gcp.py) and heat1d's Diviner points.

    python -I figures.py [runs] [heat1d's data folder]

Writes moon_heat1d.png, moon_diviner.png and moon_apollo.png beside this script. Colour is one thing a figure (a code,
a grid or a latitude); a filled mark or a full line is the reference of its panel."""
import sys
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy

HERE = Path(__file__).resolve().parent
RUNS = Path(sys.argv[1] if len(sys.argv) > 1 else HERE / "runs")
H1D_DATA = Path(sys.argv[2] if len(sys.argv) > 2 else "/Users/gregoireh/data/heat1d/heat1d/data")
BLUE, ORANGE, AQUA, INK, MUTED = "#2a78d6", "#eb6834", "#1baf7a", "#1f2328", "#6e7781"
GRID = 24.0 * numpy.arange(9600) / 9600
plt.rcParams.update({"font.size": 8.5, "axes.edgecolor": MUTED, "axes.labelcolor": INK, "xtick.color": MUTED, "ytick.color": MUTED, "axes.linewidth": 0.6,
                     "xtick.labelcolor": INK, "ytick.labelcolor": INK, "axes.spines.top": False, "axes.spines.right": False, "legend.frameon": False,
                     "grid.color": "#d0d7de", "grid.linewidth": 0.5, "savefig.dpi": 220, "savefig.bbox": "tight"})


def kalast(name, lat):
    d = numpy.load(RUNS / f"kalast_{name}.npz")
    j = list(d["lat"]).index(float(lat))
    return dict(s=numpy.interp(GRID, d["lt"], d["surface"][:, j], period=24.0), z=d["z"], mean=d["mean"][:, j])


def heat1d(name):
    d = numpy.load(RUNS / f"heat1d_{name}.npz")
    lt = d["lt"] % 24.0
    order = numpy.argsort(lt)
    return dict(s=numpy.interp(GRID, lt[order], d["surface"][order], period=24.0), z=d["z"], mean=d["mean"])


def clock_axis(ax, lo, hi, step):
    """Hours past noon on the data side, the clock on the labels."""
    ticks = numpy.arange(lo, hi + 1e-9, step)
    ax.set_xlim(lo, hi)
    ax.set_xticks(ticks)
    ax.set_xticklabels([f"{int((t + 12) % 24):02d}" for t in ticks])
    ax.set_xlabel("local time (h)")


# ---------------------------------------------------------------- 1. the two codes on one case
fig, (a, b, c) = plt.subplots(1, 3, figsize=(11.6, 3.5), gridspec_kw={"wspace": 0.3})
reference = kalast("ours_fine_mid38400", 0) if (RUNS / "kalast_ours_fine_mid38400.npz").exists() else kalast("ours_fine_mid9600", 0)
for name, label, colour in (("ours_lat00", "as it comes: 3 mm, x1.25", ORANGE), ("ours_lat00_m10_n20", "the paper's: 3 mm, x1.05", AQUA),
                            ("ours_lat00_m80_n100_b60", "fine: 0.4 mm, x1.01", BLUE)):
    a.plot(GRID, heat1d(name)["s"] - reference["s"], color=colour, lw=1.1, label=label)
a.axhline(0.0, color=MUTED, lw=0.6)
a.set_ylim(-3.2, 3.2)
clock_axis(a, 0.0, 24.0, 6.0)
a.set_ylabel("heat1d less kalast, surface (K)")
a.legend(fontsize=7.3, loc="lower left", handlelength=1.6, bbox_to_anchor=(0.0, 0.02), title="heat1d's layers: top, growth", title_fontsize=7.3, alignment="left")
a.grid(axis="y")

ratio = lambda n: 1.0 + 1.0 / n
for m, marker, face in ((10, "o", "none"), (40, "o", ORANGE)):
    points = []
    for n in (4, 5, 10, 20, 50, 100):
        for name in (f"ours_lat00_m{m}_n{n}_b60", f"ours_lat00_m{m}_n{n}", "ours_lat00" if (m, n) == (10, 4) else None, "ours_lat00_m40" if (m, n) == (40, 4) else None):
            if name and (RUNS / f"heat1d_{name}.npz").exists():
                points.append((ratio(n), heat1d(name)["s"][4800]))
                break
    points = numpy.array(points)
    b.plot(points[:, 0], points[:, 1], marker=marker, mfc=face, mec=ORANGE, color=ORANGE, lw=1.0, ms=5, label=f"heat1d, top {30.2 / m:.2g} mm")
b.plot([1.01], [heat1d("ours_lat00_m80_n100_b60")["s"][4800]], marker="D", mfc=ORANGE, mec=ORANGE, ms=4.5, ls="none", label="heat1d, top 0.38 mm")
k = numpy.array([(1.2, kalast("ours_top05", 0)["s"][4800]), (1.1, kalast("ours_fine", 0)["s"][4800]), (1.05, kalast("ours_top025_r105", 0)["s"][4800])])
b.plot(k[:, 0], k[:, 1], marker="s", mfc=BLUE, mec=BLUE, color=BLUE, lw=1.0, ms=4.5, label="kalast, top 0.5 to 0.25 mm")
b.set_xlim(1.262, 1.0)
b.set_xlabel("each layer's thickness over the one above")
b.set_ylabel("surface temperature at midnight (K)")
b.legend(fontsize=7.3, loc="upper left")
b.set_ylim(97.0, 102.6)
b.grid(axis="y")

for label, r, colour, style, width in (("kalast", kalast("ours_fine", 0), BLUE, "-", 2.4), ("heat1d, fine", heat1d("ours_lat00_m80_n100_b60"), AQUA, (0, (3, 2)), 1.1),
                                       ("heat1d as it comes", heat1d("ours_lat00"), ORANGE, "-", 1.2), ("the same, stepped 30 years", heat1d("ours_lat00_stepped"), ORANGE, (0, (1, 1.5)), 1.3)):
    c.plot(r["mean"], r["z"], color=colour, ls=style, lw=width, label=label)
c.set_ylim(1.5, 0.0)
c.set_xlim(205.0, 262.0)
c.set_xlabel("temperature, mean over a lunar day (K)")
c.set_ylabel("depth (m)")
c.legend(fontsize=7.3, loc="lower left")
c.grid(axis="x")
for ax, tag in ((a, "a"), (b, "b"), (c, "c")):
    ax.text(0.0, 1.03, tag, transform=ax.transAxes, fontweight="bold", color=INK)
fig.savefig(HERE / "moon_heat1d.png")
plt.close(fig)

# ---------------------------------------------------------------- 2. the night against Diviner
gcp = numpy.load(RUNS / "diviner_gcp.npz") if (RUNS / "diviner_gcp.npz").exists() else None
fig, (a, b) = plt.subplots(1, 2, figsize=(10.4, 3.9), gridspec_kw={"wspace": 0.24})
for lat, colour in ((0, BLUE), (30, ORANGE), (60, AQUA)):
    r, r7 = kalast("ours_fine", lat), kalast("H007", lat)
    night = (GRID >= 6.0) & (GRID <= 18.0)
    a.plot(GRID[night], r["s"][night], color=colour, lw=1.2)
    a.plot(GRID[night], r7["s"][night], color=colour, lw=0.9, ls=(0, (4, 2)))
    d = numpy.loadtxt(H1D_DATA / f"diviner_regtemp_lat{lat:02d}.csv", delimiter=",", skiprows=1)
    a.plot(d[:, 0], d[:, 1], "o", mfc=colour, mec="white", mew=0.6, ms=5.5, zorder=5)
    b.plot(d[:, 0], numpy.interp(d[:, 0], GRID, r["s"]) - d[:, 1], "o-", mfc=colour, mec="white", mew=0.6, ms=5.5, color=colour, lw=1.0, zorder=5)
    b.plot(d[:, 0], numpy.interp(d[:, 0], GRID, r7["s"]) - d[:, 1], "o", mfc="none", mec=colour, ms=5.0, ls=(0, (4, 2)), color=colour, lw=0.9, zorder=5)
    if gcp is not None and f"lt_{lat}" in gcp.files:
        lt = (gcp[f"lt_{lat}"] - 12.0) % 24.0
        v, lo, hi = gcp[f"tbol_{lat}"][0], gcp[f"tbol_{lat}"][2], gcp[f"tbol_{lat}"][3]
        keep = (lt > 6.4) & (lt < 17.6) & numpy.isfinite(v)
        order = numpy.argsort(lt[keep])
        a.fill_between(lt[keep][order], lo[keep][order], hi[keep][order], color=colour, alpha=0.12, lw=0)
        a.plot(lt[keep][order], v[keep][order], color=colour, lw=0.7, ls=":")
    a.text(18.2, r["s"][int(17.9 / 24 * 9600)] - 0.4, f"{lat}°", color=colour, va="center", fontsize=8.5, fontweight="bold")
a.set_ylim(78.0, 126.0)
clock_axis(a, 6.0, 18.0, 2.0)
a.set_xlim(6.0, 18.9)
a.set_ylabel("surface temperature at night (K)")
handles = [plt.Line2D([], [], color=INK, lw=1.2, label="kalast, table A1 of Hayne et al. (H = 0.06 m)"), plt.Line2D([], [], color=INK, lw=0.9, ls=(0, (4, 2)), label="kalast, H = 0.07 m"),
           plt.Line2D([], [], marker="o", mfc=INK, mec="white", ms=5.5, ls="none", label="Diviner, regolith (Hayne et al. 2017, fig. A2)"),
           plt.Line2D([], [], color=INK, lw=0.7, ls=":", label="Diviner, bolometric (Williams et al. 2017), median\nover longitude and its 16th to 84th percentiles")]
a.legend(handles=handles, fontsize=7.3, loc="upper right", handlelength=2.2)
b.axhline(0.0, color=MUTED, lw=0.6)
b.set_ylim(-1.6, 1.6)
clock_axis(b, 8.0, 17.0, 1.0)
b.set_ylabel("kalast less Diviner's regolith temperature (K)")
b.legend(handles=[plt.Line2D([], [], marker="o", mfc=INK, mec="white", ms=5.5, color=INK, lw=1.0, label="H = 0.06 m"),
                  plt.Line2D([], [], marker="o", mfc="none", mec=INK, ms=5.0, color=INK, lw=0.9, ls=(0, (4, 2)), label="H = 0.07 m")], fontsize=7.3, loc="upper center", ncol=2)
b.grid(axis="y")
for ax, tag in ((a, "a"), (b, "b")):
    ax.text(0.0, 1.03, tag, transform=ax.transAxes, fontweight="bold", color=INK)
fig.savefig(HERE / "moon_diviner.png")
plt.close(fig)

# ---------------------------------------------------------------- 3. the Apollo sites
fig, axes = plt.subplots(1, 2, figsize=(8.6, 3.9), sharey=True, gridspec_kw={"wspace": 0.08})
for ax, lat, site, points in ((axes[0], 20, "Apollo 17, 20° N", ((0.0, 216.0), (1.30, 256.0))), (axes[1], 26, "Apollo 15, 26° N", ((0.0, 211.0), (0.83, 252.0)))):
    for name, label, colour, style in (("ours", "table A1: albedo 0.12", BLUE, "-"), ("apollo_A007", "mare albedo, 0.07", ORANGE, "-"),
                                       ("apollo_A007_scaled", "0.07, its growth with\nincidence scaled with it", ORANGE, (0, (4, 2))),
                                       ("apollo_A006_scaled_north", "heat1d's check: 0.06,\nscaled, Sun 1.54° north", AQUA, (0, (1, 1.5)))):
        r = kalast(name, lat)
        ax.plot(r["mean"], r["z"], color=colour, ls=style, lw=1.25, label=label)
    ax.errorbar([p[1] for p in points], [p[0] for p in points], xerr=5.0, fmt="s", color=INK, ms=4.5, mfc=INK, capsize=2.5, lw=0.9, zorder=6, label="measured (Keihm &\nLangseth 1973), ± 5 K")
    ax.set_ylim(1.5, -0.06)
    ax.set_xlim(200.0, 266.0)
    ax.set_xlabel("temperature, mean over a lunar day (K)")
    ax.text(0.03, 0.04, site, transform=ax.transAxes, color=INK, fontweight="bold")
    ax.grid(axis="x")
axes[0].set_ylabel("depth (m)")
axes[1].legend(fontsize=7.3, loc="center left", bbox_to_anchor=(0.0, 0.5), handlelength=2.4)
fig.savefig(HERE / "moon_apollo.png")
plt.close(fig)
print("wrote moon_heat1d.png, moon_diviner.png, moon_apollo.png")
