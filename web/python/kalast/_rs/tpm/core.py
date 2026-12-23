"""`kalast._rs.tpm.core` in the page: the thermophysical model's steps, the
engine's own, on the arrays the script holds -- `t` stepped in place, as on
the desktop: `python.js` hands the engine numpy's own memory."""

import numpy
from pyodide.ffi import to_js

from kalast._rs._page import (
    _DESKTOP, Properties, _b, _call, _dec, _drop, _f32, _fn, _g, _Kept, _Obj, _per_facet, _shaped, _temperatures, _token,
)

def stability(d, dt, dx2):
    return float(_fn("stability", d, dt, dx2))


def stability_maxdt(d, dx2, s=0.5):
    return float(_fn("stability_maxdt", d, dx2, s))


def radiation_sun_reflected(viewf, a, cosi, dau):
    return float(_fn("radiation_sun_reflected", viewf, a, cosi, dau))


def radiation_sun_reflected_reuse(viewf, f, a):
    return float(_fn("radiation_sun_reflected_reuse", viewf, f, a))


def newton_method_fn(t, f, set3, k, subt1, subt2, twodx):
    return float(_fn("newton_method_fn", t, f, set3, k, subt1, subt2, twodx))


def newton_method_dfn(set3, k, twodx):
    return float(_fn("newton_method_dfn", set3, k, twodx))


def newton_method(t, f, se, k, subt1, subt2, twodx):
    return float(_fn("newton_method", t, f, se, k, subt1, subt2, twodx))


def conduction_1d(t, d, dtpdx2):
    return _fn("conduction_1d", t, d, dtpdx2)


def conduction_1d_nonuniform(t, d, coef_lo, coef_hi):
    return _fn("conduction_1d_nonuniform", t, d, coef_lo, coef_hi)


def conduction(t, f, k, dx):
    return float(_fn("conduction", t, f, k, dx))


def radiation_sun(dau, cosi, a):
    return float(_fn("radiation_sun", dau, cosi, a))


def radiation_emitted(viewf, t, e):
    return float(_fn("radiation_emitted", viewf, t, e))


def _node_kept(v, layers: int, facets: int, name: str):
    """`v` one a layer and a facet, as two axes that broadcast to (layers,
    facets) as numpy broadcasts -- a number (1, 1), one a facet (1, facets),
    one a layer (layers, 1) -- kept at that shape, as the desktop keeps it."""
    v = numpy.asarray(v, dtype=numpy.float32)
    shape = {0: (1, 1), 1: (1,) + v.shape}.get(v.ndim, v.shape)
    rows, cols = shape if len(shape) == 2 else (0, 0)
    if not ((rows == layers or rows == 1) and (cols == facets or cols == 1)):
        hint = " -- one value a layer is (layers, 1): values[:, None]" if v.shape == (layers,) else ""
        raise ValueError(f"{name} of shape {list(v.shape)} does not broadcast to ({layers}, {facets}), layers by facets{hint}")
    return numpy.ascontiguousarray(v.reshape(rows, cols))


def _node(v, layers: int, facets: int, name: str):
    """`v` broadcast to (layers, facets) whole."""
    return numpy.ascontiguousarray(numpy.broadcast_to(_node_kept(v, layers, facets, name), (layers, facets)), dtype=numpy.float32)


def _facet(v, facets: int, name: str):
    """A property one a facet: `(facets,)`, or one value for all, kept as one."""
    v = numpy.asarray(v, dtype=numpy.float32)
    if v.ndim == 0 or v.shape == (1,):
        return v.reshape(1)
    if v.ndim == 1 and v.size == facets:
        return numpy.ascontiguousarray(v)
    raise ValueError(f"{name} is one value a facet, {facets} of them, or one for all: not {list(v.shape)}")


def columns(layers: int, facets: int, t):
    """The temperatures of `layers` layers under each of `facets` facets
    (K), `t` broadcast to them: a number, one a facet, or (layers, 1)."""
    return _node(t, layers, facets, "t")


