"""`kalast._rs.tpm.radiance` in the page: a band's radiance against
temperature, tabulated in double precision (`src/tpm/radiance.rs`), and what
an observer sees of a body's facets on the CPU -- each facet's radiance with
roughness and reflected sunlight, the thermal image, the disc's flux
(`src/tpm/observe.rs`)."""

import numpy

from kalast._rs._page import _fn, _Kept, _like, _rows3, _three
from kalast._rs.tpm.roughness import Crater


class Band(_Kept):
    """A band's response integrated with Planck's radiance, against temperature."""

    _kind = "Band"
    __slots__ = ()

    def __init__(self, wavelength, response, emissivity=1.0, t_min=30.0, t_max=500.0, n_table=20000):
        made = _fn("Band.new", _like(wavelength, "wavelength"), _like(response, "response"), float(emissivity),
                   float(t_min), float(t_max), int(n_table))
        object.__setattr__(self, "_i", int(made))

    def radiance(self, t):
        return _fn("Band.radiance", object.__getattribute__(self, "_i"), _like(t, "t"))

    def exact(self, t):
        return _fn("Band.exact", object.__getattribute__(self, "_i"), _like(t, "t"))

    def brightness_temperature(self, l):
        return _fn("Band.brightness_temperature", object.__getattribute__(self, "_i"), _like(l, "l"))

    def solar_irradiance(self, dau, temperature=5772.0):
        return float(_fn("Band.solar_irradiance", object.__getattribute__(self, "_i"), float(dau), float(temperature)))

    @property
    def table(self):
        return self._get("table")

    @property
    def range(self):
        lo, hi = self._get("range")
        return float(lo), float(hi)

    @property
    def norm(self) -> float:
        return float(self._get("norm"))

    @property
    def effective_wavelength(self) -> float:
        return float(self._get("effective_wavelength"))

    @property
    def emissivity(self) -> float:
        return float(self._get("emissivity"))


def _indices(indices):
    a = numpy.asarray(indices)
    if a.size and (a.dtype.kind not in "iu" or a.min() < 0):
        raise TypeError("indices must be whole numbers, three a facet")
    return a.astype(numpy.float64).ravel()


def thermal_image(vertices, indices, radiance, pos, dir, up, width, height, fovy=None, half_height=None, distance=0.0):
    """The image of what each pixel sees of the facets' `radiance`: `(image, facets, flux)`, `(height, width)`
    arrays of the radiance and of the facet seen (-1 for none), and the flux at the camera."""
    image, facets, flux = _fn(
        "radiance.thermal_image", _rows3(vertices, "vertices"), _indices(indices), _like(radiance, "radiance"),
        _three(pos, "pos"), _three(dir, "dir"), _three(up, "up"), int(width), int(height),
        None if fovy is None else float(fovy), None if half_height is None else float(half_height), float(distance),
    )
    return image, facets, float(flux)


def disc_flux(vertices, indices, seen, observer, lambert=True):
    """The flux at `observer` of what the facets send toward it."""
    return float(_fn("radiance.disc_flux", _rows3(vertices, "vertices"), _indices(indices),
                     _like(seen, "seen"), _three(observer, "observer"), bool(lambert)))


def observed(normals, thermal, sun, det, crater=None, irradiance=0.0, reflectance=None, lit=None,
             max_emission_deg=75.0, max_incidence_deg=85.0):
    """Each facet's radiance toward the detector: its thermal radiance, with a rough surface's correction
    (`crater`), and the sunlight it reflects in the band (`irradiance`, `reflectance`, `lit`)."""
    if crater is not None and not isinstance(crater, Crater):
        raise TypeError(f"argument 'crater': '{type(crater).__name__}' object cannot be converted to 'Crater'")
    if reflectance is not None:
        try:
            reflectance = float(reflectance)
        except (TypeError, ValueError):
            try:
                reflectance = numpy.asarray(reflectance, dtype=numpy.float64)
            except (TypeError, ValueError):
                reflectance = None
            if reflectance is None or reflectance.ndim != 1:
                raise TypeError("reflectance must be a number, or one a facet") from None
    return _fn(
        "radiance.observed", _rows3(normals, "normals"), _like(thermal, "thermal"), _three(sun, "sun"),
        _three(det, "det"), crater, float(irradiance), reflectance, None if lit is None else _like(lit, "lit"),
        float(max_emission_deg), float(max_incidence_deg),
    )
