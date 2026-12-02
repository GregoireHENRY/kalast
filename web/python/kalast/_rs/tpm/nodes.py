"""`kalast._rs.tpm.nodes` in the page: the older solvers on node depths, which
`kalast.tpm.routine`, `explicit`, `implicit` and `nonuniform` compute with --
the engine's own (`src/tpm/nodes.rs`), in double precision as on the desktop.

Temperatures are `(facets, nodes)`, or `(nodes,)` for one column. Where the
desktop steps an array in place, the page's engine steps a copy, in its own
memory, and the result is written back into the script's array.
"""

import numpy

from kalast._rs._page import _fn, _Kept, _strict


def _floats(v):
    """Numbers as the desktop reads them here: one, or an array of any shape, flat."""
    return numpy.ascontiguousarray(v, dtype=numpy.float64).ravel()


def _maybe(v):
    return None if v is None else _floats(v)


def _grid(v):
    """`(facets, nodes)` temperatures flat, their shape, and whether they were one column's."""
    a = numpy.asarray(v, dtype=numpy.float64)
    if a.ndim == 1:
        return numpy.ascontiguousarray(a), 1, a.shape[0], True
    if a.ndim == 2:
        return numpy.ascontiguousarray(a).ravel(), a.shape[0], a.shape[1], False
    raise ValueError("temperatures are (nodes,) or (facets, nodes)")


def _back(flat, facets, nodes, single):
    flat = numpy.asarray(flat, dtype=numpy.float64)
    return flat if single else flat.reshape(facets, nodes)


def column(d, m=10.0, n=5.0, b=20.0):
    return _fn("nodes.column", float(d), float(m), float(n), float(b))


def coefficients(z, dt):
    lo, hi = _fn("nodes.coefficients", _strict(z, numpy.float64, 1, "z"), float(dt))
    return lo, hi


def uniform_coefficients(z, dt):
    return _fn("nodes.uniform_coefficients", _strict(z, numpy.float64, 1, "z"), float(dt))


def max_dt(z, diffusivity, s=0.5):
    return float(_fn("nodes.max_dt", _strict(z, numpy.float64, 1, "z"), float(diffusivity), float(s)))


def surface_newton(temperature, flux, se, conductivity, twodz, max_iter=100, threshold=0.1) -> None:
    """The radiative surface balance for every facet, in column 0 of `temperature`, `(facets, nodes)`."""
    t, _, nodes, _ = _grid(temperature)
    first = _fn("nodes.surface_newton", t, int(nodes), _floats(flux), _floats(se), _floats(conductivity), float(twodz),
                int(max_iter), float(threshold))
    temperature[:, 0] = first


def conduction_step(temperature, diffusivity, lo, hi=None) -> None:
    """One explicit step of every column's interior, `temperature` `(facets, nodes)` changed in place."""
    t, _, nodes, _ = _grid(temperature)
    out = _fn("nodes.conduction_step", t, int(nodes), _floats(diffusivity), _floats(lo), _maybe(hi))
    temperature[:] = numpy.reshape(out, numpy.shape(temperature))


def rkc_coefficients(s, damping=2.0 / 13.0):
    first, mu, nu, tilde = _fn("nodes.rkc_coefficients", int(s), float(damping))
    return float(first), mu, nu, tilde


def rkc_stability_boundary(s, damping=2.0 / 13.0, tol=1e-6):
    return float(_fn("nodes.rkc_stability_boundary", int(s), float(damping), float(tol)))


def rkc_stages_for(speedup, damping=2.0 / 13.0):
    return int(_fn("nodes.rkc_stages_for", float(speedup), float(damping)))


def transition_layers(p1, p2, h, z):
    """`p2 - (p2 - p1) exp(-z / H)`, each argument one value or one each."""
    return _fn("nodes.transition_layers", _floats(p1), _floats(p2), _floats(h), _floats(z))


def conductivity_law(k, t, r):
    """`k (1 + r T^3)`, each argument one value or one each."""
    return _fn("nodes.conductivity_law", _floats(k), _floats(t), _floats(r))


def polynomial(c, t):
    """The polynomial `c` (highest power first) at each temperature."""
    return _fn("nodes.polynomial", _strict(c, numpy.float64, 1, "c"), _strict(t, numpy.float64, 1, "t"))


