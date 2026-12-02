# Ryugu against Hayabusa2's TIR: a first comparison with kalast (2 December 2026)

The user, 2 December: "as comparison/validation vs others TPM and Binary TPM and existing thermal dataset (Moon
missions/observations, Hayabusa2, ...) are being done, they can be included in paper", and of the data: "check what i
have already at gregoireh@atmos in home kalast archive folder". His committee, 23 November: validate against real
data (the Moon, Deimos and Phobos, Hayabusa2), with numbers and not only pictures.

Nothing on Ryugu had been started. This is the first pass: one observation of TIR (1 August 2018, 120 images
over 13 hours, more than a turn of Ryugu), kalast's thermal model on Ryugu's shape with the kernels' geometry, and
the two set beside each other pixel by pixel, in kelvin. Hayabusa2's data are public (JAXA's DARTS): this note is not private.

Thermal inertias are in J m-2 K-1 s-1/2. Brightness temperatures are TIR's: the temperature of a black body
giving the radiance measured in the band (emissivity 1), as the archived products hold them.

## Progress

- [x] What sits on atmos listed, and the part needed copied to the laptop (578 MB); nothing from the internet
- [x] TIR's products read, their camera laid on the shape: 120 images, the silhouettes overlap at 0.97
- [x] TIR as read here against TIR as published: the same three numbers
- [x] kalast's thermal model on the whole shape (196,608 facets), with shadows: 14 thermal inertias
- [x] Roughness as Kuehrt's ratio, four roughnesses: 70 models scored against 3.0 million pixels
- [x] Roughness as craters with their own columns, on a coarser shape (13,643 facets): 9 cases of the 20 planned
- [x] The exchange between facets, on the coarser shape: one case
- [x] What the runs leave out, measured: the season, the settling, the steps, the reflected sunlight, the pointing
- [ ] Not done: a fit facet by facet, the craters' columns on the whole shape, the observation of 30 June 2018,
      TIR's own blur in the model (the last section)

## In short

1. **The geometry, the shadows and the image hold on real data.** With SPICE's kernels alone the shape falls within
   7 pixels of TIR's Ryugu; after a shift fitted on the silhouette, the two silhouettes overlap at 0.965 to
   0.972 in each of the 120 images, and the relief's own marks (boulders, the ridge's flanks) correlate at 0.53 to
   0.62 between TIR's images and kalast's.
2. **TIR as read here is TIR as published.** The day's peak of the mean curves is 339.9 K in Shimaki et al.'s
   convention (theirs: 339 ± 12 K), at 13.8 h (13.5 ± 1.2 h), and the hottest pixel 375.2 K (their hottest facet:
   374.9 K).
3. **A smooth Ryugu fits at no thermal inertia**, as Okada et al. (2020) and Shimaki et al. (2020) found with their
   own models. TIR's day is flat: at the equator 320 K at 9 h, 333 K at 14 h, 324 K at 17 h. kalast's smooth
   surface at its best (200) is 15 K too warm there at 13 h and 17 K too cold at 9 h, and 20 to 25 K too cold in
   the morning and the late afternoon at 30 to 50 N: 16 K rms over the pixels, 10 K between the mean curves.
4. **Kuehrt's ratio flattens the day, not enough.** Applied to the smooth surface's radiance it brings the pixels'
   rms from 15.7 to 12.6 K at best, along a valley from (250, 20 deg) to (600, 47 deg): each roughness has its
   thermal inertia, none follows the morning.
5. **Craters with their own columns follow TIR's day.** On the coarser shape, hemispherical craters over 92 % of the
   ground (an rms slope of 47 degrees, the published roughness) with a thermal inertia of 500: a mean difference of
   -0.9 K, 5.9 K rms over the pixels, **2.1 K between the mean curves**, under TIR's stated accuracy (3 K). At 40
   degrees the best is 400 (0.0 K, 6.6 K, 3.3 K).
