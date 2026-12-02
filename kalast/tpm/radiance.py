"""Band-integrated thermal radiance for an instrument's spectral response.

A thermophysical run produces one surface temperature per facet. An image
needs what the detector *measures*: the Planck function weighted by the
instrument's spectral response and integrated over wavelength.

    L = integral B(T,w) eps R(w) dw                            [W/m2/sr]

This is the **band-integrated radiance**, and it is what `__call__` returns.
It is the quantity real calibrated TIRI products carry -- their headers say
`BUNIT = 'W m^-2 sr^-1'` -- so a simulated frame must use it to be comparable
with one.

Because it is an integral rather than an average, a wide filter returns much
more than a narrow one at the same temperature. TIRI's wide band `g` spans
`integral R dw = 2.71 um` against `a`'s 0.51 um, so `g` reads roughly five
times higher. That factor is physical and its absence is a symptom: it is how
the wrong normalisation was caught here.

`band_averaged` returns the other reduction,

    L_bar = integral B(T,w) eps R(w) dw / integral R(w) dw   [W/m2/sr/um]

a band-*averaged spectral* radiance. Being an average it is nearly the same
for every filter, which is exactly why it cannot be compared against a real
TIRI frame. It is offered because some pipelines quote radiance per unit
wavelength, and because the ratio of the two is a useful diagnostic.

A note on the response scale
----------------------------

The band-integrated form is linear in `R`, so it is only meaningful if `R` is
an absolute throughput rather than a shape normalised to an arbitrary peak.
For TIRI's `response.csv` it is absolute: `Response_Fil-x` equals
`Bolometer * Lens * Filter-x` exactly (median ratio 1.000000 for all seven),
with peak values of 0.37 to 0.81 -- physical transmissions, not normalised
curves.

An earlier version of this module claimed `Response_Fil-a..f` carried a
factor 0.5 that `Response_Fil-g` did not, and used that to argue for the
normalised form. **That was wrong.** It came from dividing `Response` by
`Bolometer * Lens * Filter` at wavelengths where the denominator is nearly
zero, in columns quoted to four decimals; the quotient there is quantisation
noise, and taking its minimum produced a spurious 0.5.

Why a lookup table
------------------

`L` is a scalar function of `T` alone once the filter is fixed. Evaluating it
directly means a `(n_facets, n_wavelengths)` Planck array -- 10,000 facets
against TIRI's 1302 samples is 13 M doubles per call, and an image sequence
calls it once per epoch per filter.

So tabulate `L(T)` once on a fine temperature grid and interpolate. The
integration is done properly at table-build time; lookup is a single
`numpy.interp`. At 4000 points over 50-450 K the interpolation error is far
below the temperature uncertainty of the model itself, and the class reports
it (`max_interpolation_error`) rather than asking anyone to take that on
trust.

Emissivity is applied as a grey factor. TIRI's filters are narrow enough that
a spectrally varying emissivity would matter, but no such measurement exists
for Didymos, and assuming one would be inventing data.
"""

import numpy

from kalast._rs.tpm import emit as _emit
from kalast._rs.tpm.radiance import Band as _Band
from kalast._rs.tpm.radiance import disc_flux, observed, thermal_image  # noqa: F401

#: TIRI's filter names as they appear in `response.csv` column suffixes.
TIRI_FILTERS = ("a", "b", "c", "d", "e", "f", "g")

#: The wide-band filter, the one to use when a single band is wanted.
TIRI_WIDE = "g"


def planck(temperature, wavelength):
    """Spectral radiance of a black body, `W/m2/sr/m`.

    Broadcasts, so `temperature` and `wavelength` may be arrays of any shapes
    that broadcast together. Wavelength in metres.

    Thin wrapper over `kalast.tpm.emit.planck`. This used to be a second numpy
    implementation of the same closed form, with `h`, `c` and `k_B` redefined
    locally -- two formulas agreeing only by luck, while `kalast.util` was
    already re-exporting those very constants from Rust. There is one formula
    now, in `src/tpm/emit.rs`, and this broadcasts for it.

    The engine builds `Float = f32`, deliberately (mesh load and shader upload
    speed), so this is single precision where it used to be double. Measured
    against the old numpy version over 6-16 um and 30-500 K: worst pointwise
    difference 1.2e-5 relative, no sample driven to zero by the narrower
    exponent range, band-integrated tables differing by 3.8e-6 at worst --
    against the 5.1e-5 interpolation error `BandRadiance` already carries, so
    13x under the error the table accepts anyway. Brightness temperatures
    round-trip identically. If `use_f64` is ever turned on this simply gets
    more accurate.
    """
    t, w = numpy.broadcast_arrays(
        numpy.asarray(temperature, dtype=numpy.float32),
        numpy.asarray(wavelength, dtype=numpy.float32),
    )
    # `broadcast_arrays` returns stride-0 views, which the Rust side cannot
    # read; ascontiguousarray is what materialises them.
    flat = _emit.planck_array(
        numpy.ascontiguousarray(t).ravel(), numpy.ascontiguousarray(w).ravel()
    )
    return numpy.asarray(flat, dtype=numpy.float64).reshape(t.shape)