def heat1d_step(t, rho, cap, a, b, dt):
    arrays = [_strict(v, numpy.float64, 1, name) for v, name in ((t, "t"), (rho, "rho"), (cap, "cap"), (a, "a"), (b, "b"))]
    return _fn("nodes.heat1d_step", *arrays, float(dt))


def newton_law_fn(t, f, e, k, t1, t2, r, dx):
    """heat1d's surface balance with `k(T)`, each argument one value or one each."""
    return _fn("nodes.newton_law_fn", *(_floats(v) for v in (t, f, e, k, t1, t2, r, dx)))


def newton_law_dfn(t, e, k, t1, t2, r, dx):
    """Its derivative in `T`, each argument one value or one each."""
    return _fn("nodes.newton_law_dfn", *(_floats(v) for v in (t, e, k, t1, t2, r, dx)))


class Explicit(_Kept):
    """Forward Euler or RKC on node depths, every facet's column at once: what `kalast.tpm.explicit.Solver` runs."""

    _kind = "Explicit"
    __slots__ = ()

    def __init__(self, z, diffusivity, dt, rkc=False, stages=None, damping=2.0 / 13.0):
        made = _fn("Explicit.new", _strict(z, numpy.float64, 1, "z"), _floats(diffusivity), float(dt), bool(rkc),
                   None if stages is None else int(stages), float(damping))
        object.__setattr__(self, "_i", int(made))

    @property
    def spectral_radius(self) -> float:
        return float(self._get("spectral_radius"))

    @property
    def max_dt_forward_euler(self) -> float:
        return float(self._get("max_dt_forward_euler"))

    @property
    def stages(self) -> int:
        return int(self._get("stages"))

    @property
    def beta(self) -> float:
        return float(self._get("beta"))

    @property
    def speedup(self) -> float:
        return float(self._get("speedup"))

    @property
    def a(self):
        """`D 2 / (h- (h- + h+))` a node between the first and the last."""
        return self._get("a")

    @property
    def c(self):
        """`D 2 / (h+ (h- + h+))` a node between the first and the last."""
        return self._get("c")

    def step(self, temperature, surface=None, flux=None, se=None, conductivity=None, threshold=0.1):
        """One step: the surface `surface` (K) given, or the radiative balance from `flux`, `se`, `conductivity`."""
        t, facets, nodes, single = _grid(temperature)
        out = _fn("Explicit.step", object.__getattribute__(self, "_i"), t, _maybe(surface), _maybe(flux), _maybe(se),
                  _maybe(conductivity), float(threshold))
        return _back(out, facets, nodes, single)


class Implicit(_Kept):
    """Backward Euler, Crank-Nicolson or BDF2 on node depths, every facet's column at once: what
    `kalast.tpm.implicit.Solver` runs."""

    _kind = "Implicit"
    __slots__ = ()

    def __init__(self, z, diffusivity, dt, scheme="backward-euler"):
        made = _fn("Implicit.new", _strict(z, numpy.float64, 1, "z"), _floats(diffusivity), float(dt), scheme)
        object.__setattr__(self, "_i", int(made))

    @property
    def theta(self) -> float:
        return float(self._get("theta"))

    @property
    def v(self):
        """The interior's response to a unit surface temperature."""
        return self._get("v")

    @property
    def a(self):
        """`D 2 / (h- (h- + h+))` every node, 0 at the first and the last."""
        return self._get("a")

    @property
    def c(self):
        """`D 2 / (h+ (h- + h+))` every node, 0 at the first and the last."""
        return self._get("c")

    @property
    def history(self):
        """The temperatures of the step before, for BDF2, `(facets, nodes)` flat, or `None`."""
        return self._get("history")

    def step(self, temperature, surface=None, flux=None, se=None, conductivity=None, threshold=0.1, max_iter=100):
        """One step: the surface `surface` (K) given, or the radiative balance from `flux`, `se`, `conductivity`."""
        t, facets, nodes, single = _grid(temperature)
        out = _fn("Implicit.step", object.__getattribute__(self, "_i"), t, _maybe(surface), _maybe(flux), _maybe(se),
                  _maybe(conductivity), float(threshold), int(max_iter))
        return _back(out, facets, nodes, single)

    def reset(self) -> None:
        _fn("Implicit.reset", object.__getattribute__(self, "_i"))

    def set_history(self, t) -> None:
        """Give the step before, for BDF2; `None` to forget it."""
        _fn("Implicit.set_history", object.__getattribute__(self, "_i"), None if t is None else _grid(t)[0])