6. **So kalast reads a thermal inertia of 400 to 500 with a rough surface of 40 to 47 degrees, where Shimaki et al.
   read 225 ± 45 at 47 ± 5 degrees.** The roughness is the same; the thermal inertia is about twice theirs. The
   cause is the kind of roughness, not the data: a concave crater takes back half of what it radiates and so
   sends more toward an observer near the Sun at any hour, where their random relief lowers the noon level. With
   craters, 225 is 19 K too warm (section "Beside the published values").
7. **This is a check, not a retrieval.** One ground for the whole body, two numbers tried on a grid, the best
   read off the rms; no error bars. It shows that kalast, given a published shape and published kernels, makes
   thermal images whose mean curves sit within 2 to 3 K of TIR's, and how much the thermal inertia read leans on
   the roughness model.
8. **For Paper I:** the case is usable as a validation against measurements with these numbers; the sentence that
   needs care is the thermal inertia, which cannot be quoted without its roughness model. A roughness of tilted
   facets without a cavity is the model kalast does not have.
9. **Found in kalast** (not patched; reproductions below): Kuehrt's ratio at its default 32 nodes is up to 6 % from
   its settled value; `Stepper("crank-nicolson")` and the craters' calls each run on one core; `CraterColumns` has
   no band; `thermal_image` refuses single-precision radiances with a message that does not say so.

![TIR's day beside kalast's, by latitude](ryugu_curves.png)

## The data

**On atmos** (`gregoireh@atmos-rob.oma.be:~/kalast/data/`, read only, nothing written there):

| | size | what |
|---|--:|---|
| `hayabusa2/bundles/TIR/` | 34 GB | the PDS4 bundle: `data_btemp` (3.7 GB, the brightness temperature images, 179 days), `data_raw`, `calibration`, `browse`, `document` |
| `hayabusa2/SHAPE_SPC_3M_v20190328.obj` | 349 MB | Ryugu at 3 million facets |
| `hayabusa2/ryugu_g_200p_spc_v20200323/` | 91 MB | L3 products of 1 August 2018 on the 200k shape (`*_l3.txt`, `*_l3.vtk`), with four alignment files (`*_l2.tf`) |
| `hayabusa2/RyuguShapeProjection/` | 17 MB | the C tool that made them, with an example |
| `spice/hayabusa2/` | 1.4 GB | the kernels (attitude 1.3 GB) |

**Copied to the laptop** (578 MB, the same layout, nothing overwritten; nothing downloaded from the internet):

| | size |
|---|--:|
| `~/data/hayabusa2/bundles/TIR/data_btemp/proximity/20180801/` (120 images and their labels) | 40 MB |
| `~/data/hayabusa2/bundles/TIR/data_btemp/proximity/20180630/` (64 images, not used yet) | 21 MB |
| `~/data/hayabusa2/bundles/TIR/document/`, `calibration/temp_radiance_table.csv`, the bundle's and collection's labels | 15 MB |
| `~/data/hayabusa2/ryugu_g_200p_spc_v20200323/`, `RyuguShapeProjection/` (no binaries), `temp_radiance_table.csv` | 106 MB |
| `~/data/spice/hayabusa2/` without `ck/` | 186 MB |
| `~/data/spice/hayabusa2/ck/hyb2_aocsc_2018_v02.bc`, `hyb2_hkattrpt_2018_v02.bc` | 209 MB |

- **The shape** is SHAPE_SPC_200k_v20200323, read out of an L3 file (`hyb2_tir_20180801_185808_l3.vtk`), which
  holds it whole: 99,846 vertices, 196,608 facets, 0.3795 km3 (a sphere of 898.3 m), a facet 5.7 m across at the
  median. TIR's pixel is 4.5 to 5.9 m on the ground under the spacecraft that day: the two match. No smaller
  model of Ryugu is here: the coarser shape below is made from this one.
