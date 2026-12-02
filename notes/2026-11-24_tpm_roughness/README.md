# Roughness in the boundary condition, and Kuehrt's correction on the GPU

24 November 2026. Item E6 of the papers' plan (`~/projects/paper-tpm/notes/2026-11-17_plan.md`, section 3.0), and
the rest of the engine items the user asked for that day, all at once and each on the CPU and the GPU:

> "ok, i want you to do roughness in BC so we have two independent way of simulating thermal roughness. Do it on
> CPU and GPU like all the other methods. Existing roughness with Kuhrt correction should be CPU and GPU also"

> "as a general rule, all methods should be implemented both CPU and GPU fully so they can be compared and users
> can [choose] on which hardware they run"

Continues `notes/2026-11-23_tpm_view_factor_exact/`.

## Progress

- [x] `tpm::craters::CraterColumns`: a spherical crater under each facet, a column under each element, on the CPU.
- [x] The rim's shadow and an observer's view integrated exactly over each element (Stokes), whatever the number of
      elements.
- [x] Checked against Lagerros (1998, equation 18), the crater's energy, Kuehrt's port and the ground's inertia.
- [x] `tpm::gpu_craters::GpuCraterColumns`: the same on the GPU, nothing crossing to the host at a step.
- [x] `tpm::gpu_roughness::GpuCrater`: Kuehrt's correction on the GPU.
- [x] Python: `kalast.tpm.roughness.CraterColumns`, `Crater.corrections`, `GpuCraterColumns`, `GpuCrater`.
- [x] `tests/test_tpm_roughness.py`: 14 checks pass on the new module (built as a wheel, swapped in by rename).
- [x] Docs (`docs/API.md`), changelog, timeline, commit.
- [x] `rays::Bvh`: rays against triangles on the CPU, a tree of boxes, in double precision.
- [x] Blocking facets in the CPU view factors: `ViewFactors::visible` (`exchange.ViewFactors.visible`).
- [x] The Sun's disc in the CPU shadows: `shadowing::lit_fractions_disc`, the GPU's ray mode traced the same way.
- [x] Both against the GPU (`tests/test_cpu_rays.py`), commit.
- [x] The GPU loop kept on the GPU: `sim.gpu_context()`, `sim.shadows_into`, `GpuStepper.insolate` / `step_flux`,
      `GpuExchange.exchange`; `tests/test_gpu_loop.py`.
- [x] E7: the thermal image and the disc's thermal flux, CPU (`tpm::observe`) and GPU (the renderer), with E5's
      band radiance (`tpm::radiance::Band`, against `GpuRadiance`); `tests/test_thermal_image.py`.
- [x] E12: `kalast.tpm.routine`, `nonuniform`, `explicit`, `implicit` and `heating` compute in the core
      (`tpm::nodes`, `tpm::heating`), against the modules as they were function by function, and the tests.
- [x] Docs, changelog, timeline, commit.

## Two ways of modelling roughness

| | `roughness.Crater` (Kuehrt) | `roughness.CraterColumns` (in the boundary condition) |
|---|---|---|
| What it is | a ratio applied to what a smooth facet sends toward a detector | craters that are part of the ground: each element has its own column |
| Temperatures | the smooth surface's | each element's, with its own history |
| Conduction in the crater | none: every node at instantaneous equilibrium | each element's column, by any of the stepper's schemes |
| Night side, eclipses | no correction (1) | the elements cool through the night and through an eclipse as columns do |
| Cost | a quadrature a facet at each observation | `4 rings^2` columns a facet |
| CPU | `Crater.correction`, `correction_many`, `corrections` | `CraterColumns` with `core.Stepper` |
| GPU | `GpuCrater` | `GpuCraterColumns` |

They describe the same crater: a spherical cap of opening angle `gamma` (Kuehrt's, 180 degrees a hemisphere,
twice the largest slope) covering the share `density` of each facet. Without conduction the second is the first:
the test of both.

## The crater in the boundary condition

`src/tpm/craters.rs` has the equations. In short, on the unit sphere with the crater's floor at `(0, 0, -1)`:

- **Every element sees the same share of the rest**: between two elements of a sphere the view factor is the second's
  area over `4 pi R^2`. Each element receives `S = sin^2(gamma / 4)` times the crater's mean radiosity and sends
  `1 - S` of its own out through the opening. No view-factor matrix: a mean over the elements at each step.
