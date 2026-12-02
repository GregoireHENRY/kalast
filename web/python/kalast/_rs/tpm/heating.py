"""`kalast._rs.tpm.heating` in the page: what `kalast.tpm.heating` computes
with, in double precision on the engine's view factors (`src/tpm/heating.rs`)."""

import numpy

from kalast._rs._page import _fn, _Kept, _strict
from kalast._rs.tpm.exchange import ViewFactors
from kalast._rs.tpm.nodes import _floats, _maybe


def _rows(factors):
    if not isinstance(factors, ViewFactors):
        raise TypeError(f"argument 'factors': '{type(factors).__name__}' object cannot be converted to 'ViewFactors'")
    return factors


def dot(factors, x):
    return _fn("heating.dot", _rows(factors), _floats(x))


def radiosity(factors, source, reflectivity, bounces):
    return _fn("heating.radiosity", _rows(factors), _floats(source), _floats(reflectivity), int(bounces))


def absorbed_rows(factors, emitted, reflected, emissivity, albedo, bounces=1, own=None):
    own = None if own is None else [int(own[0]), int(own[1])]
    return _fn("heating.absorbed_rows", _rows(factors), _maybe(emitted), _maybe(reflected), _floats(emissivity),
               _floats(albedo), int(bounces), own)


def emitted(temperature, emissivity):
    return _fn("heating.emitted", _floats(temperature), _floats(emissivity))


def delta_t_estimate(flux, temperature, emissivity):
    return _fn("heating.delta_t_estimate", _floats(flux), _floats(temperature), _floats(emissivity))


def synodic_period(a, b):
    return float(_fn("heating.synodic_period", float(a), float(b)))


def _points(a, name):
    a = _strict(a, numpy.float64, 2, name.split()[-1])
    if a.shape[1] != 3:
        raise ValueError(f"{name} are (n, 3), got {tuple(a.shape)}")
    return a


class FacetMap(_Kept):
    """A body's facets paired with the nearest of a proxy's, by their points."""

    _kind = "FacetMap"
    __slots__ = ()

    def __init__(self, positions, proxy_positions):
        made = _fn("FacetMap.new", _points(positions, "positions"), _points(proxy_positions, "proxy positions"))
        object.__setattr__(self, "_i", int(made))

    @property
    def index(self):
        return self._get("index")

    @property
    def n_proxy(self) -> int:
        return int(self._get("n_proxy"))

    def aggregate(self, values, areas):
        return _fn("FacetMap.aggregate", object.__getattribute__(self, "_i"), _floats(values), _floats(areas))

    def counts(self):
        return _fn("FacetMap.counts", object.__getattribute__(self, "_i"))