- **The meta-kernel** `mk/hyb2_v03.tm` lists every year's attitude; the scripts load the 2018 files in its order
  (`ryugu.py`), the meta-kernel is left as it is.
- **The papers** are his own copies: Shimaki et al. (2020, Icarus 348, 113835) and Okada et al. (2020, Nature 579,
  518) in `~/Nextcloud/gregoire/biblio/`. Every published number below was read in them today.

## The set-up, and every assumption

| | |
|---|---|
| Observation | 1 August 2018, 10:04 to 23:11 UTC: 8 images in 22 min, 4 h without, then 112 images over 8.7 h, 192 s apart with thirteen gaps of 16 to 19 min |
| Geometry (kernels) | the Sun at 1.0588 to 1.0603 au and at latitude -8.37 deg; the spacecraft at latitude -5.4 deg, 7.2 to 6.6 km from the centre over the first eight images, then 5.6 to 6.2 km; phase 19 deg; the spacecraft's local time 13.3 h |
| Day | synodic, 27,454.4 s (7.6262 h), from the Sun's longitude in the kernels |
| Camera | TIR's of the instrument kernel: 328 by 248 pixels of 37 micrometres at 42.2 mm, a pinhole (its distortion is under 0.1 %), +X to the right and +Y down in the products |
| Pointing | the kernels', then a shift across the boresight for each image from the silhouettes (-3.1 to +6.5 px, -2.9 to +1.6 px); no turn about the boresight |
| TIR's band | TIR's own table of radiance against a black body's temperature (150 to 500 K); kalast's top hat from 8 to 12 micrometres has its shape within 0.1 %, 0.13 K from 230 to 420 K |
| Surface | emissivity 0.9, Bond albedo 0.0146 (Ishiguro et al. 2014), as Shimaki et al. took for their run on the shape; one ground for the whole body |
| Thermal model | `kalast.tpm.core`: a column under each facet, 64 layers, 10 a skin depth, down to `l_2pi` (173 mm at 225); Crank-Nicolson, 360 steps a day (76 s); 15 days from the temperature that radiates each facet's mean absorbed sunlight |
| Shadows | `kalast._rs.shadowing.lit_fractions_disc` on the shape at each of the 360 Sun positions, the Sun a disc (16 rays a point): 125 s for the day |
| Not in the whole-shape runs | heat from one facet to another (measured on the coarse shape: +1 K); the season before (measured: under 0.3 K near the equator); the sunlight reflected in the band (0.06 to 0.11 % of the emission) |
| Image | `kalast.tpm.radiance.thermal_image`: three rays a pixel each way, the radiance averaged over the pixel, read back as a brightness temperature through TIR's table, floor 150 K as the products |
| Scored on | pixels wholly on Ryugu and one pixel in from its edge: 3,037,846 over the 120 images; "the window" is Shimaki et al.'s: local time 8.6 to 16.6 h, latitude within 64 deg (2,579,174 pixels) |
| TIR's products | L2, brightness temperatures for an emissivity of 1, calibrated from 230 to 420 K, 3 K in absolute, corrected by the team for the size of the source; Shimaki et al.'s temperatures are these times 1.027 (an emissivity of 0.9) |
| On the coarser shape | 240 steps a day, 12 days, 8 layers a skin depth (within 0.25 K rms of the settings above on the smooth surface); 36 elements a crater; the direction to the spacecraft one for the whole body in the craters' radiance (up to 5 deg off at the limb) |

**Roughness, two ways, both kalast's, on the same hemispherical crater:**

- **Kuehrt's ratio** (`roughness.Crater`, as `radiance.observed` applies it): each facet's radiance times the
  ratio of a cratered facet to a flat one, both at equilibrium with the Sun, for its incidence, emission and
  azimuth; 1 beyond 75 degrees of emission or 85 of incidence. The temperatures are the smooth surface's. Here from
  the engine's table of angles (`Crater.table`) at 128 nodes, each facet with its own direction to the spacecraft.
