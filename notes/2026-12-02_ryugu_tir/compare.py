"""kalast's Ryugu beside TIR's, image by image: brightness temperatures, pixel by pixel.

For each image: the shape through TIR's camera at the fitted pointing (`radiance.thermal_image`, three rays a
pixel each way), each facet's radiance in TIR's band from its modelled temperature (TIR's own table, the surface's
emissivity 0.9), with Kuehrt's correction for a rough surface (`roughness.Crater`, as `radiance.observed` applies
it) where a roughness is asked, averaged over each pixel and read back as a brightness temperature through the
same table: what the L2 products hold (a black body's temperature for the radiance measured, emissivity 1).

Then the differences, over the pixels that lie wholly on Ryugu: for the whole day, by image, and by local time
and latitude. Writes `<SCRATCH>/compare_<name>.npz` for each model and a line in `compare.csv`.

    .venv/bin/python compare.py 225 [300 ...]      # thermal inertias; every roughness of ROUGH for each
"""

import csv
import os
import sys
import time

import numpy as np

import ryugu
import tpm
from register import camera
from kalast.tpm import radiance, roughness

HERE = os.path.dirname(os.path.abspath(__file__))
N = 3                               # rays a pixel, each way
#: The rough surfaces tried: hemispherical craters over a share of each facet, named by their rms slope (deg).
ROUGH = {0: None, 20: 0.166, 30: 0.374, 40: 0.664, 47: 0.917}
LST_BINS = np.arange(0.0, 24.01, 0.5)
LAT_BINS = np.arange(-90.0, 90.01, 20.0)
WINDOW = (8.6, 16.6)                # h: the part of the day Shimaki et al. (2020) fitted
MAX_LAT = 64.0


def registration():
    return list(csv.DictReader(open(f"{HERE}/registration.csv")))


def views(v32, idx, seq, reg, name=""):
    """For each image, the facet under each of the 3 by 3 rays of each pixel (-1 for the sky), kept in the
    scratch folder: the camera does not depend on the thermal model."""
    path = f"{ryugu.SCRATCH}/views{name}_{N}.npy"
    if os.path.exists(path):
        return np.load(path, mmap_mode="r")
    ones = np.ones(len(idx))
    out = np.empty((len(seq), ryugu.HEIGHT * N, ryugu.WIDTH * N), dtype=np.int32)
    for k, (g, r) in enumerate(zip(seq, reg)):
        pos, d, up = camera(g, (float(r["dx_px"]), float(r["dy_px"]), float(r["twist_deg"])))
        _, fac, _ = radiance.thermal_image(v32, idx, ones, pos, d, up, ryugu.WIDTH * N, ryugu.HEIGHT * N, fovy=ryugu.FOVY)
        out[k] = fac
    np.save(path, out)
    return out


def crater_table(slope, au):
    """Kuehrt's correction on a grid of the three angles (`Crater.table`), for hemispherical craters giving the
    rms slope `slope`, with what reads between its nodes."""
    from scipy.interpolate import RegularGridInterpolator
    # 128 nodes each way in the crater: at the 32 of the default the ratio is 0.2 % from this at the median and
    # up to 6 % where a node sits on the rim's shadow.
    crater = roughness.Crater(gamma_deg=180.0, density=ROUGH[slope], emissivity=tpm.EMISSIVITY, albedo=tpm.ALBEDO, rh=au, wavelength=10e-6, ntheta=128, nphi=128)
    inc, emi, psi = np.arange(0.0, 85.01, 2.5), np.arange(0.0, 75.01, 2.5), np.arange(0.0, 180.01, 5.0)
    return crater, RegularGridInterpolator((inc, emi, psi), np.asarray(crater.table(inc, emi, psi)), bounds_error=False, fill_value=None)


def angles(normals, centres, g):
    """Each facet's incidence, emission and the angle between the Sun's and the spacecraft's directions as the
    facet's plane sees them (deg): the spacecraft's direction from each facet, not from the body's centre."""
    s = g["sun"] / np.linalg.norm(g["sun"])
    d = g["sc"] - centres
    d /= np.linalg.norm(d, axis=1)[:, None]
    ci = normals @ s
    ce = np.einsum("ij,ij->i", normals, d)
    ps = s - ci[:, None] * normals
    pd = d - ce[:, None] * normals
    c = np.einsum("ij,ij->i", ps, pd) / np.maximum(np.linalg.norm(ps, axis=1) * np.linalg.norm(pd, axis=1), 1e-12)
    return np.degrees(np.arccos(np.clip(ci, -1, 1))), np.degrees(np.arccos(np.clip(ce, -1, 1))), np.degrees(np.arccos(np.clip(c, -1, 1)))


