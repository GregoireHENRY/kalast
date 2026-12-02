# The Moon of Hayne et al. (2017) in kalast, against Diviner and Apollo (plan item P1.25)

23 November 2026, the evening of the PhD committee's meeting. The committee asked where the model is
compared with data ("analytical validation is just validating the heat conduction [...] Can we
explain Moon data?"). The engine has had what the Moon needs since 19 to 22 November: a ground whose
properties change with depth and with temperature, graded layers, a heat flow at the base, implicit
steps. This is the first run of it against measurements.

## The model

`moon_hayne.py`, beside this note: the standard regolith of Hayne et al. (2017, table A1), one
column a latitude, on `core.Stepper` with a `core.Ground`.

| | |
|---|---|
| Sunlight | 1361 W/m2 at 1 au, equinox, a lunar day of 29.5306 d |
| Albedo | 0.12 at normal incidence, `A0 + 0.06 (i / 45 deg)^3 + 0.25 (i / 90 deg)^8` |
| Emissivity | 0.95 |
| Density | 1100 kg/m3 at the surface to 1800 at depth, e-folding 0.06 m |
| Conductivity | `K_c (1 + 2.7 (T / 350)^3)`, `K_c` from 7.4e-4 to 3.4e-3 W/m/K with the density |
| Heat capacity | the polynomial of the lunar samples (`heat_capacity_polynomial`) |
| Base | a heat flow of 0.018 W/m2 |
| Grid | `Ground.graded`: three layers of 1 mm, then each 1.2 times the one above, 35 layers to 1.9 m |
| Step | Crank-Nicolson, 2400 steps a lunar day (1063 s, 70 times the explicit limit of 15 s), 2000 days |

The albedo's change with incidence is in the script, which gives the stepper the absorbed flux: the
engine has no such law yet.

## Against the measurements (their table A2)

![The lunar equator through a day, the night at three latitudes, the day's mean against depth](moon_hayne.png)

| | measured | kalast | difference |
|---|---|---|---|
| Equator, noon (Diviner; Vasavada et al. 2012) | 385 K | 385.2 K | +0.2 K |
| Equator, midnight | 101 K | 100.2 K | -0.8 K |
| Equator, minimum of the night | 95 K | 93.7 K | -1.3 K |
| Apollo 17, 20 N: day's mean at the surface (Keihm & Langseth 1973) | 216 ± 5 K | 207.1 K | -8.9 K |
| Apollo 17: day's mean at 1.30 m | 256 ± 5 K | 249.3 K | -6.7 K |
| Apollo 17: 1.30 m minus surface | 40 K | 42.2 K | +2.2 K |
| Apollo 15, 26 N: day's mean at the surface | 211 ± 5 K | 204.5 K | -6.5 K |
| Apollo 15: day's mean at 0.83 m | 252 ± 5 K | 243.9 K | -8.1 K |
| Apollo 15: 0.83 m minus surface | 41 K | 39.4 K | -1.6 K |

- **Diviner's equator is matched within 1.3 K**, noon to the end of the night.
- **The ground is 40 K warmer at depth than at the surface on average**, as Apollo's probes found,
  within 2 K. It comes from the conductivity growing with temperature: the ground takes heat in by
  day more easily than it gives it back at night. A model with constant properties has the same mean
  at every depth, but for the heat flow.
- **The means themselves are 7 to 9 K under Apollo's**, outside the 5 K of the measurements. Not
  explained. Hayne et al.'s own figure A1 shows their model on Apollo's points with these parameters;
  their figure A4 gives 93, 212 and 388 K for the surface's minimum, mean and maximum and 255 K at
  0.5 m, where this run has 93.7, 210.8, 385.2 and 252.8 K. A maximum of 388 K is above the 386.1 K
  of a surface in balance with 1361 W/m2 at albedo 0.12, so their run had more sunlight than this
  one (the Earth's distance through the year, perhaps); the conditions of their figure A1 are not
  given beyond "the Moon at 1.017 AU". To settle: the same case with their public code (`heat1d`),
  and the sites' own albedo.

## How well the run itself is converged

| | noon | midnight | minimum | mean, surface | mean, 1.30 m (20 N) |
|---|---|---|---|---|---|
| 600 steps a day, top layer 4 mm | 385.2 | 99.8 | 93.3 | 210.6 | 249.2 |
| 1200 | 385.2 | 99.8 | 93.3 | 210.6 | 249.2 |
| 2400 | 385.2 | 99.8 | 93.3 | 210.6 | 249.2 |
| 4800 | 385.2 | 99.7 | 93.3 | 210.6 | 249.2 |
| 2400, BDF2 | 385.2 | 99.8 | 93.3 | 210.6 | 249.2 |
| 2400, top layer 2 mm | 385.2 | 100.1 | 93.6 | 210.8 | 249.2 |
| 2400, top layer 1 mm | 385.2 | 100.2 | 93.7 | 210.8 | 249.3 |

The time step does not matter from 600 to 4800 steps a day (the implicit schemes, 2.6 to 21 times
the explicit limit of 202 s with 4 mm layers), nor the scheme. The top layer's thickness moves the night by 0.4 K from 4 mm to
1 mm, 0.1 K from 2 to 1. After 2000 days the day's mean no longer moves at any depth (under 1e-4 K a
day; after 600 days the base still cooled by 0.002 K a day). Over a day the surface absorbs what it
emits within 0.011 W/m2 with 1 mm layers (0.095 with 4 mm). 600 lunar days of five columns at 1200
steps a day took 3.3 s on the laptop.

## Open

- The 7 to 9 K under Apollo's means (above).
- The night's cooling curves at latitudes 0, 30 and 60 against Diviner's points (their figure A2):
  the points are to be read from the figure or taken from Diviner's gridded data.
- The same on the GPU (`GpuStepper` takes the same ground; within 0.003 K of the CPU on a graded
  ground with these laws in the tests).
- An albedo that changes with the incidence angle, in the engine.
- For the paper: the script moves to `paper-tpm/fig/src/` with the paper's figure style.