- **The rim's shadow is a plane**: a point is lit when `p . (z - 2 mu0 s) > -cos theta_m` (Lagerros 1998, p. 1126),
  so the part of the crater the rim hides from a direction is a cap of the sphere of radius `theta_m`.
- **Each element's sunlight is exact.** `mu = -p . s` is linear in `p`, so its integral over the lit part of an
  element is `-s` dotted with the vector area of that part, half the integral of `p x dp` around its edge. The edge
  is made of circles of latitude, meridians and the shadow's circle, each with that integral in closed form; the
  runs of the element's edge inside the shadow and of the shadow's circle inside the element make the edge of their
  common part. An element wholly lit or wholly dark, most of them, needs none of it.
- The means of the radiosities close in one line each, with the reflections to every order (Lagerros 1998, equations
  14 to 17):

```text
<J_V>  = A (F L D + (1 - S) E_V) / (1 - A S)
<J_IR> = (<e sigma T^4> + (1 - e) (1 - S) E_IR) / (1 - (1 - e) S)
Q_k    = (1 - A) (F L D_k + (1 - S) E_V + S <J_V>)  +  e ((1 - S) E_IR + S <J_IR>)
```

  `D_k` element `k`'s share of the sunlight, `L` the facet's lit fraction (shadows of the body and of others), `E_V`
  and `E_IR` what other facets send to it (the exchange's results), taken as coming from the whole sky.
- The elements have equal areas: ring `j` holds `4 (2 j + 1)` of them, `4 rings^2` in all (64 for 4 rings).
- What an observer sees, per unit of a facet's area: `(1 - f) e B(T_flat) mu_e` and `f` times the crater's emission
  seen through the opening, with what the elements reflect (Mueller 2007).

Two choices, both the literature's:

- The crater's own radiation is taken from the step before, as Rozitis & Green (2011) do: first order in the step.
- What other facets send reaches the crater from the whole sky, and the crater sends to them as a flat facet would:
  the coupling to the shape goes one way, as in Rozitis & Green (2013).

### Measured

`KALAST_MEASURE=1 cargo test --release --lib tpm::craters -- --nocapture --test-threads=1`:

| Test | Result |
|---|---|
| Each element's vector area from the integral round its edge | the closed form to 1e-13 |
| The crater's sunlight, 5 ring counts, 5 openings, incidences to 89.9 degrees, 4 azimuths | `mu0 (1 - S)` to 2.3e-8 (the axis tilted by 1e-10, see below) |
| Each element's share against a 400 by 400 grid of it | within 3.8e-4, the grid's own error |
| Equilibrium against Lagerros (1998, equation 18), element by element | to 1e-5 (single precision of the result) |
| At equilibrium, out through the opening against in | 1 to 1e-5 |
| A settled turn with conduction (thermal inertia 200, 60 turns of 6 h, 64 elements, Crank-Nicolson) | out / in = 0.999995 |
| Without conduction, against Kuehrt's port converged (512 by 512 nodes) | 32 rings: 4e-5 to 2.2e-3; 8 rings: 4e-5 to 8.6e-3 |
| Thermal inertia 8, 2, 0.5 against the equilibrium, at noon | 2.67, 0.70, 0.18 K: in proportion |
| The same 45 degrees from noon, 400, 800, 1600 steps a turn | 1.70, 1.02, 0.68 K: 0.33 K of inertia plus 547 K / steps |

How the column model comes to Kuehrt's integral at the worst geometry tried (hemisphere, sun 70, detector 50,
azimuth 90 degrees, A 0.3, e 0.7, 20 micrometres), where Kuehrt's own quadrature has settled to 1e-5 by 512 nodes:

| rings (elements) | 4 (64) | 8 (256) | 16 (1024) | 32 (4096) | 48 (9216) |
|---|---|---|---|---|---|
| difference | 2.1 % | 0.79 % | 0.42 % | 0.21 % | 0.13 % |

First order in the size of an element: an element that the shadow's edge crosses is part lit and part dark, and
its one temperature is neither. That is the model's own discretisation, as in every crater model with one column an
element (Spencer 1990; Rozitis & Green 2011), not an error of either code.

Two things found on the way:

