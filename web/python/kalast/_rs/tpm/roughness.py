"""`kalast._rs.tpm.roughness` in the page: the engine's roughness models --
Kuehrt's correction of a facet's radiance (`Crater`,
`src/tpm/roughness.rs`) and a crater of columns under each facet in the
boundary condition (`CraterColumns`, `src/tpm/craters.rs`). The random
relief of Senshu et al. (`Relief`, `ReliefColumns`, `ReliefProfiles`,
`src/tpm/relief.rs`) is not in the page yet: its names say so when used."""

from kalast._rs._page import _fn, _Kept, _like, _per_facet, _rows3, _three, missing
from kalast._rs.tpm.core import Ground, _body, _prop


class Crater(_Kept):
    """A spherical-section crater, for Kuehrt's correction of what a rough facet sends to a detector."""

    _kind = "Crater"
    __slots__ = ()

    def __init__(self, gamma_deg=180.0, density=0.25, emissivity=0.95, albedo=0.12, rh=1.0, wavelength=8.0e-6,
                 ntheta=32, nphi=32, solar_constant=1361.0):
        made = _fn("Crater.new", float(gamma_deg), float(density), float(emissivity), float(albedo), float(rh),
                   float(wavelength), int(ntheta), int(nphi), float(solar_constant))
        object.__setattr__(self, "_i", int(made))

    def correction(self, sun, det, psi):
        """`(ratio, flat, rough)` for the Sun's and the detector's zenith angles and the azimuth between them (rad)."""
        ratio, flat, rough = _fn("Crater.correction", object.__getattribute__(self, "_i"), float(sun), float(det), float(psi))
        return float(ratio), float(flat), float(rough)

    def correction_many(self, sun, det, psi):
        return _fn("Crater.correction_many", object.__getattribute__(self, "_i"), _like(sun, "sun"), _like(det, "det"),
                   _like(psi, "psi"))

    def corrections(self, normals, sun, det):
        """The ratio for each facet's normal, the Sun's and the detector's directions."""
        return _fn("Crater.corrections", object.__getattribute__(self, "_i"), _rows3(normals, "normals"), _three(sun, "sun"),
                   _three(det, "det"))

    @staticmethod
    def angles(normal, sun, det):
        i, e, psi = _fn("Crater.angles", _three(normal, "normal"), _three(sun, "sun"), _three(det, "det"))
        return float(i), float(e), float(psi)

    def table(self, sun_deg, det_deg, psi_deg):
        return _fn("Crater.table", object.__getattribute__(self, "_i"), _like(sun_deg, "sun_deg"), _like(det_deg, "det_deg"),
                   _like(psi_deg, "psi_deg"))


def rms_slope_deg(coverage, opening_deg):
    return float(_fn("roughness.rms_slope_deg", float(coverage), float(opening_deg)))


def coverage_for_rms_slope_deg(rms_deg, opening_deg):
    coverage = _fn("roughness.coverage_for_rms_slope_deg", float(rms_deg), float(opening_deg))
    return None if coverage is None else float(coverage)


def _direction(v, name):
    return _three(v, name, f"{name} must be three numbers, a direction")


def _optional(v, name):
    return None if v is None else _per_facet(v, name)


class CraterColumns(_Kept):
    """A spherical crater under each facet, cut into elements that each have a column of layers."""

    _kind = "CraterColumns"
    __slots__ = ()

    def __init__(self, normals, gamma_deg=180.0, density=0.25, rings=4):
        made = _fn("CraterColumns.new", _rows3(normals, "normals"), float(gamma_deg), float(density), int(rings))
        object.__setattr__(self, "_i", int(made))

    @property
    def gamma_deg(self) -> float:
        return float(self._get("gamma_deg"))

    @property
    def density(self) -> float:
        return float(self._get("density"))

    @density.setter
    def density(self, v) -> None:
        _fn("CraterColumns.set_density", object.__getattribute__(self, "_i"), float(v))

    @property
    def rings(self) -> int:
        return int(self._get("rings"))

    @property
    def elements(self) -> int:
        return int(self._get("elements"))

    @property
    def facets(self) -> int:
        return int(self._get("facets"))

    @property
    def columns(self) -> int:
        return int(self._get("columns"))

    @property
    def self_view(self) -> float:
        return float(self._get("self_view"))

    @property
    def centres(self):
        return self._get("centres")

    @property
    def frames(self):
        return self._get("frames")

    def __repr__(self) -> str:
        return self._get("__repr__")

    def ground(self, prop):
        """The ground of the elements' columns: `prop` itself for a body's `Properties`, a `Ground` of each
        facet's column under each of its elements for a `Ground`."""
        if isinstance(prop, Ground):
            return _fn("CraterColumns.ground", object.__getattribute__(self, "_i"), prop)
        _body(prop)
        return prop

    def seen(self, direction):
        return _fn("CraterColumns.seen", object.__getattribute__(self, "_i"), _direction(direction, "direction"))

    def absorbed(self, sun, flux, temperature, prop, lit=None, scattered=None, thermal=None):
        """What each element absorbs (W/m2), one a column."""
        return _fn("CraterColumns.absorbed", object.__getattribute__(self, "_i"), _direction(sun, "sun"), float(flux),
                   _per_facet(temperature, "temperature"), _prop(prop), _optional(lit, "lit"),
                   _optional(scattered, "scattered"), _optional(thermal, "thermal"))

    def equilibrium(self, sun, flux, prop, lit=None, scattered=None, thermal=None):
        """The temperatures without conduction: `(flat, elements)`, one a facet and one a column."""
        flat, out = _fn("CraterColumns.equilibrium", object.__getattribute__(self, "_i"), _direction(sun, "sun"),
                        float(flux), _prop(prop), _optional(lit, "lit"), _optional(scattered, "scattered"),
                        _optional(thermal, "thermal"))
        return flat, out

    def radiance(self, observer, surface, temperature, prop, wavelength=None):
        """What each facet sends toward `observer`, per unit of its area."""
        return _fn("CraterColumns.radiance", object.__getattribute__(self, "_i"), _direction(observer, "observer"),
                   _per_facet(surface, "surface"), _per_facet(temperature, "temperature"), _prop(prop),
                   None if wavelength is None else float(wavelength))


Relief = missing("kalast.tpm.roughness.Relief")
ReliefColumns = missing("kalast.tpm.roughness.ReliefColumns")
ReliefProfiles = missing("kalast.tpm.roughness.ReliefProfiles")
