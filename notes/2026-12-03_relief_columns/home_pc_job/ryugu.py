"""Ryugu and Hayabusa2's TIR: the kernels, the shape, the images and the camera, for the scripts of this note.

The copy of the home PC's job (kalast's note notes/2026-12-03_ryugu_models_map/home_pc_job): the data are read
from the job's `inputs` folder and the large arrays kept in a scratch folder, both set by `configure` (run_job.py
calls it); the Mac's note of 2 December has the original with that machine's paths.
"""

import glob
import os
import pathlib

import numpy as np
import spiceypy as sp
from astropy.io import fits

INPUTS = pathlib.Path(__file__).resolve().parent / "inputs"
KERNELS = BTEMP = TABLE = SHAPE_VTK = REGISTRATION = None
#: Where the runs' large arrays go (surface temperatures of 200,000 facets at each image).
SCRATCH = None


def configure(inputs=INPUTS, scratch=None):
    """The job's inputs (`spice/`, `tir/20180801/`, the table, the shape, the registration) and its scratch folder."""
    global INPUTS, KERNELS, BTEMP, TABLE, SHAPE_VTK, REGISTRATION, SCRATCH
    INPUTS = pathlib.Path(inputs)
    KERNELS = str(INPUTS / "spice")
    BTEMP = str(INPUTS / "tir")
    TABLE = str(INPUTS / "temp_radiance_table.csv")
    SHAPE_VTK = str(INPUTS / "hyb2_tir_20180801_185808_l3.vtk")    # SHAPE_SPC_200k_v20200323 inside
    REGISTRATION = str(INPUTS / "registration.csv")
    SCRATCH = str(pathlib.Path(scratch) if scratch else INPUTS.parent / "scratch")
    os.makedirs(SCRATCH, exist_ok=True)

# The meta-kernel hyb2_v03.tm lists every year's attitude; these are the files 2018 needs, in its order.
_KERNELS = (
    "lsk/naif0012.tls",
    "pck/pck00010.tpc", "pck/hyb2_ryugu_shape_v20190328.tpc",
    "fk/hyb2_v14.tf", "fk/hyb2_hp_v01.tf", "fk/hyb2_ryugu_v01.tf",
    "ik/hyb2_tir_v03.ti",
    "sclk/hyb2_20141203-20191231_v01.tsc",
    "spk/de430.bsp", "spk/2162173_Ryugu.bsp", "spk/2162173_ryugu_20180601-20191230_0060_20181221.bsp",
    "spk/hyb2_approach_od_v20180811114238.bsp", "spk/hyb2_hpk_20180627_20190213_v01.bsp",
    "spk/lidar_derived_trj_20191114_20180630053224_20190213030000_v02.bsp",
    "ck/hyb2_hkattrpt_2018_v02.bc", "ck/hyb2_aocsc_2018_v02.bc",
)

WIDTH, HEIGHT = 328, 248
FOCAL = 42.2e-3          # m (hyb2_tir_v03.ti)
PIXEL = 37.0e-6          # m
FOVY = 2.0 * np.arctan(0.5 * HEIGHT * PIXEL / FOCAL)   # rad, the pinhole's
AU = 1.495978707e11      # m
R_SUN = 6.957e8          # m
SKY = 150.0              # K, the products' floor


def furnish():
    sp.kclear()
    for k in _KERNELS:
        sp.furnsh(os.path.join(KERNELS, *k.split("/")))


def shape():
    """`(vertices (n, 3) float64 in m, indices (m, 3) uint32)` of SHAPE_SPC_200k_v20200323, read from an L3 file."""
    with open(SHAPE_VTK) as f:
        lines = f.read().split("\n")
    i = next(k for k, l in enumerate(lines) if l.startswith("POINTS"))
    n = int(lines[i].split()[1])
    v = np.array([l.split() for l in lines[i + 1:i + 1 + n]], dtype=np.float64) * 1e3
    j = next(k for k, l in enumerate(lines) if l.startswith("POLYGONS"))
    m = int(lines[j].split()[1])
    idx = np.array([l.split()[1:4] for l in lines[j + 1:j + 1 + m]], dtype=np.uint32)
    return v, idx


def images(day="20180801"):
    """The day's L2 files, in time order."""
    return sorted(glob.glob(f"{BTEMP}/{day}/hyb2_tir_*_l2.fit"))


def read(path):
    """`(image (248, 328) K, row 0 the file's first row; UTC of the middle of the exposure)`."""
    with fits.open(path) as h:
        return np.asarray(h[0].data, dtype=np.float64), h[0].header["DATE-OBS"]


def geometry(utc):
    """Where things are at `utc`, in Ryugu's body-fixed frame (m): the Sun, the spacecraft, and TIR's axes
    (rows of `cam`: its X, Y and Z, the boresight) as the kernels have them."""
    et = sp.str2et(utc)
    sun, _ = sp.spkpos("SUN", et, "RYUGU_FIXED", "LT+S", "RYUGU")
    sc, _ = sp.spkpos("HAYABUSA2", et, "RYUGU_FIXED", "LT+S", "RYUGU")
    cam = sp.pxform("HAYABUSA2_TIR-S", "RYUGU_FIXED", et).T      # rows: TIR's X, Y, Z in the body frame
    return dict(et=et, sun=np.array(sun) * 1e3, sc=np.array(sc) * 1e3, cam=np.array(cam))


def sequence(day="20180801"):
    """The day's images as the kernels see them: for each, its file, time and `geometry`, with the sub-solar
    longitude and latitude (deg) and the Sun's distance (au)."""
    out = []
    for path in images(day):
        utc = fits.getheader(path)["DATE-OBS"]
        g = geometry(utc)
        s = g["sun"]
        g.update(file=path, utc=utc, sun_lon=np.degrees(np.arctan2(s[1], s[0])) % 360.0,
                 sun_lat=np.degrees(np.arcsin(s[2] / np.linalg.norm(s))), sun_au=np.linalg.norm(s) / AU)
        out.append(g)
    return out


class TirTable:
    """TIR's own table of band radiance against a black body's temperature (150 to 500 K, 1 K apart): what the
    products' brightness temperatures were made with. `radiance(T)` and `temperature(L)`, by straight lines."""

    def __init__(self, path=None):
        a = np.loadtxt(path or TABLE, delimiter=",")
        self.t, self.l = a[:, 0], a[:, 1]

    def radiance(self, t):
        return np.interp(t, self.t, self.l)

    def temperature(self, l):
        return np.interp(l, self.l, self.t)
