# What the notes of November still listed as open, finished

2 December 2026. The user, quoting the "Not done" and "Open" lists of `notes/2026-11-19_tpm_bottom_flux/`,
`notes/2026-11-22_tpm_stepper/` and `notes/2026-11-23_tpm_view_factor_exact/`: "finish all the above not done and
still open". Most of those lists had been done on 23 and 24 November and not written back; what each line became is
in `notes/2026-12-02_status/README.md`, section 3. This note is what was really left, done today, each on the CPU and
on the GPU.

## Progress

- [x] The lists read against the code: what was left.
- [x] One material takes the laws a ground takes (`Properties` with `k(T)`, `c(T)`), CPU and GPU.
- [x] An albedo that grows with the Sun's angle of incidence, CPU and GPU.
- [x] A graded ground of a material that changes with depth.
- [x] E7, the rest: the sunlight a surface reflects in the band, and a rough surface in the thermal image, CPU and
      GPU.
- [x] The engine builds in double precision, and its thermal tests run that way.
- [x] The GPU's five schemes against the CPU's, timed.
- [x] The Moon: on the GPU, with the sites' own albedo, and as an example (`examples/moon/equator.py`).
- [x] Found on the way and mended: the GPU lost every change under a float's spacing (below).
- [x] Docs (`docs/API.md`), changelog, timeline, the papers' plan, commit.

## What was left

| From | The line | What it became |
|---|---|---|
| 22 Nov | "`Properties` has no laws" | one material takes them (below) |
| 22 Nov | "The crate does not build in float64" | the engine does, without the UI app (below) |
| 22 Nov | "A benchmark of the GPU's schemes against the CPU's: not measured yet" | measured, on the laptop (below) |
| 19 Nov | "No example uses it yet" (the heat flow at the base) | `examples/moon/equator.py` |
| 23 Nov, the Moon | "An albedo that changes with the incidence angle, in the engine" | `albedo_incidence` (below) |
| 23 Nov, the Moon | "The same on the GPU" | done (below) |
| 23 Nov, the Moon | "The 7 to 9 K under Apollo's means" | half of it is the sites' albedo (below); `heat1d` not run |
| 24 Nov | E7: "the reflected sunlight in the band and the roughness correction in the image itself are open" | `radiance.observed`, `GpuObserved` (below) |
| 22 Nov | the old Python BDF2's first step, "to settle" | kept, so that `implicit.Solver` gives what it gave; `implicit.py` says so |

## One material takes the laws a ground takes

`Properties` has `laws`, as a `Ground` has: `prop.radiative_conductivity`, `prop.heat_capacity_polynomial` and
`prop.stability_maxdt(dz, temperatures=(lowest, highest))` from Python. No second code path: a material whose laws
change it with temperature is read as the ground of one material that it is (`GroundView::of`, a view of its five
numbers, nothing allocated), wherever a step takes `&prop`. Without laws it takes the path it took, to the bit.
A `Ground` made from a `Properties` has its laws.

| Test | Result |
|---|---|
| Every scheme, the material against a `Ground` of it, 60 steps (Rust and Python) | the same to the bit |
| The same against the material without laws | apart by more than 0.5 K: the laws are read |
| The GPU against the CPU, the Moon's laws, a heat flow at the base, 400 steps, five schemes | within 0.00006 to 0.00008 K |
| A material whose conductivity was never computed | refused, as before |

## An albedo that grows with the angle of incidence

`Laws.albedo = [a, b]`, `albedo_incidence = (a, b)` on a `Properties` or a `Ground`:

```text
A(i) = A0 + a (i / 45 deg)^3 + b (i / 90 deg)^8
```

`A0` the albedo at normal incidence (Keihm 1984; Hayne et al. 2017, equation A8, where `a` = 0.06 and `b` = 0.25:
`Laws::MOON_ALBEDO`). The Moon's 0.12 becomes 0.18 at 45 degrees and 0.85 at the horizon.

