"""The note's figures, from `compare.csv`, `compare_coarse.csv` and the sums kept in the scratch folder.

    .venv/bin/python figures.py
"""

import csv
import os

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
from matplotlib.colors import LinearSegmentedColormap

import compare
import ryugu
import tpm

HERE = os.path.dirname(os.path.abspath(__file__))
BLUE, ORANGE, AQUA = "#2a78d6", "#eb6834", "#1baf7a"
INK, SOFT, GRID = "#1a1a1a", "#5b6470", "#e3e6ea"
HEAT = LinearSegmentedColormap.from_list("heat", ["#fdf1e7", "#f4a276", ORANGE, "#8a3212", "#3d1505"])
DIFF = LinearSegmentedColormap.from_list("diff", ["#123e78", BLUE, "#dcdfe3", ORANGE, "#7a2b0c"])
SLOPES = LinearSegmentedColormap.from_list("slopes", ["#bcd6f5", BLUE, "#0f305e"])
WARM = LinearSegmentedColormap.from_list("warm", ["#f8c9ae", ORANGE, "#5c200a"])

plt.rcParams.update({"font.size": 9, "axes.edgecolor": SOFT, "axes.labelcolor": INK, "xtick.color": SOFT, "ytick.color": SOFT,
                     "axes.spines.top": False, "axes.spines.right": False, "axes.grid": True, "grid.color": GRID, "grid.linewidth": 0.6,
                     "legend.frameon": False, "figure.dpi": 150, "savefig.bbox": "tight"})

#: The cases shown beside TIR in the curves and the images: (file's name in the scratch folder, label).
SMOOTH = ("ti200_s0", "kalast: 200, smooth", "kalast: 200, smooth")
ROUGH = ("ti400_s30", "kalast: 400, Kuehrt's ratio at 30 deg", "400, Kuehrt's ratio, 30 deg")
CRATERS = ("coarse_craters180_0.917_ti500", "kalast: 500, craters with columns at 47 deg", "500, craters' columns, 47 deg")


def rows(name):
    """A table's lines, a case once (a case run twice keeps its last line)."""
    path = f"{HERE}/{name}"
    if not os.path.exists(path):
        return []
    once = {}
    for r in csv.DictReader(open(path)):
        once[(r.get("model", ""), r["thermal_inertia"], r.get("opening_deg", ""), r["craters_share"])] = r
    return list(once.values())


def misfit():
    """The grid of models against TIR: Kuehrt's ratio on the whole shape (top), the craters' columns on the
    coarse one (bottom)."""
    panels = (("rms_window_K", "rms of kalast less TIR, pixel by pixel (K)"), ("curves_rms_K", "rms between the mean curves by latitude (K)"),
              ("bias_window_K", "mean of kalast less TIR (K)"))
    fig, ax = plt.subplots(2, 3, figsize=(11.0, 6.6), sharex=True, sharey="col")
    for row, (r, ramp, what) in enumerate(((rows("compare.csv"), SLOPES, "Kuehrt's ratio, the whole shape"),
                                           ([x for x in rows("compare_coarse.csv") if x["model"] in ("smooth", "craters")], WARM, "craters with columns, the coarse shape"))):
        slopes = sorted({int(round(float(x["rms_slope_deg"]))) for x in r})
        for a, (key, title) in zip(ax[row], panels):
            a.axvspan(180, 270, color="#eef0f2", lw=0)
            for i, sl in enumerate(slopes):
                pts = sorted((float(x["thermal_inertia"]), float(x[key])) for x in r if int(round(float(x["rms_slope_deg"]))) == sl)
                g, y = np.array(pts).T
                c = ramp(i / max(len(slopes) - 1, 1))
                a.plot(g, y, color=c, lw=2, marker="o", ms=4, mec="white", mew=0.8, label="smooth" if sl == 0 else f"{sl} deg")
                a.annotate("smooth" if sl == 0 else f"{sl}", (g[-1], y[-1]), xytext=(5, 0), textcoords="offset points", color=INK, fontsize=8, va="center")
            a.set_xscale("log")
            a.set_xticks([50, 100, 200, 400, 800])
            a.set_xticklabels(["50", "100", "200", "400", "800"])
            a.set_xlim(45, 2100)
            if row == 0:
                a.set_title(title, color=INK, fontsize=9, loc="left")
            else:
                a.set_xlabel("thermal inertia (J m$^{-2}$ K$^{-1}$ s$^{-1/2}$)")
        ax[row, 2].axhline(0, color=SOFT, lw=0.8)
        ax[row, 0].set_ylabel(what)
    ax[0, 0].set_ylim(0, 45)
    ax[0, 1].set_ylim(0, 45)
    ax[1, 0].text(225, 0.8, "Shimaki et al.\n225 $\\pm$ 45", color=SOFT, fontsize=7, ha="center", va="bottom")
    ax[1, 2].text(0.03, 0.05, "each line a roughness, named at its end\nby its rms slope (deg)", transform=ax[1, 2].transAxes, color=SOFT, fontsize=7.5)
    fig.savefig(f"{HERE}/ryugu_misfit.png")
    plt.close(fig)