class Ground(_Obj):
    """A body's thermal properties facet by facet and layer by layer: each
    an array, changed in place where the ground differs; and the laws its
    material follows with temperature and with the Sun's height
    (`radiative_conductivity`, `heat_capacity_polynomial`,
    `albedo_incidence`). The engine keeps it, until this handle is dropped."""

    _kind = "Ground"

    def __init__(self, prop=None, layers=None, facets=None, *, _i=None):
        if _i is None:
            made = _call(_b.py_fn, "ground_new", to_js([_body(prop), int(layers), int(facets)]))
            _i = int(made.i)
        object.__setattr__(self, "_i", _i)

    def __del__(self):
        _drop(self)

    @staticmethod
    def graded(prop, facets, dz, depth, ratio=1.2, conductivity=None, density=None):
        """Layers thin at the surface and thicker with depth, `ratio` each;
        `conductivity` and `density` one a layer for a material that changes
        with depth, at `graded_depths`."""
        if not isinstance(prop, Properties):
            raise TypeError(f"argument 'prop': '{type(prop).__name__}' object cannot be converted to 'Properties'")
        k = None if conductivity is None else _per_facet(conductivity, "conductivity")
        rho = None if density is None else _per_facet(density, "density")
        return _fn("ground_graded_with", prop._numbers(), int(facets), float(dz), float(depth), float(ratio), k, rho)

    @staticmethod
    def graded_depths(dz, depth, ratio=1.2):
        """The depths (m) of a graded column's layers, top down, the surface at 0."""
        return _fn("ground_graded_depths", float(dz), float(depth), float(ratio))

    def _law(self, name):
        return _dec(_call(_b.py_get, "Ground", object.__getattribute__(self, "_i"), name))

    # Its numbers and arrays by name, as the class says them (`dir`, the python tab's completion): each is the
    # engine's, an array written back when changed in place.
    layers = property(lambda self: int(_Obj.__getattr__(self, "layers")), doc="The temperatures' layers.")
    facets = property(lambda self: int(_Obj.__getattr__(self, "facets")))
    albedo = property(lambda self: _Obj.__getattr__(self, "albedo"), doc="One a facet: its share of sunlight reflected.")
    emissivity = property(lambda self: _Obj.__getattr__(self, "emissivity"), doc="One a facet: bolometric.")
    conductivity = property(lambda self: _Obj.__getattr__(self, "conductivity"), doc="One a layer and a facet, W/m/K.")
    density = property(lambda self: _Obj.__getattr__(self, "density"), doc="One a layer and a facet, kg/m3.")
    heat_capacity = property(lambda self: _Obj.__getattr__(self, "heat_capacity"), doc="One a layer and a facet, J/kg/K.")

    @property
    def radiative_conductivity(self) -> float:
        """`chi` in `k(T) = k_c (1 + chi (T / 350)**3)`; 0 for a conductivity that does not change."""
        return float(self._law("radiative_conductivity"))

    @property
    def heat_capacity_polynomial(self):
        """`c(T) = a[0] + a[1] T + ... + a[4] T**4`, in place of `heat_capacity`; `None` for none."""
        v = self._law("heat_capacity_polynomial")
        return None if v is None else [float(x) for x in v]

    @property
    def albedo_incidence(self):
        """`(a, b)` of `A(i) = A0 + a (i / 45 deg)**3 + b (i / 90 deg)**8`; `None` for none."""
        v = self._law("albedo_incidence")
        return None if v is None else tuple(float(x) for x in v)

    def stability_maxdt(self, dz, s=0.5, temperatures=None):
        """The largest stable time step (s) for layers `dz` (m) apart; for a
        ground that changes with temperature, over the `temperatures` it
        will meet, `(lowest, highest)` in K."""
        between = None if temperatures is None else [float(temperatures[0]), float(temperatures[1])]
        return float(_fn("ground_stability_maxdt", object.__getattribute__(self, "_i"), float(dz), float(s), between))

    def __setattr__(self, name, value):
        if name in ("albedo", "emissivity"):
            value = _facet(value, self.facets, name)
            _fn("ground_set_array", object.__getattribute__(self, "_i"), name, _f32(value), 1, int(value.size))
            return
        if name in ("conductivity", "density", "heat_capacity"):
            value = _node_kept(value, self.layers, self.facets, name)
            _fn("ground_set_array", object.__getattribute__(self, "_i"), name, _f32(value), int(value.shape[0]), int(value.shape[1]))
            return
        if name == "heat_capacity_polynomial" and value is not None:
            value = [float(x) for x in value]
        elif name == "albedo_incidence" and value is not None:
            if not isinstance(value, tuple):
                raise TypeError(f"argument 'v': '{type(value).__name__}' object cannot be converted to 'PyTuple'")
            value = [float(x) for x in value]
        super().__setattr__(name, value)


