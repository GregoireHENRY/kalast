"""Explicit conduction: forward Euler, and super-time-stepping.

The implicit schemes in `kalast.tpm.implicit` buy an unbounded timestep at
the price of a banded solve. This module asks the other question: keeping the
scheme explicit -- no linear algebra, no matrix, trivially vectorised over
facets -- how much larger can the timestep be made?

What does *not* help
--------------------

The instinct from ODE work is to reach for a higher-order explicit method.
For diffusion that is a poor trade. The eigenvalues of the discrete Laplacian
are real and negative, spread over `[-4D/h^2, 0]`, and what limits the
timestep is how far down the negative real axis a scheme's stability region
extends -- not its order. Forward Euler reaches `|z| = 2`; classical RK4
reaches 2.79, for four times the work per step. That is a net loss.

Nor does raising the *spatial* order help: a fourth-order stencil resolves
the wave better per node but widens the eigenvalue spread, tightening the
same limit.

DuFort-Frankel is the other classical answer -- an explicit three-level
scheme that is unconditionally stable. It is not offered here because its
stability is bought with consistency rather than accuracy: its truncation
error carries a term in `(dt/h)^2`, so it converges to the heat equation only
if `dt/h -> 0`. On a geometric grid whose first layer is a millimetre, a
timestep large enough to be worth having makes that term large, and the
scheme quietly solves a different equation. Unconditional stability with no
accuracy warning is exactly the kind of trap this module exists to avoid.

What does help
--------------

Super-time-stepping. Instead of one forward-Euler step, take `s` substeps
with *unequal*, deliberately chosen lengths -- some individually unstable --
whose composite amplification polynomial is a shifted Chebyshev polynomial.
Chebyshev polynomials are the ones that stay within `[-1, 1]` over the
longest possible interval, so the composite stays stable over a stretch of
the negative real axis growing like `s^2`.

`s` substeps therefore advance `~s^2` times as far as one forward-Euler step,
at `s` times the cost: a speedup of order `s`. Ten stages is roughly a
six-fold saving here, and unlike the implicit path it needs no solve, so it
vectorises across facets exactly as the current code does.

The scheme implemented is first-order RKC (Runge-Kutta-Chebyshev) in Verwer's
damped form. The damping `eps` pulls the polynomial slightly inside the unit
circle so the stability region has width around the real axis rather than
touching it at isolated points -- without it, any eigenvalue landing between
two touch points is unstable, and a variable-spacing grid guarantees some
will.

Accuracy is first order in `dt`, like forward Euler; the gain is stability,
not order. That is the catch, and it decides the recommendation.

Where it lands here
-------------------

Measured on the analytical wave (`examples/analytical/sinusoidal.py`), 4
spins of Didymos, 16-node geometric grid, error against a time-converged
reference on the same grid:

    scheme                    dt [s]   steps   stages   err [K]
    forward Euler                9.0    3636        1     0.588
    RKC                         89.7     363        3     4.489
    implicit BDF2               81.4     400        -     0.023

RKC is three times faster than forward Euler and stays stable out to 200x its
limit -- the stability claim holds. But it is beaten outright by the implicit
path, which at the same timestep is both faster and two orders of magnitude
more accurate, because a tridiagonal solve batched across facets costs less
than three explicit stages.

So for the 1D column this module is the *second* choice, and it is here for
the case where it becomes the first: any problem where the solve stops being
cheap. Lateral conduction or an FEM discretisation gives a matrix that is no
longer tridiagonal, and a GPU implementation has no banded solver at all --
in both, RKC keeps its `s^2` timestep with nothing but array arithmetic.
Those are exactly the directions the roughness and lateral-heating work in
`notes/2026-08-27_conduction_solvers/` points at, which is why this was
worth measuring rather than assuming either way.

The numbers are the Rust core's, `kalast._rs.tpm.nodes.Explicit` and the RKC
functions beside it; this module keeps the names scripts call. For new work,
`kalast.tpm.core.Stepper("rkc")` steps the conservative layered column, on
the CPU or the GPU.
"""

import functools

import numpy

from kalast._rs.tpm import nodes as _nodes

SCHEMES = ("forward-euler", "rkc")