- **Sampling the rim's shadow is not enough.** Taken first at `samples^2` points an element, and then exactly along
  `samples` circles of latitude, the sunlight was 2.7 % off at 85 degrees of incidence with 64 elements, and missed
  entirely at 89 degrees: the lit part is then a sliver about 2 degrees wide under the rim, between the circles. Hence
  the exact integral.
- **An edge can lie on the shadow's circle**: with the Sun overhead in a hemisphere the circle is the rim, and at 45
  degrees it runs along two meridians of the elements. Whether such an edge is in the shadow is then a matter of
  rounding, and one case was 25 % off. The shadow's axis is tilted by 1e-10 (1e-5 on the GPU), so that no edge lies
  on the circle; what lies along it then cancels, and the sunlight moves by that much. A crossing at an element's
  corner is taken on both of its runs: a split too many changes nothing, one missed puts a whole arc on the wrong
  side.

### The step's lag

An element's heating by the rest of its crater is computed from the surfaces at the start of the step. Where the
shadow moves, an element that has just entered it keeps for a step the crater's light of the step before: 1.4 K at
most at 400 steps a turn, at 45 degrees from noon, on the elements at the shadow's edge, half that at twice the steps.
With the Sun overhead nothing moves and there is none. Solving the crater's mean with the step (it couples the
elements of a crater as one rank) would remove it; not done.

## On the GPU

`src/tpm/gpu_craters.rs`, `shaders/tpm_craters.wgsl`. The elements' columns are a `GpuStepper`; before each of its
steps a pass, one thread a facet, reads the elements' surfaces where the stepper keeps them and writes what each
absorbs where it reads it, the same exact clipping in single precision. A step sends the Sun's direction and the
sunlight; nothing comes back.

`KALAST_MEASURE=1 cargo test --release --lib tpm::gpu_craters -- --nocapture --test-threads=1`:

| Test | Result |
|---|---|
| What the elements absorb, 300 facets, albedo per facet, partial lit fractions, three Suns | within 2.9e-5 of the largest |
| A turn of 64 facets' craters (576 columns), explicit, Crank-Nicolson, BDF2 | within 0.0022 K of the CPU |
| What an observer sees, at two wavelengths and over all of them | within 3.1e-6 of the largest |

## Kuehrt's correction on the GPU

`src/tpm/gpu_roughness.rs`, `shaders/tpm_kuehrt.wgsl`: `Crater::correction` with the same trapezium over the
crater, one thread a geometry, in single precision. `Crater::angles` and `Crater::corrections` (new on the CPU too)
take a facet's normal and the Sun's and detector's directions in place of the three angles.

| Test | Result |
|---|---|
| Incidence 0 to 85, emission 0 to 75, azimuth 0 to 180 degrees, three craters and materials | within 5.4e-5 of the CPU |
| 400 facets from their normals | within 2e-4, more than a degree from either horizon |
| 300 facets from Python (`tests/test_tpm_roughness.py`) | 4e-5, and 4e-4 on one facet |

The 4e-4 is one node of Kuehrt's quadrature lying on the rim's shadow to within the rounding, lit in single
precision and dark in double: one node's share of the integral, at most a thousandth at 32 by 32 nodes. The tests
allow that much.

The two cut the model off near a horizon at different heights (cosines of 1e-12 and 1e-6), where the correction is
not to be trusted anyway (`Crater::valid_emission`).

## What stands in the way, on the CPU

The user, of the list of what was still one-sided: "it should! Blocking facets (occultations and eclipses) should be
used in view factor on both CPU and GPU", and of the CPU's shadows: "Implement penumbra on the CPU too then no?".

**`rays::Bvh`** (`src/rays.rs`): a tree of axis-aligned boxes over every body's triangles, in double precision, split
at the median of the centres along the widest axis, four triangles a leaf; a segment walks it from the root, and a
triangle is tested by Moller & Trumbore's method. Against testing every triangle on 2,000 random segments through a
holed plane of 800 triangles: the same answer each time. Not `src/shape/bvh.rs`, which another session owns.

**`ViewFactors::visible(triangles, points, threshold, probe)`**: for each pair of facets each in front of the other,
the exact factor (`view_factor::exact`) times the share of the rays between `points` points on each (1, 4 or 16, the
middles of the triangle cut into equal pieces) that no other facet crosses. Two things it took to be right:

