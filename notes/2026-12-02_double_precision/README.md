# Double precision as an option, in the UI app and the Python module too

2 December 2026, afternoon. The user, reading the morning's status ("Double precision covers the engine only; the UI
app and the Python module stay single precision"): "UI app and python should allow to use double precision as
optional too". And of `tests/test_stubs.py`, which "still fails its coverage check, as before": "fix this".

The morning's work on the same subject is in `notes/2026-12-02_tpm_open_items/README.md`, "The engine in double
precision": there `use_f64` built the engine alone.

## Progress

- [x] The UI app compiles with `use_f64` (64 errors, 61 of them in `src/app/window.rs`).
- [x] The Python bindings compile with it (4 errors, one cause).
- [x] The binaries, the Rust examples and the tests compile with it.
- [x] The Rust tests in double precision, the UI app included: 513 of 513.
- [x] The Python module built in double precision, and the whole Python suite run against it: 65 of 66 files.
- [x] `kalast.Float` and `kalast.FLOAT_BITS`: a script can ask which precision it runs on.
- [x] A Rust example run in a double-precision UI app is built in double precision.
- [x] `tests/test_stubs.py`: its coverage check passes, 6 of 6.
- [x] Single precision after the change: every target compiles, the two suites run again (below).
- [x] README, `docs/API.md`, changelog.
- [x] Found by the paper's verification runs the same evening, and mended: in single precision the explicit
      scheme stood still on layers much thinner than a problem asks for (below).
- [x] The exact view factor takes arrays of either precision; Newton's method stops at a float's spacing.

## In short

- **`use_f64` now builds everything in double precision**: the engine, the UI app, the Python module, the binaries
  and the Rust examples. Single precision stays the default, and what is released (wheels, bundles, the page).
- **What a GPU computes stays single precision in both builds.** A GPU has no other; the scene (places, poses, the
  Sun, the thermal model on the CPU) is in the engine's precision and is narrowed where it is written to the GPU.
- **In single precision nothing changes**: each conversion added is the identity there, and no operation was
  reordered.
- **Tests:** 513 of 513 Rust tests in double precision; the Python suite against a double-precision module: 65 of
  66 files, the 66th (`test_crate_package`) failing on my scratch copy's layout and not on precision.

## How to build it

```sh
maturin develop --release --features ext,use_f64       # the Python module
cargo run --release --features use_f64 --bin kalast    # the UI app
cargo test --release --lib --no-default-features --features use_f64    # the Rust tests
```

`ext` is named with `use_f64` because features given on maturin's command line take the place of
`pyproject.toml`'s.

## What a script sees

- `kalast.Float` is the build's numpy type, `numpy.float32` or `numpy.float64`; `kalast.FLOAT_BITS` is 32 or 64
  (`kalast.util` has both).
- The arrays the engine returns have that type. Those it changes in place must have it: `core.columns` makes them,
  or `numpy.zeros(shape, dtype=kalast.Float)`. An array of the other type is refused there with a message naming
  the type wanted. Other arguments are converted.
- The GPU's classes (`kalast._rs.tpm.gpu`), the renderer's buffers and what is read back from them are `float32` in
  both builds.
- A script written with `core.columns` and `kalast.Float` runs on both builds unchanged: the test suite does.

## What was changed