- **Craters with columns** (`roughness.CraterColumns`): a crater under each facet, cut into 36 elements, each with
  its own column of layers, lit past the rim and heated by the other elements; the flat part beside it keeps its
  own. What the camera sees is `CraterColumns.radiance` toward the spacecraft, summed over the band by hand (nine
  wavelengths from 8 to 12 micrometres), read back through kalast's top-hat band.
- The roughness is named by its **rms slope**: hemispherical craters over 17, 37, 66 and 92 % of the ground are 20,
  30, 40 and 47 degrees (`roughness.rms_slope_deg`). Shimaki et al.'s 0.41 ± 0.08 is 47 ± 5 degrees.

## Results

### The whole shape: smooth, and Kuehrt's ratio

kalast less TIR in the window, **rms over the pixels (K)**; in bold each roughness's best:

| rms slope | 100 | 150 | 200 | 250 | 300 | 400 | 500 | 600 | 800 | 1000 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| smooth | 18.2 | 16.2 | **15.7** | 16.2 | 17.4 | 20.6 | 23.9 | 26.9 | 31.7 | 35.3 |
| 20 deg | 19.4 | 16.2 | 14.2 | **13.5** | 13.9 | 16.2 | 19.3 | 22.2 | 27.0 | 30.7 |
| 30 deg | 23.3 | 19.2 | 16.0 | 13.8 | **12.6** | 12.9 | 14.9 | 17.4 | 22.0 | 25.7 |
| 40 deg | 30.5 | 25.9 | 22.0 | 18.8 | 16.3 | 13.3 | **12.7** | 13.7 | 16.9 | 20.1 |
| 47 deg | 37.3 | 32.4 | 28.2 | 24.6 | 21.6 | 17.3 | 14.8 | **13.9** | 14.8 | 17.0 |

**Mean of kalast less TIR (K)**:

| rms slope | 100 | 150 | 200 | 250 | 300 | 400 | 500 | 600 | 800 | 1000 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| smooth | +6.6 | +2.3 | **-1.8** | -5.5 | -8.9 | -14.7 | -19.4 | -23.2 | -29.0 | -33.2 |
| 20 deg | +12.5 | +8.1 | +3.9 | **+0.0** | -3.4 | -9.4 | -14.2 | -18.2 | -24.2 | -28.4 |
| 30 deg | +19.5 | +14.8 | +10.5 | +6.5 | **+2.9** | -3.2 | -8.2 | -12.3 | -18.5 | -22.9 |
| 40 deg | +28.5 | +23.7 | +19.1 | +15.0 | +11.2 | +4.8 | **-0.4** | -4.7 | -11.1 | -15.7 |
| 47 deg | +35.9 | +30.9 | +26.2 | +21.9 | +18.0 | +11.3 | +5.9 | **+1.5** | -5.1 | -9.9 |