- **Only the rays between points each in front of the other's plane.** The exact factor counts only those parts; a
  ray to a point behind went through the facet's own side of the body, and the inner box below was 3 % short.
- **Each ray weighed by the factor's integrand between its ends, `cos cos / r^2`.** Counted alike, the rays measured
  the share of the pairs of points that see each other, which is not what the factor weighs: 16 points a triangle
  were worse than 4. Weighed, the share comes to the factor's own as the points grow many.

With `probe`, the default, four rays between the middles of the facets' quarters go first and the rest only where
they disagree, as the GPU's shadows do with theirs: what hides less than about a quarter of a facet from all four is
missed. On every core (rayon; one thread in the browser).

| Test (`cargo test --release --lib tpm::exchange`) | Result |
|---|---|
| Inside a closed box, nothing between the walls | the exact factors to 1e-6, rows summing to 1 within 1e-5, at 1, 4 and 16 points |
| A box (1 m, facing out) inside a box (4 m, facing in) | the inner box's rows sum to 1 within 1e-5; the walls' within 2.2, 1.9 and 0.9 % at 1, 4 and 16 points, all rays; 2.2 % with the probe |
| The floor's triangle and the ceiling, the box between | 0.1998 seen alone, 0.1458 with the box |
| Two squares with a wall between | nothing seen |

The walls' few per cent come from triangles of 8 m2 against a box 1 m wide; on a shape model's facets, small against
what hides them, the share is finer for the same points.

**`shadowing::lit_fractions_disc(triangles, sun, facets)`**: each facet's lit share with the Sun a disc, traced as the
GPU's ray mode traces it (`shaders/raytrace.wgsl`, `sun_rays.wgsl`): its three corners and its centre, each seeing the
share of the limb-darkened disc (linear, `u = 0.56`) that its rays reach, `samples` rays a point each carrying the
same share of the light, on a golden-angle spiral turned for each point by the GPU's own hash, and `probe` rays first,
half on the rim and half inside. A point Sun takes one ray a point. Every body's triangles in one frame: the body's
own relief and the other body both shadow. The CPU's exact clipping (`lit_fractions`, a point Sun) stays as the
reference.

| Test (`cargo test --release --lib shadowing`) | Result |
|---|---|
| A tiny facet under the edge of a wall's shadow, the Sun overhead, 256 rays | half the disc, within 0.02 |
| The Sun moved 20 units across the edge either way, then 120 (the disc 50 wide) | less, more, none, all |
| A point Sun, 1,152 facets under a tilted plate | the exact clipping on every facet it finds wholly lit or wholly dark |

### Against the GPU

`tests/test_cpu_rays.py`, on `res/plane_crater_1024-5000_h=0.437.obj` (a crater in a plane, 2,048 facets), the GPU's
in a window in the background:

| | |
|---|---|
| `ViewFactors.visible`, 16 points, the probe | 2.4 s on the laptop's cores; reciprocity to 2.9e-6; the plane's flat facets see nothing of each other |
| Each facet's share sent to the crater, against the hemicube (128 px) | within 0.0003 at the median, 0.0038 at most, over the bowl's 1,296 facets |
| Each factor of 1e-3 or more, against the hemicube | within 2.1 % at the median (the hemicube's are from each facet's centre) |
| `lit_fractions_disc`, 64 rays and 16 tried first, the Sun 20 degrees up | 0.02 s; 86 facets in a penumbra |
| A point Sun against the exact clipping, facets facing the Sun all lit or all dark | 99.92 % of 1,296 the same; the one other a corner shared across a ridge |
| Against the GPU's ray mode, facets all lit or all dark | all 1,962 the same |
| In the penumbrae | the same at the median, 0.17 at most: one of a facet's four points whose first rays agree on one side and not on the other |

The exact clipping gives what nothing hides along the direction whichever way a facet faces; the rays, as the GPU's,
give nothing to a facet facing away. The 276 facets of the crater's far wall that differed at first were those.

## The GPU loop on the GPU

The user: "GPU path could be improved to be GPU only without CPU blocking unless users asks data accessed? like the
shadowed facets indices". Before, a script read each frame's shadows back (`sim.facet_shadow`), gave them to
`GpuStepper.set_lit`, read the exchange's fluxes back from `GpuExchange.absorbed` and gave them to `GpuStepper.step`;
and the steppers ran on a GPU device of their own, not the window's.

