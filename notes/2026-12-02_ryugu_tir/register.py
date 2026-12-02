"""Where TIR really pointed: each image's silhouette of Ryugu against the shape's, as the kernels place it.

The kernels' attitude and trajectory leave the shape a few pixels from the image. For each image a small turn of
the camera across its boresight is found that lays the shape's silhouette on TIR's (pixels over `THRESHOLD` K),
from the two masks' cross-correlation. Only the silhouette is used, never the
temperatures inside it. Writes `registration.csv`.

    .venv/bin/python register.py [day]
"""

import csv
import sys

import numpy as np
from scipy.spatial.transform import Rotation

import ryugu
from kalast.tpm import radiance

THRESHOLD = 175.0     # K: over the products' floor of 150 K, under the coldest ground in view
IFOV = ryugu.PIXEL / ryugu.FOCAL


def camera(g, turn=(0.0, 0.0, 0.0)):
    """`(pos, dir, up)` for `radiance.thermal_image` from the kernels' geometry `g`, the camera turned by `turn`:
    `(right, down, twist)`, the first two in pixels (the scene moves that way in the image), the third in degrees
    about the boresight. TIR's +X is the image's right and its +Y the image's bottom."""
    dx, dy, twist = turn
    w = np.array([dy * IFOV, -dx * IFOV, np.radians(twist)])      # about X, about Y, about Z (camera axes)
    cam = Rotation.from_rotvec(w).as_matrix().T @ g["cam"]
    return g["sc"], cam[2], -cam[1]


def mask_of(v32, idx, ones, g, turn, n=1):
    pos, d, up = camera(g, turn)
    _, fac, _ = radiance.thermal_image(v32, idx, ones, pos, d, up, ryugu.WIDTH * n, ryugu.HEIGHT * n, fovy=ryugu.FOVY)
    m = np.asarray(fac) >= 0
    if n == 1:
        return m.astype(np.float64)
    return m.reshape(ryugu.HEIGHT, n, ryugu.WIDTH, n).mean(axis=(1, 3))


def overlap(a, b):
    """Intersection over union of two masks, the first one a share of each pixel."""
    return np.minimum(a, b).sum() / np.maximum(a, b).sum()


def fit(v32, idx, ones, g, tir):
    """The shift that lays the shape's silhouette on TIR's, from the two masks' cross-correlation, read between
    pixels by a parabola through its top. The turn about the boresight is left as the kernels have it: the
    silhouette of a body this round does not say it (tried on twelve images: 0.0 to 0.5 degree, the overlap the
    same to the third digit)."""
    m0 = mask_of(v32, idx, ones, g, (0, 0, 0), 2)
    f = np.fft.irfft2(np.fft.rfft2(tir) * np.conj(np.fft.rfft2(m0)), s=tir.shape)
    iy, ix = np.unravel_index(np.argmax(f), f.shape)

    def top(c, i, n):
        a, b, d = c[(i - 1) % n], c[i], c[(i + 1) % n]
        return 0.5 * (a - d) / (a - 2.0 * b + d)

    fy = iy + top(f[:, ix], iy, f.shape[0])
    fx = ix + top(f[iy, :], ix, f.shape[1])
    dy = fy if fy < tir.shape[0] / 2 else fy - tir.shape[0]
    dx = fx if fx < tir.shape[1] / 2 else fx - tir.shape[1]
    turn = (round(float(dx), 2), round(float(dy), 2), 0.0)
    return overlap(m0, tir), (overlap(mask_of(v32, idx, ones, g, turn, 2), tir), *turn)


def main(day="20180801"):
    ryugu.furnish()
    v, idx = ryugu.shape()
    v32 = v.astype(np.float32)
    ones = np.ones(len(idx))
    rows = []
    for k, path in enumerate(ryugu.images(day)):
        img, utc = ryugu.read(path)
        g = ryugu.geometry(utc)
        tir = (img > THRESHOLD).astype(np.float64)
        before, (after, dx, dy, twist) = fit(v32, idx, ones, g, tir)
        model = mask_of(v32, idx, ones, g, (dx, dy, twist), 2)
        s, c = g["sun"], g["sc"]
        lon = lambda x: np.degrees(np.arctan2(x[1], x[0])) % 360
        lat = lambda x: np.degrees(np.arcsin(x[2] / np.linalg.norm(x)))
        rows.append(dict(index=k, file=path.split("/")[-1], utc=utc, et=f"{g['et']:.3f}", dx_px=dx, dy_px=dy, twist_deg=round(twist, 3),
                         overlap_before=round(before, 4), overlap_after=round(after, 4), model_px=round(model.sum(), 1), tir_px=int(tir.sum()),
                         range_km=round(np.linalg.norm(c) / 1e3, 4), sun_au=round(np.linalg.norm(s) / ryugu.AU, 5),
                         subsolar_lon=round(lon(s), 4), subsolar_lat=round(lat(s), 4), subsc_lon=round(lon(c), 4), subsc_lat=round(lat(c), 4),
                         phase_deg=round(np.degrees(np.arccos(np.dot(s, c) / np.linalg.norm(s) / np.linalg.norm(c))), 3)))
        print(k, utc[11:19], f"shift ({dx:+.2f}, {dy:+.2f}) px, twist {twist:+.2f} deg, overlap {before:.3f} -> {after:.3f}, area model {model.sum():.0f} TIR {tir.sum():.0f}", flush=True)
    name = "registration.csv" if day == "20180801" else f"registration_{day}.csv"
    with open(name, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)


if __name__ == "__main__":
    main(*sys.argv[1:])
