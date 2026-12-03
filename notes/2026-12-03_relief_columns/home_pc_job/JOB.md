# ryugu_relief_grid

Ryugu against Hayabusa2's TIR on 1 August 2018 with kalast's new roughness, the random relief of Senshu et al.
(2022) that Shimaki et al. (2020) fitted as their TPM2: a grid of the relief's roughness `sigma` and the thermal
inertia, each case the relief stepped at the latitudes -88 to 88 by 4 degrees through the day, then each facet of
the whole shape (196,608 facets) by its normal's latitude and local time, scored against the day's 120 TIR images.
The question: with a relief like theirs, does kalast find their 225 tiu where its craters needed 500?
From the Mac's note `notes/2026-12-03_relief_columns` (kalast). Public data only.

## kalast

GitHub's main at the commit that main names when it starts this job (it has `kalast.tpm.roughness.Relief`,
`ReliefColumns`, `ReliefProfiles`; check with `python -c "from kalast.tpm import roughness; roughness.ReliefProfiles"`),
built in release in `C:/projects/kalast/.venv`. CPU only, all 16 threads (do not set RAYON_NUM_THREADS).

## Inputs

None sent: the job reads the inputs of `ryugu_craters_layers` where they are on the home PC,
`C:/data/ryugu_craters_layers/inputs` (the TIR images, the kernels, the shape, `registration.csv`, TIR's table),
and its scratch folder `C:/data/ryugu_craters_layers/scratch` for the rays already traced (`views_3.npy`; traced
again, some 10 minutes, if it is gone). Start only if those inputs are still there.

## Run

From this job's folder:

    C:/projects/kalast/.venv/Scripts/python ryugu_tpm2.py --modules . --inputs C:/data/ryugu_craters_layers/inputs --scratch C:/data/ryugu_craters_layers/scratch --out ../../results/ryugu_relief_grid --sigma 0.41 --gamma 225
    C:/projects/kalast/.venv/Scripts/python ryugu_tpm2.py --modules . --inputs C:/data/ryugu_craters_layers/inputs --scratch C:/data/ryugu_craters_layers/scratch --out ../../results/ryugu_relief_grid --sigma 0.2 0.3 0.41 0.5 --gamma 150 200 300 400 500
    C:/projects/kalast/.venv/Scripts/python ryugu_tpm2.py --modules . --inputs C:/data/ryugu_craters_layers/inputs --scratch C:/data/ryugu_craters_layers/scratch --out ../../results/ryugu_relief_grid --physics kalast --sigma 0.41 --gamma 225 300 400

The first is one case (some 5 minutes expected; a check that everything is found). The second is the grid, 20
cases; the third kalast's own physics at three. Each case appends a line to `ryugu_tpm2.csv` in the results folder
as it ends (the scores, and the seconds its two parts took); a restart repeats the cases asked for.

## Outputs

`results/ryugu_relief_grid/ryugu_tpm2.csv`, and the small sums by local time and latitude `compare_relief_*.npz`
that `compare.py` writes into the scratch folder (copy those into the results folder at the end). A `DONE.md` last,
listing every result file with its size in bytes.

## Message back

When `DONE.md` is written: `ryugu_tpm2.csv` whole (some 24 lines) and the hours it took. If anything fails: the last
lines of the traceback.

## Files of this job (path, size in bytes)

- `compare.py` 11014
- `register.py` 968
- `ryugu_tpm2.py` 5836
- `ryugu.py` 5125
- `tpm.py` 7096
- `JOB.md` (this file)