- **`sim.gpu_context()`**: the window's device and queue as a `GpuContext` (wgpu's handles are shared by cloning),
  once the window is open. Steppers, exchanges and craters built on it run where the renderer's results are. In the
  browser, where a page cannot wait for a GPU of its own, it is the only one a script has.
- **`sim.shadows_into(body, target)`**: each frame the window draws, after its own facet pass (maps or rays), a small
  pass (`shaders/facet_lit.wgsl`, `src/app/facet_lit.rs`) turns the body's answer into lit fractions and writes them
  into the target's `set_lit` buffer: the maps' fixed-point sums over `2^24`, or one minus the rays' hidden share.
  Nothing read back. The two facet passes were split so that their compute is encoded once and then either read back
  or written into the targets (`penumbra::Pass::facets_into`, `RayTracing::facet_shadows_into`); the rays' pass is
  whole there, not a range of facets a turn of the loop as the UI app's readback is.
- **The exchange inside the stepping** (`GpuExchange::exchange`, `shaders/tpm_exchange_io.wgsl`): each body's
  stepper writes its sunlight (`insolate`, `step_sun`'s first half); `gather` takes it over `1 - A` and the surfaces
  into the exchange, the reflections are followed as `absorbed` follows them, and `scatter` adds what each facet
  absorbs to its stepper's flux, and gives it to the body's craters if it has them; `step_flux` steps from there. One
  submission, nothing read back.

| Test | Result |
|---|---|
| Two plates facing each other, the lower in sunlight, 200 steps (Rust) | the GPU loop within 0.0001 K of the host's, insolation, exchange and step on the CPU between steps; the plate facing away at 264 K |
| The same from Python, 100 steps | within 6.1e-5 K; the plate facing away at 240.6 K |
| A crater in a plane, the Sun turned over it in 40 frames, the shadow maps into a stepper | the same temperatures as the readback and `set_lit`, to the bit; up to 553 facets shaded |
| The same with the ray mode, the Sun a disc | the same to the bit; up to 716 facets shaded |

## The thermal image and the disc's flux (E7), and the band (E5)

The user: "E7, thermal image and disc-integrated thermal flux in the renderer ... implement this in core", and of
E5's band radiance: "complete this".

- **The band** (`tpm::radiance::Band`): `e int B(T, lambda) R(lambda) dlambda` by the trapezium over the response's
  wavelengths, in double precision with the defined constants, tabulated and read by straight lines between nodes as
  `GpuRadiance` reads the same table. Python's `BandRadiance` keeps its names and wraps it. A first try with the
  Planck function of Kuehrt's port was 1.2e-4 off at 40 K: its constants are the MATLAB's, rounded (`C1 = 1.191e-16`,
  `C2 = 1.438769e-2`); the two roughness models keep that one between them, the band has the defined constants.
- **On the CPU** (`tpm::observe`): `disc_flux`, the sum over the facets of what each sends toward the observer times
  its area and its share in view (the ray shadows with the observer a point) over its distance squared; `image`, a
  ray through each pixel to the nearest facet (`rays::Bvh::nearest`), the renderer's camera (a view along `dir`,
  vertical field, row 0 at the top), and the image's flux, each pixel's radiance times its solid angle,
  `(2 tan(fovy/2) / height)^2 cos^3`, or for an orthographic camera its area over the distance squared.
- **On the GPU** (the renderer): `sim.request_thermal_image(radiance)` renders the facet ids as `facet_id` does, and
  a compute pass (`shaders/thermal_image.wgsl`) gives each pixel the radiance of its facet; the image is read back,
  and its flux taken as on the CPU (`simulation::image_flux`). The radiance comes from the host or from each body's
  `GpuRadiance` on the window's GPU, put together there; `GpuRadiance.bind_stepper` reads a `GpuStepper`'s surfaces
  where they are and `run` computes without a readback. The facet-id pass draws flat meshes only, and so does this.

| Test (`tests/test_thermal_image.py`, an icosphere of 5,120 facets, radiance varying over it) | Result |
|---|---|
| The band's integral against numpy's | 7.8e-16 |
| The table against the integral between nodes, 30 to 500 K | 8.6e-5 |
| The band on the GPU against the CPU | 6.7e-7 |
| The GPU's image against the CPU's rays, pixel by pixel | 99.8 % of 4,144 the same, the rest on edges between facets |
| The two images' fluxes | the same, 0.12941 |
| The image's flux against the sum over the facets | 0.12941 and 0.12942 |
| The image from a `GpuStepper`'s surfaces, nothing crossing to the host | the same within 2.2e-7 |

