# A random relief in the boundary condition (Senshu et al. 2022), the flux correction by the lit share, and the implicit schemes on threads

3 December 2026. Greg: "can we implement the same roughness model for TPM as they have so this is comparable and
is another option in kalast to simulate roughness and compare different methods and results?" On weighting the
flux correction by the lit share, "C = 1 + s f (R - 1) with s the lit fraction, so a shadowed facet gets no
correction": "agreed". And, relayed by the main session the same day, the home PC's Ryugu job ran on one core of
sixteen: the implicit schemes and the crater columns were to step on threads, the same to the bit.

## Progress

- [x] The implicit schemes (backward Euler, Crank-Nicolson, BDF2, Newton's surface included) step their columns on
      threads, a share of the facets each; the crater columns' absorbed light, equilibrium and radiance go over the
      facets on threads. The same temperatures to the bit (tests against one thread, single and double precision)
- [x] The flux correction weighted by each facet's lit share, `1 + s (C - 1)`, on the CPU, the GPU, in Python and
      in the browser's bridge
- [x] The Lommel-Seeliger albedo as a law of the material (`albedo_lommel_seeliger`), on the CPU and in the GPU's
      sunlight
- [x] `relief.rs`: Senshu et al.'s generator, a repeating lattice, the horizons' table, view factors by rays and by
      their formula, `ReliefColumns` (the relief under each facet, a column under each triangle), `ReliefProfiles`
      (TPM2's way: references by latitude, a facet by its normal); Python classes
- [x] `gpu_relief.rs` and `shaders/tpm_relief.wgsl`: the GPU's twin
- [ ] The relief's tests run (Rust, CPU and GPU)
- [ ] Senshu et al.'s figures 10 and 12 (the generator), 4 and 5 (the patch through 1 August 2018)
- [ ] Ryugu with TPM2's relief at Shimaki et al.'s best fit, against their curves and TIR
- [ ] The grid in sigma and thermal inertia, on the home PC

## The implicit schemes on threads

`core.Stepper`'s implicit step went along each layer across all the facets, one thread. It now cuts the facets into
shares (512 facets at least, up to four a thread) that the threads eliminate, balance at the surface and fill in
side by side; nothing is written to the temperatures before every share has its surface, so an error leaves them
as they were, as before. Each column's arithmetic is the one it was, operation for operation, so the temperatures
are the same to the bit whatever the threads: `implicit_steps_on_threads_are_one_threads_to_the_bit` steps 2,600
columns of 14 layers twelve times by each scheme, with one material and with a ground whose every column, layer and
law (the Moon's) differ, the surface by a flux and by a given temperature, Newton's balance to six iterations, on
one thread and on four, and compares every value's bits. `CraterColumns.absorbed`, `equilibrium` and `radiance`
compute each facet on a thread of its own; `the_facets_on_threads_are_each_facet_alone` compares 300 facets on four
threads with each facet computed alone, bit for bit. `stepper.parallel = False` steps on one thread.

Crank-Nicolson on 491,148 columns of 48 layers (the craters of 13,643 facets, 36 elements each), on this laptop
through the machine's queue, 4 threads, the median of seven times four steps:

| | before (the installed module) | one thread now | 4 threads now |
|---|--:|--:|--:|
| one material | 42.9 ms a step | 33.7 ms | 15.8 ms |
| a ground (arrays of each layer and column) | | 56.5 ms | 21.2 ms |

The first version, which read each row through a vector of rows, took 330 ms on one thread: every element loaded
its row's address again and nothing was vectorised. Each row is bound to a slice of its own before its loop now.
On 4 threads the step is bound by memory, not by arithmetic: 2.7 times, not 4.

## The flux correction by the lit share

`radiance.observed(..., crater=..., lit=...)` and `GpuObserved` weight Kuehrt's correction by each facet's lit share
`s`: `1 + s (C - 1)`, `C` the correction of a facet in full sunlight. A facet in the shadow of the body takes none
of it, one half lit half. Without `lit` (or `set_lit`, `bind_stepper` on the GPU) every facet is lit, as before.
The correction's ratio is that of a crater in sunlight: in the shadow of the relief the crater is not lit, and what
the smooth surface's temperature carries is the whole of what the facet sends.

For Paper I's section 2.7.2, in its list of assumptions: "A facet that the relief of the body shadows in part,
its lit share s, takes 1 + s (C_i - 1) of the correction: none in shadow."

## The Lommel-Seeliger albedo

Senshu et al. (2022, section 2.4 and appendix 1) absorb the sunlight by the Lommel-Seeliger law, `I/J = w / (4 pi)
cos i / (cos i + cos e)`, with `w` set from Ryugu's reflectance at `i = 30, e = 0`. What such a surface absorbs is one
less what it sends back to the sky, its directional-hemispherical reflectance:

```text
A(i) = (w / 2) (1 - mu ln(1 + 1/mu)),   mu = cos i
     = A0 (1 - mu ln(1 + 1/mu)) / (1 - ln 2)
```

kalast keeps the material's `albedo` the albedo at normal incidence, `A0 = (w / 2)(1 - ln 2)`, so that
`albedo_lommel_seeliger = True` on a `Properties` or a `Ground` makes the albedo grow toward `A0 / (1 - ln 2) = 3.26
A0` at grazing incidence, in place of `albedo_incidence`. It is read where the sunlight is computed from the Sun's
direction, as the Moon's law is: `solar_bc`, `insolation`, the GPU's `step_sun` and `insolate`, the exchange's
first scattering, and the relief's triangles each at its own incidence. Tests: the integral of the law over the sky
at four incidences within 2e-5; the GPU's sunlight within 5e-3 K of the CPU's columns after 100 steps.

## The relief: kalast's code (`src/tpm/relief.rs`, `gpu_relief.rs`, `shaders/tpm_relief.wgsl`)

**The generator** (Senshu et al. 2022, section 2.1): a patch of 32 x 32 x 2 equilateral triangles of unit side; the
vertices of the lattice of side `2^L` raised or lowered by a normal law, then each triangle cut into four and the three
middles of its edges moved from the middle of their ends, `D` times; the smallest side `2^(L - D)`. The papers say
the move is drawn with "variance sigma times the horizontal side length": as a standard deviation of `sigma l`
(`spread="deviation"`) their figures 10 and 12 come out, as a variance (`"variance"`) they do not (below). The lattice
repeats across the plane (`periodic`, the default), so that no triangle stands at an edge; `periodic=False` is the bare
patch as they drew it. Their numbers are SplitMix64's and Box-Muller's, the same on every machine; `seed` chooses one.

**Shadows and view**: a point of a triangle is lit when the Sun is above its horizon in the Sun's azimuth, its own
triangle's slope included. Along a straight line the relief is a plane within each triangle, so the steepest rise
from a point is at the edges the line crosses: the horizon is exact from those crossings (the lines `u`, `v`, `u + v`
of the lattice). It is kept for `samples` points of each triangle (1, 4, 16 or 64: the centroids of its quarters,
and so on) in `azimuths` azimuths, read between two by a straight line; `lit(d, exact=True)` marches the rays at the
very azimuth. A point is in view of an observer by the same test.

**Exchange inside the relief** (`compute_views`): `"rays"`, kalast's: from each triangle `rays` rays over its
hemisphere weighted by the cosine (a stratified grid, turned by a golden-ratio angle from a triangle to the next),
followed through the repeating relief to the triangle they meet or to the sky; then each pair's two estimates
averaged so that `A_k V_kj = A_j V_jk`, and `sky_k = 1 - sum_j V_kj`. `"disc"`, Senshu et al.'s: `V_kj = 2 cos t_kj
(1 - 1 / sqrt(1 + A_j cos t_jk / (pi d^2)))` between centroids where the line between them is clear, the nearest copy
of `j`, no sky.

**A step** (`ReliefColumns.absorbed`), for facet `f` and its triangles `k`, `F` the sunlight at the body, `L` the
facet's lit share, `s_k` the triangle's lit share, `mu_k` the cosine of the Sun on it, `A(mu)` the material's albedo
by its law, `A0 = A(1)`, `e` the emissivity, `E_V`, `E_IR` what other facets send to the facet (W/m2 on its plane):

```text
D_k   = F L s_k mu_k
J_V   = A(mu) D + A0 (V J_V + sky E_V)                  (physics.scattered; else nothing scattered)
J_IR  = e sigma T^4 + (1 - e) (V J_IR + sky E_IR)       (Bounces::All; One: e sigma T^4, absorbed once; None: no exchange)
Q_k   = (1 - A(mu_k)) D_k + (1 - A0) (V J_V + sky E_V)_k + e (V J_IR + sky E_IR)_k
```

the radiosities iterated to `1e-7` of their size; on the GPU a fixed number of bounces that leaves them there
(`ceil(ln 1e-7 / ln c)`, `c` the largest albedo or `1 - e`). What an observer sees of a facet, per unit of its area:
`mu_e sum_k a_k L_k / sum_k a_k`, `a_k` the projected area of triangle `k` in view, `L_k = e B(T_k)`, plus what it
reflects of the others' (as far as the thermal exchange is followed) with `physics.reflected`: the mean radiance over
what is seen, as Senshu et al. render it, times the facet's projection. `physics="senshu"` is theirs: one thermal
bounce, nothing scattered, nothing reflected in what is seen; with `compute_views("disc")` and the material's
`albedo_lommel_seeliger`, their model whole.

**TPM2's way** (`ReliefProfiles`): one reference facet a latitude (its normal at the longitude 0, the spin about `z`)
covered by the relief, stepped through the Sun's path of the day (`suns`, equal steps over one turn) for `rotations`
turns, the last kept. A facet of normal `n` takes the latitude of `n` (`asin n_z`) and its local time from the Sun's
hour angle from `n`'s meridian, the reference's step with that hour; read between the two nearest latitudes and the
two nearest steps; the observer turned with the facet back to the reference's meridian. Shimaki et al.'s "effective
latitude and longitude" are the same. The shadows the body casts on the facet are not in it, as they are not in TPM2.

### Tests (Rust, `cargo test --release --lib tpm::`: 119 passed with the relief, CPU and GPU)

- `the_relief_is_senshus_lattice`: 2048 triangles (`L = D = 2`), 33 x 33 vertices bare, 512 at `D = 1`; a seed one
  relief; the triangles' shadows on the plane tile the patch; every normal up; more sigma, more slope.
- `the_horizons_table_is_the_rays_marched`: triangles read otherwise from the table than by the rays at 180, 720 and
  2880 azimuths, over 24 directions from 5 to 85 degrees of elevation: under 1 % at 720, fewer at 2880.
- `a_flat_relief_is_a_flat_facet`: no view factor, the whole sky, `(1 - A) F mu` absorbed, `e B mu_e` seen.
- `the_view_factors_are_reciprocal_and_close`: `A_k V_kj = A_j V_jk` to 1e-12, each row and its sky one.
- `the_disc_factor_is_the_point_formula_far_off`: Senshu et al.'s factor within 1 % of `cos cos A / (pi d^2)` past 8
  units.
- `at_equilibrium_the_relief_sends_out_the_sunlight_it_takes`: without conduction, what leaves to the sky, scattered
  and emitted, is what the Sun gives, to 1e-5 (and what the triangles take is the sunlight crossing the plane within
  2 %, the horizons' sampling).
- `senshus_physics_is_one_bounce_and_no_scattering`: term by term, the Lommel-Seeliger albedo included.
- `the_facets_on_threads_are_each_facet_alone`: 40 facets on four threads, each alone, bit for bit.
- `a_facet_by_its_normal_takes_its_latitudes_profile`: a facet five steps of longitude east is its reference five
  steps on, to 1e-6.
- On the GPU, `the_gpu_is_the_cpu` (each physics, 40 facets of 512 triangles: what each triangle absorbs, median and
  worst against the CPU, at most a point's share of the sunlight where a point's horizon is within a float of the
  Sun; what each facet shows within 2e-3) and `a_day_on_the_gpu_is_the_cpus` (two days of Crank-Nicolson, the GPU's
  columns within 0.05 K of the CPU's on the mean). Skipped on a software adapter, as the GPU's other comparisons.

The first GPU run read the stepper's surfaces as if they came first in its buffer; they are each column's first
layer (`t[c * layers]`), as the craters' shader reads them. Mended before any of these numbers.

## Senshu et al.'s figures 10 and 12: the generator (`generator.py`, `generator.csv`, `generator.png`)

At sigma 0.4, four seeds:

| reading | D | peak of cos(slope) | FWHM | mean slope |
|---|--:|--:|--:|--:|
| deviation | 0 | 0.91 | 0.34 | 33.6 deg |
| deviation | 1 | 0.77 | 0.44 | 40.1 deg |
| deviation | 2 | **0.57** | **0.56** | 44.3 deg |
| variance | 0 | 0.95 | 0.26 | 28.3 deg |
| variance | 1 | 0.93 | 0.44 | 38.7 deg |
| variance | 2 | 0.55 | 0.60 | 47.8 deg |

Their figure 10, for D = 2: the peak "at around cos theta = 0.56 and FWHM of the distribution is about 0.55" (p. 13).

The bulk reflectance at `i = 30, e = 0` over a flat surface's, by the Lommel-Seeliger law (their figure 12, read at
sigma 0.5: about 0.955, 0.925 and 0.89 for D = 0, 1, 2, read off the figure, +-0.005):

| reading | D = 0 | D = 1 | D = 2 |
|---|--:|--:|--:|
| deviation | 0.950 +- 0.005 | 0.919 +- 0.010 | **0.890 +- 0.008** |
| variance | 0.976 +- 0.002 | 0.942 +- 0.008 | 0.885 +- 0.006 |

(+- the spread over four seeds.) The standard deviation is their reading: figure 12 at every D, figure 10's peak and
width. `spread="deviation"` is the default.

**Sigma against the rms slope** (kalast's definition, as for craters: the slope angles' mean square weighted by the
plane's area; D = 2, four seeds): sigma 0.2 is 30.3 +- 0.9 degrees, 0.4 is 46.8 +- 1.0, 0.5 is 52.1 +- 0.9. Shimaki
et al.'s 0.41 +- 0.08 is 47 +- 5 degrees, as quoted before from their numbers.
