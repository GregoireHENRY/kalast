# The Moon against `heat1d` and against Diviner's night (plan item P1.25)

2 December 2026. The note of 23 November (`notes/2026-11-23_moon_hayne/`) left two things open, each a download:
the same lunar case run with Hayne et al.'s own code, and the night's cooling at three latitudes against Diviner.
Greg, 2 December, of the downloads: "yes! this is important"; then "i said yes but also check what i have already at
gregoireh@atmos in home kalast archive folder". The committee (23 November) asked for the model against real data and
against other codes, with numbers.

Hayne et al. (2017) is the paper of the lunar regolith model (its appendix A: tables A1 and A2, figures A1 to A4).
Temperatures in K, depths in m. Local times are the Moon's clock: 12 is noon, 00 midnight, 06 sunrise at the equinox.

## Progress

- [x] `heat1d` cloned (version 0.4.1 of 26 October 2026), read, run in a Python environment of its own
- [x] The same case in the two codes: the equator and four other latitudes, each code on finer and finer layers
- [x] Why `heat1d`'s numbers differ, tested by changing two lines of its scheme at run time (its folder untouched)
- [x] Hayne et al.'s figure A4 (93, 212, 388 K, 255 K at 0.5 m): which run it is
- [x] The Apollo sites in both codes, with `heat1d`'s own choices one at a time
- [x] What atmos holds of Diviner: eleven tables, copied; what they give
- [x] Diviner's cumulative product from the PDS (six bands of latitude, 937 MB), reduced to curves at 0, 30 and 60 degrees
- [x] The night against Diviner: the published regolith temperatures and the bolometric ones
- [x] This note, its scripts, three figures

## In short

- **kalast and `heat1d` give the same Moon.** On Hayne et al.'s standard model (table A1, the equinox at 1 au), with
  both codes on fine layers, the surface temperatures differ by 0.21 K at most through the whole lunar day (0.11 K
  rms), and the day's mean from 0.5 to 1.3 m by 0.02 K. At 20, 26, 30 and 60 degrees of latitude: 0.09 to 0.14 K at
  night.
- **`heat1d` as it comes is 1.1 K colder at night than the solution of its own equations**, at every latitude, and 1.1
  to 3.0 K warmer at depth. On the grid the paper names for accuracy it is 1.2 K warmer at night. The cause is found
  and tested: its temperature gradient at the surface is written for equal layers, and its layers grow by 1.25 (it
  takes 87.5 % of the gradient). With the formula for unequal layers its night rises by 2.0 to 2.8 K, and with a fine
  top layer it is then kalast's within 0.15 K.
- **kalast needs no such care:** its night is the same within 0.05 K whether the layers grow by 1.2, 1.1 or 1.05, and
  from 1 mm to 0.25 mm at the top.
- **Figure A4 need not be an albedo of 0.10** (what the note of this morning read in it). `heat1d` left to itself
  puts noon at the Earth's perihelion, the Sun at 0.983 au, with a scale height of 0.07 m. kalast there: 93.1, 211.9,
  388.5 and 255.1 K for the figure's 93, 212, 388 and 255. The albedo stays 0.12.
- **Apollo's means: the two codes agree within 0.3 K, and both stay 2 to 6 K under the measurements** with the mare
  albedo (0.07) and table A1's law for its growth with incidence. `heat1d`'s own check passes because it changes three
  things: albedo 0.06, the growth with incidence halved with it, and the Sun 1.54 degrees north. The second counts
  most. With the growth scaled to an albedo of 0.07, kalast is within 0.2 K of Apollo 15's two means and within 2.4 K
  of Apollo 17's. What is left is the sites' photometry, not the conduction.
- **The night against Diviner, nothing fitted:** kalast with table A1 is 0.5 to 0.8 K above the published regolith
  temperatures at 0, 30 and 60 degrees (0.5 to 0.8 K rms over nine hours of night), and 0.7 to 1.2 K under Diviner's
  bolometric temperatures (which hold the rocks' warmth). That is the model's temperature set beside Diviner's as it
  is, as the paper does. Diviner's are brightness temperatures: read the same way (0.95^(1/4) of it, 1.3 K less at
  night), kalast is 0.4 to 0.8 K under the regolith temperatures. **Within 0.8 K either way.**
- **The scale height the night asks for depends on that reading:** 0.065 to 0.069 m as the paper compares, 0.053 to
  0.056 m as brightness temperatures. Table A1's 0.06 m is between the two.