def corrections(normals, centres, seq, slope):
    """Kuehrt's correction for each facet at each image (images by facets, float32), read from `crater_table`;
    kept in the scratch folder. As `radiance.observed` applies it: 1 beyond 75 degrees of emission or 85 of
    incidence."""
    path = f"{ryugu.SCRATCH}/kuehrt_{slope}.npy"
    if os.path.exists(path):
        return np.load(path, mmap_mode="r")
    _, read = crater_table(slope, float(np.mean([g["sun_au"] for g in seq])))
    out = np.ones((len(seq), len(normals)), dtype=np.float32)
    for k, g in enumerate(seq):
        inc, emi, psi = angles(normals, centres, g)
        m = (inc < 85.0) & (emi < 75.0)
        out[k, m] = read(np.stack([inc[m], emi[m], psi[m]], axis=1))
    np.save(path, out)
    return out


def pixels(view):
    """Of one image's rays: which pixels lie wholly on the body and not on its edge, and the facet at each
    pixel's middle."""
    on = (view >= 0).reshape(ryugu.HEIGHT, N, ryugu.WIDTH, N)
    share = on.mean(axis=(1, 3))
    whole = share == 1.0
    inner = whole.copy()                      # one pixel in from the edge, where a shift of half a pixel counts
    inner[1:] &= whole[:-1]
    inner[:-1] &= whole[1:]
    inner[:, 1:] &= whole[:, :-1]
    inner[:, :-1] &= whole[:, 1:]
    return share, inner, view[N // 2::N, N // 2::N]


def image_of(view, facet_radiance, table):
    """The modelled image: each pixel the mean of the radiance its rays meet (none from the sky), as a
    brightness temperature, with the products' floor."""
    l = np.where(view >= 0, facet_radiance[np.maximum(view, 0)], 0.0)
    l = l.reshape(ryugu.HEIGHT, N, ryugu.WIDTH, N).mean(axis=(1, 3))
    return np.maximum(table.temperature(l), ryugu.SKY)


class Scene:
    """What every model's comparison shares: the shape, the day's images, the rays, the facets' places."""

    def __init__(self, v=None, idx=None, name=""):
        ryugu.furnish()
        if v is None:
            v, idx = ryugu.shape()
        self.v, self.idx = v, idx
        self.normals = tpm.normals_of(v, idx)
        self.centres = v[idx].mean(axis=1)
        self.lat = np.degrees(np.arcsin(self.centres[:, 2] / np.linalg.norm(self.centres, axis=1)))
        self.lon = np.degrees(np.arctan2(self.centres[:, 1], self.centres[:, 0]))
        self.seq = ryugu.sequence()
        self.view = views(v.astype(np.float32), idx, self.seq, registration(), name)
        self.tirs = [ryugu.read(g["file"])[0] for g in self.seq]

    def score(self, radiance_of, table, save=None):
        """A model against TIR over the day. `radiance_of(k)` gives each facet's radiance toward the camera at
        image `k`, as a pixel sees it, in the units of `table`. The numbers of `compare.csv`, and the sums by
        local time and latitude in `<SCRATCH>/compare_<save>.npz`."""
        nb = (len(LST_BINS) - 1, len(LAT_BINS) - 1)
        acc = dict(n=np.zeros(nb), tir=np.zeros(nb), model=np.zeros(nb), d2=np.zeros(nb))
        per_image = np.zeros((len(self.seq), 4))          # pixels, bias, rms, TIR's mean
        tot, win, low_e = np.zeros(3), np.zeros(3), np.zeros(3)
        for k, g in enumerate(self.seq):
            model = image_of(self.view[k], radiance_of(k), table)
            _, inner, mid = pixels(self.view[k])
            tir = self.tirs[k]
            ok = inner & (tir > ryugu.SKY + 1.0)
            d = (model - tir)[ok]
            f = mid[ok]
            lst = (12.0 + ((self.lon[f] - g["sun_lon"] + 180.0) % 360.0 - 180.0) / 15.0) % 24.0
            lat = self.lat[f]
            to_sc = g["sc"] - self.centres[f]
            cose = np.einsum("ij,ij->i", self.normals[f], to_sc) / np.linalg.norm(to_sc, axis=1)
            per_image[k] = (d.size, d.mean(), np.sqrt((d ** 2).mean()), tir[ok].mean())
            tot += (d.size, d.sum(), (d ** 2).sum())
            w = (lst >= WINDOW[0]) & (lst <= WINDOW[1]) & (np.abs(lat) < MAX_LAT)
            win += (w.sum(), d[w].sum(), (d[w] ** 2).sum())
            e = cose > 0.5
            low_e += (e.sum(), d[e].sum(), (d[e] ** 2).sum())
            i = np.clip(np.digitize(lst, LST_BINS) - 1, 0, nb[0] - 1)
            j = np.clip(np.digitize(lat, LAT_BINS) - 1, 0, nb[1] - 1)
            np.add.at(acc["n"], (i, j), 1.0)
            np.add.at(acc["tir"], (i, j), tir[ok])
            np.add.at(acc["model"], (i, j), model[ok])
            np.add.at(acc["d2"], (i, j), d ** 2)
        stat = lambda s: (int(s[0]), float(s[1] / s[0]), float(np.sqrt(s[2] / s[0])))
        (n_all, bias, rms), (n_win, bias_w, rms_w), (n_e, bias_e, rms_e) = stat(tot), stat(win), stat(low_e)
        # The curves by latitude band (the bands of 20 degrees between 50 S and 50 N, the window's hours): how
        # far the model's mean curve is from TIR's, which leaves out what a pixel's relief and noise add.
        with np.errstate(invalid="ignore", divide="ignore"):
            curve = (acc["model"] - acc["tir"]) / acc["n"]
        mid_lst = 0.5 * (LST_BINS[:-1] + LST_BINS[1:])
        sel = (mid_lst >= WINDOW[0]) & (mid_lst <= WINDOW[1])
        part = curve[sel][:, 2:7]
        weight = acc["n"][sel][:, 2:7]
        curve_rms = float(np.sqrt(np.nansum(weight * part ** 2) / np.nansum(weight)))
        if save:
            np.savez_compressed(f"{ryugu.SCRATCH}/compare_{save}.npz", per_image=per_image, lst_bins=LST_BINS, lat_bins=LAT_BINS, **acc)
        return dict(pixels=n_all, bias_K=round(bias, 3), rms_K=round(rms, 3), pixels_window=n_win, bias_window_K=round(bias_w, 3),
                    rms_window_K=round(rms_w, 3), curves_rms_K=round(curve_rms, 3), pixels_e60=n_e, bias_e60_K=round(bias_e, 3), rms_e60_K=round(rms_e, 3),
                    image_bias_min_K=round(float(per_image[:, 1].min()), 2), image_bias_max_K=round(float(per_image[:, 1].max()), 2))


def record(row, name="compare.csv"):
    path = f"{HERE}/{name}"
    new = not os.path.exists(path)
    with open(path, "a", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(row))
        if new:
            w.writeheader()
        w.writerow(row)


def main(gammas, slopes=tuple(ROUGH)):
    scene = Scene()
    table = ryugu.TirTable()
    for gamma in gammas:
        surface = np.load(f"{ryugu.SCRATCH}/surface_ti{int(gamma)}.npy", mmap_mode="r")
        for slope in slopes:
            corr = None if ROUGH[slope] is None else corrections(scene.normals, scene.centres, scene.seq, slope)
            t0 = time.time()

            def radiance_of(k):
                l = tpm.EMISSIVITY * table.radiance(np.asarray(surface[k], dtype=np.float64))
                return l if corr is None else l * corr[k]

            row = dict(thermal_inertia=gamma, rms_slope_deg=slope, craters_share=ROUGH[slope] or 0.0)
            row.update(scene.score(radiance_of, table, save=f"ti{int(gamma)}_s{slope}"))
            print(row, f"({time.time() - t0:.0f} s)", flush=True)
            record(row)


if __name__ == "__main__":
    main([float(a) for a in sys.argv[1:]] or [225.0])