- Read where the engine turns the Sun's direction into sunlight: `core.solar_bc`, the new `core.insolation(dau,
  cosi, prop, lit=None)` (what each facet absorbs, W/m2, for a step that takes a flux), and on the GPU
  `GpuStepper.step_sun` and `insolate` (`shaders/tpm_stepper_sun.wgsl`).
- Without a law the albedo is the one given, to the bit.
- **Left as it was:** what facets send to one another (`exchange`) and the craters of a rough surface take the
  albedo at normal incidence. The exchange inside the GPU's loop reads each facet's sunlight from what it absorbs
  over `1 - A`, one albedo a facet, so it refuses a body with the law and says so.

| Test | Result |
|---|---|
| The law at 0, 45 and 90 degrees | 0.12, 0.181, 0.85 |
| `solar_bc` against `flux_bc` given `insolation`, a material and a ground with each facet's albedo | the same to the bit |
| The GPU's `step_sun` with the law against the CPU given `insolation`, 100 steps, facets from facing the Sun to 86 degrees | within 0.00006 K |

**Since (the same evening): the exchange follows the law.** The user, on the paper's note that "a facet absorbs
1 - A(i) of the direct sunlight and scatters A0 of it to the others: the two do not add up to one", to decide
between the law in the radiosity as well and the law kept to convex bodies: "im not sure to understand, but yeah we
dont limit ourself to convex bodies". In plain words: with the law a facet reflects more of a low Sun. The engine
took that into account for what the facet keeps, and still sent on to its neighbours only the share of the
albedo at normal incidence, so on a concave shape some of the light was neither absorbed nor passed on.

- **Now what a facet does not absorb of the direct sunlight is what it scatters**, `A(i)` of it. What arrives from
  the other facets comes from every side and keeps the albedo at normal incidence, absorbed and scattered alike.
- CPU: `core.albedo_at(cosi, prop)` gives each facet's albedo at the Sun's incidence, and
  `exchange.absorbed(..., incident_albedo=...)` (`exchange::absorbed_with`) scatters the direct sunlight by it.
- GPU: `GpuExchange.absorbed(..., incident_albedo=...)` the same, and the exchange inside the GPU's loop by itself:
  the stepper's sunlight pass (`insolate`) now writes the sunlight falling on each facet beside what the facet
  absorbs of it, and the exchange takes what the facet scatters as the first less the second. It no longer
  refuses a body with the law (it still does if the flux came from the host and not from `insolate`).
- Inside a crater of a rough surface the albedo stays the one at normal incidence: absorbed and scattered by the
  same number there, so nothing is lost; the law is not applied at that scale.
- The browser's Python has both (`albedo_at`, `incident_albedo`).

| Test | Result |
|---|---|
| Light let into a closed box, the Moon's law, facets lit at 0 to 84 degrees of incidence | 1041.30 W absorbed of 1041.30 W let in; with the direct sunlight scattered by the albedo at normal incidence, as before: 910.66 W, 12.5 % missing |
| `GpuExchange.absorbed` with an albedo for the direct sunlight against the CPU's, 2,000 facets | 2.7e-7 of the largest flux |
| Two plates under a Sun at 70 degrees with the law (the lit plate's albedo 0.563), 200 steps, the GPU's loop against the host's | the same temperatures (0.0000 K); the plate facing away at 192.4 K |
| Without a law | as before, to the bit (the albedo is its own albedo for the direct sunlight) |

## A graded ground of a material that changes with depth

`Ground.graded` made a graded column of one material; a script that wanted the Moon's regolith, denser and more
conductive with depth, had to find the layers' widths back from the arrays and put them into its own. Now:

```python
z = core.Ground.graded_depths(dz, 2.0)                     # the layers' depths (m), the surface at 0
density = 1800.0 - 700.0 * numpy.exp(-z / 0.06)
conductivity = 3.4e-3 - (3.4e-3 - 7.4e-4) * (1800.0 - density) / 700.0
ground = core.Ground.graded(moon, facets, dz, 2.0, conductivity=conductivity, density=density)
```

`Ground::graded_widths`, `graded_depths` and `graded_with` in Rust; the values are the material's own at each
depth, and the widths are put into them there.

## E7, the rest: what an observer receives

The thermal image and the disc's flux (24 November) took each facet's radiance as given. Two things of the plan's
E7 were left to the script: the sunlight the surface reflects in the band, and the roughness correction.

```text
L = R L_T + rho E mu0 lit / pi
```

`L_T` the band radiance of the facet's temperature, `R` Kuehrt's correction for its incidence, emission and azimuth,
and the last term what a Lambertian facet of reflectance `rho` sends back of the Sun's irradiance `E` in the band.

- **CPU:** `tpm::observe::observed`, `kalast.tpm.radiance.observed(normals, thermal, sun, det, crater=None,
  irradiance=0, reflectance=None, lit=None, max_emission_deg=75, max_incidence_deg=85)`. Its result goes to
  `thermal_image`, `disc_flux` or `sim.request_thermal_image`.
- **GPU:** `tpm::gpu_observe::GpuObserved`, `kalast._rs.tpm.gpu.GpuObserved(radiance, normals)`: a second entry of
  `shaders/tpm_kuehrt.wgsl`, which reads the band radiance where a `GpuRadiance` leaves it and the lit shares where a
  `GpuStepper` holds them (the renderer's shadows, `sim.shadows_into`). `sim.request_thermal_image([seen])` takes
  it as it takes a `GpuRadiance`: from the stepper's temperatures to the image nothing crosses to the host.
- **The Sun in a band:** `Band::solar_irradiance(dau, temperature)`, `BandRadiance.solar_irradiance(dau)`: a
  black body of the Sun's nominal radius. At 5772 K it gives 1361 W/m2 over every wavelength (within 0.2 % from 0.1
  to 1000 micrometres); in the thermal infrared the Sun is some 5000 K bright, 15 % less.

**How much the reflected sunlight is**, a reflectance of 0.1 with the Sun overhead at 1.2 au, against the emission
of the same surface:

| Band | Sun's irradiance (W/m2) | reflected (W/m2/sr) | of the emission at 350 K | at 250 K | at 150 K |
|---|--:|--:|--:|--:|--:|
| 8 to 14 micrometres | 1.05 | 0.033 | 0.03 % | 0.17 % | 5 % |
| 3 to 5 micrometres | 15.2 | 0.48 | 6 % | 2.5 times | (all of it) |
| 1 to 2.5 micrometres | 235 | 7.5 | 500 times | (all of it) | (all of it) |

In a band like TIRI's it is under 0.2 % wherever the Sun shines on warm ground. From 5 micrometres down it counts.

**The correction needs a bound on the incidence too.** Found by the first test: on a sphere the disc's flux came out
11 times too high. Kuehrt's ratio compares a cratered facet with a flat one, both at instantaneous equilibrium.
Toward the terminator the flat one goes cold and the ratio runs away, while the ground of a thermal model keeps its
heat:

| emission | incidence 0 | 30 | 60 | 75 | 80 | 85 | 88 | 89.5 degrees |
|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 0 | 1.125 | 1.101 | 0.958 | 0.823 | 0.769 | 0.717 | 0.712 | 1.42 |
| 30 | 1.102 | 1.083 | 0.959 | 0.853 | 0.831 | 0.851 | 1.164 | 11.9 |
| 60 | 0.969 | 0.964 | 0.974 | 1.001 | 1.046 | 1.241 | 2.198 | 32.9 |

(Hemispheres over 0.6 of the surface, 10.3 micrometres, azimuth 90 degrees.) Steady to 85 degrees, then not. So the
correction is applied under 75 degrees of emission, the bound it was used with (toward the limb a flat facet's
projected area vanishes), **and under 85 degrees of incidence**; beyond either it is 1 (`observe::Rough`). The
reflected sunlight is the flat facet's: the craters' own shadowing of it is left out.

| Test | Result |
|---|---|
| Nothing asked | the thermal radiance itself |
| The sunlight sent back, against `rho E cos(i) lit / pi` | 1e-12 |
| The correction under the bounds, 1 beyond; the ratio at 89.5 degrees left out | as `Crater.corrections`, to 1e-12 |
| `GpuObserved` against the CPU, 600 facets, thermal alone, with sunlight, rough with shadows (Rust) | 2.6e-7, 2.7e-7 and 6.2e-7 of the largest radiance |
| The same from Python, 20,480 facets | 3.1e-4 of the largest radiance at most (one node of Kuehrt's quadrature on the rim's shadow), 7e-9 at the median |
| The rough image with sunlight, the GPU's against the CPU's rays | 99.8 % of 4,144 pixels within 0.2 %, the two fluxes the same (0.12372) |

**Not done:** the craters' columns (`CraterColumns.radiance`) are seen at one wavelength or over all of them, not
through a band's response; on a grey surface the band radiance of each element could stand for Planck's there.

## The engine in double precision

`use_f64` failed with 69 errors, all in the UI app and its Python bindings: the app draws in the GPU's single
precision and is written in it (`glam::Mat4` beside `crate::Vec3`, uniforms laid out for `f32`). The rest of the
crate compiled. So the feature now builds the engine alone:

```sh
cargo check --lib --no-default-features --features use_f64
cargo test  --lib --no-default-features --features use_f64 -- tpm::
```

- `src/lib.rs`: the app is left out under `use_f64`; kalast's own `println!` goes to std's there; with the Python
  module asked for as well, one error says what to build instead of 69.
- The GPU's steppers stay single precision under it, so their tests then compare the GPU in single precision with
  the CPU in double: what Paper I's P1.23 asks.

`cargo test --release --lib --no-default-features --features use_f64 -- tpm::`: **99 of 99 pass.** Five lines of
test code mixed the two widths and were mended, and one test compared a surface on the GPU with the CPU's for
equality, which holds once both are single precision. What the run measures, the GPU in single precision against the
CPU in double:

| | GPU against CPU |
|---|---|
| One material, 400 steps of a day, the five schemes | 0.00004 to 0.00007 K |
| A graded ground with the Moon's laws and a heat flow at the base | 0.00003 to 0.00005 K |
| One material with the Moon's laws | 0.00002 to 0.00008 K |
| The sunlight computed on the GPU; with the albedo's law | 0.00004 K; 0.00005 K |
| 6,400 steps of a wave, Crank-Nicolson and RKC | 0.00002 K |
| The craters' columns over a turn, three schemes | 0.0022 K |
| The exchange: what 3,000 facets absorb, 1 to 5 bounces and to the end | 1.9e-7 to 3.3e-7 of the largest flux |
| An isothermal closed box, four emissivities | `e sigma T^4` within 1.4e-7 |
| Kuehrt's correction; what an observer receives | 5.4e-5; 6.2e-7 |
| A layer gaining 5.389 mK in steps under a float's spacing | 5.341 to 5.402 mK on the GPU |

With both in single precision the same tests gave 0.00006 to 0.00008 K and 0.0015 to 0.0033 K on the graded ground
(22 November): against a CPU in double precision the GPU is nearer, so that half of those differences was the CPU's
own rounding. This is the table of Paper I's P1.23, from the engine's tests.

**Not done:** the UI app and the Python module in double precision (the 69 errors). A script cannot ask for it.

**Since (the same afternoon):** done. `use_f64` builds the UI app and the Python module too, `kalast.Float` tells a
script which it runs on, and the whole of both test suites passes in double precision:
`notes/2026-12-02_double_precision/README.md`.

## The GPU's schemes against the CPU's

`bench_schemes.py` beside this note (one scheme, one side, one size a process; seconds a step, the median of five
runs after one thrown away; a GPU run ends with a readback, so the steps counted are steps done), results in
`bench_schemes.csv`. The laptop (M1 Pro), **in use, another process drawing on the same GPU**: the five
runs spread by 12 % at the median, by more than the median in the worst case. A first measure, to make again on a
quiet machine and on the desktop's GPU.

Time a step: CPU / GPU given the flux / GPU computing the sunlight; in brackets the CPU's time over the GPU's best.

One material, 32 equal layers:

| facets | explicit | RKC (3) | backward Euler | Crank-Nicolson | BDF2 |
|--:|---|---|---|---|---|
| 1,000 | 10 us / 209 us / 237 us (0.05) | 58 us / 363 us / 371 us (0.2) | 33 us / 110 us / 129 us (0.3) | 31 us / 115 us / 130 us (0.3) | 46 us / 135 us / 144 us (0.3) |
| 10,000 | 97 us / 1.2 ms / 1.2 ms (0.1) | 639 us / 2.8 ms / 2.8 ms (0.2) | 371 us / 1.1 ms / 925 us (0.4) | 368 us / 995 us / 915 us (0.4) | 528 us / 1.3 ms / 1.3 ms (0.4) |
| 100,000 | 1.2 ms / 8.9 ms / 4.6 ms (0.3) | 7.1 ms / 11 ms / 11 ms (0.6) | 3.8 ms / 4.6 ms / 7.8 ms (0.8) | 3.7 ms / 7.7 ms / 7.7 ms (0.5) | 5.3 ms / 8.9 ms / 8.8 ms (0.6) |
| 1,000,000 | 12 ms / 60 ms / 64 ms (0.2) | 94 ms / 124 ms / 125 ms (0.8) | 44 ms / 59 ms / 59 ms (0.7) | 44 ms / 57 ms / 70 ms (0.8) | 66 ms / 71 ms / 91 ms (0.9) |

A graded ground with the Moon's laws, 24 layers:

| facets | explicit | RKC (3) | backward Euler | Crank-Nicolson | BDF2 |
|--:|---|---|---|---|---|
| 1,000 | 66 us / 195 us / 205 us (0.3) | 124 us / 334 us / 331 us (0.4) | 46 us / 104 us / 99 us (0.5) | 47 us / 102 us / 111 us (0.5) | 58 us / 106 us / 127 us (0.5) |
| 10,000 | 730 us / 413 us / 415 us (1.8) | 1.3 ms / 1.1 ms / 2.1 ms (1.1) | 507 us / 891 us / 937 us (0.6) | 509 us / 898 us / 909 us (0.6) | 706 us / 1.2 ms / 1.1 ms (0.7) |
| 100,000 | 7.0 ms / 7.6 ms / 7.2 ms (1.0) | 13 ms / 17 ms / 16 ms (0.8) | 5.1 ms / 7.1 ms / 6.4 ms (0.8) | 5.0 ms / 6.9 ms / 6.0 ms (0.8) | 6.5 ms / 13 ms / 9.2 ms (0.7) |
| 1,000,000 | 78 ms / 50 ms / 52 ms (1.6) | 153 ms / 133 ms / 111 ms (1.4) | 61 ms / 51 ms / 47 ms (1.3) | 64 ms / 75 ms / 72 ms (0.9) | 75 ms / 55 ms / 49 ms (1.5) |

- **On this laptop the GPU does not step faster than the CPU.** One material: the CPU is 1.1 to 5 times faster at a
  million facets, 2.5 to 20 times at a thousand. A ground with laws: about level, the GPU 1.3 to 1.6 times faster at
  a million facets on four schemes of five.
- The CPU steps a million columns of 32 layers explicitly in 12 ms: 2.7 thousand million layers a second, on its
  eight fast cores.
- An implicit step costs the CPU 3 to 4 times an explicit one and takes a step 15 times longer (12 against 0.8 of
  the explicit limit here): 4 to 5 times less work for the same span of time.
- What the GPU gives, then, is not the stepping. It is that the shadows, the view factors and the image are made
  there, and that nothing has to come back (`notes/2026-11-24_tpm_roughness/`, "The GPU loop on the GPU").
- The GPU's stepper has not been profiled. A step is under 0.2 ms below ten thousand facets, which is its floor.
- Measured before the mend of the GPU's remainder (below), which adds a few integer operations a layer.

## The Moon

`moon.py` beside this note: the lunar case of `notes/2026-11-23_moon_hayne/` on the engine's own laws (the albedo's,
and the ground by depth), on the CPU or on the GPU.

- **The engine's laws give the run of 23 November to the digit**: 385.2, 100.2 and 93.7 K at the equator's noon,
  midnight and minimum; 207.1 and 249.3 K at Apollo 17's latitude, 204.5 and 243.9 K at Apollo 15's. 2000 lunar
  days of five columns, 4.8 million Crank-Nicolson steps, in 14 s.
- **On the GPU: the same column**, once mended (next section). 300 lunar days from the same start, 720,000 steps:

| | surfaces through the last day | the day's mean at every depth |
|---|--:|--:|
| the GPU as it was, against the CPU | 0.056 K at most (0.005 at the median) | 2.24 K at most, at the base (1.9 m) |
| the GPU mended | 0.0001 K at most | the same to four decimals |

  Those 720,000 steps of five columns take 2.0 s on the CPU and 69 s on the GPU: with so few columns a GPU step is
  at its floor, a tenth of a millisecond.

**The sites' own albedo.** The run of 23 November had the Moon's mean albedo, 0.12. Apollo 15 and 17 landed on mare
ground: 0.07 (the mean 0.12, mare 0.07, highland 0.16, as Mueller et al. 2021 quote them). The day's mean, kalast
less the measured (Keihm & Langseth 1973, ± 5 K):

| | measured | albedo 0.12 | 0.10 | 0.07 |
|---|--:|--:|--:|--:|
| Apollo 17 (20 N), surface | 216 K | -8.9 | -7.6 | -5.8 |
| Apollo 17, at 1.30 m | 256 K | -6.7 | -4.9 | -2.2 |
| Apollo 17, 1.30 m less surface | 40 K | +2.2 | +2.7 | +3.6 |
| Apollo 15 (26 N), surface | 211 K | -6.5 | -5.3 | -3.4 |
| Apollo 15, at 0.83 m | 252 K | -8.1 | -6.2 | -3.6 |
| Apollo 15, 0.83 m less surface | 41 K | -1.6 | -0.9 | -0.2 |

- **With the sites' albedo three of the four means are within the measurements' 5 K**, and the fourth 5.8 K under.
  The albedo is about half of the 7 to 9 K.
- **Hayne et al.'s own figure A4** (the equator: minimum 93, mean 212, maximum 388 K at the surface, 255 K at 0.5 m)
  is this run with an albedo of 0.10: 94.0, 212.1, 387.4 and 254.6 K. With 0.12, as their table A1 has it: 93.7,
  210.8, 385.2, 252.8 K. So their figure was made with 2.3 % more absorbed sunlight than their table gives: an albedo
  of 0.10, or the Sun 1.1 % nearer.
- Left: the 2 to 6 K still under Apollo's means (the valley's walls at Taurus-Littrow, the sites' own `H`), the
  same case with `heat1d` (a download), and the night's cooling at three latitudes against Diviner (its data).

**Since (the same afternoon), from `notes/2026-12-02_moon_heat1d_diviner/`:**

- **Figure A4 is not settled as an albedo of 0.10.** `heat1d` left to itself puts noon at the Earth's perihelion (the
  Sun at 0.983 au) with a scale height of 0.07 m, the albedo staying 0.12: kalast there gives 93.1, 211.9, 388.5 and
  255.1 K, within 0.5 K of the figure's four numbers. An albedo of 0.10 at 1 au is within 1.0 K. The numbers do not
  choose between the two; the code's defaults make the first the likelier.
- **`heat1d` run:** on fine layers the two codes give the same Moon, 0.21 K apart at most over the lunar day. As it
  comes `heat1d` is 1.1 K colder at night than its own equations' solution (its surface gradient is the formula for
  equal layers, on layers that grow by 1.25).
- **Diviner's night:** kalast is 0.5 to 0.8 K above the published regolith temperatures at 0, 30 and 60 degrees,
  nothing fitted.
- **What is left under Apollo's means is the sites' photometry, not the conduction:** the two codes agree within
  0.3 K there, and `heat1d`'s own check passes with an albedo of 0.06, its growth with incidence halved, and the Sun
  1.54 degrees north.

**The example.** `examples/moon/equator.py`, 76 lines with its text: three latitudes through a lunar day, on the CPU
or with `gpu` on the GPU, beside Diviner's equator. It is the first example to use the heat flow at the base, the
laws, the albedo's law and the ground by depth.

## The GPU lost what a float cannot hold

Found by the Moon on the GPU, and the one thing here that was wrong in what was released (0.5.15).

A thick layer near where it settles moves by less than a float's spacing a step (3e-5 K at 270 K). The steppers keep
the part of each step the float cannot hold and add it to the next (a compensated sum; `notes/2026-11-22_tpm_stepper/`,
"Single precision drifted"). In the shader it reads

```text
added = d + rest;   next = v + added;   rest = added - (next - v)
```

which is zero in exact arithmetic. Metal compiles shaders with fast math, wgpu has no switch for it, and the compiler
removed the last term: `rest` was always nothing. The note of 22 November says the sum held on the GPU ("wgpu
compiles without fast math"); its test, 6,400 steps of a wave, passes either way, the wave's changes being larger
than a float's spacing.

| Test: 24 layers of 5 cm held at 270 K at the surface, 5e-5 W/m2 at the base, 20,000 steps | CPU | GPU as it was | GPU mended |
|---|--:|--:|--:|
| what a layer near the base gains, Crank-Nicolson | 10.712 mK | 0 | 10.712 mK |
| the same, BDF2 and backward Euler | 10.620 mK | 0 | 10.620 mK |
| the same, RKC | 10.620 mK | 0 | 10.803 mK |

On the Moon's column the base then moved by whole spacings, 1.4501 K every ten days whatever its true rate, and
stood 2.2 K above the CPU's after 300 days. The surfaces, which move by kelvins a step, were right within 0.06 K, and
every test of a day or a turn passed.

**The mend** (`shaders/tpm_stepper.wgsl`, `exact_difference`): `next - v` is taken from the two floats' bits, their
mantissas subtracted as integers and scaled by their exponent. The difference of two floats near each other is exact,
and nothing in it can be cancelled against the sum that made `next`. Tests:
`tpm::gpu_stepper::tests::changes_under_a_floats_spacing_add_up_on_the_gpu` and its twin in
`tests/test_tpm_gpu_stepper.py`.

- **Who it touched:** any long run of `GpuStepper` on a graded ground, or with steps far under the explicit limit,
  read at depth. `GpuCraterColumns` steps through it too. Not `GpuTpm`, the earlier explicit model, which never had
  a remainder.
- The CPU's explicit step on one material (`Properties`) has no remainder either, by design (a `Ground` has): at 2 %
  of its stable step it loses the same changes. No run steps there.

## Tests

- Rust, single precision (`cargo test --release --lib -- tpm:: shadowing rays::`): 113 pass, nine of them new (one
  material's laws; the albedo's law; a graded ground by depth; what is observed, CPU and GPU, and its refusals; the
  Sun's light in a band; the two on the GPU's stepper).
- Rust, double precision (`--no-default-features --features use_f64 -- tpm::`): 99 pass.
- Python: the 19 files of the thermal model pass, with new cases in `test_tpm_stepper.py`,
  `test_tpm_gpu_stepper.py` and `test_thermal_image.py`; `test_crate_package.py` passes; `test_stubs.py` passes but
  for its coverage check, as before (`TelescopeConfig`, six classes of `kalast/shape.pyi`).
  **Since (the same afternoon):** the coverage check passes, the seven classes compared with live objects
  (`notes/2026-12-02_double_precision/README.md`).
- The browser's build compiles (`cargo check --target wasm32-unknown-unknown` in `web/`).
- `examples/moon/equator.py`: 385.2, 100.1 and 93.5 K at the equator on the CPU (1.5 s) and on the GPU (29 s).

## Where it is

| | |
|---|---|
| `src/tpm/core.rs` | `Laws::albedo`, `albedo_at`, `NONE`, `MOON_ALBEDO`, the setters' checks; `Thermal::from(&Properties)` and `GroundView::of`; `insolation`; `Ground::graded_widths`, `graded_depths`, `graded_with`; the bindings; three tests |
| `src/tpm/properties.rs`, `src/py/tpm/properties.rs` | `Properties::laws`, `stability_maxdt`, and from Python |
| `src/tpm/stepper.rs` | a test: one material takes the laws a ground takes |
| `src/tpm/gpu_stepper.rs`, `shaders/tpm_stepper_sun.wgsl` | the albedo's law in the GPU's sunlight; two tests |
| `shaders/tpm_stepper.wgsl` | `exact_difference`: the GPU's remainder from the floats' bits |
| `src/tpm/gpu_exchange.rs` | the exchange in the loop refuses the albedo's law |
| `src/tpm/radiance.rs` | `Band::solar_irradiance`, a test |
| `src/tpm/observe.rs` | `observed`, `Rough`, `Sunlight`, the binding, a test |
| `src/tpm/gpu_observe.rs`, `shaders/tpm_kuehrt.wgsl`, `src/tpm/gpu_roughness.rs` | `GpuObserved`, the shader's second entry, its parameters; two tests |
| `src/py/tpm/gpu.rs`, `src/py/app/simulation.rs`, `src/py/mod.rs` | `GpuObserved` from Python, and in `sim.request_thermal_image` |
| `src/lib.rs`, `src/locked.rs` | `use_f64` without the app |
| `kalast/tpm/core.py`, `radiance.py`, the stubs | `insolation`, `observed`, `BandRadiance.solar_irradiance` |
| `tests/test_tpm_stepper.py`, `test_tpm_gpu_stepper.py`, `test_thermal_image.py` | the same from Python |
| `examples/moon/equator.py`, `examples/README.md` | the example |
| `docs/API.md`, `CHANGELOG.md` | for users; the changelog's head is now `v0.5.16-beta`, 0.5.15 being released |
| `web/python/kalast/_rs/tpm/` | the page's stand-ins: `insolation`, and `radiance`, `roughness`, `nodes`, `heating`, `gpu`, which say they are not in the browser yet. **Since (the same evening):** all but `gpu` are bridged and tested against the desktop, `notes/2026-12-02_web_tpm_bridge/` |
| `moon.py`, `bench_schemes.py`, `bench_schemes.csv` (this folder) | the lunar runs and the benchmark |
