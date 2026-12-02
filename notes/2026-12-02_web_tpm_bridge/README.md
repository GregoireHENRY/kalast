# 2026-12-02 — The browser page's Python: the thermal model's newer parts

The user, 2 December, of the status note's line "The browser page's Python lacks the newer thermal parts. They now
say 'not in the browser yet', and the bridge must be written before the beta is redeployed": "do this".

Written by a parallel agent of the kalast session, in `web/` only. Nothing is committed, nothing is deployed: the
page was built into a scratch folder and tested there. The numbers below are of the tree at `6cae400` with these
changes on it.

## Progress

- [x] `kalast._rs.tpm.nodes` and `heating`: `kalast.tpm.routine`, `explicit`, `implicit`, `nonuniform` and `heating`
      run in the page again (numpy until 24 November, in the Rust core since, which the page did not reach)
- [x] `core`: `Stepper`, `flux_bc`, `bottom_flux`, `insolation`; a material's laws on `Properties` and `Ground`;
      a graded ground by depth; `examples/moon/equator.py` runs in the page
- [x] `exchange`, `emit`, `column`, `radiance`, `roughness`
- [x] Tested: the same calls on the desktop and in the page (`digest.py`), the package's own tests, the examples
- [ ] The GPU's thermal classes (`kalast._rs.tpm.gpu`): not possible from `web/` alone, see below

## In short

- **Every name of `kalast._rs.tpm` that the package imports is in the page**, computed by the engine's own
  function: 77 names in nine modules, each class with every member the desktop's has (`names.py`). The eight GPU
  classes still say "not in the browser yet".
- **The page gives the desktop's numbers.** 3,907 values on 348 lines, the same inputs on both sides: all the same
  to the bit but 111, which differ in their last digits, by at most 1.2e-7 of the value in single precision (one
  unit in the last place) and 9e-15 in double precision: the page's `exp`, `acos` and `powf` are not the desktop's.
  The 69 errors among them are of the same type on both sides, and all but one in the same words.
- **The package's own tests pass in the page** where they need neither a window nor the GPU: the 73 the desktop
  passes, in eight files.
- **The examples give the desktop's output**: `moon/equator.py` (385.2, 100.1, 93.5 K), `analytical/roughness.py`,
  `slab_relaxation.py` and `sinusoidal.py`, line for line. The Moon takes 16 s in the page for 2 s on the desktop.
- **Three faults found on the way.** One in the engine: Simpson's rule read past its arrays, so
  `kalast.tpm.emit.radiance` never worked (told to the main session, mended there the same hour). Two in the page as
  it was: one `Ground` stepping two arrays in turn mixed what it keeps for each (45 units in the last place after
  4,000 steps), and a `Ground` did not keep the shape it was assigned. Both mended here.
- **Not in the page:** the thermal model on the GPU, the hemicube's view factors, the CPU's shadows
  (`kalast._rs.shadowing`). The first two need the engine to read a GPU result without waiting on the device.

## What is in the page now

Each is the engine's function, called as the desktop's bindings call it; `web/src/tpm.rs` holds them, behind the
bridge's `py_fn` and three new steps on numpy's own memory (`py_tpm_flux_bc`, `py_tpm_bottom_flux`,
`py_tpm_stepper_step`).

