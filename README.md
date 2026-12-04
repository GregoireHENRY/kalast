<img src="res/kalast-256.png" alt="" width="120" align="right">

# kalast

DOI: [10.5281/zenodo.24840634](https://doi.org/10.5281/zenodo.24840634), every version of kalast on Zenodo.

Kalast is a thermophysical model (TPM) for binary asteroids; it applies to
other airless bodies as well. Kalast is also an image simulator for spacecraft
cameras, in the visible and in the infrared. Its renderer serves several other
uses — viewing and interacting with meshes, generating lightcurves — see the
[`examples/`](examples/) folder.

Download the [latest version of kalast here](https://github.com/GregoireHENRY/kalast/releases).
You can directly run the executable and open an example script from the UI.
Or use it in your browser, nothing to install, at
[kalast.greghy.com](https://kalast.greghy.com): the same UI app, computing on
your machine (a browser with WebGPU: a recent Chrome, Edge or Safari). In
Chrome or Edge it can work in a folder of yours, where a script's data goes.
It is the latest release; *offer betas*, in its app tab, opens the beta.

Kalast focus is doing sciences with highest performance possible (core written
in Rust + GPU/shaders) while being accessible by everyone (wrapper written in
Python + UI).

![The kalast UI app](res/kalast-ui.png)

![Four Mars Express HRSC SRC images of Phobos, drawn by kalast and through the camera's response](res/phobos-hrsc-showcase.jpg)

Four Mars Express HRSC SRC images of Phobos (top), drawn by kalast with the
light of Mars and a bounce (middle), and as the camera would record kalast's
(bottom): [examples/phobos_shadows_fit](examples/phobos_shadows_fit).

You can also run it in your terminal:

```sh
./kalast                                        # starts the kalast UI app
./kalast examples/crater_self_shadow/main.py    # load a Python example
./kalast examples/crater_self_shadow/main.rs    # load a Rust example
./kalast res/plane_crater_1024-5000_h=0.437.obj # load a mesh
```

More info on [Running kalast for the first time](#running-kalast-for-the-first-time).
There are also additional resources to read, here or in the documentation tab
of the UI app:
- [res/README.md](res/README.md) to get data
- [docs/API.md](docs/API.md) python API
- [docs/CONFIG.md](docs/CONFIG.md) config options
- [docs/CONTROLS.md](docs/CONTROLS.md) UI controls
- [examples/README.md](examples/README.md) examples scripts

You can also write me an email at [gregoireh@pm.me](mailto:gregoireh@pm.me) if
you have any question or want any feature added.

## TPM

Several solvers of the heat conduction equation are implemented, all on a
variable-spacing depth grid:
- explicit: forward Euler, plus Runge–Kutta–Chebyshev super-time-stepping for
  problems where the depth system is no longer tridiagonal — lateral
  conduction, FEM, or a GPU port
- implicit: backward Euler, Crank–Nicolson, BDF2

Validated against analytical solutions (damped thermal wave, slab relaxation)
in `examples/analytical/`, and pinned by tests: error budgets, amplitude decay
and phase lag, and the observed order of accuracy — 1 for backward Euler, 2 for
Crank–Nicolson and BDF2.

The surface boundary condition includes:
- solar radiation
- self- and mutual heating (thermal re-emission and reflected sunlight)

Depth BC:
- adiabatic
- internal flux for larger bodies

Shadows, eclipses and occultations are computed by shadow mapping on the GPU
(a CPU ray-tracing path exists, and is slower).

View factors for self- and mutual heating are computed by the hemicube method
on the GPU: occlusion comes free from the depth test, one render yields a whole
row, and the result is stored sparse (0.3 % dense on the Didymos pair).
Radiosity is first order by default, with more bounces on request. Validated
to 0.07 % against the closed form for perpendicular squares.

Once surface temperatures are known, the infrared image is rendered from the
observer: emitted plus reflected flux, through a camera's resolution, field of
view, filters and spectral response function.

Surface roughness is treated twice, once per wavelength range. In the infrared,
the Kuehrt spherical-crater model corrects the emitted flux — beaming, which
makes a rough surface read hotter and flatter at low phase — with multiple
scattering after Lagerros (1996) and Mueller (2007). In the visible, Hapke's
macroscopic roughness (θ̄, 1984) enters the photometry and the lightcurves.

## Renderer

Kalast's renderer was first written to watch TPM results — surface temperatures
evolving as the bodies spin. Matplotlib and MATLAB had served before, and both
slowed the CPU simulation down.

The renderer runs on the GPU through [wgpu](https://github.com/gfx-rs/wgpu), a
pure-Rust implementation of the [WebGPU](https://gpuweb.github.io/gpuweb/)
standard, natively on every platform.

Shadow mapping uses PCF and fits its light frustum to the bounding boxes of the
bodies in the scene automatically.

Kalast is also a UI app for editing scripts and interacting with the rendered
scene, in the spirit of Blender or Unity.

## Shape models

Shape models represent a body's surface as triangular facets. Of the many
formats, kalast reads Wavefront `.obj` only.

## Running kalast for the first time

Kalast carries its own Python. Rust examples `.rs` come pre-compiled.
Editing one, or opening a `.rs` of your own, means compiling it.
If the machine has no cargo the kalast UI app fetches a minimal toolchain into
`toolchain/` next to the executable. 

The bundles are not code-signed, so Windows warns once at the first launch of
`kalast.exe`: *More info*, then *Run anyway*.

macOS refuses to run a bundle downloaded with a browser until it is flagged
cleared, use: 

```sh
xattr -cr /path/to/kalast-v*-*
```

Then double-click `kalast.app` in that folder to open the UI app; `./kalast`
runs it from a terminal.

Write your own scripts in `scripts/`. `examples/` holds kalast's examples,
which each update replaces: an example you changed or added there is first
moved, whole, to `scripts/backup/before-v<version>/`.

Kalast is also available as a [PyPI package](https://pypi.org/project/kalast)
and as a [crate](https://crates.io/crates/kalast).

```sh
pip install kalast          # Python -- do this in a venv, you can use astral uv
pip install "kalast[editor]"  # the same, with ty for the UI app's script editor
cargo add kalast            # Rust
```

## Linux requirements

- `glibc >= 2.35`

## If you want to clone and compile it yourself

- `src/`: Rust core. Written to be usable standalone by Rust users, independent
  of Python — the Python wrapper must not compromise its speed.
- `kalast/`: Python wrapper. Provides Pythonic usage of Kalast (e.g. object
  references) for users less familiar with Rust. Built with maturin.
- `shaders/`: wgpu shaders (`.wgsl`) used by the rendering pipeline.
- `examples/`: Examples of usage of Kalast. `examples/old/`
  are earlier/superseded versions kept for reference, not maintained
- `res/`: resources folder.
- `out/`: default output directory for simulation results.

Create a virtual environment for the dependencies and the build. I recommend
Astral's `uv`. Then, from within your venv, run the following to build
kalast DLL for python `kalast/_rs.abi3.so` (its name on macOS):

```sh
maturin develop
```

Build in debug (the default) while implementing features or fixing bugs. But use
`--release` for benchmarks, and once a feature works.

```sh
maturin develop --release
```

Beyond the default `opt-level = 3` there is nothing worth adding:
`lto = "fat"` + `codegen-units = 1` were measured on this project and gave
no improvement.

kalast computes in single precision. For double precision build with the
`use_f64` feature: the engine, the UI app and the Python module then compute
in `f64` (`kalast.Float` is `numpy.float64`), and what a GPU computes and
draws stays single, as GPUs are.

```sh
maturin develop --release --features ext,use_f64       # the Python module
cargo run --release --features use_f64 --bin kalast    # the UI app
```

The UI app can also be started from the kalast python module:

```sh
python -m kalast examples/two_spheres/main.py
```

## Citing kalast

If you use kalast in your work, please cite it:

> G. Henry, *kalast: binary asteroid thermophysical model and image simulator*, Zenodo,
> doi:[10.5281/zenodo.24840634](https://doi.org/10.5281/zenodo.24840634).

This DOI stands for every version of kalast. Each release also has its own DOI on
[Zenodo](https://doi.org/10.5281/zenodo.24840634), to cite the version you used.

```bibtex
@software{henry_kalast,
  author    = {Henry, Grégoire},
  title     = {kalast: binary asteroid thermophysical model and image simulator},
  publisher = {Zenodo},
  year      = {2026},
  doi       = {10.5281/zenodo.24840634},
  url       = {https://doi.org/10.5281/zenodo.24840634}
}
```

## Credits

The UI app's icons are VS Code's [Codicons](https://github.com/microsoft/vscode-codicons)
(CC BY 4.0) and [Catppuccin's icons for VS Code](https://github.com/catppuccin/vscode-icons)
(MIT); their licences are in `src/app/gui/assets/`.
