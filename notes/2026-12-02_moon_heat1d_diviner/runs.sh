#!/bin/sh
# Every run of this note, by name. From this folder:
#
#     sh runs.sh kalast                       # kalast's runs: about 20 min
#     sh runs.sh heat1d <heat1d's Python>     # heat1d's: about 45 min; an environment of its own, see README.md
#     sh runs.sh diviner                      # the two reductions of Diviner's data
#     sh runs.sh tables                       # compare.txt and the three figures
#
# The paths are this laptop's: change them here.
K=/Users/gregoireh/projects/kalast/.venv/bin/python
HEAT1D=$HOME/data/heat1d/heat1d/python
DIVINER=$HOME/data/diviner
set -e
mkdir -p runs
case "$1" in
kalast)
    $K kalast_moon.py ours                                   # the notes' run of 23 November and 2 December
    $K kalast_moon.py ours_fine --top 0.5 --ratio 1.1
    $K kalast_moon.py ours_fine_mid --top 0.5 --ratio 1.1 --sun middle
    $K kalast_moon.py ours_fine_4800 --top 0.5 --ratio 1.1 --steps 4800
    $K kalast_moon.py ours_fine_mid4800 --top 0.5 --ratio 1.1 --sun middle --steps 4800
    $K kalast_moon.py ours_fine_mid9600 --lat 0 --top 0.5 --ratio 1.1 --sun middle --steps 9600 --days 1000
    $K kalast_moon.py ours_fine_mid38400 --lat 0 --top 0.5 --ratio 1.1 --sun middle --steps 38400 --days 600
    $K kalast_moon.py ours_top4 --lat 0 --top 4
    $K kalast_moon.py ours_top2 --lat 0 --top 2
    $K kalast_moon.py ours_top05 --lat 0 --top 0.5
    $K kalast_moon.py ours_r11 --lat 0 --ratio 1.1
    $K kalast_moon.py ours_top025_r105 --lat 0 --top 0.25 --ratio 1.05 --steps 4800
    $K kalast_moon.py apollo_A007 --lat 20 26 --albedo 0.07
    $K kalast_moon.py apollo_A006 --lat 20 26 --albedo 0.06
    $K kalast_moon.py apollo_A007_scaled --lat 20 26 --albedo 0.07 --coef 0.035 0.1458
    $K kalast_moon.py apollo_A006_scaled --lat 20 26 --albedo 0.06 --coef 0.03 0.125
    $K kalast_moon.py apollo_A006_scaled_north --lat 20 26 --albedo 0.06 --coef 0.03 0.125 --dec 1.54
    $K kalast_moon.py perihelion --lat 0 --au 0.98331
    $K kalast_moon.py perihelion_H007 --lat 0 --au 0.98331 --H 0.07
    for h in 05 07 08; do $K kalast_moon.py H0$h --lat 0 30 60 --H 0.$h; done
    $K kalast_moon.py ks_low --lat 0 30 60 --ks 5.92e-4
    $K kalast_moon.py ks_high --lat 0 30 60 --ks 8.88e-4
    $K kalast_moon.py kd_low --lat 0 30 60 --kd 2.72e-3
    $K kalast_moon.py kd_high --lat 0 30 60 --kd 4.08e-3
    $K kalast_moon.py dec2009 --lat 0 30 -30 60 -60 --au 0.982 --dec -0.62 --sun middle --steps 9600 --days 700
    ;;
heat1d)
    "$2" heat1d_cases.py "$HEAT1D" runs | tee runs/heat1d_cases.log
    "$2" heat1d_gradient_test.py "$HEAT1D" | tee runs/heat1d_gradient_test.log
    ;;
diviner)
    $K -I diviner_gcp.py "$DIVINER/gcp" runs/diviner_gcp.npz
    # The eleven RDR tables: nadir rows (af 110) with quality flags qca and qmi nought and emission under 10 degrees,
    # within 1 degree of latitudes 0, 30 and 60, north and south; by channel the mean, the scatter and the count.
    for f in "$DIVINER"/2009*_RDR.TAB; do
        LC_ALL=C awk -F, -v f="$(basename "$f")" 'NR>4 && $15+0==110 && $31+0==0 && $33+0==0 && $18+0>=3 && $27+0<10 {
            lat=$25+0; b=""; if (lat>-1&&lat<1) b="  0"; else if (lat>29&&lat<31) b=" 30"; else if (lat>-31&&lat<-29) b="-30"; else if (lat>59&&lat<61) b=" 60"; else if (lat>-61&&lat<-59) b="-60";
            if (b=="") next; k=b SUBSEP ($18+0); n[k]++; s[k]+=$24; q[k]+=$24*$24; lt[b]+=$30; sz[b]+=$28; m[b]++; lon[b]+=$26}
            END {for (b in m) {printf "%s lat %s: local time %.3f h, Sun zenith %.2f, longitude %.1f |", substr(f,1,8), b, lt[b]/m[b], sz[b]/m[b], lon[b]/m[b];
                 for (c=3;c<=9;c++) {k=b SUBSEP c; if (n[k]>0) printf " ch%d %.1f+-%.1f (%d)", c, s[k]/n[k], sqrt(q[k]/n[k]-(s[k]/n[k])^2), n[k]} print ""}}' "$f"
    done | tee runs/diviner_rdr.txt
    ;;
tables)
    $K -I compare.py > compare.txt
    $K -I figures.py
    ;;
*)
    sed -n 2,9p "$0"
    ;;
esac