In Rust (`cargo test --release --lib tpm::observe`): a sphere of uniform radiance sends it times its disc (the
icosphere's own projected polygon) within 3e-3 by the facets and 1e-2 by a perspective and an orthographic image; a
sphere half behind another is seen for what shows.

## The Python modules on the core (E12)

The user, of the list of what still computed in numpy and scipy: "fix this". The five modules keep their names,
their signatures and their results; the numbers come from the core.

Wrapping them over `core.Stepper` would have changed their results: they step **nodes** at depths `z` by the
variable-spacing second difference, where the stepper steps **layers** by the heat crossing between them. So their
numerics were ported as they are, in double precision as numpy computed them:

- `tpm::nodes`: the coefficients, the stable step, the surface balance by Newton's method for every facet at once,
  the explicit step (in place on the caller's array when it is contiguous double precision, so a long run copies
  nothing), RKC's coefficients and stability boundary (scanned and bisected as before), `Explicit` (forward Euler,
  RKC, the surface solved again at every stage) and `Implicit` (backward Euler, Crank-Nicolson, BDF2: the surface
  eliminated, the interior's tridiagonal system factorised once and solved for every facet, Newton's method on the
  surface, BDF2's first step the 2/3 one as before); heat1d's grid, layers and laws, element-wise over arguments
  broadcast as numpy did.
- `tpm::heating`: the first-order flux a body's rows absorb, the reflections on its own block (the Neumann series),
  the emitted flux, the screening estimate, the synodic period, and the pairing with a proxy (a k-d tree, the nearest
  centroid, the lower index on a tie). The view factors are `exchange::ViewFactors`, which gained `block`, `hstack`
  and `vstack` for it; `heating.ViewFactors.matrix` still gives a `scipy.sparse` matrix, made on request, and the
  saved file is the same.

Against copies of the modules as they were (`git show HEAD:...`), every public function and class, 1-D and 2-D,
scalars and arrays, single-precision temperatures, errors:

| | largest difference |
|---|---|
| `routine` (coefficients, stable step, surface balance, conduction), `nonuniform` (all), `explicit` (RKC's coefficients, boundary and stages; `Solver` both schemes, both boundaries, its attributes) | 0, to the bit |
| `implicit.Solver`, three schemes, both boundaries, BDF2's history given from outside | 4e-14 of the temperatures (Thomas's elimination where scipy called LAPACK) |
| `heating`: products, absorbed flux (1, 3, 8 bounces), reflections, saved file, `SynodicTable` | 3e-16 |
| `heating`: emitted flux, screening estimate, synodic period, `FacetMap` (against scipy's `cKDTree`), the builder (values exactly at the threshold kept, as before), `pathological_facets` | 0 |
| `heating.ViewFactors.row_sums` | 1.3e-7 (summed in double precision; scipy summed in single) |

`examples/analytical/sinusoidal.py`, run as it was and on the core (copies, in the scratch folder), prints the same
errors on every line; its timing table, one run each:

| scheme | before (s) | on the core (s) | error (K), both |
|---|---|---|---|
| explicit forward Euler | 0.49 | 0.15 | 0.588 |
| explicit RKC | 0.16 | 0.06 | 4.489 |
| implicit backward Euler | 0.09 | 0.06 | 0.805 |
| implicit Crank-Nicolson | 0.14 | 0.08 | 0.006 |
| implicit BDF2 | 0.10 | 0.07 | 0.023 |

The tests: `test_conduction`, `test_tpm_stepper` (its Python references now on the core), `test_tpm_exchange`,
`test_lazy_imports`, `test_self_heating`, `test_cpu_rays` pass; `test_stubs` passes but for its coverage check,
which fails on stub classes no case covers (`TelescopeConfig`, six in `kalast/shape.pyi`), from before this.

What changed by design:

- The heating factors are kept in the core's single precision. A hemicube's are single precision already, so for
  them nothing changes; factors given in double precision are rounded (6e-8 at most).
- A single-precision temperature array is computed in double precision and written back, where numpy computed part
  of the stencil in single (1e-6 at most).
- `implicit.Solver.ab`, the banded matrix for `scipy.linalg.solve_banded`, is gone with the call; `a`, `c` and `v`
  stay. `heating.ViewFactors.block()` gives the core's `ViewFactors` where it gave a `scipy.sparse` matrix.
- `nonuniform.conduction_1d` also takes scalars for its properties, and the heat1d laws broadcast every argument.

The module was built as a wheel and swapped in by rename before any `.py` imported a new name, the working tree
being in use by other runs: those going on then import none of the five.

## Where it is

| | |
|---|---|
| `src/tpm/craters.rs` | `CraterColumns`, the exact clipping (`Shadow`), the binding, eleven tests |
| `src/tpm/gpu_craters.rs`, `shaders/tpm_craters.wgsl` | `GpuCraterColumns`, three tests against the CPU |
| `src/tpm/gpu_roughness.rs`, `shaders/tpm_kuehrt.wgsl` | `GpuCrater`, two tests against the CPU |
| `src/tpm/roughness.rs`, `src/py/tpm/roughness.rs` | `Crater::angles`, `Crater::corrections`, from Python too |
| `src/tpm/gpu_stepper.rs` | what another pass on the same device reads and writes |
| `src/tpm/core.rs` | `Ground::from_parts`, for the elements' ground |
| `src/py/tpm/gpu.rs` | `GpuCraterColumns`, `GpuCrater` |
| `kalast/tpm/roughness.py`, `.pyi` | `kalast.tpm.roughness` |
| `tests/test_tpm_roughness.py` | both models, both sides, from Python |
| `src/rays.rs` | `Bvh`, two tests |
| `src/tpm/exchange.rs` | `ViewFactors::visible` and its binding, three tests |
| `src/shadowing.rs` | `lit_fractions_disc` and its binding (`kalast._rs.shadowing.lit_fractions_disc`), two tests |
| `tests/test_cpu_rays.py` | both on a crater in a plane, and against the GPU's hemicube and ray mode |
| `src/app/facet_lit.rs`, `shaders/facet_lit.wgsl` | the shadows turned into lit fractions on the GPU |
| `src/app/pass/penumbra.rs`, `src/app/raytrace.rs`, `src/app/window.rs`, `src/app/mod.rs`, `src/app/simulation.rs` | the facet passes encoded once; the targets written each frame; the window's GPU given to the simulation |
| `src/py/app/simulation.rs` | `sim.gpu_context()`, `sim.shadows_into` |
| `src/tpm/gpu_exchange.rs`, `shaders/tpm_exchange_io.wgsl` | `GpuExchange::exchange`, a test against the host |
| `src/tpm/gpu_stepper.rs`, `src/py/tpm/gpu.rs` | `insolate`, `step_flux` and their bindings |
| `tests/test_gpu_loop.py` | the shadows into a stepper and the exchange in the loop, from Python |
| `src/tpm/observe.rs` | `image`, `disc_flux`, the camera, their bindings, two tests |
| `src/tpm/radiance.rs` | `Band` and its binding; `GpuRadiance::bind_stepper`, `run` |
| `src/app/facet_id.rs`, `shaders/thermal_image.wgsl`, `src/app/window.rs`, `src/app/mod.rs`, `src/app/simulation.rs` | the GPU's thermal image and its flux |
| `src/py/app/simulation.rs` | `sim.request_thermal_image`, `sim.thermal_image` |
| `kalast/tpm/radiance.py` | `BandRadiance` over the Rust band; `disc_flux`, `thermal_image` |
| `tests/test_thermal_image.py` | the band, the image and the flux, CPU against GPU |
| `src/tpm/nodes.rs` | the older solvers on node depths and heat1d's helpers, their bindings (`kalast._rs.tpm.nodes`), three tests |
| `src/tpm/heating.rs` | the first-order absorbed flux, the reflections, the proxy pairing, their bindings (`kalast._rs.tpm.heating`), two tests |
| `src/tpm/exchange.rs` | `ViewFactors::block`, `hstack`, `vstack`; `from_dense` in either precision, `from_csr` reading numpy's index arrays |
| `kalast/tpm/routine.py`, `nonuniform.py`, `explicit.py`, `implicit.py`, `heating.py` | the wrappers |