- **By day Diviner is not a flat surface:** its bolometric temperature at noon is 3 to 8 K above the model's
  temperature (8 to 12 K above the model's brightness temperature), and 15 to 17 K above it at 09:00 and 15:00 at
  60 degrees. That is roughness seen from overhead: a case for the crater model.
- **atmos's eleven Diviner tables are ten minutes each, all at dawn or dusk.** They give four points in the dark,
  where kalast is within 0 to 6 K. The night curves needed the PDS product.

## 1. `heat1d`

### What it is and how it was run

`github.com/phayne/heat1d`, commit `5b73a6c` (26 October 2026), version 0.4.1: Python, C and MATLAB. The Python
package was run, from its folder (`~/data/heat1d/heat1d/python`), nothing installed and nothing changed in it, in an
environment of its own (numpy 1.26, astropy, numba, scipy; never kalast's). `heat1d_cases.py` beside this note runs
every case and keeps the last day (`runs/heat1d_*.npz`).

What it uses when nothing is asked (its `planets.Moon` and `Configurator`):

| | `heat1d` as it comes | Hayne et al. (2017) | kalast in these runs |
|---|---|---|---|
| Albedo, its growth with incidence | 0.12; a = 0.06, b = 0.25 | the same (table A1) | the same |
| Emissivity, heat flow, conductivities, densities, heat capacity | table A1's | | the same |
| Scale height H | **0.07 m** (0.06 in its validation) | "0 to > 0.2 m (avg. = 0.06 m)" | 0.06 m |
| The Sun | the Earth's orbit: **noon at perihelion, 0.983 au**; obliquity 1.54 deg | 1361 W/m2 at 1 au | 1 au, equinox |
| Layers | 19 nodes to 0.66 m; the top one 3.0 mm, each **1.25** times the one above (m = 10, n = 4, b = 20) | m = 10 with n = 5 usually; n = 20 "for improved accuracy" | 35 layers to 1.9 m; three of 1 mm, then 1.2 times |
| Step | explicit, at its stability limit: 2,135 s at first, about 1,480 a lunar day | explicit | Crank-Nicolson, 2,400 a day (1,063 s) |
| Start | its Fourier solver's periodic state, then 3 days stepped | 5 years stepped | 2,000 days stepped |
| Conductivity and heat capacity | recomputed when a temperature has moved by 1 K | each step | each step |

Its top layer is the day's skin depth over 2π m: `l_2pi` = 190 mm in the surface material at 600 J/kg/K, so 3.0 mm
for m = 10.

### The same case in the two codes

Table A1, the equinox at 1 au, the equator (`compare.txt`, section 1; every row is a run). "Night" is 18:30 to 05:30.

| | maximum | midnight | minimum | day's mean, surface | mean at 0.13 m | at 0.5 m | at 1.30 m | night, less kalast | whole day, rms / largest |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| **kalast**, top 0.5 mm, layers x1.1, 38,400 steps a day | 385.19 | 100.23 | 93.72 | 210.85 | 251.71 | 252.93 | 255.01 | | |
| kalast, the notes' grid (1 mm, x1.2, 2,400 steps) | 385.19 | 100.20 | 93.67 | 210.83 | 251.54 | 252.78 | 254.87 | -0.02 | 0.43 / 2.0 |
| `heat1d` as it comes (3 mm, x1.25) | 385.28 | 99.11 | 92.64 | 210.32 | 254.67 | 254.00 | | **-1.07** | 1.21 / 4.5 |
| `heat1d`, the paper's usual grid (m 10, n 5) | 385.26 | 99.68 | 93.18 | 210.61 | 254.41 | 253.83 | | -0.51 | 1.02 / 4.3 |
| `heat1d`, the paper's accurate grid (m 10, n 20) | 385.19 | 101.39 | 94.80 | 211.44 | 253.67 | 253.46 | | **+1.19** | 1.25 / 3.6 |
| `heat1d`, finer at the top only (m 40, n 4) | 385.31 | 97.32 | 91.01 | 209.38 | 253.33 | 253.48 | | -2.93 | 2.10 / 3.2 |
| **`heat1d`, fine** (m 80, n 100, b 60: 0.38 mm, x1.01) | 385.19 | 100.37 | 93.85 | 210.93 | 251.90 | 252.92 | 255.00 | **+0.15** | **0.11 / 0.21** |

- **Fine against fine, the two codes agree: 0.21 K at most at any moment of the day, 0.11 K rms**; 0.02 K on the
  day's mean at 0.5, 0.83 and 1.30 m, 0.2 K at 0.13 m. The maximum is the same to 0.01 K.
- kalast's largest differences in this table (2.0 K for the notes' grid) are within an hour of sunrise and of sunset
  and come from the step, not the layers: see "A remark on kalast's scripts" below. At night it is within 0.05 K of
  the finest run on every grid from 1 mm down, and 0.5 K under it with a top layer of 4 mm.
- The other latitudes (section 2 of `compare.txt`): `heat1d` as it comes is 1.09 to 1.12 K colder than kalast at
  night at 20, 26, 30 and 60 degrees; fine, 0.09 to 0.14 K warmer; on the paper's accurate grid 1.1 K (30 degrees) and
  0.8 K (60 degrees) warmer.

![heat1d less kalast through the day, the midnight temperature against the layers' growth, the day's mean against depth](moon_heat1d.png)

*a. `heat1d` less kalast at the equator through a lunar day, on three of `heat1d`'s grids. b. The equator's midnight
temperature against how fast the layers thicken with depth: `heat1d`'s moves by 3 K, kalast's by 0.02 K. c. The day's
mean temperature against depth: `heat1d` as it comes holds the state its Fourier solver starts from; stepped until
it repeats, it settles 5 K above kalast.*

### Where `heat1d`'s differences come from

Two lines of its scheme, each tested by putting another in its place at run time (`heat1d_gradient_test.py`; nothing
in `heat1d`'s folder is changed):

**1. The gradient at the surface.** `heat1d` balances the surface with the gradient `(-3 T0 + 4 T1 - T2) / (2 dz0)`
(the paper's equation A24). That is the three-point formula for two equal layers. `heat1d`'s layers grow by
`r = 1 + 1/n`, and for a straight profile the formula then gives `(3 - r) / 2` of the gradient: 87.5 % with n = 4,
90 % with n = 5, 97.5 % with n = 20. The night's surface is fed by that gradient, so it comes out cold, and refining
the top layer (m) does not mend it: it uncovers it.

| equator, midnight | as it is | with the formula for unequal layers | kalast |
|---|--:|--:|--:|
| m 10, n 4 (as it comes) | 99.11 | 101.14 | 100.23 |
| m 40, n 4 | 97.32 | 100.09 | |
| m 10, n 20 (the paper's accurate grid) | 101.37 | 101.76 | |
| m 40, n 20 | 100.07 | 100.60 | |

So as it comes `heat1d` holds two errors of opposite sign: 2.0 K too cold from the gradient, 0.9 K too warm from its
3 mm top layer. They leave it 1.1 K under. On the paper's accurate grid the first is small and the second is whole:
1.2 K over.

**2. The day's mean at depth.** `heat1d` takes the conductivity between two nodes at the upper node. Where the
temperature changes by tens of kelvins from one node to the next, that pumps too much heat down by day. Its default
start hides it: the Fourier solver's state is kept but for three days of stepping, and deep layers move over years.

| equator, day's mean at 0.5 m | |
|---|--:|
| kalast (fine) | 252.93 |
| `heat1d` fine, as it comes (Fourier start) | 252.92 |
| `heat1d` as it comes (Fourier start) | 254.00 |
| `heat1d` as it comes, stepped 30 years | 258.25 |
| `heat1d` m 40, n 4, stepped 60 years | 256.05 |
| `heat1d` m 40, n 50, stepped 60 years | 253.94 |
| `heat1d` as it comes, stepped 30 years, with the two nodes' mean conductivity and the gradient for unequal layers | 252.38 |
| `heat1d` m 40, n 4, the same two changes, stepped 30 years | 252.75 (midnight 100.27, minimum 93.75) |

With both lines changed, `heat1d`'s own scheme on layers growing by 1.25 gives kalast's Moon: 0.04 K at midnight and
at the minimum, 0.2 K at depth.

Smaller things, for the record: its output day at perihelion is one mean solar day, which stops 1 degree of hour
angle before the next noon (0.5 K on a day's mean taken over it); its Crank-Nicolson solver takes the explicit
step's size for the output day (1,479 steps here where the explicit takes 1,480); `equilibration_years` is not stepped
while `equil_solver` is the Fourier solver, which is the default.

This is what the public code does on 2 December 2026. The paper's own runs were made in 2017 with a code this note
has not seen; its figure A2 shows its model through Diviner's points with H = 0.06 m.

### Hayne et al.'s figure A4

The figure gives the standard model's profiles: minimum 93, mean 212 and maximum 388 K at the surface, 255 K at 0.5 m.
Table A1 at 1 au cannot reach 388 K (385.2 K at most). The note of this morning found that an albedo of 0.10 would
(94.0, 212.1, 387.4, 254.6). `heat1d` says otherwise: left to itself it puts noon at the Earth's perihelion.

| | minimum | mean | maximum | at 0.5 m |
|---|--:|--:|--:|--:|
| the figure | 93 | 212 | 388 | 255 |
| kalast, table A1 at 1 au | 93.7 | 210.8 | 385.2 | 252.8 |
| kalast, the Sun at 0.9833 au, H = 0.06 m | 94.1 | 212.4 | 388.5 | 255.3 |
| **kalast, the Sun at 0.9833 au, H = 0.07 m (`heat1d`'s defaults)** | **93.1** | **211.9** | **388.5** | **255.1** |
| `heat1d`, its defaults, fine layers | 93.2 | 211.4 | 388.5 | 255.2 |
| `heat1d` as it comes | 91.8 | 210.7 | 388.6 | 256.2 |

- **The figure fits the code's default run: the albedo 0.12, the Sun 1.7 % nearer** (3.4 % more sunlight), all four
  numbers within 0.5 K. The albedo of 0.10 at 1 au fits them within 1.0 K: the numbers alone do not choose, the
  code's defaults do.
- For the paper: quote table A2's constraints, not figure A4, or say at what distance.

### The Apollo sites

The day's mean at the surface and at depth, less the measured (Keihm & Langseth 1973, ± 5 K; the paper's table A2:
216 and 256 K at 20 N, surface and 130 cm; 211 and 252 K at 26 N, surface and 83 cm). The equinox at 1 au unless said.

| | Apollo 17 surface | at 1.30 m | Apollo 15 surface | at 0.83 m |
|---|--:|--:|--:|--:|
| kalast, table A1 as it is (albedo 0.12) | -8.9 | -6.7 | -6.5 | -8.1 |
| kalast, albedo 0.07 (mare) | -5.8 | -2.2 | -3.4 | -3.6 |
| `heat1d` (fine), albedo 0.07 | -5.6 | -2.1 | -3.3 | -3.4 |
| kalast, albedo 0.06 | -5.2 | -1.4 | -2.8 | -2.7 |
| **kalast, albedo 0.07, its growth with incidence scaled by 0.07 / 0.12** | **-2.4** | **+1.2** | **+0.2** | **+0.2** |
| kalast, albedo 0.06, growth scaled by 0.06 / 0.12 | -1.2 | +2.7 | +1.4 | +1.8 |
| `heat1d` (fine), the same | -1.1 | +2.9 | +1.5 | +2.0 |
| kalast, the same with the Sun 1.54 deg north (`heat1d`'s validation) | 0.0 | +4.1 | +3.0 | +3.7 |
| `heat1d` (fine), its validation's settings | -0.1 | +4.4 | +2.9 | +3.9 |

- **On the same settings the two codes agree within 0.3 K at both sites, surface and depth.** `heat1d` does not
  explain what the notes left: with the mare albedo and table A1's law it is 2 to 6 K under Apollo's means as kalast
  is.
- **`heat1d`'s own validation passes by three choices that are not in table A1** (`python/heat1d/validation.py`):
  - the albedo at normal incidence 0.06 ("slightly below the mare average of 0.07");
  - the two coefficients of the growth with incidence scaled with the albedo: a = 0.03, b = 0.125 in place of 0.06 and
    0.25. Its reason: they were fitted for the highlands, and added whole to a dark surface they raise its albedo too
    much. This is the largest of the three: about 4 K, where the albedo's 0.01 is 0.6 to 0.9 K;
  - noon where the Earth is at 1 au, which is where the Moon's whole obliquity tips the north to the Sun: 1.2 to 1.9 K
    at 20 to 26 N.
- Two slips in that validation, to know if its numbers are quoted: it reads Apollo 17's depth as 0.13 m where the
  paper has 130 cm, and its grid for the sites ends at 1.02 m.
- **What this leaves for the paper:** the conduction is not in doubt (two codes, 0.3 K). The 2 to 6 K are the sites'
  photometry: 0.06 or 0.07, and above all how the albedo of mare ground grows with incidence. Scaled with the albedo,
  kalast is within 2.4 K of all four means. Which law to state is Greg's to decide; the paper's figure A1 shows the
  model on the points and says only "all model parameters are from table A1, with the Moon at 1.017 au".

![The day's mean temperature against depth at the two Apollo sites](moon_apollo.png)

*kalast at the latitudes of Apollo 17 and 15 with four readings of the sites' albedo, and the probes' means.*

## 2. Diviner

### What atmos holds

`gregoireh@atmos:~/kalast/data/diviner/`: eleven RDR tables, `200912210000_RDR.TAB` to `200912310000_RDR.TAB`, 303 MB
each, copied to `~/data/diviner/` (3.2 GB). Each is ten minutes of data, the first ten minutes of a day from 21 to
31 December 2009: 885,843 rows, nine channels of 21 detectors. LRO's orbit then lay over the terminator: every
crossing is at local time 06:00 to 06:37 or 18:01 to 18:31, the Sun 81 to 96 degrees from the zenith. Of the ten
crossings of latitudes 0, ±30 and ±60, four are in the dark with a scatter of 3 to 7 K; the six others have sunlit
ground in them (9 to 45 K of scatter).

| crossing (21 to 31 December 2009, the Sun at 0.982 au, 0.6 deg south) | Diviner, channels 7 and 8 | kalast |
|---|--:|--:|
| 60 N at 06:01, just before sunrise | 82.5 ± 3.1, 81.0 ± 2.9 | 82.4 |
| 30 S at 18:31 | 114.2 ± 3.1, 112.5 ± 3.0 | 117.8 |
| 60 N at 18:11 | 103.3 ± 6.8, 101.7 ± 6.5 | 108.2 |
| 30 N at 18:01, the Sun on the horizon | 122.1 ± 3.6, 120.3 ± 3.6 | 125.3 (153.5 a quarter of an hour before, 120.0 after) |

Within 0 to 6 K, kalast warmer at dusk. It is a weak check: one longitude each, on ground that cools by 30 K in half
an hour of local time. **These tables cannot give the night's curve.**

### The two products used

- **Diviner's regolith temperatures**, nine points a night at 0, 30 and 60 degrees, from 20:30 to 04:30: the points
  of the paper's figure A2 ("nighttime Diviner regolith temperature data, selected from the 128 ppd gridded data
  set"; rock-free temperatures in the sense of Bandfield et al. 2011). `heat1d` ships them
  (`data/diviner_regtemp_lat00.csv`, `lat30`, `lat60`), read from the figure.
- **Diviner's Global Cumulative Product** (Williams et al. 2017; PDS data set `LRO-L-DLRE-5-GCP-V1.0`): every nadir
  observation from 5 July 2009 to 1 April 2015, averaged in tiles of 0.5 degree and a quarter of an hour of local time;
  channels 3 to 9 and the bolometric brightness temperature. Six bands of latitude downloaded (937 MB).
  `diviner_gcp.py` takes the tiles within 1 degree of 0, 30 N and 60 N and, for each quarter of an hour, their median
  over longitude: 1,300 to 2,600 tiles each.

### The night at three latitudes

kalast (fine layers) less Diviner, in K. Nothing is fitted: table A1's regolith, then one parameter moved at a time.

| | equator | 30 N | 60 N |
|---|--:|--:|--:|
| **Regolith temperatures (nine points, 20:30 to 04:30): mean / rms** | | | |
| kalast, table A1 (H = 0.06 m) | **+0.71 / 0.73** | **+0.48 / 0.50** | **+0.76 / 0.83** |
| kalast, H = 0.07 m | -0.33 / 0.36 | -0.53 / 0.55 | -0.13 / 0.37 |
| kalast, H = 0.05 m; 0.08 m | +1.89; -1.16 | +1.62; -1.33 | +1.77; -0.84 |
| kalast, the surface conductivity -20 %; +20 % | -0.75; +1.85 | -0.95; +1.59 | -0.53; +1.77 |
| kalast, the conductivity at depth -20 %; +20 % | -1.18; +2.33 | -1.35; +2.04 | -0.84; +2.12 |
| the H at which kalast's mean difference is nought | 0.067 m | 0.065 m | 0.069 m |
| **the same points, kalast as a brightness temperature** (0.95^(1/4) T): table A1 | **-0.57** | **-0.77** | **-0.37** |
| H = 0.05 m; 0.07 m | +0.59; -1.60 | +0.36; -1.77 | +0.63; -1.25 |
| the H of no mean difference | 0.055 m | 0.053 m | 0.056 m |
| `heat1d` as it comes (H = 0.06 m) | -0.40 / 0.43 | -0.66 / 0.68 | -0.39 / 0.53 |
| `heat1d`, the paper's accurate grid | +1.86 / 1.86 | +1.53 / 1.54 | +1.54 / 1.58 |
| `heat1d`, fine | +0.84 / 0.85 | +0.59 / 0.61 | +0.84 / 0.90 |
| **Cumulative product, 19:00 to 05:00, table A1: mean** | | | |
| bolometric | -1.03 | -1.19 | -0.68 |
| bolometric, kalast as a brightness temperature | -2.32 | -2.45 | -1.82 |
| channel 6 (13 to 23 µm) | -2.85 | -3.03 | -3.09 |
| channel 7 (25 to 41 µm) | -0.52 | -0.79 | -0.80 |
| channel 8 (50 to 100 µm) | +1.05 | +0.86 | +0.71 |
| the tiles' spread over longitude (16th to 84th percentile) | 2.1 | 2.3 | 3.8 |
| **Single times, bolometric, table A1** | | | |
| midnight (Diviner 101.5, 99.1, 89.0) | -1.24 | -1.38 | -0.84 |
| 04:30 to 05:30 (Diviner 95.2, 92.9, 83.5) | -0.68 | -0.71 | -0.24 |

![The night at three latitudes against Diviner](moon_diviner.png)

*a. kalast at latitudes 0, 30 and 60 through the night, with table A1's regolith and with a scale height of 0.07 m;
Diviner's regolith temperatures (points) and its bolometric temperatures (dotted, with the spread over longitude).
b. kalast less the regolith temperatures.*

- **With the published regolith and nothing fitted, kalast follows the night within 0.5 to 0.8 K at three latitudes**,
  a little warm. The cooling's shape is right: the difference changes by 0.5 K at most in nine hours at 0 and
  30 degrees.
- **Which temperature is compared** (`compare.txt`, section 7). The rows above set kalast's surface temperature
  beside Diviner's as it is: that is what Hayne et al. (2017) and `heat1d` do. Diviner's are brightness
  temperatures. A grey surface of emissivity 0.95 at temperature T sends out what a black body sends at
  0.95^(1/4) T = 0.9873 T: 1.3 K less at 100 K, 4.9 K less at 385 K. Read so, kalast is 0.4 to 0.8 K under the
  regolith temperatures in place of 0.5 to 0.8 K over. Either way within 0.8 K; the paper has to say which it
  compares.
- **Diviner's two temperatures are 1.7 K apart at the equator at night**, the bolometric above the regolith's. The
  usual reading (Bandfield et al. 2011): rocks stay warm, and each channel reads a different mix (channel 6 is 3.9 K
  above channel 8 here). A model of regolith alone belongs with the regolith temperature or a little above it.
- Table A2's "101 K at midnight, 95 K before sunrise" (Vasavada et al. 2012) are bolometric: the product gives 101.5
  and 95.2. kalast: 100.2 and 93.7 at the minimum (94.5 from 04:30 to 05:30).
- **What the night says of the regolith:** a kelvin of night is 0.01 m of scale height, or 15 % of the surface
  conductivity, or 11 % of the deep one; the night alone does not tell them apart (the three move the whole curve
  together). Holding the paper's conductivities, the regolith temperatures ask for H = 0.065 to 0.069 m compared as
  the paper compares, 0.053 to 0.056 m as brightness temperatures. Table A1 has 0.06 m; the paper's abstract gives the
  Moon's mean as "~7 cm".
- **A fitted parameter carries its solver's error:** 1 K of night is 0.01 m of H. `heat1d` as it comes (1.1 K cold)
  fits the same points with H = 0.06 m to 0.4 to 0.7 K rms (its documentation says 0.3 K); on the grid the paper names
  for its fit (m = 10, n = 20) today's `heat1d` runs 1.2 K warm and is 1.5 to 1.9 K over them. Which grid and which
  code made the paper's fit cannot be told from here.

### The day

| bolometric, Diviner and kalast (table A1) | equator | 30 N | 60 N |
|---|--:|--:|--:|
| noon | 390.8, 385.1 (-5.6) | 372.9, 369.6 (-3.3) | 316.8, 308.5 (-8.3) |
| 09:00 | 351.9, 345.7 (-6.1) | 338.5, 329.7 (-8.8) | 289.0, 271.5 (-17.5) |
| 15:00 | 353.3, 347.8 (-5.5) | 338.1, 331.8 (-6.3) | 289.3, 273.9 (-15.4) |

- A flat surface is 3 to 8 K under Diviner at noon and 15 to 17 K under it in the morning and afternoon at 60 degrees.
  As a brightness temperature the model is lower still: 380.2, 364.8 and 304.5 K at noon, 10.5, 8.0 and 12.2 K under
  Diviner. Diviner looks straight down on a rough surface: at noon near the equator it looks along the sunlight
  (thermal beaming), and under a low Sun it sees the slopes that face the Sun.
- At the equator's noon the product's median, 390.8 K, is 5.8 K above table A2's 385 K as well. A smooth grey surface
  in balance with the Sun cannot be brighter than 381.2 K there at an albedo of 0.12, whatever its emissivity: the
  385 K of the lunar models is a temperature, set beside a brightness temperature.
- This is the measurement the crater model (the plan's E6, `kalast.tpm.roughness.CraterColumns`) can be held to: one
  roughness for 09:00, noon and 15:00 at three latitudes. Not run here.
- The albedo's growth with incidence in table A1 (a and b, "best fit constants" in the paper) was fitted with flat
  models: it may stand partly for roughness. My reading, to check before the paper has both a law and craters.

## 3. Numbers for the paper

| statement | number | from |
|---|---|---|
| kalast against `heat1d` 0.4.1, Hayne et al.'s standard Moon, fine layers in both | 0.21 K at most through the lunar day, 0.11 K rms; the day's mean at 0.5 to 1.3 m within 0.02 K | section 1 |
| the same at latitudes 20 to 60, at night | 0.09 to 0.14 K | `compare.txt` 2 |
| `heat1d` on its default grid against the same solution | 1.1 K colder at night at every latitude; +1.1 K at 0.5 m | section 1 |
| kalast's own convergence at night | 0.05 K from a top layer of 1 mm down; 0.02 K whatever the layers' growth (1.05 to 1.2) | `compare.txt` 1 |
| table A2: equator's noon, midnight, minimum (385, 101, 95) | 385.2, 100.2, 93.7 | |
| Diviner's regolith temperatures, the night at 0, 30, 60 degrees, table A1, nothing fitted | +0.7, +0.5, +0.8 K (0.5 to 0.8 K rms) | section 2 |
| the same, kalast as a brightness temperature (emissivity 0.95) | -0.6, -0.8, -0.4 K | section 2 |
| Diviner's bolometric temperatures, 19:00 to 05:00 | -1.0, -1.2, -0.7 K | section 2 |
| the same with H = 0.07 m | -0.3, -0.5, -0.1 K against the regolith temperatures | section 2 |
| Apollo 15 and 17, the day's means, mare albedo 0.07, table A1's law | 2.2 to 5.8 K under (± 5 K) | section 1 |
| the same, the law scaled to the albedo | within 0.2 K at Apollo 15, 2.4 K at Apollo 17 | section 1 |
| 1.30 m (0.83 m) warmer than the surface on average | 43.5 K for 40 (40.9 K for 41), albedo 0.07 | `compare.txt` 4 |

## A remark on kalast's scripts

Nothing wrong was found in kalast. One thing in how the lunar scripts drive it: a step takes one value of the
sunlight, and `moon_hayne.py`, `moon.py` and `examples/moon/equator.py` take it where the step begins. Within an hour
of sunrise and of sunset, where the surface moves by kelvins a minute, the curve is then late:

| equator, against 38,400 steps a day | largest difference | at night |
|---|--:|--:|
| 2,400 steps, the Sun at the step's start (the notes) | 2.1 K (just after sunrise) | 0.03 K |
| 2,400 steps, the Sun at mid-step | 1.0 K | 0.01 K |
| 4,800, mid-step | 0.5 K | 0.01 K |
| 9,600, mid-step | 0.2 K | 0.00 K |

First order in the step either way. Noon, the night and the means do not feel it. For a figure that shows sunrise:
the Sun at mid-step (`kalast_moon.py --sun middle`) and 9,600 steps a day.

For scale, not a benchmark: 2,000 lunar days of five columns of 35 layers (4.8 million Crank-Nicolson steps) take
kalast 14 s from Python; `heat1d`'s Python takes 16 s for 30 years of one column on its default grid (0.55 million
explicit steps).

## Open

- Which temperature the paper compares with Diviner: the model's, as Hayne et al. do, or its brightness temperature
  (1.3 K apart at night, 4.9 K at noon). kalast has the band radiance for the second (`kalast.tpm.radiance`).
- Which albedo law the paper states for the Apollo sites (Greg). A source for mare ground's growth with incidence
  would settle it better than either code.
- The day against Diviner with the crater model (above): the strongest test of roughness with real data that is at
  hand, and the data are on the laptop now.
- 30 and 60 degrees south, and each latitude split into mare and highland: four more bands (624 MB), not downloaded
  (the download was kept near 1 GB).
- The regolith temperatures here are nine points read from a figure. The gridded rock-free temperatures themselves
  (Bandfield et al.; the PDS's level 3 products) would give every local time and longitude: larger, not looked at.
- `heat1d`'s authors may want the two lines (the gradient on unequal layers, the conductivity between nodes): Greg's
  to send or not.
- The plan's optional Schorghofer case stays undone.

## Downloads and copies

| what | from | size | where |
|---|---|--:|---|
| `heat1d` (with its history, its documents, the paper's PDF and the Diviner points) | `https://github.com/phayne/heat1d` (git clone), commit `5b73a6c1ba5047f59f6210185b37539e46e68136` | 34 MB | `~/data/heat1d/heat1d/` |
| its Python dependencies: numpy 1.26.4, astropy 7.2.4, numba 0.68.1, scipy 1.17.1, matplotlib, pyyaml, click | PyPI (pip) | 458 MB | scratch, can go: `/private/tmp/claude-501/-Users-gregoireh-projects-kalast/d04e9fde-8291-45a3-ada3-973b3c74e259/scratchpad/moon/heat1d_venv` |
| Diviner's cumulative product: `global_cumul_avg_cyl_{00n10n,10s00s,20n30n,30n40n,50n60n,60n70n}_002.tab` (156,211,313 bytes each), their `.lbl`, `dlre_gcp.fmt` | `https://pds-geosciences.wustl.edu/lro/urn-nasa-pds-lro_diviner_derived1/data_derived_gcp/` and `.../label/` | 937 MB | `~/data/diviner/gcp/` |
| the eleven RDR tables (a copy, not from the internet) | `gregoireh@atmos-rob.oma.be:kalast/data/diviner/` (rsync; atmos untouched) | 3.2 GB | `~/data/diviner/` |

## Files, and how to run

| | |
|---|---|
| `kalast_moon.py` | kalast's run, every setting an option; `runs/kalast_<name>.npz` |
| `heat1d_cases.py` | every `heat1d` case of this note; `runs/heat1d_<name>.npz`, `runs/heat1d_*.log` (in these logs a depth below a grid's base shows the base's value) |
| `heat1d_gradient_test.py` | the two lines of `heat1d`'s scheme changed at run time; `runs/heat1d_gradient_test.log` |
| `diviner_gcp.py` | the cumulative product reduced to curves; `runs/diviner_gcp.npz` |
| `runs.sh` | every run by its name, and the reduction of the eleven RDR tables (`runs/diviner_rdr.txt`) |
| `compare.py`, `compare.txt` | every table of this note |
| `figures.py` | `moon_heat1d.png`, `moon_diviner.png`, `moon_apollo.png` |

```sh
cd notes/2026-12-02_moon_heat1d_diviner
sh runs.sh kalast          # kalast's runs, about 20 min (the notes' own run: 14 s)
python3.12 -m venv /tmp/heat1d_venv        # an environment for heat1d, anywhere outside kalast's
/tmp/heat1d_venv/bin/pip install "numpy<2" astropy pyyaml matplotlib scipy click numba
sh runs.sh heat1d /tmp/heat1d_venv/bin/python     # about 45 min: two runs of 11 and 16 min are in it
sh runs.sh diviner         # the cumulative product and the eleven tables
sh runs.sh tables          # compare.txt and the figures
```

`runs/` holds the last day of each run (22 MB of `.npz`): the tables and figures are made from it, and `runs.sh`
makes it again. `.gitignore` beside this note keeps the `.npz` out of a commit; the logs and `compare.txt` are text.