def _broadcast(**given):
    """Numbers given together, broadcast as numpy broadcasts them, or an
    error naming the one that does not fit, as the desktop names it."""
    arrays = {k: numpy.asarray(v, dtype=numpy.float64) for k, v in given.items()}
    ndim = max(a.ndim for a in arrays.values())
    shape = [1] * ndim
    for name, a in arrays.items():
        for back, n in enumerate(reversed(a.shape)):
            axis = ndim - 1 - back
            if shape[axis] == 1:
                shape[axis] = n
            elif n != 1 and n != shape[axis]:
                raise ValueError(f"{name} of shape {list(a.shape)} does not broadcast with the rest, {shape}")
    shape = tuple(shape)
    return shape, [numpy.broadcast_to(a, shape).ravel() for a in arrays.values()]


def effective_temperature(dau, r, a, e):
    shape, (r, a, e) = _broadcast(r=r, a=a, e=e)
    return _shaped(_fn("effective_temperature", dau, r, a, e), shape)


def mean_incidence(lat, dec):
    shape, (lat, dec) = _broadcast(lat=lat, dec=dec)
    return _shaped(_fn("mean_incidence", lat, dec), shape)


def _body(prop):
    if not isinstance(prop, Properties):
        raise TypeError("prop must be the body's Properties, or a Ground for them facet by facet and layer by layer")
    return prop._seven()


def _prop(prop):
    """`prop` for the page: a `Ground`'s index, or a body's numbers."""
    if isinstance(prop, Ground):
        return object.__getattribute__(prop, "_i")
    return _body(prop)


class SolarConstant:
    """The solar constant through time (the solar cycle): not in the browser
    yet, where the sunlight keeps kalast's 1361 W/m2."""

    @staticmethod
    def fixed(*args, **kwargs):
        raise NotImplementedError(f"kalast._rs.tpm.core.SolarConstant is not in the browser yet: {_DESKTOP}")

    series = cycle = fixed


def _one_sun(solar_constant):
    """The solar constant given to a step: the page's engine has kalast's own only."""
    if solar_constant is not None:
        raise NotImplementedError(f"a solar constant other than kalast's is not in the browser yet: {_DESKTOP}")


def solar_bc(t, dau, cosi, prop, dz, solar_constant=None) -> None:
    _one_sun(solar_constant)
    _temperatures(t)
    cosi = to_js(numpy.ascontiguousarray(cosi, dtype=numpy.float32).ravel())
    if isinstance(prop, Ground):
        _call(_g.step, t, "solar_bc_ground", t.shape[0], float(dau), cosi, object.__getattribute__(prop, "_i"), float(dz))
        return
    _call(_g.step, t, "solar_bc", t.shape[0], float(dau), cosi, _body(prop), float(dz))


def bottom_adiabatic(t) -> None:
    _temperatures(t)
    _call(_g.step, t, "bottom_adiabatic", t.shape[0])


def heat_conduction(t, prop, dt, dz) -> None:
    _temperatures(t)
    if isinstance(prop, Ground):
        _call(_g.step, t, "heat_conduction_ground", t.shape[0], object.__getattribute__(prop, "_i"), float(dt), float(dz),
              _token(t))
        return
    _call(_g.step, t, "heat_conduction", t.shape[0], _body(prop), float(dt), float(dz))