#: Verwer's standard damping for RKC. Larger values widen the stability
#: region around the real axis and shorten it.
DEFAULT_DAMPING = 2.0 / 13.0


def rkc_coefficients(s, damping=DEFAULT_DAMPING):
    """Recursion coefficients for `s`-stage first-order damped RKC.

    Returns `(mu_tilde_1, mu, nu, mu_tilde)`, where the stage recursion is

        Y1 = Y0 + mu_tilde_1 dt F(Y0)
        Yj = mu[j] Y_{j-1} + nu[j] Y_{j-2} + mu_tilde[j] dt F(Y_{j-1})

    and `mu[j] + nu[j] = 1`, which is what makes the method first-order
    consistent regardless of `s`.
    """
    return _nodes.rkc_coefficients(int(s), float(damping))


@functools.lru_cache(maxsize=None)
def rkc_stability_boundary(s, damping=DEFAULT_DAMPING, tol=1e-6):
    """How far down the negative real axis `s` stages stay stable.

    Returns `beta` such that the method is stable for `|lambda| dt <= beta`.
    Forward Euler is `beta = 2`, so `beta / 2` is the factor by which the
    timestep may be raised, and `beta / (2 s)` the net saving after paying
    for `s` stages.

    Computed by scanning the amplification polynomial rather than quoted from
    a table, so it stays correct if the damping is changed. The scan is
    coarse and then bisected, because the polynomial is cheap in bulk but the
    interval to search grows like `s^2`.
    """
    return _nodes.rkc_stability_boundary(int(s), float(damping), float(tol))


def stages_for(speedup, damping=DEFAULT_DAMPING):
    """Smallest `s` whose timestep is at least `speedup` x forward Euler's."""
    return _nodes.rkc_stages_for(float(speedup), float(damping))


class Solver:
    """Explicit conduction for a column, or every facet's column at once.

    Mirrors `kalast.tpm.implicit.Solver`, so the two are interchangeable at
    the call site and a run can be switched between them by name.

    Parameters
    ----------
    z, diffusivity, dt
        As for the implicit solver.
    scheme : str
        One of `SCHEMES`.
    stages : int, optional
        RKC stages. If omitted, the smallest `s` that makes `dt` stable is
        chosen automatically -- which is the sensible default, because taking
        more stages than needed costs work without buying anything.
    """

    def __init__(self, z, diffusivity, dt, scheme="forward-euler",
                 stages=None, damping=DEFAULT_DAMPING):
        if scheme not in SCHEMES:
            raise ValueError(f"scheme must be one of {SCHEMES}, got {scheme!r}")

        z = numpy.asarray(z, dtype=numpy.float64)
        if z.ndim != 1 or z.size < 4:
            raise ValueError("z must be 1-D with at least 4 nodes")

        self.z = z
        self.dt = float(dt)
        self.scheme = scheme
        self.nx = z.size
        self.damping = damping
        self._rs = _nodes.Explicit(numpy.ascontiguousarray(z), diffusivity, self.dt,
                                   rkc=scheme == "rkc", stages=stages, damping=float(damping))

        # D times the variable-spacing second difference weights, no dt, a
        # node between the surface and the base.
        self.a = self._rs.a
        self.c = self._rs.c
        # Largest eigenvalue magnitude of the discrete operator, bounded by
        # Gershgorin: the tightest node sets the whole column's limit.
        self.spectral_radius = self._rs.spectral_radius
        self.max_dt_forward_euler = self._rs.max_dt_forward_euler
        self.stages = self._rs.stages
        self.beta = self._rs.beta
        self.speedup = self._rs.speedup
        self._twodz = 2.0 * (z[1] - z[0])

    def step_dirichlet(self, temperature, surface_temperature):
        """One step with the surface temperature prescribed."""
        return self._rs.step(temperature, surface=surface_temperature)

    def step_radiative(self, temperature, flux, conductivity, se,
                       threshold=0.1):
        """One step with the radiative surface balance."""
        return self._rs.step(temperature, flux=flux, se=se, conductivity=conductivity,
                             threshold=float(threshold))

    def reset(self):
        """No history to discard; present so the two solvers match."""