def curves():
    cases = [SMOOTH, ROUGH, CRATERS]
    colors = [BLUE, ORANGE, AQUA]
    bands = [(6, "30 to 50 N"), (4, "10 S to 10 N"), (2, "50 to 30 S")]
    fig, ax = plt.subplots(1, 3, figsize=(11.0, 3.5), sharey=True)
    for a, (j, name) in zip(ax, bands):
        z = np.load(f"{ryugu.SCRATCH}/compare_{cases[0][0]}.npz")
        lst = 0.5 * (z["lst_bins"][:-1] + z["lst_bins"][1:])
        ok = z["n"][:, j] > 3000
        a.plot(lst[ok], (z["tir"][:, j] / np.maximum(z["n"][:, j], 1))[ok], color=INK, lw=0, marker="o", ms=4.5, label="TIR")
        for (case, label, _), c in zip(cases, colors):
            z = np.load(f"{ryugu.SCRATCH}/compare_{case}.npz")
            okc = z["n"][:, j] > 3000
            a.plot(lst[okc], (z["model"][:, j] / np.maximum(z["n"][:, j], 1))[okc], color=c, lw=2, label=label)
        a.axvspan(compare.WINDOW[0], compare.WINDOW[1], color="#f3f4f6", lw=0, zorder=0)
        a.set_title(name, color=INK, fontsize=9, loc="left")
        a.set_xlabel("local time (h)")
        a.set_xlim(6, 20)
    ax[0].set_ylabel("brightness temperature (K)")
    handles, labels = ax[1].get_legend_handles_labels()
    fig.legend(handles, labels, fontsize=8, loc="lower center", ncol=4, bbox_to_anchor=(0.5, -0.07))
    fig.savefig(f"{HERE}/ryugu_curves.png")
    plt.close(fig)


