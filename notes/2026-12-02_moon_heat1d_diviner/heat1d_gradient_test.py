#!/usr/bin/env python
"""Is heat1d's colder night its surface gradient? The same runs with the gradient written for unequal layers.

    <heat1d's Python> heat1d_gradient_test.py <heat1d's python folder>

heat1d takes the temperature gradient at the surface as (-3 T0 + 4 T1 - T2) / (2 dz0) (Hayne et al. 2017, eq. A24), which
is exact to second order when the first two layers are equal. Its layers grow by 1 + 1/n, and for a straight profile the
formula then gives (3 - r) / 2 of the gradient: 0.875 with heat1d's n = 4. Here the surface balance is solved with the
three-point formula for layers h1 and h2,

    T'(0) = -(2 h1 + h2) / (h1 (h1 + h2)) T0 + (h1 + h2) / (h1 h2) T1 - h1 / (h2 (h1 + h2)) T2,

put in place of heat1d's at run time (`heat1d.profile.surfTemp`); nothing in heat1d's folder is changed."""
import copy
import sys

sys.path.insert(0, sys.argv[1])
import numpy as np  # noqa: E402
import heat1d.profile as profile_module  # noqa: E402
from heat1d import Configurator, Model, planets  # noqa: E402

original = profile_module.surfTemp


def surface_unequal(p, Qs, max_iterations=100, Qs_prev=None, dt=None):
    h1, h2 = p.dz[0], p.dz[1]
    a0, a1, a2 = -(2 * h1 + h2) / (h1 * (h1 + h2)), (h1 + h2) / (h1 * h2), -h1 / (h2 * (h1 + h2))
    es, kc, R = p.emissivity * p.config.sigma, p.kc[0], p.surface_R350
    Ts, T1, T2 = p.T[0], p.T[1], p.T[2]
    for _ in range(max_iterations):
        gradient = a0 * Ts + a1 * T1 + a2 * T2
        k = kc * (1 + R * Ts**3)
        f = es * Ts**4 - Qs - k * gradient
        fp = 4 * es * Ts**3 - 3 * kc * R * Ts**2 * gradient - k * a0
        step = -f / fp
        Ts += step
        if abs(step) < 1e-7:
            break
    p.T[0] = Ts


def run(label, patched, m=10, n=4, b=20, equil="fourier-matrix", years=0):
    profile_module.surfTemp = surface_unequal if patched else original
    planet = copy.copy(planets.Moon)
    planet.H, planet.eccentricity, planet.obliquity = 0.06, 0.0, 0.0
    model = Model(planet=planet, lat=0.0, ndays=1, config=Configurator(solver="explicit", equil_solver=equil, NYEARSEQ=years, m=m, n=n, b=b, adaptive_tol=None))
    model.run()
    lt, T, z = np.asarray(model.lt), np.asarray(model.T), np.asarray(model.profile.z)
    mean = np.trapz(T, lt, axis=0) / (lt[-1] - lt[0])
    s = T[:, 0]
    print(f"{label:62s} max {s.max():7.2f} midnight {s[np.argmin(abs(lt - 12.0))]:7.2f} min {s.min():6.2f} mean {mean[0]:7.2f}; 0.13 m {np.interp(0.13, z, mean):7.2f} 0.5 m {np.interp(0.5, z, mean):7.2f}", flush=True)


print("kalast, converged, for reference                               max  385.19 midnight  100.25 min  93.73 mean  210.86; 0.13 m  251.7  0.5 m  252.9")
for m, n, b in ((10, 4, 20), (40, 4, 20), (10, 20, 20), (40, 20, 20)):
    run(f"heat1d m {m}, n {n}, as it is", False, m, n, b)
    run(f"heat1d m {m}, n {n}, the gradient for unequal layers", True, m, n, b)
run("heat1d m 10, n 4, as it is, stepped 30 years", False, equil="explicit", years=30)
run("heat1d m 10, n 4, the gradient for unequal layers, stepped 30 years", True, equil="explicit", years=30)


# The day's mean at depth, once heat1d is stepped to its own periodic state: is it where the conductivity between two
# nodes is taken (heat1d: at the upper node, `alpha = g1 * k[0:-2]`, `beta = g2 * k[1:-1]`)? The same step with the two
# nodes' mean conductivity, in place of heat1d's at run time.
original_explicit = profile_module.solve_explicit


def explicit_mean_conductivity(T, dt, rho, cp, k, g1, g2):
    alpha = g1 * 0.5 * (k[0:-2] + k[1:-1])
    beta = g2 * 0.5 * (k[1:-1] + k[2:])
    T[1:-1] = T[1:-1] + dt / (rho[1:-1] * cp[1:-1]) * (alpha * T[0:-2] - (alpha + beta) * T[1:-1] + beta * T[2:])


profile_module.solve_explicit = explicit_mean_conductivity
print("with the conductivity between two nodes their mean:")
run("heat1d m 10, n 4, stepped 30 years", False, equil="explicit", years=30)
run("heat1d m 10, n 4, the gradient for unequal layers too, stepped 30 years", True, equil="explicit", years=30)
run("heat1d m 40, n 4, the gradient for unequal layers too, stepped 30 years", True, m=40, equil="explicit", years=30)
profile_module.solve_explicit = original_explicit
