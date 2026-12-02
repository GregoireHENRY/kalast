"""heat1d's helpers (Hayne et al. 2017): its column of depths, a property changing between two layers, the
conductivity and heat capacity that change with temperature, its explicit step and its surface balance. The numbers
are the Rust core's (`kalast._rs.tpm.nodes`); this module keeps the names scripts call. For new work,
`kalast.tpm.core.Ground` takes the same laws (`radiative_conductivity`, `heat_capacity_polynomial`)."""

import numpy

from kalast._rs.tpm import nodes as _nodes


def _elementwise(fn, *args):
    """`fn` from the core over its arguments broadcast together as numpy would: an array of that shape, or a float."""
    arrays = numpy.broadcast_arrays(*(numpy.asarray(a, dtype=numpy.float64) for a in args))
    out = fn(*(numpy.ascontiguousarray(a.ravel()) for a in arrays))
    shape = arrays[0].shape
    return out.reshape(shape) if shape else float(out[0])


def R350(chi: float = 2.7) -> float:
    """
    Based on Mitchell and de Pater (1994) and heat1d.

    Args:
        Radiative conductivity parameter
    """
    return chi / 350**3


R350_DEFAULT = R350()


def column(d: float, m: int = 10, n: float = 5, b: int = 20) -> numpy.array:
    """Non-uniform depth column, layer thickness increasing.
    From heat1d.

    Args:
        depth of the first layer (m)
        number elements first layer
        factor of depth increase as in: dz[i]=dz[i-1]*(1+1/n)
        number of skin depths to bottom layer
    """
    return _nodes.column(float(d), float(m), float(n), float(b))


def transition_layers(p1: float, p2: float, H: float, z: numpy.array) -> numpy.array:
    """Change in properties over depth between two different layers.
    Using H-parameter of heat1d.

    Args:
        property of 1st layer (upper)
        property of 2nd layer (deeper)
        H-parameter (e-folding scale of property)
        depth array (m) [list]

    H=0.07 for the Moon
    """
    return _elementwise(_nodes.transition_layers, p1, p2, H, z)


def conductivity(k: float, t: float, r: float = R350_DEFAULT) -> float:
    """Calculate a temperature-dependent thermal conductivity.
    Based on Mitchell and de Pater (1994), McNoleg (1996), Vasavada et al. (2012) and heat1d.

    Args:
        conductivity (..)
        temperature (K) [list]
        grain-size related parameter
    """
    return _elementwise(_nodes.conductivity_law, k, t, r)


def heat_capacity(c: numpy.array, t: numpy.array) -> numpy.array:
    """Calculate a temperature-dependent heat capacity.
    Based on Ledlow et al. (1992), Hemingway et al. (1981) and heat1d.

    This is valid for T > ~10 K, yields negative (non-physical) values for T < 1.3 K.

    Args:
        polynomial coefficients of heat capacity (..) [list]
        temperature (K) [list]

    Moon: [8.9093e-9, -1.234e-5, 2.3616e-3, 2.7431, -3.6125]
    """
    tt = numpy.asarray(t, dtype=numpy.float64)
    out = _nodes.polynomial(numpy.ascontiguousarray(c, dtype=numpy.float64), numpy.ascontiguousarray(tt.ravel()))
    return out.reshape(tt.shape) if tt.ndim else float(out[0])


def conduction_1d(
    t: numpy.ndarray,
    p: numpy.ndarray,
    c: numpy.array,
    a: numpy.array,
    b: numpy.array,
    dt: float,
) -> numpy.ndarray:
    """One-step conduction of temperatures inside of a 1d column.
    Based on heat1d.

    Args:
        temperature (K) [list of N]
        density and heat capacity (...) [list of N]
        alpha and beta (...) [list of N-2]
        delta time (s)

    Out:
        temperature (K) [list of N-2]

    Size of dx and diffu matches size of t[1:-1]
    t[:-2] is "before" / above / in the past
    t[2:] is "after" / deeper / the future
    """
    t = numpy.ascontiguousarray(t, dtype=numpy.float64)
    n = t.size

    def spread(v, size):
        return numpy.ascontiguousarray(numpy.broadcast_to(numpy.asarray(v, dtype=numpy.float64), (size,)))

    return _nodes.heat1d_step(t, spread(p, n), spread(c, n), spread(a, n - 2), spread(b, n - 2), float(dt))


def newton_method_fn(
    t: float, f: float, e: float, k: float, subt: numpy.ndarray, r350: float, dx: float
) -> float:
    return _elementwise(_nodes.newton_law_fn, t, f, e, k, subt[0], subt[1], r350, dx)


def newton_method_dfn(
    t: float, e: float, k: float, subt: numpy.array, r350: float, dx: float
) -> float:
    return _elementwise(_nodes.newton_law_dfn, t, e, k, subt[0], subt[1], r350, dx)
