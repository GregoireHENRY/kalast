"""Helpers that turn a depth grid into what the conduction solvers want.

The solvers in `kalast.tpm.core` take precomputed coefficients rather than a
grid, because those coefficients are constant across a run and recomputing
them every timestep would dominate the cost. These functions build them once,
and answer the questions that otherwise get derived by hand and got wrong:
what the stable timestep is, and how well a grid resolves the thermal wave.

The numbers are the Rust core's (`kalast._rs.tpm.nodes`): this module keeps
the names scripts call.
"""

import numpy

from kalast._rs.tpm import nodes as _nodes
from kalast.tpm import properties as _properties


def uniform_coefficients(z, dt):
    """`dt/dx^2` per interior node, for `core.conduction_1d`.

    Only correct when `z` is equally spaced -- `conduction_1d` applies the
    equal-spacing second difference. Use `nonuniform_coefficients` otherwise;
    see the warning there.
    """
    z = numpy.ascontiguousarray(z, dtype=numpy.float64)
    return _nodes.uniform_coefficients(z, float(dt)).astype(numpy.float32)


def nonuniform_coefficients(z, dt):
    """Coefficients for `core.conduction_1d_nonuniform` on any depth grid.

    Returns `(coef_lo, coef_hi)`, one pair per interior node, for the
    variable-spacing second derivative

        d2T/dz2 ~ 2/(h- + h+) * [ (T+ - T)/h+ - (T - T-)/h- ]

    where `h- = z[i] - z[i-1]` and `h+ = z[i+1] - z[i]`. On an equally spaced
    grid both reduce to `dt/dx^2` and the result matches
    `uniform_coefficients` exactly.

    **Why this exists.** `conduction_1d` assumes equal spacing. Feeding it a
    geometric grid -- the practical way to reach the seasonal skin depth in
    tens of nodes rather than thousands -- is silently wrong: validated
    against the analytical damped wave it errs by ~12 K where the uniform
    stencil on a uniform grid errs by 0.3 K. See
    `examples/analytical/sinusoidal.py`.
    """
    z = numpy.ascontiguousarray(z, dtype=numpy.float64)
    coef_lo, coef_hi = _nodes.coefficients(z, float(dt))
    return coef_lo.astype(numpy.float32), coef_hi.astype(numpy.float32)


def nonuniform_max_dt(z, diffusivity, s=0.5):
    """Largest explicitly stable timestep on a variable-spacing grid.

    The explicit scheme is stable while `D * dt * (coef_lo + coef_hi) <= 2s`,
    which reduces to `dt <= s * h- * h+ / D`. The tightest node sets the
    limit, so a grid with one thin surface layer costs the whole run a small
    timestep -- that trade is the reason to check this before starting.
    """
    z = numpy.ascontiguousarray(z, dtype=numpy.float64)
    return float(_nodes.max_dt(z, float(diffusivity), float(s)))


def resolution_report(z, diffusivity, period, label=""):
    """How well `z` resolves the thermal wave of `period`, as a dict.

    Reports nodes per skin depth near the surface and how many skin depths
    the grid spans, which are the two things that decide whether a run is
    trustworthy. A grid too shallow loses the wave into the bottom boundary;
    too coarse at the surface and the diurnal swing is damped numerically.
    """
    z = numpy.asarray(z, dtype=numpy.float64)
    dz = numpy.diff(z)
    ls1 = _properties.skin_depth_1(diffusivity, period)

    return {
        "label": label,
        "nodes": int(z.size),
        "skin_depth_1": ls1,
        "depth": float(z[-1]),
        "depth_in_skin_depths": float(z[-1] / ls1),
        "first_layer": float(dz[0]),
        "nodes_per_skin_depth": float(ls1 / dz[0]),
        "last_layer": float(dz[-1]),
        "max_dt_stable": nonuniform_max_dt(z, diffusivity),
    }


def print_resolution_report(z, diffusivity, period, label=""):
    r = resolution_report(z, diffusivity, period, label)
    head = f"[{r['label']}] " if r["label"] else ""
    print(
        f"{head}{r['nodes']} nodes, {r['depth']:.4g} m deep "
        f"({r['depth_in_skin_depths']:.1f} skin depths)\n"
        f"  ls1={r['skin_depth_1'] * 100:.3f} cm, first layer "
        f"{r['first_layer'] * 1000:.3f} mm "
        f"({r['nodes_per_skin_depth']:.1f} nodes per skin depth), "
        f"last layer {r['last_layer']:.4g} m\n"
        f"  max stable dt = {r['max_dt_stable']:.2f} s"
    )
    return r


def step_surface_newton(temperature, flux, se, conductivity, twodz,
                        max_iter=100, threshold=0.1):
    """Solve the radiative surface boundary for every facet at once.

    `temperature` is `(n_facets, n_nodes)`, modified in place at column 0.
    Balances absorbed flux against emission and conduction into the column,

        F - se T^4 + k (-3 T + 4 T1 - T2) / (2 dz) = 0

    which is `core::newton_method` for one facet. Doing all facets as one
    array is what makes a long run affordable: the per-facet call costs ~2 us
    of Python and FFI overhead against a few flops of actual work, so at 10k
    facets the loop dominates everything else in the timestep.
    """
    _nodes.surface_newton(temperature, flux, se, conductivity, float(twodz),
                          max_iter=int(max_iter), threshold=float(threshold))
    return temperature


def step_conduction(temperature, diffusivity, coefficients):
    """Advance every facet's interior one explicit step, in place.

    `coefficients` is what `uniform_coefficients` or
    `nonuniform_coefficients` returned; the length of the tuple selects the
    stencil, so the caller does not branch. The base node is held at zero
    gradient.
    """
    if len(coefficients) == 1:
        _nodes.conduction_step(temperature, diffusivity, coefficients[0])
    else:
        _nodes.conduction_step(temperature, diffusivity, coefficients[0], coefficients[1])
    return temperature


def area_mean(values, areas):
    """Area-weighted mean, which is what "the mean over the surface" means.

    A facet-count mean weights every facet equally, and on a decimated shape
    model that is not the surface: areas on the 10k Dimorphos mesh span a
    factor of **541**, with a coefficient of variation of 1.09. Measured there,
    the two disagree by 11 K on surface temperature and by 14 % on the
    self-plus-mutual heating effect — the count mean reading 260.7 K and
    +2.92 K against 249.8 K and +2.56 K.

    Use this whenever a single number is meant to describe the surface. For
    anything radiometric use `emission_mean` instead: emission goes as `T^4`,
    so the temperature that reproduces a body's actual output is different
    again, 265.8 K in that same case.
    """
    v = numpy.asarray(values, dtype=numpy.float64)
    a = numpy.asarray(areas, dtype=numpy.float64)
    if v.shape != a.shape:
        raise ValueError(f"values {v.shape} and areas {a.shape} must match")
    total = a.sum()
    if total <= 0:
        raise ValueError("areas sum to zero")
    return float((v * a).sum() / total)


def emission_mean(temperature, areas):
    """The single temperature that emits what the surface actually emits.

    `(<A T^4> / <A>)^(1/4)`. Above the area-weighted mean, because `T^4` is
    convex and the hot facets dominate the flux — 265.8 K against 249.8 K on
    the Dimorphos case in `area_mean`. This is the number to quote when the
    question is about radiance or the energy budget rather than about the
    surface.
    """
    t = numpy.asarray(temperature, dtype=numpy.float64)
    return float(area_mean(t ** 4, areas) ** 0.25)
