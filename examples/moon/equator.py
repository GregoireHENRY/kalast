#!/usr/bin/env python
"""The Moon through a lunar day, against Diviner.

The regolith of Hayne et al. (2017, table A1) in kalast's thermal model, with
nothing fitted: a ground denser and more conductive with depth, a
conductivity that grows as T**3, a heat capacity that follows a polynomial of
T, an albedo that grows with the Sun's angle of incidence, and the Moon's own
heat flow at the base of the columns.

    python examples/moon/equator.py          # on the CPU
    python examples/moon/equator.py gpu      # the same columns on the GPU

At the equator Diviner measured 385 K at noon, 101 K at midnight and 95 K at
the end of the night (Vasavada et al. 2012; Hayne et al. 2017, table A2).
"""

import sys

import numpy

from kalast.tpm import core, properties
from kalast.util import AU

GPU = "gpu" in sys.argv[1:]
DAY = 2.55024e6  # a lunar day, noon to noon (s)
LATITUDES = numpy.radians([0.0, 30.0, 60.0])
STEPS, DAYS = 1200, 200  # steps a lunar day, and days for the columns to settle
DZ, DEPTH = 2e-3, 2.0  # the top layers' thickness and the columns' depth (m)
HEAT_FLOW = 0.018  # W/m2, through the base

# The regolith at depth, and how it changes with temperature and with the Sun's height.
moon = properties.Properties(albedo=0.12, emissivity=0.95, density=1800.0, heat_capacity=600.0, conductivity=3.4e-3)
moon.compute_thermal_inertia()
moon.compute_diffusivity()
moon.radiative_conductivity = 2.7
moon.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
moon.albedo_incidence = (0.06, 0.25)

# Toward the surface it is looser: 1100 kg/m3 and 7.4e-4 W/m/K, over a scale of 6 cm.
z = core.Ground.graded_depths(DZ, DEPTH)
density = 1800.0 - 700.0 * numpy.exp(-z / 0.06)
conductivity = 3.4e-3 - (3.4e-3 - 7.4e-4) * (1800.0 - density) / 700.0
ground = core.Ground.graded(moon, len(LATITUDES), DZ, DEPTH, conductivity=conductivity, density=density)

# One column a latitude at the equinox: its normal, and the Sun going round the equator.
normals = numpy.stack([numpy.cos(LATITUDES), 0.0 * LATITUDES, numpy.sin(LATITUDES)], axis=1).astype(numpy.float32)
dt = DAY / STEPS
t = core.columns(ground.layers, len(LATITUDES), 250.0)
if GPU:
    from kalast._rs.tpm.gpu import GpuStepper

    stepper = GpuStepper(ground, ground.layers, len(LATITUDES), DZ, scheme="crank-nicolson")
    stepper.set_geometry(numpy.zeros_like(normals), normals)
    stepper.set_bottom_flux(HEAT_FLOW)
    stepper.upload(t)
else:
    stepper = core.Stepper("crank-nicolson")

surface = numpy.zeros((STEPS, len(LATITUDES)))
for day in range(DAYS):
    for k in range(STEPS):
        hour = 2.0 * numpy.pi * k / STEPS  # 0 at noon
        sun = numpy.array([numpy.cos(hour), numpy.sin(hour), 0.0])
        if GPU:
            if day == DAYS - 1:
                surface[k] = stepper.surface()
            stepper.step_sun((AU * sun).tolist(), float(AU), dt)
        else:
            surface[k] = t[0]
            stepper.step(t, core.insolation(1.0, normals @ sun, ground), ground, dt, DZ, bottom_flux=HEAT_FLOW)

print(f"{ground.layers} layers to {z[-1]:.2f} m, {STEPS} steps of {dt:.0f} s a lunar day, {DAYS} days, on the {'GPU' if GPU else 'CPU'}")
print("latitude    noon   midnight   minimum of the night (K)")
for j, latitude in enumerate(numpy.degrees(LATITUDES)):
    print(f"{latitude:8.0f}  {surface[0, j]:6.1f}     {surface[STEPS // 2, j]:6.1f}     {surface[:, j].min():6.1f}")
print(" Diviner   385.0      101.0       95.0   at the equator")
