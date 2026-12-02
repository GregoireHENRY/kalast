"""Is the camera's scale right, and its turn about the boresight? The relief's own marks in the thermal images
(boulders, the ridge's sides) say it: for a few images, the modelled image is stretched and turned about the
body's middle by small amounts and laid on TIR's, both with their slow part taken off, and the best match kept.
Prints the stretch and the turn that match best. The silhouette alone could not say them.

    .venv/bin/python pointing_check.py
"""

import numpy as np
from scipy import ndimage

import compare
import ryugu
import tpm


def high(im, mask, sigma=4.0):
    """An image less its slow part, inside a mask."""
    w = ndimage.gaussian_filter(mask.astype(float), sigma)
    s = ndimage.gaussian_filter(np.where(mask, im, 0.0), sigma) / np.maximum(w, 1e-6)
    return np.where(mask, im - s, 0.0)


def main(case="ti400", slope=30, picks=(10, 30, 50, 70, 90, 110)):
    scene = compare.Scene()
    table = ryugu.TirTable()
    surface = np.load(f"{ryugu.SCRATCH}/surface_{case}.npy", mmap_mode="r")
    corr = np.load(f"{ryugu.SCRATCH}/kuehrt_{slope}.npy", mmap_mode="r")
    for k in picks:
        model = compare.image_of(scene.view[k], tpm.EMISSIVITY * table.radiance(np.asarray(surface[k], dtype=np.float64)) * corr[k], table)
        share, inner, _ = compare.pixels(scene.view[k])
        mask = ndimage.binary_erosion(inner, iterations=6)
        ys, xs = np.nonzero(share > 0.5)
        c = np.array([ys.mean(), xs.mean()])
        a = high(scene.tirs[k], mask)
        best = (-1.0, 1.0, 0.0)
        table_ = {}
        for s in np.arange(0.97, 1.0301, 0.005):
            for th in np.arange(-1.0, 1.01, 0.25):
                r = np.radians(th)
                m = np.array([[np.cos(r), -np.sin(r)], [np.sin(r), np.cos(r)]]) / s       # output -> input coordinates
                moved = ndimage.affine_transform(model, m, offset=c - m @ c, order=1, mode="nearest")
                b = high(moved, mask)
                cc = float((a * b)[mask].sum() / np.sqrt((a[mask] ** 2).sum() * (b[mask] ** 2).sum()))
                table_[(round(s, 3), round(th, 2))] = cc
                if cc > best[0]:
                    best = (cc, s, th)
        print(f"image {k}: as the kernels and the silhouette have it, correlation {table_[(1.0, 0.0)]:.3f}; best {best[0]:.3f} at stretch {best[1]:.3f}, turn {best[2]:+.2f} deg", flush=True)


if __name__ == "__main__":
    main()