The UI app mixed the two: `glam::Mat4` (always single) beside `crate::Vec3` and `Float` (the engine's), and uniforms
declared with the engine's types, which a double-precision build would have sent to the GPU as `f64`.

- **One rule.** The scene is computed in the engine's `Float`; a value is narrowed once, where it is written to a
  uniform or a buffer. `kalast::Precision` (`src/lib.rs`) gives the two crossings, `single()` and `of_single()`,
  for `Float`, `Vec2`, `Vec3`, `Vec4`, `Mat3`, `Mat4` and `Quat`: the identity unless `use_f64`.
- `src/app/uniform.rs`: the uniforms are `glam`'s single-precision types by name.
- `src/app/window.rs`: the camera's matrix and each shadow layer's fit are computed in the engine's precision and
  narrowed into the uniform; the level-of-detail cuts, the grid and the frame's export take the engine's copy; the
  shadow layers kept from frame to frame compare in the engine's precision; the labels and the diagnosis project
  through the GPU's matrix, as the GPU draws.
- `src/py/app/simulation.rs`: a body's matrix from a script is the engine's `Mat4`.
- `src/app/cargo.rs`, `src/app/mod.rs`: a `.rs` example run in the UI app is compiled against kalast with the app's
  own features. `use_f64` is now passed on with `embed` or `ext`, its build folder is its own (`python-f64`,
  `plain-f64`), and the precision is part of the number the app checks before it loads the library. Without this a
  double-precision app would have loaded an example compiled in single precision.
- `src/lib.rs`: the app is back in the `use_f64` build, kalast's own `println!` with it, and the error that said
  "the engine alone" is gone.
- `src/util.rs`, `src/py/mod.rs`, `kalast/util.py`, `kalast/__init__.py`: `FLOAT_BITS` and `Float`. The Python side
  reads the constant with a default of 32, so the browser's page, which has not the constant, is single precision
  as it is.
- `examples/crater_self_shadow/main.rs`: one `f32` became `kalast::Float`, so the example builds in both.
- Two tests (`src/app/lod.rs`, `src/app/window.rs`) used `f32` by name.

## Tests

| | Single precision | Double precision |
|---|---|---|
| Every target compiles (`cargo check --all-targets`) | yes | yes (`--features use_f64`) |
| Rust, `cargo test --release --lib --no-default-features` | 513 of 513; 516 of 516 with the evening's three tests | 513 of 513; the thermal model's 100 of 100 again in the evening |
| Python, the 66 files of `tests/` | 66 of 66 | 65 of 66 (`test_crate_package` needs the real repository) |
| The UI app's binary (`cargo build --release --bin kalast`): its interpreter starts (`--python-check`) | yes | yes (`--features use_f64`) |
| A Rust example built for that binary (`--precompile examples/crater_self_shadow/main.rs`) | | 1 built, 0 failed, against kalast with `embed` and `use_f64` |
| The browser's build (`cargo check --target wasm32-unknown-unknown` in `web/`) | yes | not built: the page is single precision |

The double-precision Python run: the wheel built with `--features ext,use_f64` into a scratch folder, unpacked
beside a copy of `tests/`, and each file run there, so that the installed module (which other runs on this laptop use) was
not touched. `core.columns` gives `float64` there.

## The explicit scheme on thin layers, in single precision

Found the same evening by the runs made for Paper I's section 4 (December's own test of the paper, the adiabatic
slab): with 1000 layers of 0.1 mm and 2 million explicit steps of 0.072 s, the profile ended 2.5 K from its solution
after 40 h on average (3.8 K at most), where 100 layers were within 0.003 K and BDF2 with 1000 layers within
0.0005 K.

- **The cause.** Each step changed a temperature by under a millionth of a kelvin, and a temperature near 285 K is
  known to 3e-5 K in single precision: every step was rounded away. kalast keeps what a step cannot add (a
  compensated sum) since 22 November, but the explicit scheme kept it only in the layers that take a small share of
  the differences around them: the thick layers of a graded column, where it was first needed. Equal layers at their
  stability limit take a share near 1, so they kept nothing, on the reasoning that a float then drops only
  differences under 3e-4 K. That holds for a profile nearly settled, not for a smooth one far from it that crosses
  each thin layer in tiny steps. The implicit schemes and the GPU's explicit scheme always kept it.
- **The mend** (`src/tpm/core.rs`, `src/tpm/stepper.rs`). A layer now keeps its remainder also where its largest step
  is under 128 spacings of its temperatures' float, measured every 64 steps, whatever its share. `core.Stepper`'s
  explicit scheme does the same for one `Properties`, which the three calls `flux_bc`, `heat_conduction`,
  `bottom_flux` cannot: they remember nothing between two steps. Layers whose steps are large are stepped as
  before, to the bit, so an active column costs what it did.