def flux_bc(t, flux, prop, dz) -> None:
    """The surface boundary condition from an absorbed flux, every facet at
    once: `t` stepped in place."""
    _temperatures(t)
    flux = _f32(_per_facet(flux, "flux"))
    _call(_g.step, t, "flux_bc", t.shape[0], flux, _prop(prop), float(dz))


def insolation(dau, cosi, prop, lit=None, solar_constant=None):
    """What each facet absorbs of the direct sunlight (W/m2): `S (1 - A(i))
    max(cos i, 0) lit / dau**2`."""
    _one_sun(solar_constant)
    cosi = _per_facet(cosi, "cosi")
    lit = None if lit is None else _per_facet(lit, "lit")
    return _fn("insolation", float(dau), cosi, _prop(prop), lit)


def albedo_at(cosi, prop):
    """Each facet's albedo for the direct sunlight, at its cosine of
    incidence: `prop`'s, grown with the angle where `albedo_incidence` is set."""
    return _fn("albedo_at", _per_facet(cosi, "cosi"), _prop(prop))


def bottom_flux(t, q, prop, dz) -> None:
    """The bottom with a heat flow `q` (W/m2) entering each column from below."""
    _temperatures(t)
    _call(_g.step, t, "bottom_flux", t.shape[0], float(q), _prop(prop), float(dz))


class Stepper(_Kept):
    """One step of every column at once, by the time scheme of one's choice:
    `"explicit"`, `"rkc"`, `"backward-euler"`, `"crank-nicolson"`, `"bdf2"`.
    The engine's, kept there for this handle: what its steps could not add
    to the temperatures in single precision, and BDF2's step before."""

    _kind = "Stepper"
    __slots__ = ()

    def __init__(self, scheme="explicit", stages=1, newton_threshold=None, newton_iterations=None):
        made = _fn("Stepper.new", scheme, stages, newton_threshold, newton_iterations)
        object.__setattr__(self, "_i", int(made))

    @property
    def scheme(self) -> str:
        return self._get("scheme")

    @property
    def stages(self) -> int:
        return int(self._get("stages"))

    @property
    def newton_threshold(self) -> float:
        return float(self._get("newton_threshold"))

    @property
    def newton_iterations(self) -> int:
        return int(self._get("newton_iterations"))

    def _advance(self, t, given, flux, name, prop, dt, dz, bottom) -> None:
        _temperatures(t)
        given = _f32(_per_facet(given, name))
        _call(_g.step, t, "stepper_step", t.shape[0], object.__getattribute__(self, "_i"), given, flux, _prop(prop),
              float(dt), float(dz), float(bottom), _token(t))

    def step(self, t, flux, prop, dt, dz, bottom_flux=0.0) -> None:
        """One step of `dt` (s) of the columns `t`, changed in place: each
        surface from the `flux` it absorbs (W/m2), the layers by conduction,
        the base from the heat flow `bottom_flux` (W/m2)."""
        self._advance(t, flux, True, "flux", prop, dt, dz, bottom_flux)

    def step_surface(self, t, temperature, prop, dt, dz, bottom_flux=0.0) -> None:
        """`step` with each surface's `temperature` (K) given in place of a flux."""
        self._advance(t, temperature, False, "temperature", prop, dt, dz, bottom_flux)

    def reset(self) -> None:
        """Forget the steps before: BDF2 starts again with a backward-Euler step."""
        _fn("Stepper.reset", object.__getattribute__(self, "_i"))

    def __repr__(self) -> str:
        return self._get("__repr__")

    @staticmethod
    def rkc_stability(stages) -> float:
        return float(_fn("Stepper.rkc_stability", stages))

    @staticmethod
    def rkc_stages(speedup) -> int:
        return int(_fn("Stepper.rkc_stages", float(speedup)))
