"""`kalast._rs.tpm.emit` in the page: Planck's law and what a surface sends
(`src/tpm/emit.rs`), in single precision as the engine is built."""

import numpy

from kalast._rs._page import _f32, _fn, _strict


def planck(t, w):
    return float(_fn("emit.planck", float(t), float(w)))


def planck_photon_count(t, w):
    return float(_fn("emit.planck_photon_count", float(t), float(w)))


def spectral_radiance(f, e, cose, r):
    return float(_fn("emit.spectral_radiance", float(f), float(e), float(cose), float(r)))


def steradian(a, d):
    return float(_fn("emit.steradian", float(a), float(d)))


def irradiance(f, sr):
    return float(_fn("emit.irradiance", float(f), float(sr)))


def reflectance(w, a, area, cose, d, r):
    return float(_fn("emit.reflectance", float(w), float(a), float(area), float(cose), float(d), float(r)))


def radiance(f, r, w):
    return float(_fn("emit.radiance", float(f), _f32(_strict(r, numpy.float32, 1, "r")), _f32(_strict(w, numpy.float32, 1, "w"))))


def planck_array(t, w):
    return _fn("emit.planck_array", _f32(_strict(t, numpy.float32, 1, "t")), _f32(_strict(w, numpy.float32, 1, "w")))
