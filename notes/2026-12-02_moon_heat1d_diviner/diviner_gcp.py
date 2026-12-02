#!/usr/bin/env python
"""Diviner's temperatures through the lunar day in bands of latitude, from the Global Cumulative Product on the PDS.

    python -I diviner_gcp.py <folder of global_cumul_avg_cyl_*_002.tab> <out.npz>

The product (Williams et al. 2017; data set LRO-L-DLRE-5-GCP-V1.0): every nadir observation from 5 July 2009 to 1 April
2015, averaged in tiles of 0.5 degree and 0.25 h of local time; channels 3 to 9 as brightness temperatures and the
bolometric brightness temperature, -9999 where a tile has no observation. Rows go by longitude, then latitude, then local
time. For each band (the tiles within 1 degree of latitudes 0, 30 N and 60 N) and each quarter of an hour: over the
longitudes, the median, the mean, the 16th and 84th percentiles and the count, for `tbol` and channels 6 to 9."""
import sys
from pathlib import Path

import numpy

folder, out = Path(sys.argv[1]), sys.argv[2]
BANDS = {0: ("00n10n", "10s00s"), 30: ("20n30n", "30n40n"), 60: ("50n60n", "60n70n")}
COLUMNS = {"t6": 6, "t7": 7, "t8": 8, "t9": 9, "tbol": 10}
result = {}
for centre, names in BANDS.items():
    parts = []
    for name in names:
        path = folder / f"global_cumul_avg_cyl_{name}_002.tab"
        if not path.exists():
            print("missing", path.name)
            continue
        table = numpy.loadtxt(path, delimiter=",", skiprows=1, dtype=numpy.float32)
        keep = numpy.abs(table[:, 1] - centre) < 1.0
        parts.append(table[keep])
        print(f"{path.name}: {len(table)} rows, kept {keep.sum()} at latitudes {sorted(set(numpy.round(table[keep, 1], 2).tolist()))}", flush=True)
    if not parts:
        continue
    rows = numpy.concatenate(parts)
    times = numpy.unique(rows[:, 2])
    assert len(times) == 96, len(times)
    stats = {key: numpy.full((5, 96), numpy.nan) for key in COLUMNS}
    for i, time in enumerate(times):
        at = rows[rows[:, 2] == time]
        for key, column in COLUMNS.items():
            v = at[:, column]
            v = v[v > 0.0]  # -9999: no observation; below zero: under the channel's sensitivity
            if len(v) >= 20:
                stats[key][:, i] = numpy.median(v), v.mean(), numpy.percentile(v, 16), numpy.percentile(v, 84), len(v)
    result[f"lt_{centre}"] = times
    for key in COLUMNS:
        result[f"{key}_{centre}"] = stats[key]
    night = (times > 19.0) | (times < 5.0)
    print(f"latitude {centre}: tiles a quarter of an hour {numpy.nanmedian(stats['tbol'][4]):.0f} (median); "
          f"tbol at midnight {numpy.nanmean(stats['tbol'][0][(times > 23.75) | (times < 0.25)]):.2f}, "
          f"at noon {numpy.nanmean(stats['tbol'][0][numpy.abs(times - 12.0) < 0.25]):.2f} K; "
          f"night, 16th to 84th percentile across longitude: {numpy.nanmean(stats['tbol'][3][night] - stats['tbol'][2][night]):.2f} K wide", flush=True)
numpy.savez(out, **result)
print("wrote", out)