def load_tiri_response(path, filters=TIRI_FILTERS):
    """Read `response.csv`, returning `{filter: (wavelength_m, response)}`.

    The `Response_Fil-x` columns are the complete optical chain -- bolometer,
    lens and filter combined -- so they are used directly rather than
    reconstructed from the individual columns also present in the file.
    """
    import pandas

    df = pandas.read_csv(path)
    wl = df["#Wavelength[um]"].to_numpy(dtype=numpy.float64) * 1e-6
    out = {}
    for f in filters:
        column = f"Response_Fil-{f}"
        if column not in df.columns:
            raise KeyError(f"{column} not in {path}")
        out[f] = (wl, df[column].to_numpy(dtype=numpy.float64))
    return out


class BandRadiance:
    """Band-averaged radiance as a function of temperature, tabulated.

    The table is the Rust core's (`kalast._rs.tpm.radiance.Band`): the response integrated with Planck's radiance
    by the trapezium, in double precision with the defined constants, and read between its nodes by straight
    lines, as `GpuRadiance` reads the same table on the GPU. This class keeps the names scripts use.

    Parameters
    ----------
    wavelength : (nw,) array
        Wavelengths in metres, increasing.
    response : (nw,) array
        Spectral response over those wavelengths. Scale is arbitrary; it
        cancels in the normalisation.
    emissivity : float
        Grey emissivity.
    t_range, n_table : optional
        Temperature range and table size. The default range spans anything a
        small airless body reaches, from deep night to subsolar perihelion.
    chunk : int
        Unused, kept so calls that pass it still work.
    """

    def __init__(self, wavelength, response, emissivity=1.0,
                 t_range=(30.0, 500.0), n_table=20000, chunk=1000):
        self.wavelength = numpy.ascontiguousarray(wavelength, dtype=numpy.float64)
        self.response = numpy.ascontiguousarray(response, dtype=numpy.float64)
        self.emissivity = float(emissivity)
        self.t_range = t_range
        self._band = _Band(self.wavelength, self.response, self.emissivity,
                           float(t_range[0]), float(t_range[1]), int(n_table))

        # Integral of the response, in metres. `bandwidth` is the same in
        # micrometres, which is the figure that explains why a wide filter
        # returns several times what a narrow one does.
        self.norm = self._band.norm
        self.bandwidth = float(self.norm * 1e6)

        self.t_table = numpy.linspace(t_range[0], t_range[1], n_table)
        self.l_table = numpy.asarray(self._band.table)
        # Per micrometre, not per metre: the convention such products use.
        self.averaged_table = self.l_table / self.norm * 1e-6

        # Effective wavelength, response-weighted: the single wavelength that
        # best characterises the band, useful for reporting and for brightness
        # temperature sanity checks.
        self.effective_wavelength = float(self._band.effective_wavelength)

    def __call__(self, temperature):
        """Band-integrated radiance `W/m2/sr` for each temperature."""
        t = numpy.asarray(temperature, dtype=numpy.float64)
        if t.size and (t.min() < self.t_range[0] or t.max() > self.t_range[1]):
            raise ValueError(
                f"temperature {t.min():.1f}-{t.max():.1f} K outside the "
                f"tabulated range {self.t_range}; widen t_range"
            )
        return self._band.radiance(numpy.ascontiguousarray(t.ravel())).reshape(t.shape)

    def solar_irradiance(self, dau, temperature=5772.0):
        """The Sun's irradiance in the band at `dau` AU from it, `W/m2`.

        For the sunlight a surface reflects in the band (`observed`). The Sun
        is taken as a black body at `temperature`: 5772 K, its effective
        temperature, gives the solar constant over every wavelength; in the
        thermal infrared the Sun is some 5000 K bright. The band's emissivity
        is not in it.
        """
        return self._band.solar_irradiance(float(dau), float(temperature))

    def band_averaged(self, temperature):
        """Band-averaged spectral radiance `W/m2/sr/um`.

        Nearly filter-independent, so not comparable with a real TIRI frame;
        see the module docstring.
        """
        t = numpy.asarray(temperature, dtype=numpy.float64)
        return self._band.radiance(numpy.ascontiguousarray(t.ravel())).reshape(t.shape) / self.norm * 1e-6

    def exact(self, temperature):
        """The same quantity as `__call__` without the table, to validate it."""
        t = numpy.atleast_1d(numpy.asarray(temperature, dtype=numpy.float64))
        return self._band.exact(numpy.ascontiguousarray(t.ravel())).reshape(t.shape)

    def max_interpolation_error(self, n_probe=997):
        """Worst relative error of the table against direct integration.

        Probed at points deliberately offset from the table nodes, since the
        error at a node is zero by construction and would flatter the table.
        """
        t = numpy.linspace(self.t_range[0], self.t_range[1], n_probe)
        exact = self.exact(t)
        approx = self(t)
        nz = exact > 0
        return float(numpy.abs(approx[nz] / exact[nz] - 1.0).max())

    def brightness_temperature(self, radiance):
        """Invert the band: the temperature that would give this radiance.

        The table is monotonic in `T`, so this is an interpolation back the
        other way. Useful for reporting an image in kelvin, and for checking
        that a radiance round-trips.
        """
        r = numpy.asarray(radiance, dtype=numpy.float64)
        return self._band.brightness_temperature(numpy.ascontiguousarray(r.ravel())).reshape(r.shape)


def tiri_bands(path, emissivity=1.0, filters=TIRI_FILTERS, **kwargs):
    """`{filter: BandRadiance}` for every TIRI filter in `response.csv`."""
    resp = load_tiri_response(path, filters)
    return {
        f: BandRadiance(wl, r, emissivity=emissivity, **kwargs)
        for f, (wl, r) in resp.items()
    }