- **Measured** (`tpm::stepper::tests::thin_layers_stepped_explicitly_follow_their_solution`): 1001 rows of 0.1 mm at
  0.56 of the stability limit, a quarter wave of 10 K held at the top over an adiabatic base, which decays by the
  same factor at every step exactly. A step is 6.9e-6 K, a fifth of a float's spacing; over 60,000 steps the base
  cools by 0.4064 K.

| | Distance from the exact solution |
|---|---|
| `Stepper("explicit")`, one material, single precision | 2.7e-5 K (one spacing of the float) |
| `Stepper("explicit")`, a `Ground` of equal layers, single precision | 2.7e-5 K |
| The three calls with one material, single precision | 0.406 K: the profile did not move |
| Any of the three, double precision | 1.6e-11 K |

- **Its cost:** none measured. An explicit step of 200,000 columns on the CPU (`bench_schemes.py` of
  `notes/2026-12-02_tpm_open_items/`, the module of before and the new one run in turn, three times each, the
  machine in use): 2.28 to 2.37 ms before and 2.36 to 2.47 ms after on one material of 32 layers, where most
  layers now keep their remainder (a constant flux: the deep layers hardly move); 15.0 to 15.5 ms before and 15.1
  to 15.6 ms after on a graded ground with the Moon's laws.
- **What stays:** `heat_conduction(t, properties, dt, dz)` called by itself keeps nothing and cannot; a script that
  steps thin layers explicitly with it wants a `Ground`, a `Stepper`, or the double-precision build. The API
  reference says so.
- For Paper I: the red note of section 4.1 ("the compensated sum in every explicit step, or this warning kept") is
  answered by the code; table 4's last lines are to be made again.

Two smaller things from the same runs:

- The same message met a float32 array given to `radiance.thermal_image` (the Ryugu runs): the thermal image, the
  disc's flux, `observed`, a band's table and the roughness corrections take arrays of either precision now.
- `kalast.mesh.view_factor_exact` refused float64 arrays with "'ndarray' object is not an instance of 'ndarray'".
  It takes arrays of either precision and lists now. Its result has the build's precision: 2e-8 from the closed
  forms through single-precision vertices, 2e-14 in double.
- Newton's method at the surface could not meet a threshold under the spacing of the temperature's own float
  (1e-5 K near 393 K): the iterations ran out between two neighbouring floats and the balance was refused, with a
  message about the temperatures. It stops at the spacing now (`tpm::core::tests::newtons_method_stops_at_a_floats_spacing`).

## `tests/test_stubs.py`

Its coverage check failed on seven classes that no case looked at: `TelescopeConfig`, and the shape module's
`View`, `Maplet`, `ViewReport`, `Report`, `Surface` and `Hull`. Each now has a live object in the test's list, so
each stub is compared with what the module really has: the config's telescope group, and a small hill of 17 points
rendered under three Suns and solved once from those three images (under a second). 6 of 6 pass, and the stubs
agree with the module. Only `tests/test_stubs.py` changed.

## Not done

- **Nothing builds double precision by itself.** The release workflow tests single precision only, so the option
  can rot as it had (64 errors grown unseen). A `cargo check --features use_f64 --all-targets` step would keep it:
  offered, not added, as a failing step on another platform would hold a release.
- **Linux and Windows were not built in double precision**: only this Mac. Code under another platform's `cfg` may
  still mix the two.
- The browser's page in double precision: not asked, not built.
- The renderer's images were not compared between the two precisions beyond the tests' own tolerances.
- The double-precision binary was not driven through a session by hand: its window code is the Python module's,
  which the suite runs (thermal images, shadows, the GPU loop, the reference renderer), and the binary itself was
  only started and asked to build an example.
- Releases, wheels and bundles stay single precision: double is a build from source.