def images(picks=(20, 62, 100)):
    """TIR beside the models, three images of the day. The craters' columns are shown where their radiances
    were kept (`<SCRATCH>/seen_<case>.npy`, a run of `coarse_runs.py`)."""
    scene = compare.Scene()
    table = ryugu.TirTable()
    kept = f"{ryugu.SCRATCH}/seen_{CRATERS[0]}.npy"
    with_craters = os.path.exists(kept)
    if with_craters:
        import coarse
        import coarse_runs
        cv, cidx = coarse.shape(coarse_runs.CELL)
        cscene = compare.Scene(cv, cidx, name="_coarse")
        band = coarse_runs.Band()
        seen = np.load(kept, mmap_mode="r")
    columns = 5 if with_craters else 4
    fig, ax = plt.subplots(len(picks), columns, figsize=(2.6 * columns, 2.6 * len(picks)))
    for r, k in enumerate(picks):
        g = scene.seq[k]
        tir = scene.tirs[k]

        def model(case):
            gamma, slope = case.split("_")
            surface = np.load(f"{ryugu.SCRATCH}/surface_{gamma}.npy", mmap_mode="r")
            l = tpm.EMISSIVITY * table.radiance(np.asarray(surface[k], dtype=np.float64))
            sl = int(slope[1:])
            if sl:
                l = l * np.load(f"{ryugu.SCRATCH}/kuehrt_{sl}.npy", mmap_mode="r")[k]
            return compare.image_of(scene.view[k], l, table)

        smooth, rough = model(SMOOTH[0]), model(ROUGH[0])
        sky = lambda im: np.where(im > ryugu.SKY + 1, im, np.nan)
        panels = [(sky(tir), HEAT, (270, 350), f"TIR, {g['utc'][11:16]} UTC"), (sky(smooth), HEAT, (270, 350), SMOOTH[2]),
                  (sky(rough), HEAT, (270, 350), ROUGH[2])]
        if with_craters:
            craters = compare.image_of(cscene.view[k], np.asarray(seen[k], dtype=np.float64), band)
            _, inner, _ = compare.pixels(cscene.view[k])
            panels += [(sky(craters), HEAT, (270, 350), CRATERS[2]), (np.where(inner, craters - tir, np.nan), DIFF, (-30, 30), "the last less TIR")]
        else:
            _, inner, _ = compare.pixels(scene.view[k])
            panels += [(np.where(inner, rough - tir, np.nan), DIFF, (-30, 30), "the last less TIR")]
        for c, (im, cmap, (lo, hi), title) in enumerate(panels):
            h = ax[r, c].imshow(im, cmap=cmap, vmin=lo, vmax=hi, interpolation="nearest")
            ax[r, c].set_xlim(35, 295)
            ax[r, c].set_ylim(232, 16)
            ax[r, c].set_xticks([])
            ax[r, c].set_yticks([])
            ax[r, c].grid(False)
            for sp in ax[r, c].spines.values():
                sp.set_visible(False)
            if r == 0 or c == 0:
                ax[r, c].set_title(title, color=INK, fontsize=8.5, loc="left")
            if r == len(picks) - 1 and c in (0, columns - 1):
                cb = fig.colorbar(h, ax=ax[:, :columns - 1] if c == 0 else ax[:, columns - 1], orientation="horizontal", fraction=0.035, pad=0.02, aspect=60 if c == 0 else 15)
                cb.set_label("brightness temperature (K)" if c == 0 else "difference (K)", color=INK, fontsize=8)
                cb.outline.set_visible(False)
    fig.savefig(f"{HERE}/ryugu_images.png", dpi=130)
    plt.close(fig)


def through_the_day():
    """Each image's mean difference and rms, through the day."""
    scene_rows = compare.registration()
    hours = np.array([(float(r["et"]) - float(scene_rows[0]["et"])) / 3600.0 for r in scene_rows])
    fig, ax = plt.subplots(1, 2, figsize=(8.6, 3.2), sharex=True)
    for (case, label, _), c in zip((SMOOTH, ROUGH), (BLUE, ORANGE)):
        z = np.load(f"{ryugu.SCRATCH}/compare_{case}.npz")["per_image"]
        ax[0].plot(hours, z[:, 1], color=c, lw=0, marker="o", ms=3, label=label)
        ax[1].plot(hours, z[:, 2], color=c, lw=0, marker="o", ms=3, label=label)
    ax[0].axhline(0, color=SOFT, lw=0.8)
    ax[0].set_title("mean of kalast less TIR, image by image (K)", color=INK, fontsize=9, loc="left")
    ax[1].set_title("rms, image by image (K)", color=INK, fontsize=9, loc="left")
    for a in ax:
        a.set_xlabel("hours from the first image (10:04 UTC)")
    ax[1].legend(fontsize=8)
    fig.savefig(f"{HERE}/ryugu_day.png")
    plt.close(fig)


if __name__ == "__main__":
    import sys
    for name in sys.argv[1:] or ("misfit", "curves", "through_the_day", "images"):
        globals()[name]()