**Rms between the mean curves** (the day's curve of each band of 20 degrees of latitude from 50 S to 50 N, in the
window: what is left when a pixel's own relief and noise are averaged out) (K):

| rms slope | 100 | 150 | 200 | 250 | 300 | 400 | 500 | 600 | 800 | 1000 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| smooth | 13.7 | 10.8 | **9.8** | 10.5 | 12.2 | 16.4 | 20.4 | 23.8 | 29.2 | 33.2 |
| 20 deg | 16.7 | 12.6 | 9.8 | **8.5** | 8.8 | 12.1 | 15.9 | 19.3 | 24.7 | 28.7 |
| 30 deg | 21.8 | 17.2 | 13.4 | 10.5 | **8.6** | 8.6 | 11.3 | 14.4 | 19.7 | 23.7 |
| 40 deg | 29.7 | 24.8 | 20.6 | 16.9 | 13.9 | 9.9 | **8.9** | 10.0 | 14.0 | 17.7 |
| 47 deg | 36.6 | 31.5 | 27.1 | 23.2 | 19.9 | 14.7 | 11.4 | **10.0** | 11.1 | 13.7 |

- The runs at 50, 225, 700 and 1500 are in `compare.csv` with these (70 lines).
- **No mean difference** at a thermal inertia of 176 (smooth), 250 (20 deg), 344 (30 deg), 491 (40 deg) and 641
  (47 deg): a factor 3.6 from the smooth surface to the roughest.
- Through the day an image's mean difference stays within 2.2 K of the day's (smooth 200: -6.9 to -3.4 K over
  the 120 images, -4.7 K for the day; Kuehrt's ratio at (400, 30 deg): -4.9 to -2.5 K), so no hour of the turn is
  off by itself (`ryugu_day.png`).
- With the pixels seen at less than 60 degrees of emission only, the smooth surface reads 230 by its mean
  difference (+0.5 K at 225) with 11.0 K rms, and Kuehrt's ratio at 30 degrees 400 (+0.2 K, 8.2 K rms).
- The pattern that is left has one shape whatever the model: the middle of the disc too warm, the morning side
  and the north too cold (`ryugu_images.png`, the right column).

### The coarser shape: craters with columns, and the exchange

The shape gathered by cells of 24 m (`coarse.py`): 13,643 facets of 21 m, the volume within 0.2 % of the whole
shape's. Smooth at 225 it scores as the whole shape does (mean -3.7 K for -3.7, rms 16.4 for 15.8 K in the
window, 11.3 for 10.0 K between the curves): the coarser shape changes the pixels' rms by half a kelvin and
the curves' by one.

| model | rms slope | thermal inertia | mean (K) | rms over the pixels (K) | spread about the mean (K) | rms between the mean curves (K) |
|---|--:|--:|--:|--:|--:|--:|
| smooth |  | 225 | -3.7 | 16.4 | 16.0 | 11.3 |
| smooth, with the exchange |  | 225 | -2.8 | 16.1 | 15.9 | 11.0 |
| craters with columns, over 37 % | 30 deg | 300 | +0.4 | 9.6 | 9.6 | 6.2 |
| craters with columns, over 37 % | 30 deg | 400 | -6.0 | 11.1 | 9.4 | 8.0 |
| craters with columns, over 66 % | 40 deg | 300 | +6.9 | 9.6 | 6.7 | 7.9 |
| craters with columns, over 66 % | 40 deg | 400 | +0.0 | 6.6 | 6.6 | 3.3 |
| craters with columns, over 66 % | 40 deg | 600 | -10.0 | 12.0 | 6.6 | 10.3 |
| craters with columns, over 92 % | 47 deg | 225 | +18.8 | 19.7 | 5.8 | 19.0 |
| craters with columns, over 92 % | 47 deg | 400 | +4.9 | 7.6 | 5.8 | 5.2 |
| craters with columns, over 92 % | 47 deg | **500** | **-0.9** | **5.9** | 5.9 | **2.1** |
| craters with columns, over 92 % | 47 deg | 600 | -5.7 | 8.2 | 5.9 | 6.0 |

In the window, as the tables above (`compare_coarse.csv`).

- **The roughness sets the day's shape, the thermal inertia its level.** The spread about the mean does not move
  with the thermal inertia: 5.8 to 5.9 K at 47 degrees from 225 to 600, 6.6 to 6.7 K at 40 degrees, 9.4 to 9.6 K at
  30 degrees, 16 K smooth. The mean goes down by some 6 K for each 100 of thermal inertia near the best.
- **The craters' columns flatten the day where Kuehrt's ratio does not.** At (225, 47 deg) both are far too warm
  (+19 and +24 K), but over all the pixels the craters' columns leave a spread of 6.9 K about their mean where
  the ratio leaves 13.7 K and the smooth surface 16.6 K.
- **The best of the cases run is (500, 47 deg)**: mean -0.9 K, 5.9 K rms over the pixels, 2.1 K between the mean
  curves. Its curve at the equator is within 3.5 K of TIR's from 8.6 to 16.6 h, those of 50 to 10 S within 4.2 K,
  those of 10 to 50 N within 7.9 K (the morning, 8 K too cold; from 13 h within 2.5 K). Then (400, 40 deg): 0.0 K,
  6.6 K, 3.3 K. At 30 degrees the mean crosses zero near 300 with 6.2 K between the curves.
- **The exchange between facets** (`exchange.ViewFactors.visible`, 723,118 pairs in 4 s; `exchange.absorbed` in
  each step) warms the smooth surface by 1.0 K on average where the Sun shines (0.4 K at the median, 2.4 K for one
  facet in ten) and moves the mean difference with TIR from -3.7 to -2.8 K. At 21 m a facet sends 0.6 % of its
  radiation to other facets at the median: Ryugu is convex at that scale. The boulders' own scale is not in it.
- 114 facets of the coarser shape (0.8 %) are folded onto their neighbours by the gathering (two thirds of them
  face inward). There the view factors are not physical (four facets with a sum over 1) and the exchange gives
  absurd temperatures (611 K at most): left out of the numbers above. A fault of this mesh, not of the whole one.

![The grid of models against TIR](ryugu_misfit.png)

### The images

![TIR beside kalast's images](ryugu_images.png)

Three of the 120 images. Light is cold, dark is warm, on one scale. TIR's Ryugu is nearly even from limb to
limb. The smooth surface is dark at the middle and pale toward the limbs and the north; Kuehrt's ratio lifts the
limbs without reaching them on the morning side (the left); the craters' columns (the coarser shape, so without
the boulders) are as even as TIR, and the difference with TIR, the right column, stays within 10 K but at the
northern and the morning limbs.

## Checks

| What | Result |
|---|---|
| kalast's image against the facets' radiances looked up under its own rays | the same to the last digit, 732,000 rays |
| The camera's layout | +Y down, +X right: an overlap of 0.967 against 0.88 to 0.92 for the three other layouts |
| The pointing fit | the silhouettes' cross-correlation, read between pixels; a full search with a turn about the boresight on twelve images gave turns of 0.0 to 0.5 deg and the same overlap within 0.001 |
| A turn of ± 0.25 deg about the boresight, the images made again | the rms changes by under 0.1 K |
| The camera's scale | TIR's silhouette (over 175 K) holds 2.9 to 3.6 % more pixels than the shape's; the relief's marks match best with no stretch beyond 0.5 %: the edge's blur, not the scale |
| TIR softer than the model (six images, Kuehrt's ratio at (400, 30 deg)) | the relief's marks have 4.7 K rms in TIR and 8.8 K in kalast's images; blurred by a pixel (a Gaussian's sigma) kalast's have 5.3 K, their correlation with TIR's goes from 0.59 to 0.62 and the spread of the differences from 11.8 to 10.0 K. TIR's own blur, or relief under a facet: not told apart |
| The season (`season.py`) | four orbits with the Sun's latitude and distance as they were, against the day alone: at 225, +0.05 K at the equator's noon, +0.9 K at 60 N, -0.3 K at 60 S; at 800, up to 3.3 K at 60 N. Ryugu passed its perihelion (0.963 au) fifty days before |
| Settled? (`convergence.py`, the coarser shape) | 40 days in place of 15: -0.24 K on average; with twice and four times the steps the surfaces move by 0.26 and 0.38 K rms, so 0.5 K rms comes from the step (first order, where a shadow's edge passes), with no mean; 20 layers a skin depth: 0.16 K rms |
| The reflected sunlight in 8 to 12 micrometres | 0.06 % of the emission at 340 K, 0.11 % at 300 K, 0.28 % at 250 K (`BandRadiance.solar_irradiance`, a reflectance of 0.1): left out |
| Kuehrt's table read between its nodes | within 0.04 % of the crater itself at the median, 0.8 % at 99 in 100 |

## Beside the published values

| | thermal inertia | roughness | how |
|---|--:|---|---|
| Müller et al. (2017), from the ground | 150 to 300 | | as Shimaki et al. quote it |
| Grott et al. (2019), MARA, one boulder | 282 (+93, -35) | | as Shimaki et al. quote it |
| Okada et al. (2020), TIR | 300 ± 100 | the flat day put down to a strong roughness | smooth models from 50 to 1,000 against the images and the peak temperatures; none matches fully, as they say |
| Shimaki et al. (2020), TIR, 1 August 2018 | 225 ± 45 | 0.41 ± 0.08, an rms slope of 47 ± 5 deg | a random rough patch (32 by 32 polygons) with its own thermal model, fitted to each facet's curve from 8.6 to 16.6 h; fits within 10 K rms kept; TIR's 3 K is ± 30 in thermal inertia |
| kalast, smooth | 180 to 200 | none | 15.7 K rms; fits at no value |
| kalast, Kuehrt's ratio | 250 to 640 | 20 to 47 deg | 12.6 to 13.9 K rms along the valley |
| kalast, craters with columns (coarse shape) | 400 to 500 | 40 to 47 deg | 5.9 to 6.6 K rms over the pixels, 2.1 to 3.3 K between the mean curves |

- **Where kalast and the papers agree:** TIR's own numbers (the day's peak and its hour); a smooth surface cannot
  give TIR's flat day; a rough surface of 40 to 47 degrees can.
- **Where they differ:** the thermal inertia that goes with that roughness, 400 to 500 here for 225 there. At
  their pair (225, 47 deg) kalast's craters are 19 K too warm.
- **Why, as far as this run can say.** TIR's noon is cold for a thermal inertia of 225: the equator's curve
  peaks at 333 K, where a smooth surface of 225 peaks at 345 K and one of 600 at 322 K; the peak alone asks for
  about 380. Shimaki et al. write that in their rough model more roughness warms the morning and the evening,
  and at noon warms latitude 40 but cools the equator ("decreased at θ = 0°"): their roughness lowers the noon
  level there, and a low thermal inertia then fits. A hemispherical crater does the opposite at noon: each
  element sees the others over half its sky, the crater is warmer than flat ground, and Kuehrt's ratio is 1.13
  with the Sun overhead and the camera 20 degrees away. So with craters the noon level has to be brought down by
  the thermal inertia.
- Which roughness is Ryugu's is not settled here. Ryugu is covered with boulders, relief that stands out rather
  than bowls: the case for a model of tilted facets without a cavity, which kalast has not.

## Found in kalast

Nothing was patched. In the order met:

1. **`radiance.thermal_image` and a single-precision radiance.** `thermal_image(v, idx, numpy.ones(n,
   dtype="f4"), ...)` raises `TypeError: argument 'radiance': 'ndarray' object is not an instance of 'ndarray'`.
   It wants float64; the message does not say so.
2. **Kuehrt's ratio at its default 32 by 32 nodes** is 0.2 % from the 128-node value at the median, 4.7 % at 99 in
   100 and 6.0 % at most; at 64 nodes 0.11 %, 2.7 % and 3.0 %: first order in the nodes, where a node sits on the
   rim's shadow. 5 % of radiance is 3 K at 300 K. Reproduction:
   `Crater(gamma_deg=180, density=0.917, emissivity=0.9, albedo=0.0146, rh=1.0597, wavelength=10e-6, ntheta=n,
   nphi=n).table(arange(0, 85.01, 5), arange(0, 75.01, 5), arange(0, 180.01, 15))` for `n` = 32, 64, 128.
   `radiance.observed` and `GpuObserved` use the crater they are given, so its default.
3. **One core.** `Stepper("crank-nicolson").step` on 491,148 columns of 52 layers: 50 ms of wall time for 48 ms of
   CPU, with four threads allowed; `CraterColumns.absorbed` 55 ms for 45 ms; `CraterColumns.radiance` 44 ms for
   43 ms. Each runs on one core. The whole-shape runs showed the same (a process at 100 % of one core): 21 ms a
   step for 12.6 million nodes.
4. **`CraterColumns.radiance` has no band**: one wavelength or all of them. Here nine wavelengths and Simpson's
   rule by hand (known: "the craters' columns through a band's response" is open in the status note).
5. **`ViewFactors.visible` on folded facets**: on the coarser shape, where the gathering folds facets onto their
   neighbours, four facets have view factors summing over 1 (1.004 at most) and `exchange.absorbed` then heats them
   to 611 K. A fault of the mesh; the engine says nothing.
6. **A roughness without a cavity** is not in kalast: both its models are the same concave crater.

Not a fault: `lit_fractions_disc` shadows the 196,608 facets in 0.16 s with a point Sun and 0.25 s with 16 rays
a point across the disc.

## Not done, and what a retrieval would need

- **Cut on the way.** The crater runs were first started six at a time, then five more beside them; with the
  rest of the day's work they put the laptop at a load of 200 and starved another long job on it, and were stopped
  (one at a time since, at low priority). Dropped: craters with columns at (800, 47 deg), (1000, 47 deg),
  (800, 40 deg), (225, 30 deg), (600, 30 deg), and six cases about the best ones (350 and 500 at 40 deg; 400 and
  500 at 44 deg; craters of 120 degrees of opening, with half the cavity's hold, at 300 and 400). The minimum is
  bracketed at each roughness, not mapped, and a shallower crater at the same slope was not tried.
- **The craters' columns on the whole shape**: 7.1 million columns, some 80 min a case on one core. The GPU's
  twin (`GpuCraterColumns`) was not tried.
- **A fit facet by facet**, as Shimaki et al.'s, with TIR's 3 K carried into error bars, and maps of thermal
  inertia and roughness. Here one ground for the body and a grid.
- **Other days**: 30 June 2018 from 20 km is copied (64 images); other phase angles would tell a roughness model
  from another, which one day at 19 degrees cannot.
- **TIR's blur and its size-of-source effect** in the modelled image. The products are corrected for the second on
  average; the first is not in the documents read.
- **The exchange and the craters together**, and the exchange at the boulders' scale (the 3 million facet shape).
- **Emissivity and albedo** taken as published, one value each; the craters' elements radiate as grey bodies.

## Files, and how to run

Everything runs with kalast's own Python (`.venv/bin/python`), from this folder. The large arrays go to a scratch
folder (`ryugu.SCRATCH`, 2.5 GB: the facets' temperatures at each image, the rays, the lit shares, Kuehrt's
ratios); set `RYUGU_SCRATCH` to keep them elsewhere: the default is this session's scratch folder, which a
reboot clears, and the scripts make them again (some 40 min for the whole shape on a quiet laptop). The runs each
take a core for minutes: one at a time, at low priority, and not beside another heavy job.

| | |
|---|---|
| `ryugu.py` | the kernels, the shape, the images, TIR's table, the geometry of an image |
| `register.py` -> `registration.csv` | each image's pointing from the silhouettes |
| `tpm.py <thermal inertias>` -> `tpm_runs.csv` | the thermal model on the whole shape (about 2 min a thermal inertia) |
| `compare.py <thermal inertias>` -> `compare.csv` | the images and the scores, smooth and Kuehrt's ratio (3 s a model once the rays and the ratios are kept) |
| `coarse.py`, `coarse_runs.py smooth\|exchange\|craters ...` -> `compare_coarse.csv` | the coarser shape; the craters' columns (6 to 8 min a case), the exchange |
| `season.py` -> `season.csv`, `convergence.py` -> `convergence.csv`, `pointing_check.py` | the checks |
| `figures.py` -> `ryugu_curves.png`, `ryugu_misfit.png`, `ryugu_images.png`, `ryugu_day.png` | the figures |
