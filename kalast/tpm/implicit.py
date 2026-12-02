"""Implicit conduction on a variable-spacing grid: three schemes, one solver.

The explicit scheme is bound by `dt <= h- h+ / (2 D)`, and on a geometric
grid the thinnest surface layer sets that for the whole column: a 1 mm first
layer caps dt near 13 s for Didymos, ~600 steps per rotation where ~100 would
resolve the diurnal wave. Over two solar orbits that is millions of
unnecessary steps.

Implicit schemes are unconditionally stable, so dt is chosen for accuracy
instead. The cost is a banded solve per step rather than a handful of
multiplies, which is worth it once the stability limit is the thing biting.

Schemes
-------

All three discretise the interior identically -- the variable-spacing second
difference of `core::conduction_1d_nonuniform` -- and differ only in how they
step it in time. `Solver(scheme=...)` selects between:

``backward-euler``
    First order in time, L-stable. The stiff modes it cannot resolve are
    damped to nothing in one step, which is exactly what you want on a
    geometric grid where the surface layers carry modes 1000x faster than
    anything physical. The safe default, and the reason it is the default.

``crank-nicolson``
    Second order in time (the theta = 1/2 midpoint of the same family), and
    the most accurate of the three at a given dt -- by a factor of about four
    over BDF2, whose error constant is larger. It is only A-stable, not
    L-stable: its amplification factor tends to -1 rather than 0 for stiff
    modes, so a mode with `D dt / h^2 >> 1` is not damped but *flipped in
    sign* each step, giving a decaying oscillation ("ringing") after a sharp
    change.

    That risk is real but narrower than it sounds here, and
    `examples/analytical/sinusoidal.py` measures which side of it a run falls
    on. Step the *prescribed* surface temperature and Crank-Nicolson rings
    plainly where the other two do not. Step the *flux* instead -- an eclipse
    ingress, the case one would actually worry about -- and it does not ring
    at all, because the radiative surface node is algebraic rather than
    time-integrated: it is re-solved from the flux balance at every step, and
    that re-anchoring damps the mode. So Crank-Nicolson is safe for radiative
    runs, and the warning applies to Dirichlet-forced ones.

``bdf2``
    Second order *and* L-stable, which is the combination Crank-Nicolson
    cannot offer: accuracy without the ringing. The cost is that it is a
    two-step method -- it needs the profile from two levels back, so it
    cannot start itself. The solver bootstraps with one backward-Euler step,
    which costs one order locally and nothing asymptotically. It also assumes
    a fixed dt; change dt and the stored history is discarded and the
    bootstrap repeats.

    That first step is taken with BDF2's own matrix on the temperatures
    alone, which makes it a backward-Euler step of 2/3 `dt` counted as `dt`:
    on a column far from balance, kelvins at the first step. It is kept so
    that this module gives what it gave. `kalast.tpm.core.Stepper("bdf2")`
    takes a full first step, and is the one to use.

Rule of thumb: `bdf2` for production -- second-order and L-stable, so it
needs no argument about which boundary condition is in use. `crank-nicolson`
when accuracy at a given dt is what matters and the surface is flux-driven.
`backward-euler` when something is behaving strangely and the most forgiving
scheme is wanted.

Measured on the analytical wave, 4 spins of Didymos at 10,000 facets on a
16-node geometric grid, against a time-converged reference:

    scheme                    dt [s]   steps   wall [s]   max err [K]
    explicit forward Euler       9.0    3636       2.24         0.588
    explicit RKC (3 stages)     89.7     363       0.73         4.489
    implicit backward Euler     81.4     400       0.41         0.805
    implicit Crank-Nicolson     81.4     400       0.63         0.006
    implicit BDF2               81.4     400       0.46         0.023
    implicit BDF2              325.4     100       0.12         0.393

The last row is the point of the module: 19x faster than the explicit path
and still more accurate, because the timestep no longer has to respect a
1.2 mm surface layer.

Boundary conditions
-------------------

`step_dirichlet` prescribes the surface temperature -- what the analytical
validation uses. `step_radiative` solves the real thermophysical boundary,

    F - sigma eps T0^4 + k (-3 T0 + 4 T1 - T2) / (2 dz) = 0

which is non-linear in T0 and, unlike the explicit path, cannot be applied
after the fact: T1 and T2 in that expression are the *new* profile, which
depends on T0 through the solve. Both are handled by the same decomposition.

Only the surface row is non-linear, and only the surface node couples into
the interior system, so the interior can be solved once for the two states it
can be in:

    interior = U + T0 * V

where `U` solves the interior system with the surface clamped to zero and `V`
is its response to a unit surface temperature. `V` depends only on the grid,
so it is computed once in the constructor; `U` is one banded solve per step,
batched across every facet at once. The surface then reduces to a *scalar*
Newton iteration per facet on

    R(T0) = F + H - se T0^4 + G T0,    G, H from U and V,

with `G` a constant and `H` per-facet. That is a few vectorised array
operations, not 10,000 separate linear solves, and it is exact rather than a
lagged-coefficient approximation: the surface and interior are converged
together at the new time level.

The base is a zero-gradient (adiabatic) floor throughout, matching the
explicit path.

History
-------

This module previously held a partial port of multiheats that could not run:
`flux_bc_implicit` and `bc_up_implicit` were module-level functions taking
`self` and dereferencing `self.temp` / `self.cond` / `self.dx` which never
existed, `flux_bc_implicit` called `bc_up_implicit` with two arguments
against a seven-argument signature, and no routine actually solved the
system. Nothing in the repository called any of it.

The numbers are now the Rust core's, `kalast._rs.tpm.nodes.Implicit`: the
same decomposition, the interior's tridiagonal system eliminated once and
solved for every facet, which agrees with the `scipy.linalg.solve_banded` it
replaces to rounding (1e-14 of the temperatures). This module keeps the
names scripts call. For new work, `kalast.tpm.core.Stepper` steps the
conservative layered column the same three ways, on the CPU or the GPU.
"""

