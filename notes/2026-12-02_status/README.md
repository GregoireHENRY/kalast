# Status on 2 December 2026: kalast, the thermal model, the two papers

2 December 2026. The user, after reading the notes of 19 to 24 November: "it seems notes were not updated with latest
work and what is done from previous tasks. I guess the best would be to write a status note in date of today so i can
follow up the status of the tasks in like the past two or 3 weeks or so, whats is still left opened, what was done
implemented", with conclusions "faster to read, more concise", the state of the papers and of the comparisons with
other models and with measurements; and, of what those notes list as not done: "finish all the above not done and
still open".

This note covers 9 November to 2 December. What it found still open in the engine was finished the same day, in
`notes/2026-12-02_tpm_open_items/` (the list is under Progress below).

## Since the morning (2 December, afternoon and evening)

Greg answered the morning's version of this note line by line. What changed since, so that the lines below are read
with it (each line concerned says "Since" where it stands):

| His words | What was done | Where |
|---|---|---|
| "UI app and python should allow to use double precision as optional too" | Done: `use_f64` builds the engine, the UI app, the Python module, the binaries and the Rust examples. In double precision 513 of 513 Rust tests and 65 of 66 Python test files pass (the 66th on my scratch copy's layout); single precision is unchanged, 513 and 66 of 66. `kalast.Float` tells a script which it runs on | `notes/2026-12-02_double_precision/`, `e2c4d79` |
| Of `tests/test_stubs.py`: "fix this" | Done: 6 of 6, the seven classes compared with live objects | the same |
| Of the browser's Python bridge: "do this" | Done for all but the GPU classes: 77 names bridged (the older solvers, `Stepper` and the laws, the exchange, both roughness models, the band radiance and the thermal image on the CPU), tested desktop against page on 3,907 values with none failing; `examples/moon/equator.py` and the analytical examples give the desktop's numbers there. The thermal model's GPU classes need a read that does not block, in the engine: not done | `notes/2026-12-02_web_tpm_bridge/` |
| Of the three downloads: "yes! this is important", then "check what i have already at gregoireh@atmos in home kalast archive folder" | On atmos already: eleven days of Diviner's RDR tables (December 2009), and Hayabusa2's whole TIR bundle with Ryugu's shape models and kernels. Downloaded: the bundle's Python (26.5 MB), `heat1d`, and Diviner's gridded night-time product. kalast and `heat1d` give the same Moon on fine layers (0.21 K apart at most over the lunar day); kalast's night is 0.5 to 0.8 K above Diviner's regolith temperatures at 0, 30 and 60 degrees with nothing fitted; what is left under Apollo's means is the sites' photometry, not the conduction | `notes/2026-12-02_moon_heat1d_diviner/` |
| "comparison/validation vs others TPM and Binary TPM and existing thermal dataset (Moon missions/observations, Hayabusa2, ...) ... can be included in paper" | Ryugu against Hayabusa2's TIR started, from the atmos data, with no download. A smooth Ryugu fits at no thermal inertia, as published. With craters that have their own columns (rms slope 47 degrees, thermal inertia 500) kalast follows TIR's flat day within 2.1 K between the mean curves by latitude, 5.9 K rms over 2.6 million pixels. A check, not a retrieval: Shimaki et al. read 225 at the same roughness with another roughness model | `notes/2026-12-02_ryugu_tir/` |
| "now thats engine improved, paper 1 can be updated" | Sections 3 and 4 are written from the engine: 24 pages (15 before), the numerical method as built, the verification against exact results, other codes (`heat1d` among them) and measurements (the Moon, Deimos, Ryugu), with 7 figures and 8 tables made by scripts. The new equations are listed for Greg's check in the paper's `CHANGES.md`. Not written: the abstract, sections 1, 6, 8, 9 and most of 5 | `~/projects/paper-tpm` |
| Of publishing 0.5.16-beta: "yes when other fixes i asked are done too" | The fixes he named are in (double precision, the bridge, the stubs' test). 0.5.16-beta goes out the same evening: the outcome is in `notes/TIMELINE.md`, entry of 2 December (evening) | section 6 |

Found on the way, and mended the same evening:

- **By the bridge's tests:** `kalast.tpm.emit.radiance` and the integration rules under it (`kalast.math.simpson_1_3`,
  `simpson_3_8`, `boole`) read past the end of their arrays and stopped with a panic for any input, on the desktop
  too, in every release (`469c06e`).
- **By the paper's verification runs:** in single precision the explicit scheme stood still on layers much thinner
  than a problem asks for. The paper's own slab of 1000 layers of 0.1 mm ended 2.5 K from its solution after 40 h:
  each step was under a float's spacing, and the remainder was kept in a graded column's thick layers only. It is
  kept now wherever a layer's steps are small, as the implicit schemes and the GPU did: 0.008 K on the same slab,
  at no measured cost (`13a9831`, `notes/2026-12-02_double_precision/`).
- Smaller: several functions refused arrays of the other float type with a message that named no cause; Newton's
  method could not meet a threshold under a float's spacing (`13a9831`, `6cae400`).

**Found and not mended** (each with its reproduction in the note named):

- From the Ryugu runs (`notes/2026-12-02_ryugu_tir/`): Kuehrt's ratio at its default 32 nodes is up to 6 % from
  its 128-node value at worst (0.2 % at the median); the implicit schemes and the craters' columns run on one
  core; `CraterColumns.radiance` has no band; a folded facet makes `ViewFactors.visible`'s rows sum over 1 with
  no warning; both roughness models are concave craters, and the difference with Shimaki et al.'s thermal inertia
  for Ryugu (225 against 400 to 500) is read as the kind of roughness, which is not tested.
- From the paper (`~/projects/paper-tpm/CHANGES.md`): equation (29) puts the craters' mean radiosity into the
  exchange between facets, where the engine sends what a flat facet would. (Its other remark, that with the
  albedo's law a facet absorbed `1 - A(i)` of the sunlight and scattered `A0` of it, was **mended the same
  evening** at the user's word, "we dont limit ourself to convex bodies": the exchange scatters the direct
  sunlight by the albedo at its incidence, on the CPU and the GPU;
  `notes/2026-12-02_tpm_open_items/`, the section on the albedo.)
- From the Moon (`notes/2026-12-02_moon_heat1d_diviner/`): the lunar scripts take the sunlight at the start of a
  step, 2.1 K off just after sunrise at 2,400 steps a day (night, noon and the means within 0.03 K).
- The machine: a parallel agent of mine started six runs at once in the evening and starved another session's
  long job for about a quarter of an hour, until that session said so. One heavy job at a time since, niced.

## In short

- **The engine has what Paper I needs.** Every item E1 to E13 of the papers' plan is in the Rust core, on the CPU and
  on the GPU, wrapped in Python, and each side is tested against the other. All of it was written from 18 to
  24 November.
- **What the notes still listed as open was mostly done on 24 November and not written back into them.** Really open
  on 2 December: two parts of E7 (reflected sunlight in the band, roughness inside the thermal image), a ground of
  one material with laws, the build in double precision, a benchmark of the GPU's schemes against the CPU's, an
  example with a heat flow at the base, and four points of the Moon's case. All done today but two that need a
  download (section 3).
- **A bug found today in what was released:** on macOS the GPU stepper lost every change smaller than a float's
  spacing, so the deep layers of a graded column stood still or drifted (2.2 K at 1.9 m under the Moon's surface
  after 300 lunar days; surfaces right within 0.06 K). Mended and tested: the GPU's column is now the CPU's.
- **On this laptop the GPU does not step the columns faster than the CPU** (first benchmark, the machine in use):
  the CPU is 1.1 to 5 times faster on one material at a million facets, the two are level on a ground with laws.
  What the GPU gives is the shadows, the view factors and the image made in place, with nothing read back.
- **Tests, run today on the final build:** 113 Rust tests of the thermal model, the shadows and the rays pass, and
  99 of the thermal model in double precision (new: the GPU in single precision is within 0.0001 K of the CPU in
  double on every scheme); 19 Python test files pass; one fails as before (`tests/test_stubs.py`'s coverage check,
  on seven stub classes that no case covers). **Since:** in the evening the whole of both suites, 516 Rust tests
  and the 66 Python test files, pass in single precision; in double precision 513 Rust tests and 65 of 66 files
  passed in the afternoon, before the evening's three tests were added.
- **Against measurements there is one case, the Moon** (23 November): Diviner's equator within 1.3 K, Apollo's rise
  of 40 K with depth within 2 K, Apollo's means 7 to 9 K too low. Today: half of that is the sites' albedo (mare
  ground, 0.07 where the run had the Moon's mean 0.12); with it three of the four means are within the
  measurements' 5 K. Deimos in TIRI's images of the
  Mars swing-by (September, one frame) is a second, partial one. Nothing yet on Ryugu (Hayabusa2) or Phobos, which the
  PhD committee asked for. **Since:** the Moon's night against Diviner and the whole case against `heat1d`, and a
  first comparison on Ryugu (the table above).
- **Paper I is behind the schedule given to the committee.** The draft for the co-authors was due early December.
  Section 2 (the physical model, 27 equations) is written; the rest is the text of December 2025 or empty; none of
  the 14 figures is final; the verification section is a list of tests to add. Nothing changed in the paper after
  19 November: the days went into the engine. **Since:** sections 3 and 4 written (the table above).
- **Paper II** has not been touched since 11 September.
- **Released:** kalast 0.5.15 on 23 November. The five commits of 24 November and today's are on this laptop only:
  not on GitHub, not on kalast.greghy.com (its pages were built on 23 November). The released 0.5.15 has the GPU
  bug above.
- **Waiting for Greg:** section 8, as it stands in the evening.

## Progress (today's finishing work)

Detail and measurements: `notes/2026-12-02_tpm_open_items/README.md`.

- [x] The notes of 18 to 24 November read against the code and the commits; this note.
- [x] The thermal model's tests run again (above).
- [x] The notes of 18, 19, 22 and 23 November: a line atop each list saying what was done since, their boxes ticked.
- [x] A ground of one material takes the laws (`Properties` with `k(T)` and `c(T)`), CPU and GPU.
- [x] The engine builds in double precision (`--no-default-features --features use_f64`), and the thermal tests run
      that way: 99 of 99. The UI app and the Python module stay single precision.
- [x] The GPU's five schemes against the CPU's, timed (the laptop, in use: to make again on a quiet machine and on
      the desktop).
- [x] E7, the rest: the reflected sunlight in the band, and roughness in the thermal image, CPU and GPU
      (`radiance.observed`, `GpuObserved`).
- [x] An albedo that changes with the angle of incidence, in the engine, CPU and GPU (`albedo_incidence`).
- [x] A graded ground of a material that changes with depth (`Ground.graded(conductivity=, density=)`).
- [x] The Moon on the GPU; an example with the heat flow at the base (`examples/moon/equator.py`).
- [x] The Moon's means against Apollo's with the sites' own albedo.
- [x] Found and mended: the GPU stepper lost changes under a float's spacing.
- [x] The papers' plan and the timeline updated; commit.

Not possible without a yes: the Moon's night against Diviner at three latitudes (Diviner's data to download), and
the same lunar case run with `heat1d`, Hayne's own code (to download).

## 1. What was done, 9 November to 2 December

| Date | What | Commit | Note |
|---|---|---|---|
| 9 Nov | The UI app's panels drawn after Blender's: theme, number fields with maths, fuzzy search (`Ctrl+F`, `E`), undo | `a86e6f9` to `bdd602e` | `2026-11-09_blender_panels` |
| 9 Nov | kalast.greghy.com: the latest release at `/`, the beta behind "offer betas" | (same day) | `2026-11-09_web_stable_and_beta` |
| 17 to 19 Nov | The plan for the two papers, approved on 18 November; kalast's thermal model audited; Paper I rebuilt on the December text, its section 2 written | paper-tpm `a100b7d` to `f1ddcf2` | `paper-tpm/notes/2026-11-17_plan.md` |
| 18 Nov | E1: the surface balance from an absorbed flux, `core.flux_bc` | `0921466` | `2026-11-18_tpm_flux_bc` |
| 19 Nov | The solar constant 1361 W/m2; E10: a heat flow at the base, CPU and GPU | `a854590`, `dd571a8` | `2026-11-19_tpm_bottom_flux` |
| 22 Nov | E11 and E9: `core.Stepper` (explicit, RKC, backward Euler, Crank-Nicolson, BDF2) and a ground whose `k` and `c` change with temperature; the same on the GPU, `GpuStepper` | `6c92452`, `821844a` | `2026-11-22_tpm_stepper` |
| 23 Nov | E8: the exact view factor between two triangles. E2: the exchange between facets (scattered sunlight, thermal radiation, reflections to the end), CPU and GPU | `faad807`, `631e8f3`, `fb2c313` | `2026-11-23_tpm_view_factor_exact` |
| 23 Nov | Figures for the PhD committee's meeting, made with the new stepper (prototypes of F3, F7, F10 to F13) | `a08d5f6` (the note) | `phd-manuscript/notes/2026-11-23_progress_meeting` |
| 23 Nov | kalast.greghy.com mended (the buttons, Python at start, the colour map's file); the Linux wheel builds again; **kalast 0.5.15 released** | `c5ad0a9` to `b057bc8`; GitHub `c63d007` | |
| 23 Nov | The Moon of Hayne et al. (2017) against Diviner and Apollo | `4abd58f` | `2026-11-23_moon_hayne` |
| 24 Nov | E6: roughness in the boundary condition (`CraterColumns`), and Kuehrt's correction on the GPU | `15798e7` | `2026-11-24_tpm_roughness` |
| 24 Nov | On the CPU what the GPU had: view factors with a facet in the way, shadows with the Sun a disc | `64f96c4` | same |
| 24 Nov | The GPU's loop kept on the GPU: shadows written into a stepper, the exchange inside the stepping, nothing read back unless asked | `3955b07` | same |
| 24 Nov | E7 and E5: the thermal image and the disc's thermal flux, CPU and GPU, with the band's radiance | `70749a0` | same |
| 24 Nov | E12: the five older Python thermal modules compute in the core | `77c9757` | same |
| 25 Nov to 1 Dec | Nothing in kalast's public tree nor in the papers: this session waited on a question (a download for the bundle) | | |
| 2 Dec | This note; the open items below | | `2026-12-02_tpm_open_items` |

## 2. The thermal model's engine, item by item

The rules (the user, 18 to 24 November): everything in Rust, Python only wraps; the CPU and the GPU offer the same
features and differ in speed; the GPU's loop stays on the GPU and reads back only what is asked for.

| Item | What it is | CPU | GPU | Tested how | State |
|---|---|---|---|---|---|
| E1 | The surface balance from an absorbed flux | `core.flux_bc` | in `GpuStepper.step` | against `solar_bc` to the bit; the balance's residual | done 18 Nov |
| E4 | The solar constant 1361; Newton's tolerance; the surface gradient on graded layers | `util.rs` | the same constant | | constant done 19 Nov; the two others need no code and go in the paper's text |
| E10 | A heat flow at the base | `core.bottom_flux`, `Stepper.step(bottom_flux=)` | `GpuStepper.set_bottom_flux` | the steady profile `T0 + q z / k` held 200 steps; GPU within 2e-3 K | done 19 Nov |
| E9 | `k(T)`, `c(T)` | `Ground.laws`, `Properties.laws` | the same in `GpuStepper` | a flow through `k(T)` against its closed form (0.003 K with 81 layers); the heat gained with `c(T)` within 0.03 %; one material against its ground, to the bit | done 22 Nov; one material too, 2 Dec |
| E11 | Implicit schemes and RKC | `core.Stepper` | `GpuStepper` | orders 0.98, 2.00, 2.03; a day; an eclipse; GPU within 0.003 K of the CPU on every scheme | done 22 Nov |
| E8 | Exact view factor between two triangles | `mesh.view_factor_exact`, `ViewFactors.exact`, `.visible` (a facet in the way) | the hemicube (as before) | closed forms to 1e-15; a closed box sums to 1 within 7e-16; against the hemicube 0.0003 at the median | done 23 and 24 Nov |
| E2 | The exchange between facets | `tpm.exchange.absorbed` | `GpuExchange` | an isothermal closed box absorbs what it emits within 1e-7 at any emissivity; light let into a closed box is all absorbed; GPU within 3e-7 | done 23 Nov |
| E13 | Each side has what the other had | lit fractions with the Sun a disc, view factors with blocking, without a GPU | layered ground and laws | CPU's shadows the GPU's ray mode on 1,962 facets of 1,962 all lit or all dark | done 22 and 24 Nov |
| E6 | Roughness in the boundary condition, and Kuehrt's correction | `roughness.CraterColumns`, `Crater` | `GpuCraterColumns`, `GpuCrater` | Lagerros (1998) eq. 18 to 1e-5; out over in 0.999995 with conduction; Kuehrt's port within 0.2 % at 4,096 elements; GPU within 0.002 K | done 24 Nov |
| E3 | Shadows and the exchange reaching the GPU's model by themselves | | `sim.shadows_into`, `GpuExchange.exchange`, `GpuStepper.insolate` / `step_flux` | the GPU's loop within 1e-4 K of the same loop through the host | done 24 Nov |
| E7 | The thermal image and the disc's thermal flux, with a rough surface and the reflected sunlight | `radiance.thermal_image`, `disc_flux`, `Band`, `observed` | `sim.request_thermal_image`, `GpuRadiance`, `GpuObserved` | GPU's image the CPU's on 99.8 % of the pixels; the two fluxes the same; `GpuObserved` within 3e-4 of `observed` | image and flux done 24 Nov, the rest 2 Dec. Left: the craters' columns through a band's response |
| E12 | The older Python modules as wrappers | `tpm::nodes`, `tpm::heating` | | every function against the module as it was: to the bit, but the implicit solve (4e-14) | done 24 Nov |
| E5 | The missing tests | | | GPU against CPU with each item; band radiance; both roughness models; heating at 1, 3 and 8 bounces | done with each |

Added on 2 December, outside the plan's list: an albedo that grows with the Sun's angle of incidence (the Moon's;
CPU and GPU), a graded ground of a material that changes with depth, and the engine in double precision.

Counted on the final build: 99 Rust tests under `tpm::`, 14 for the shadows and the rays; 99 under `tpm::` in double
precision; 19 Python test files of the thermal model, of which `test_stubs.py` fails on its coverage check
(`TelescopeConfig` and six classes of `kalast/shape.pyi`, which belong to the shape work of another session).

## 3. What the earlier notes left open, and where each stands

| Note | It said | Now |
|---|---|---|
| 18 Nov, flux BC | E2 to E13 open | all done but the two parts of E7 (section 2) |
| 19 Nov, bottom flux | the lunar case needs `k(T)` and `c(T)` | E9 done 22 Nov; the lunar case run 23 Nov (`2026-11-23_moon_hayne`) |
| | no example uses the heat flow | done 2 Dec: `examples/moon/equator.py` |
| | E4: Newton's tolerance, the surface gradient on graded grids | no code needed (22 Nov): the three top layers of a graded ground are equal, and Newton's 0.1 K is its last correction, the error under 1e-4 K. Both to be said in Paper I |
| 22 Nov, stepper | `[ ]` the Python modules as wrappers (E12) | done 24 Nov, `77c9757` |
| | "The compensated sum holds on the GPU" | **it did not on macOS**: found and mended 2 Dec |
| | lit fractions and view factors reaching the GPU model (E3) | done 24 Nov, `3955b07` |
| | a benchmark of the GPU's schemes against the CPU's | done 2 Dec, a first measure on the laptop in use; to make again on a quiet machine and on the desktop |
| | `Properties` has no laws | done 2 Dec, CPU and GPU |
| | the crate does not build in float64 | done 2 Dec for the engine (99 thermal tests pass in double precision: Paper I's P1.23). **Not done:** the UI app and the Python module in double precision |
| | the Python BDF2's first step is a backward-Euler step of 2/3 `dt`, "to settle with E12" | kept as it was on 24 Nov, so that the old module's results do not change; `core.Stepper` takes a full first step. `implicit.py` says so since 2 Dec |
| 23 Nov, view factors | `[ ]` visibility between two facets on the CPU | done 24 Nov, `64f96c4` (`ViewFactors.visible`) |
| | `[ ]` the exchange inside the GPU's stepping loop | done 24 Nov, `3955b07` |
| | `[ ]` `heating.py` as a wrapper | done 24 Nov, `77c9757` |
| 23 Nov, the Moon | the means 7 to 9 K under Apollo's | half explained 2 Dec: with the sites' albedo (0.07) three of four means are within 5 K. **Open:** the rest, and `heat1d` on the same case (a download) |
| | the night's cooling at latitudes 0, 30 and 60 against Diviner | **open**: needs Diviner's data (a download) |
| | the same on the GPU | done 2 Dec: the same column, once the GPU's remainder was mended |
| | an albedo that changes with the angle of incidence, in the engine | done 2 Dec, CPU and GPU. The exchange and the craters take the albedo at normal incidence |
| | the script in `paper-tpm/fig/src/` with the paper's style | open: with Paper I's section 4 |
| 24 Nov, roughness | the crater's own radiation is a step late where the rim's shadow moves (1.4 K at 400 steps a turn, half at twice the steps) | open, by choice: as Rozitis & Green (2011); solving the crater's mean with the step would remove it |
| | E7: reflected sunlight in the band, roughness in the image | done 2 Dec, CPU and GPU. **Not done:** the craters' columns through a band's response |
| 9 Nov, panels | the README's screenshot shows the old panels; three small differences from Blender's drawing of text and buttons | open, small |
| 9 Nov, web | the stable page is built on this laptop, not by the release workflow | open, small |

## 4. Checks and comparisons: what the model is trusted on

The committee's question of 23 November: "where is the comparison/validation of the model? why can it be trusted?
analytical validation is just validating the heat conduction [...] Can we explain Moon data? Can we explain
Deimos/Phobos data? Can we simulate old data like Hayabusa 2?"

**Against closed forms and exact results (done, numbers in the notes, none yet in the paper):**

| What | Result | Where |
|---|---|---|
| A damped thermal wave, the schemes' orders | 0.98, 2.00, 2.03; Crank-Nicolson and BDF2 on the layers' own error (0.044 K with 63 layers in a skin depth `l_2pi`) at any step | `2026-11-22_tpm_stepper` |
| A heat flow through `k(T)` | 0.011 K with 41 layers, 0.003 K with 81 | same |
| Energy over a day with `c(T)` | gained equals absorbed within 0.03 % | same |
| View factors against closed forms | 1e-15; a closed box sums to 1 within 7e-16 | `2026-11-23_tpm_view_factor_exact` |
| An isothermal closed cavity, any emissivity | absorbs what it emits within 1e-7, CPU and GPU | same |
| A crater at equilibrium, Lagerros (1998) eq. 18 | 1e-5, element by element | `2026-11-24_tpm_roughness` |
| A crater's energy with conduction | out over in 0.999995 | same |
| The Moon's column over a day | absorbs what it emits within 0.011 W/m2 | `2026-11-23_moon_hayne` |

**Against other codes:**

| What | Result | State |
|---|---|---|
| Kuehrt's crater code (the MATLAB port) | the column model without conduction comes to it within 0.2 % at 4,096 elements, first order in the elements' size | done 24 Nov |
| The older Python solvers (scipy, LAPACK) | `core.Stepper` within 0.002 K over a day | done 22 Nov |
| CPU against GPU | 0.003 K on a graded ground with the Moon's laws, both in single precision; the GPU in single against the CPU in double: 0.00002 to 0.00008 K on every scheme | done 22 Nov and 2 Dec |
| The Moon's column, GPU against CPU, 300 lunar days | surfaces within 0.0001 K, every depth the same (2.2 K at the base before the GPU's remainder was mended) | done 2 Dec |
| `heat1d` (Hayne et al. 2017), the same lunar case | | not done: a download |
| Schorghofer's public code, one 1-D case (plan, optional) | | not done: a download |
| Spencer et al. (1989), curves against the thermal parameter (P1.18) | | not started |
| Rozitis & Green (2011), their roughness set-up (P1.25b) | | not started |
| Mueller's model radiances for Deimos at the swing-by; Davidsson & Rickman (2014) | | not started (listed since 2 September) |

**Against measurements:**

| Body, data | Result | State |
|---|---|---|
| The Moon, Diviner at the equator (Vasavada et al. 2012; Hayne et al. 2017) | noon 385.2 K for 385, midnight 100.2 for 101, the night's minimum 93.7 for 95 | done 23 Nov on the CPU, 2 Dec on the GPU and with the engine's own albedo law |
| The Moon, Apollo 15 and 17's probes (Keihm & Langseth 1973) | 1.30 m less surface: 42.2 K for 40; the means 7 to 9 K under theirs (± 5 K) with the Moon's mean albedo, 2 to 6 K under with the sites' own (0.07): three of four within 5 K | done 23 Nov and 2 Dec; `heat1d` on the same case not run |
| The Moon, Diviner's night curves at 0, 30, 60 degrees | | open: the data |
| Deimos, TIRI at the Mars swing-by, 12 March 2025 | smooth: 34 % low (269 K for 291 K); with the roughness Giese & Kuehrt (1990) measured for Deimos (hemispherical craters over 0.9): 3 % high (1.9 K) | done 2 September on **one** frame; the result moves with the emission angle's bound, so a check, not a retrieval (`2026-09-02_deimos_roughness`) |
| Phobos | shadows against HRSC's images only (the renderer, `2026-10-12_phobos_hrsc_shadows`); nothing thermal | not started |
| Ryugu, Hayabusa2's TIR | | not started; not in the plan; the data are public and would be a download |
| Didymos from the ground before DART (Rozitis et al. 2024, VLT/VISIR) | a partial script in `examples/old` | not started |

**In short:** the conduction, the view factors, the exchange and the crater are each checked against an exact result,
and every GPU path against its CPU twin, now also with the CPU in double precision. What is missing is what the
committee named: more than one body's measurements, and one independent code on the same case. The Moon can be
closed with two downloads. Ryugu and Deimos are a decision (section 8): they are not in the plan, and each is days of
work.

A caution the day brought: every short test of the GPU passed while its deep layers were wrong. A test over a day or
a turn does not see what only builds up over hundreds of days; the Moon's column run to 300 days did.

## 5. The papers

Plan: `~/projects/paper-tpm/notes/2026-11-17_plan.md` (approved 18 November). Schedule told to the committee on
23 November: Paper I to the co-authors early December, submitted around the new year; Paper II in February 2027.
Journal: Icarus for both, arXiv at submission (19 November; the supervisors may prefer another).

**Paper I** (`~/projects/paper-tpm`, 15 pages built on 19 November; last change to the text 19 November):

| Section | State |
|---|---|
| Abstract | two placeholder sentences |
| 1 Introduction | December's text; the lineage, the other binary models and what is new are missing |
| 2 Physical model | **written in full**, 27 equations; Greg's ok on equations 6, 15 and 17; none recorded for the crater's (22 to 27) nor for the rms slope's |
| 3 Numerical method | December's explicit scheme; the engine of 18 to 24 November is not described (P1.14 to P1.17) |
| 4 Verification | 4.1 from December; 4.2 to 4.4 September's text in grey; 4.5 a list of 11 tests to add |
| 5 Demonstrations | an outline; seasons and self-heating empty |
| 6 Didymos and Dimorphos | December's text on data from before the impact, to redo with published data only |
| 7 Observables | a paragraph |
| 8 Discussion, 9 Conclusions | empty |

- About 7,500 words are in place, of 12,000 to 14,000 expected; one section of nine is complete.
- **Figures: none of F1 to F14 is final.** Seven have a slide prototype from the committee's meeting, in an idealised
  geometry. `fig/src/` holds September's four scripts only.
- **Plan items:** P1.1 to P1.11 and P1.28b done (the structure and section 2). Started: P1.12, P1.13, P1.19, P1.20,
  P1.25 (the Moon, run but not in the paper), P1.27. Not started: P1.14 to P1.18, P1.21 to P1.24, P1.25b, P1.26
  (the figures), P1.28 to P1.30. P1.31 (authors, funding) waits for Greg.
- **Review rounds R1 to R8:** none started; they begin when the full draft compiles.
- "Every number comes from a script run with a tagged kalast version": the tag v0.5.15 has not the work of
  24 November (the craters, the thermal image), so the figures need a later tag.

**What stands between today and a draft for the co-authors**, largest first:

1. Section 4 as content: the verification cases run by scripts and written (P1.18 to P1.25b, figures F5 to F10). The
   engine's numbers exist for about six of fifteen cases; five have no run at all (Spencer's curves, two spheres,
   sudden cooling, the eclipse's geometry, Rozitis & Green's roughness).
2. Every figure and the Didymos application (P1.26, P1.27, F11 to F13), with published data only.
3. The text that does not exist: the numerical method as built, the introduction's lineage and what is new, the
   discussion, the conclusions, the abstract.

The plan gave these steps "about two weeks" from 23 November. No day of them has been spent yet: a draft early
December is not possible, and mid to late December needs the engine work to stop today.

**Paper II** (`~/projects/paper-simulator`, 19 pages, September's text): none of P2.1 to P2.7 started. Its sections
on the exchange and the thermal model are to move to Paper I; E7's rest is done (2 December), so the thermal image
with roughness and reflected sunlight exists on both sides; it waits for real images beside renders (67P, Deimos and
Phobos have notes; DART's DRACO and Hera's Earth and Moon have none). First numbers for its "reflected share": in a
band of 8 to 14 micrometres the sunlight a surface reflects is under 0.2 % of what it emits wherever the Sun shines on
warm ground; from 3 to 5 micrometres it is 6 % at 350 K and more than the emission at 250 K.

## 6. The app, the page, the releases

- **kalast 0.5.15** was released on 23 November (GitHub's main, `c63d007`).
- **This laptop** was ahead of it by the five commits of 24 November and by 2 December's until the evening of
  2 December, when they went out as 0.5.16-beta.
- **The changelog's head in local main read `v0.5.15-beta`** and held the nine entries of 24 November, which the
  release does not have. Since today it is `v0.5.16-beta` (those nine and today's seven), over a `v0.5.15` section
  that is the release's text. The three manifests still say 0.5.15 and are to be bumped at the next release.
- **0.5.15 as released has the GPU stepper's bug** (macOS: the deep layers of a long graded run). A 0.5.16 would
  carry the mend.
- **kalast.greghy.com** serves the builds of 23 November 11:41 (checked today): the stable page and a beta without
  the work of 24 November. Not redeployed since.
- **The browser page's Python has not the engine's newer thermal parts.** `kalast.tpm.routine`, `explicit`,
  `implicit`, `nonuniform` and `heating` ran there as numpy until they moved to the core on 24 November; in the
  page the core's `nodes`, `heating`, `radiance`, `roughness` and `gpu` are stand-ins that say "not in the
  browser yet" (added today, where an import would have failed). To bridge before the beta is deployed again:
  the analytical examples use them. Not started.
- **The bundle in `dist/`** is that of 9 November (`bdd602e`). Its build scripts were lost from `/tmp` twice and are
  recovered in this session's scratch folder; the build needs a download (section 8).

## 7. The notes of the period, each in a line

| Note | Conclusion | Open in it |
|---|---|---|
| `2026-11-09_blender_panels` | The panels look and behave as Blender's: theme, fields with maths, two searches, undo. Three reviews by the user answered | the README's screenshot; small differences in how text is drawn |
| `2026-11-09_web_stable_and_beta` | `/` is the latest release, the beta behind a tick | the release workflow could build the stable page |
| `2026-11-18_tpm_flux_bc` | A script can add to the sunlight what a surface receives from others: the base of heating and roughness | none |
| `2026-11-19_tpm_bottom_flux` | A heat flow at the base, CPU and GPU, holds the steady profile | none: the example came on 2 Dec |
| `2026-11-22_tpm_stepper` | Five schemes on CPU and GPU, second order measured; single precision needs the step's changes summed with a remainder; a ground with `k(T)`, `c(T)` | none: the benchmark, `Properties`' laws and the engine in float64 came on 2 Dec, with a correction (the GPU's sum did not hold on macOS) |
| `2026-11-23_tpm_view_factor_exact` | Exact view factors, neighbours included, and the exchange as one system over every facet of every body | none (its three boxes done on 24 Nov) |
| `2026-11-23_moon_hayne` | The model explains Diviner's equator and Apollo's gradient with the published regolith and no fitting; 2000 lunar days in seconds with Crank-Nicolson at 70 times the explicit step | what is left of Apollo's means (2 to 6 K); Diviner's night curves; `heat1d` |
| `2026-12-02_tpm_open_items` | What the notes still listed, done on CPU and GPU: laws for one material, the albedo's law, a ground by depth, the thermal image with roughness and reflected sunlight, the engine in double precision, a first benchmark, the Moon on the GPU and as an example. **And a bug of the released GPU stepper found and mended** | the craters' columns through a band; the app in double precision; the benchmark on a quiet machine |
| `2026-11-24_tpm_roughness` | **Two independent roughness models, both on CPU and GPU**: Kuehrt's correction of the emitted flux, and craters in the boundary condition with a column under each element. Without conduction the second is the first within 0.2 %. The same day: blocking in the CPU's view factors, the Sun's disc in the CPU's shadows, the GPU's loop without the host, the thermal image and the disc's flux, the old Python modules on the core | the crater's own radiation a step late (by choice) |

The conclusion of 24 November in two sentences: every method of the thermal model now exists on both the CPU and the
GPU with the same features, and roughness can be modelled in two independent ways that agree where they must.
What the day did not produce is a result for the paper: those are section 5's.

## 8. Waiting for Greg

**As it stood in the morning** (answered the same day; kept for the record): three downloads, yes or no ("yes! this
is important", and "check what i have already at gregoireh@atmos": done, the table at the top); publish as
0.5.16-beta ("yes when other fixes i asked are done too"); which measurements go in Paper I (Hayabusa2 and the
Moon's are in it now).

**As it stands in the evening:**

1. **Paper I, his check of the equations.** The new ones of sections 2 to 4 and of section 7 are listed with their
   numbers in `~/projects/paper-tpm/CHANGES.md` ((2), (3), (10), (32) to (34), (36), (37), (42), (50), (51), (A3));
   his approved 6, 15 and 17 are now 8, 18 and 20, unchanged; the crater's (now 24 to 30) and the rms slope's still
   have no recorded ok.
2. **Paper I, the red notes "for the authors"** in section 4:
   - which temperature is set beside Diviner's, the model's own or its brightness temperature (1.3 K apart at night);
   - which albedo law for the Apollo sites (as the paper's table gives it: 2 to 6 K under the probes; scaled with
     the albedo: within 0.2 K at Apollo 15 and 2.4 K at Apollo 17);
   - Ryugu: the reading of the factor of two with Shimaki et al.'s thermal inertia as the kind of roughness, which
     is not tested; and whether the case goes further than a check (a fit with uncertainties, the craters on the
     whole shape, the observation of 30 June 2018);
   - which published binary model the coupling is compared with, and section 4.14's list of what is not tested.
3. **Paper I, still his:** the journal with his supervisors; the authors, acknowledgements and funding; the
   headline of "what is new" proposed on 23 November.
4. **`heat1d`:** whether to write to its authors about the two lines found (the surface gradient on unequal layers,
   the conductivity between two nodes).
5. **The engine, found today and not mended** (the list at the top): which first. My order would be the implicit
   schemes and the craters' columns on every core, since the Ryugu case costs 80 min a run on one; then the GPU
   thermal classes in the browser.
6. **The benchmark on the desktop** (RTX 5080): `notes/2026-12-02_tpm_open_items/bench_schemes.py`, one line a
   case.
7. **The scripts that build the bundle**: keep them in `tools/`, so that they stop being lost from `/tmp`? And a
   step in the release workflow that checks the double-precision build, so that it does not rot again?
8. Older: Eli's definition of a contact, for the overlapping events; the notes of the committee's meeting.