| Module | Names | What |
|---|--:|---|
| `tpm.nodes` | 17 | `column`, `coefficients`, `uniform_coefficients`, `max_dt`, `surface_newton`, `conduction_step`, `rkc_coefficients`, `rkc_stability_boundary`, `rkc_stages_for`, `transition_layers`, `conductivity_law`, `polynomial`, `heat1d_step`, `newton_law_fn`, `newton_law_dfn`; classes `Explicit`, `Implicit` |
| `tpm.heating` | 7 | `dot`, `radiosity`, `absorbed_rows`, `emitted`, `delta_t_estimate`, `synodic_period`; class `FacetMap` |
| `tpm.exchange` | 2 | class `ViewFactors` (`exact`, `visible`, `from_csr`, `from_dense`, `block`, `hstack`, `vstack`, `csr`, `row_sums`, `dot`, `shape`, `nnz`); `absorbed` |
| `tpm.emit` | 8 | `planck`, `planck_photon_count`, `spectral_radiance`, `steradian`, `irradiance`, `reflectance`, `radiance`, `planck_array` |
| `tpm.radiance` | 4 | class `Band` (the table, `radiance`, `exact`, `brightness_temperature`, `solar_irradiance`); `observed`, `thermal_image`, `disc_flux` on the CPU |
| `tpm.roughness` | 4 | classes `Crater` (Kuehrt's correction) and `CraterColumns` (the craters in the boundary condition); `rms_slope_deg`, `coverage_for_rms_slope_deg` |
| `tpm.column` | 1 | class `Column` |
| `tpm.core` | 23, 4 of them new | new: class `Stepper` (the five schemes), `flux_bc`, `bottom_flux`, `insolation`. `Ground` gained `graded(..., conductivity, density)`, `graded_depths`, `radiative_conductivity`, `heat_capacity_polynomial`, `albedo_incidence`, `stability_maxdt(..., temperatures)` |
| `tpm.properties` | 11 | `Properties` gained the three laws, `stability_maxdt`, `compute_thermal_inertia`, `compute_conductivity`, `compute_diffusivity`, and the engine's own words for itself |

How it is made:

- **Objects the engine keeps.** A `Ground`, a `Stepper`, view factors, a band, a solver, craters live in the
  engine's memory, in a store of their kind; Python holds an index. When Python drops its handle the engine drops
  the object and gives the index again. Before, every `Ground` a script made stayed until the page was closed.
- **Arrays.** Temperatures `(layers, facets)` are stepped on numpy's own memory, as before. Other arrays go and
  come back as typed arrays; the page's Python gives them the desktop's types and shapes (float32 from the core,
  float64 from `nodes`, `heating`, `radiance`; int64, uint32, uint64 where the desktop has them; tuples where it
  gives tuples).
- **Arguments** are checked as the desktop checks them, with its words: where it takes one float type alone
  (`nodes`' depths, `emit`'s arrays, the exchange's triangles) another is a `TypeError`; where it takes either, or
  a list (a band, the image, `observed`, the corrections, since `6cae400`), so does the page.

## What changed in the page as it was

Found by running the desktop's tests and the digest in the page; each made the page differ from the desktop.

- **One `Ground` stepping two arrays.** A ground keeps, for each temperature array it steps explicitly, what a
  float cannot hold of each node's step, by the address of the array's values. In the page numpy's memory reaches
  the engine as a copy made for the call, at the same address for every array of one size: two bodies' temperatures
  stepped in turn by one ground shared their remainders. Measured before the mend, 4,000 steps of two arrays:
  63 of 96 values off the desktop's, by up to 45 units in the last place (0.0007 K). Now the steps that read the
  remainder (`heat_conduction` with a `Ground`, `Stepper.step`) go through a copy kept at one place for each of
  the script's arrays (`tpm::at_its_place`), and the two agree to the bit. One array a ground, which is every
  example's case, was right before too: 8,000 steps to the bit.
- **A `Ground` keeps the shape it is assigned**: a number stays `(1, 1)`, one value a facet `(1, facets)`, one a
  layer `(layers, 1)`, as on the desktop, where the page made full arrays of them. Two of
  `tests/test_tpm_ground.py`'s seven tests failed in the page for it and for the next point.
- **`effective_temperature` names what does not broadcast** in the desktop's words.
- **A whole number comes back a float where the desktop gives a float** (`stability_maxdt`, the properties'
  functions, every new function): JavaScript's 250 came back as Python's `250`, not `250.0`.
- **`repr(Properties)` is the engine's**, with the laws in it; the seven numbers are kept in single precision as
  the desktop keeps them.
- `Ground` and `Properties` say their attributes by name (`dir`, the python tab's completion).
- `kalast.util.FLOAT_BITS` is in the page's constants (32).

## Tested

The page built by `web/build.sh --page <scratch folder>`, served on 127.0.0.1:8777, opened in a headless Chrome of
its own (`run_in_page.mjs`: Chrome's DevTools protocol, nothing installed). The desktop is `.venv`'s module, rebuilt
by the main session at 17:19 with the day's engine changes; the page was built after them.

**1. Names** (`names.py`): the desktop's public names of each module, and every member of each class.

| Module | In the page |
|---|---|
| `core` | 23 of 23 |
| `column` | 1 of 1 |
| `emit` | 8 of 8 |
| `exchange` | 2 of 2 |
| `heating` | 7 of 7 |
| `nodes` | 17 of 17 |
| `properties` | 11 of 11 |
| `radiance` | 4 of 4 |
| `roughness` | 4 of 4 |
| `gpu` | 0 of 8: each says it is not in the browser yet |

**2. The same calls on both sides** (`digest.py`, `compare.py`): each function and method once or more on fixed
inputs, through the package where it has a wrapper (`kalast.tpm.routine`, `explicit.Solver`, `implicit.Solver`,
`nonuniform`, `heating`, `radiance.BandRadiance`) and directly otherwise; 0.2 s on the desktop, 6 s in the page.

| Module | Lines | Values | The same to the bit | Largest difference, single | double |
|---|--:|--:|--:|--:|--:|
| properties | 22 | 48 | 48 | | |
| core | 111 | 1,482 | 1,475 | 1.1e-7 | |
| nodes | 61 | 814 | 814 | | |
| exchange | 33 | 363 | 363 | | |
| heating | 27 | 305 | 305 | | |
| emit | 8 | 36 | 32 | 9.3e-8 | |
| radiance | 40 | 391 | 314 | | 1.1e-15 |
| roughness (Kuehrt's) | 12 | 74 | 57 | | 2.9e-15 |
| roughness (the craters' columns) | 26 | 361 | 355 | | 8.7e-15 |
| column | 8 | 33 | 32 | | |
| all | 348 | 3,907 | 3,795 | 1.1e-7 | 8.7e-15 |

- Differences are relative to the value. In single precision they are in `emit` (Planck's function: the page's
  `exp` is not the desktop's) and in three of `core`'s lines (the implicit schemes on the Moon's ground, whose
  albedo's law takes an `acos`); in double precision in `radiance`, `roughness` and the craters (`acos`, `sin`,
  `powf`). Everything stepped without them is the same to the bit.
- 69 of the lines are errors (49 `ValueError`, 18 `TypeError`, an `IndexError`, an `AttributeError`): every one of
  the same type on both sides, and in the same words but one (setting `Column.t`: Python's words for a property
  without a setter, where the desktop has pyo3's).
- In it: the five schemes of `Stepper` on one material, on one material with laws and on a graded ground with the
  Moon's laws; 4,000 explicit steps of a graded ground, whose deep layers move by less than a float holds; one
  ground stepping two arrays in turn; the craters' columns stepped by Crank-Nicolson; the thermal image in both
  projections; view factors exact and with a plate in the way; `emit.radiance`, which the desktop gives since its
  module was rebuilt with the engine's mend (35.238098, Simpson's rule over the seven panels, as numpy sums it).

**3. The package's own tests** that need neither a window nor the GPU, run in the page as they are:

| Test file | Desktop | Page |
|---|--:|--:|
| `test_conduction.py` | 14 | 14 |
| `test_planck.py` | 6 | 6 |
| `test_tpm_exchange.py` (with scipy) | 18 | 18 |
| `test_tpm_flux_bc.py` | 4 | 4 |
| `test_tpm_ground.py` | 7 | 7 (5 before today's mends) |
| `test_tpm_stepper.py` | 11 | 11 |
| `test_tpm_bottom_flux.py` | 4 | 4, the GPU's one saying "no GPU here" |
| `test_tpm_roughness.py` | 14 | 9, the GPU's five not run ("no GPU here") |

**4. The examples**, the page's own files, against the desktop's output:

| Example | Desktop | Page | Output |
|---|--:|--:|---|
| `moon/equator.py` | 2 s | 16 s | the same six lines: 385.2, 100.1, 93.5 K at the equator; the same opened as a visitor opens it |
| `analytical/roughness.py` | 0.1 s | 3 s | the same 43 lines |
| `analytical/slab_relaxation.py` | 2 s | 10 s | the same 7 lines |
| `analytical/sinusoidal.py` | 2 s | 12 s | the same 75 lines but the six run times |
| `analytical/backends.py`, `machine_benchmark.py`, `tpm_gpu_vs_cpu.py` | | | stop saying `GpuRadiance`, `GpuContext`, `GpuTpm` is not in the browser yet |
| `analytical/cavity_heating.py` | | | stops at `sim.hemicube`, which the page has not |
| `sphere/tpm.py`, `tpm_variable_1.py`, `tpm_variable_2.py`, `tpm_obliquity.py` | | | opened as a visitor opens them and set going with P: 1,900 to 14,000 iterations in 10 s, no error (the ground's setters changed today) |

The page's times include its start and Python's (2 s); matplotlib and scipy are fetched the first time. The machine
was busy with other runs.

**5. In the page alone** (`page_only.py`, 15 checks): 300 grounds made and dropped in turn take one index, the
indices of 50 dropped blocks of view factors are given to the next 50, an array of a ground keeps its ground, the
eight GPU classes and the simulation's six GPU hooks say they are not in the browser, the engine's float is 32
bits.

## Not in the page, and why

- **The thermal model on the GPU**: `kalast._rs.tpm.gpu`'s eight classes (`GpuContext`, `GpuTpm`, `GpuStepper`,
  `GpuExchange`, `GpuCraterColumns`, `GpuCrater`, `GpuRadiance`, `GpuObserved`), and `sim.gpu_context()`,
  `sim.shadows_into()`, `sim.request_thermal_image()`, `sim.thermal_image()`. They read their results back by
  waiting on the device (`kalast::gpu::Context::read_f32`: `map_async`, then `device.poll(Wait)`), and
  `Context::new` waits for an adapter (`pollster::block_on`). A page cannot wait: WebGPU answers in a later turn of
  the browser's loop. It needs, in the engine, a context made from the page's own device and a read that hands back
  a promise; Python can then hold a call until it is kept, as `step()` holds one for a frame (JavaScript Promise
  Integration, Chrome and Edge). That is work in `src/`, not in `web/`.
- **The hemicube's view factors**: `sim.request_hemicube()`, `sim.hemicube()`, so `kalast.tpm.heating`'s
  `ViewFactorBuilder` and `examples/analytical/cavity_heating.py`. The same wait. View factors on the CPU
  (`ViewFactors.exact`, `visible`) are in the page now.
- **Shadows on the CPU**: `kalast._rs.shadowing` (`lit_fractions`, `lit_fractions_disc`). Not a module of the
  thermal package and not asked for here; a thermal run on the CPU alone in the page would want it. The renderer's
  shadows (`sim.facet_illumination`) are in the page.
- `kalast._rs.tpm.routine.update_thermal_state`, which the package does not import, and `kalast._rs.math`
  (`trapez`, `simpson_1_3`, ...): as before.

A caution that is not new: where the desktop raises a `PanicException` (the engine met something it does not
handle), the page stops, since its engine cannot unwind. `emit.radiance` was such a case until today's mend.

In the page the engine has one thread: `ViewFactors.visible`, `observed` and the thermal image go facet by facet
where the desktop takes every core.

## Found in the engine

`kalast::math::simpson_1_3`, `simpson_3_8` and `boole` read past the end of their arrays for any input, so
`kalast.tpm.emit.radiance(f, r, w)` raised a panic on the desktop whatever it was given. Told to the main session
with the lines and a reproduction; mended there in `src/math.rs` the same afternoon (`469c06e`), and the page is
built with the mend.

## The page's size

| | Before | After |
|---|--:|--:|
| `kalast_web_bg.wasm` | 19,794,669 bytes | 20,107,017 |
| the same, gzip | 8,312,029 | 8,429,141 |
| `kalast_web.js` | 176,343 | 178,735 |
| `kalast-python.zip` | 79,355 | 91,673 |

1.6 % more WebAssembly. "Before" was built at 16:16 and "after" at 17:23: the engine's own changes of the afternoon
are in the difference too.

## Where it is

| File | What |
|---|---|
| `web/src/tpm.rs` (new) | the thermal functions and the kept objects for the page's Python; `at_its_place` |
| `web/src/python.rs`, `web/src/lib.rs` | the grounds in `tpm.rs`'s store, a ground's laws read and set, `stability_maxdt` with temperatures, `heat_conduction` with a ground at the array's own place, the functions of `tpm.rs` after its own, `FLOAT_BITS` |
| `web/python/kalast/_rs/_page.py` | `Properties` with laws, the kept objects' handles (`_Kept`), the arguments' checks |
| `web/python/kalast/_rs/tpm/core.py` | `Stepper`, `flux_bc`, `bottom_flux`, `insolation`; `Ground`'s gains and kept shapes |
| `web/python/kalast/_rs/tpm/nodes.py`, `heating.py`, `exchange.py`, `emit.py`, `column.py`, `radiance.py`, `roughness.py` | the modules, in place of the stand-ins |
| `web/python/kalast/_rs/tpm/properties.py` | floats where the desktop gives floats |
| `digest.py`, `compare.py`, `names.py`, `page_only.py`, `run_in_page.mjs` (this folder) | the tests |

To run them again, from the repository:

```sh
nice -n 15 web/build.sh --page /tmp/kalast_page                       # this tree's page alone
python3 -m http.server 8777 --bind 127.0.0.1 --directory /tmp/kalast_page &
N=notes/2026-12-02_web_tpm_bridge
.venv/bin/python $N/digest.py > /tmp/desktop.txt
node $N/run_in_page.mjs http://127.0.0.1:8777/ $N/digest.py > /tmp/page.txt
.venv/bin/python $N/compare.py /tmp/desktop.txt /tmp/page.txt
node $N/run_in_page.mjs http://127.0.0.1:8777/ tests/test_tpm_stepper.py        # one of the package's tests
node $N/run_in_page.mjs http://127.0.0.1:8777/ --page-file examples/moon/equator.py
node $N/run_in_page.mjs http://127.0.0.1:8777/ --direct examples/sphere/tpm_variable_1.py --seconds 10 --play
node $N/run_in_page.mjs http://127.0.0.1:8777/ $N/page_only.py
```

`run_in_page.mjs` starts a Chrome of its own without a window (its profile in the system's temporary folder), puts
the script among the page's files through the browser's storage, and prints what the script printed. The page
fetches Python (Pyodide) from its CDN as it always does.

## Open

- The GPU's thermal classes and the hemicube in the page: the engine's non-blocking read first.
- `kalast._rs.shadowing` in the page.
- A line for the changelog when the beta goes out, for whoever writes it: in the browser, `kalast.tpm`'s solvers,
  `Stepper`, the exchange, the roughness models, the band radiance and the thermal image on the CPU run as on the
  desktop.