import numpy

from kalast._rs.tpm import nodes as _nodes

SCHEMES = ("backward-euler", "crank-nicolson", "bdf2")

#: Implicit weight on the new time level. `bdf2` is not a member of the theta
#: family; its effective weight is 2/3 with a three-level right-hand side.
_THETA = {"backward-euler": 1.0, "crank-nicolson": 0.5, "bdf2": 2.0 / 3.0}


class Solver:
    """Implicit conduction for a column, or for every facet's column at once.

    Parameters
    ----------
    z : (nx,) array
        Node depths, increasing. Spacing may be arbitrary.
    diffusivity : float or (nx,) array
        Thermal diffusivity, scalar or per node.
    dt : float
        Timestep. Unconditionally stable, so choose it for accuracy: a few
        hundred steps per rotation resolves the diurnal wave.
    scheme : str
        One of `SCHEMES`.

    Notes
    -----
    The matrix depends only on `(z, diffusivity, dt, scheme)`, so one solver
    serves a whole run and every facet. Temperature arrays may be `(nx,)` for
    a single column or `(n_facets, nx)`; the shape passed in is the shape
    returned.
    """

    def __init__(self, z, diffusivity, dt, scheme="backward-euler"):
        if scheme not in SCHEMES:
            raise ValueError(f"scheme must be one of {SCHEMES}, got {scheme!r}")

        z = numpy.asarray(z, dtype=numpy.float64)
        if z.ndim != 1 or z.size < 4:
            raise ValueError("z must be 1-D with at least 4 nodes")

        self.z = z
        self.dt = float(dt)
        self.scheme = scheme
        self.nx = z.size
        self.theta = _THETA[scheme]
        self._rs = _nodes.Implicit(numpy.ascontiguousarray(z), diffusivity, self.dt, scheme=scheme)

        #: The variable-spacing second difference without dt, every node, 0
        #: at the surface and the base.
        self.a = self._rs.a
        self.c = self._rs.c
        #: The interior's response to a unit surface temperature.
        self.v = self._rs.v
        # Surface stencil, shared with the explicit path.
        self._twodz = 2.0 * (z[1] - z[0])

    @property
    def _prev(self):
        """BDF2's history: the profile the last step started from, `(n, nx)`, or None."""
        h = self._rs.history
        return None if h is None else h.reshape(-1, self.nx)

    @_prev.setter
    def _prev(self, value):
        self._rs.set_history(None if value is None else numpy.asarray(value, dtype=numpy.float64))

    def step_dirichlet(self, temperature, surface_temperature):
        """One step with the surface temperature prescribed.

        `surface_temperature` is a scalar or one value per facet.
        """
        return self._rs.step(temperature, surface=surface_temperature)

    def step_radiative(self, temperature, flux, conductivity, se,
                       max_iter=100, threshold=0.1):
        """One step with the radiative surface balance, solved simultaneously.

        `flux` is the absorbed flux per facet [W/m2], `se` is
        `stefan_boltzmann * emissivity`. Returns the new profile; the surface
        and interior are converged together, so no separate boundary update
        is needed afterwards.

        `threshold` is the Newton convergence tolerance on the surface
        temperature in kelvin, matching `routine.step_surface_newton`.
        """
        return self._rs.step(temperature, flux=flux, se=se, conductivity=conductivity,
                             threshold=float(threshold), max_iter=int(max_iter))

    def reset(self):
        """Forget the BDF2 history, so the next step bootstraps again.

        Call after a discontinuity in the solution that the two-level history
        should not carry across -- or after restarting from a saved state.
        """
        self._rs.reset()


# -- backwards-compatible functional interface ---------------------------


def banded_matrix(z, diffusivity, dt, scheme="backward-euler"):
    """A `Solver`, kept under the old name.

    The original returned a raw `(3, nx)` array for `scipy.solve_banded`;
    that array no longer describes the whole system, because the surface node
    is eliminated to make the non-linear boundary tractable. Returning the
    solver keeps every existing call site working -- both this and
    `step_dirichlet` below take and pass it unchanged.
    """
    return Solver(z, diffusivity, dt, scheme=scheme)


def step_dirichlet(solver, temperature, surface_temperature):
    """One implicit step with a prescribed surface temperature."""
    return solver.step_dirichlet(temperature, surface_temperature)


def step_radiative(solver, temperature, flux, conductivity, se, **kwargs):
    """One implicit step with the radiative surface balance."""
    return solver.step_radiative(temperature, flux, conductivity, se, **kwargs)
