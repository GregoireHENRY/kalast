"""`kalast._rs.tpm.exchange` in the page: view factors between facets, kept as
sparse rows by the engine, and what every facet absorbs from the others
(`src/tpm/exchange.rs`)."""

import numpy

from kalast._rs._page import _f32, _fn, _Kept, _per_facet, _strict


def _whole(v, name):
    """Whole numbers, zero or more: numpy's index arrays, or a list of them."""
    a = numpy.asarray(v)
    if a.ndim != 1 or (a.size and (a.dtype.kind not in "iu" or a.min() < 0)):
        raise TypeError(f"{name} must be whole numbers, zero or more")
    return a.astype(numpy.float64)


def _corners(triangles):
    t = _strict(triangles, numpy.float32, 3, "triangles")
    if t.shape[1:] != (3, 3):
        raise ValueError(f"triangles are an (n, 3, 3) array of vertices, got {tuple(t.shape)}")
    return _f32(t)


class ViewFactors(_Kept):
    """View factors between facets, the rows the facets that receive."""

    _kind = "ViewFactors"
    __slots__ = ()

    def __init__(self, *args, **kwargs):
        raise TypeError("cannot create 'kalast._rs.tpm.exchange.ViewFactors' instances")

    @classmethod
    def _own(cls, i):
        self = object.__new__(cls)
        object.__setattr__(self, "_i", int(i))
        return self

    @staticmethod
    def from_csr(data, indices, indptr, columns):
        """From compressed sparse rows, as `scipy.sparse.csr_matrix` keeps them."""
        return ViewFactors._own(_fn("ViewFactors.from_csr", _f32(_per_facet(data, "data")), _whole(indices, "indices"),
                                    _whole(indptr, "indptr"), int(columns)))

    @staticmethod
    def from_dense(matrix, threshold=1.0e-7):
        """From a full matrix, what is above `threshold` kept."""
        m = numpy.ascontiguousarray(matrix, dtype=numpy.float32)
        if m.ndim != 2:
            raise TypeError("'ndarray' object is not an instance of 'ndarray'")
        return ViewFactors._own(_fn("ViewFactors.from_dense", _f32(m), int(m.shape[0]), int(m.shape[1]), float(threshold)))

    @staticmethod
    def _parts(parts):
        parts = list(parts)
        if not all(isinstance(p, ViewFactors) for p in parts):
            raise TypeError("argument 'parts': a list of ViewFactors")
        return numpy.array([object.__getattribute__(p, "_i") for p in parts], dtype=numpy.float64)

    @staticmethod
    def hstack(parts):
        """Side by side: the same rows, each part's columns after the ones before."""
        return ViewFactors._own(_fn("ViewFactors.hstack", ViewFactors._parts(parts)))

    @staticmethod
    def vstack(parts):
        """One under the other: the same columns, each part's rows after the ones before."""
        return ViewFactors._own(_fn("ViewFactors.vstack", ViewFactors._parts(parts)))

    def block(self, first, count):
        """The columns `first` to `first + count`, numbered from 0."""
        return ViewFactors._own(_fn("ViewFactors.block", object.__getattribute__(self, "_i"), int(first), int(count)))

    @staticmethod
    def exact(triangles):
        """Between every two of `triangles`, `(n, 3, 3)`, nothing standing between them."""
        return ViewFactors._own(_fn("ViewFactors.exact", _corners(triangles)))

    @staticmethod
    def visible(triangles, points=4, threshold=1.0e-7, probe=True):
        """Between every two of `triangles`, with what stands between them counted."""
        return ViewFactors._own(_fn("ViewFactors.visible", _corners(triangles), int(points), float(threshold), bool(probe)))

    @property
    def shape(self):
        rows, columns = self._get("shape")
        return int(rows), int(columns)

    @property
    def nnz(self) -> int:
        return int(self._get("nnz"))

    def csr(self):
        """`(data, indices, indptr)`, as `scipy.sparse.csr_matrix` takes them."""
        data, indices, indptr = _fn("ViewFactors.csr", object.__getattribute__(self, "_i"))
        return data, indices, indptr

    def row_sums(self):
        return _fn("ViewFactors.row_sums", object.__getattribute__(self, "_i"))

    def __repr__(self) -> str:
        return self._get("__repr__")

    def dot(self, x):
        return _fn("ViewFactors.dot", object.__getattribute__(self, "_i"), _per_facet(x, "x"))


def _spread(v, name):
    """One for all, or one a facet."""
    try:
        return float(v)
    except (TypeError, ValueError):
        return _per_facet(v, name)


def absorbed(factors, albedo, emissivity, incident=None, temperature=None, bounces=0, tolerance=1.0e-6, incident_albedo=None):
    """What every facet absorbs from the others (W/m2): `(scattered, thermal)`.
    `incident_albedo`: each facet's albedo for the direct sunlight, where it
    is not `albedo` (`core.albedo_at`)."""
    if not isinstance(factors, ViewFactors):
        raise TypeError(f"argument 'factors': '{type(factors).__name__}' object cannot be converted to 'ViewFactors'")
    scattered, thermal = _fn(
        "exchange.absorbed", factors, _spread(albedo, "albedo"), _spread(emissivity, "emissivity"),
        None if incident is None else _per_facet(incident, "incident"),
        None if temperature is None else _per_facet(temperature, "temperature"), int(bounces), float(tolerance),
        None if incident_albedo is None else _spread(incident_albedo, "incident_albedo"),
    )
    return scattered, thermal
