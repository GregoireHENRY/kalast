#!/usr/bin/env python
import os
import subprocess
import sys

import matplotlib
import numpy
import spiceypy as spice

import kalast.app
import kalast.mesh
import kalast.plot
import kalast.telescope
from kalast.app import App
from kalast.lightcurve import flux
from kalast.scattering import Hapke
from kalast.util import RPD

# No plot window beside kalast's: drawn to a file, opened at the night's end.
matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

kalast.plot.style.load("lightcurve")  # as Scheirich et al. (2024) draw theirs

KERNELS = "examples/lightcurve_didymos/kernels.tm"

# Drawn and measured at their finest.
DIDYMOS = "/Users/gregoireh/data/mesh/didymos/g_01165mm_spc_didy_v003.obj"
DIMORPHOS = "/Users/gregoireh/data/mesh/dimorphos/g_00243mm_spc_dimo_v004.obj"

# The centre of volume of DART's Didymos in the file above (km), 57 m from its
# origin: the body turns about it. Dimorphos's is at its origin.
CENTRE = [0.0157, 0.0425, -0.0342]

# Ellipsoids extents matching diameter equivalent sphere same volume as meshes above
# Dimorphos assumed sphere post impact due to tumbling not characterized.
EXTENTS = [
    [0.4053, 0.4053, 0.2960],
    [0.0737, 0.0737, 0.0737]
]

# options:
# - ellipsoids
# - meshes
SHAPES = "ellipsoids"

# options:
# - apparent: as the observatory measured it, the distances and the phase angle as they were
# - reduced: at 1 au from the Sun and the observer and the night's mean phase angle, as Pravec et al. (2022)
#   and Scheirich et al. (2024) give theirs
MAGNITUDES = "reduced"
# In this band: the Sun's magnitude in it, Cousins R.
BAND = kalast.telescope.Band("Rc")

SITE =(-7.8664, 31.20622, 2.751)  # TRAPPIST-North: longitude, latitude (deg), altitude (km)
START, END = "2022-11-18T00:30", "2022-11-18T06:30"  # UTC

DT = 30.0  # seconds of the night a frame, and between two points of the light curve
DISTANCE = 20.0  # km: the camera on the line to the observatory, this far out

# Buratti et al. (2024), from DART's images and the system's phase curve.
# Their S(0) = 0.97 is B0 w p(0), p(0) the phase function at 0: B0 is 2.3.
LAW = Hapke(w=0.126, b=0.36, c=1.0, b0=2.3, h=0.020, theta_bar=18.0 * RPD, k=1.0)

PLOT = "out/lightcurve_didymos.png"
AU = 149597870.7  # km

app = App()
sim = app.simulation
sim.config.wireframe.mode = 0
sim.config.shading.srgb_mode = "linear"  # a pixel is exposure x I/F x 255
sim.config.light.exposure = 20.0
sim.config.huds = [kalast.app.Hud("")]
sim.config.photometry.enabled = True  # each frame's light, from the frame itself

stretch = [numpy.ones(3), numpy.ones(3)]

if SHAPES == "meshes":
    sim.load_mesh(path=DIDYMOS)
    sim.load_mesh(path=DIMORPHOS)
else:
    ico = "res/ico5.obj"
    sim.load_mesh(path=ico, smooth=True)
    sim.load_mesh(path=ico, smooth=True)
    stretch[:] = EXTENTS

# A sphere under the same law: its light is the law's phase curve, which
# `reduced` takes out.
sphere = kalast.mesh.Mesh(path="res/ico5.obj")

for body in sim.bodies:
    body.scattering = LAW

sim.camera.projection.set_orthographic()
sim.camera.projection.side = 1.2

spice.kclear()
spice.furnsh(KERNELS)
radii = spice.bodvrd("EARTH", "RADII", 3)[1]
station = spice.georec(SITE[0] * RPD, SITE[1] * RPD, SITE[2], radii[0], (radii[0] - radii[2]) / radii[0])
impact = spice.str2et("2022-09-26T23:14:24.184")
et0 = spice.str2et(START)
etf = spice.str2et(END)
midnight = spice.str2et(START[:10])

# The light curve, made as the night is drawn: each frame's light summed on
# the GPU from the frame itself -- its shadows, the bodies' law -- and read
# back a frame or two later, by iteration.
times, seen_from, light = {}, {}, {}
cut = set()  # frames whose edge cut a lit body: its light short
plotted = False
et = et0

while app.running:
    for iteration, f, clipped in sim.fluxes():
        light[iteration] = f
        if clipped:
            cut.add(iteration)

    # The night drawn and all its light back: the light curve, once.
    if not plotted and et > etf and sim.fluxes_pending == 0:
        its = [i for i in sorted(times) if i in light]
        # The system's magnitude in the band: the Sun's light at r, seen from
        # delta; or at 1 au from both, the law's phase curve -- a sphere's
        # light -- taken out to the night's mean phase angle.
        if MAGNITUDES == "apparent":
            magnitude = [BAND.magnitude(light[i], seen_from[i][0], seen_from[i][1]) for i in its]
        else:
            mean = numpy.mean([seen_from[i][2] for i in its])
            magnitude = [BAND.magnitude(light[i] * mean / seen_from[i][2], 1.0, AU) for i in its]
        plt.plot((numpy.array([times[i] for i in its]) - midnight) / 3600, magnitude, "k+")
        plt.gca().invert_yaxis()  # brighter up
        plt.xlabel("UTC (h)")
        plt.ylabel(f"{BAND.name} (mag)")
        plt.title(f"Didymos and Dimorphos from TRAPPIST-North, {START[:10]}, {SHAPES}, {MAGNITUDES}")
        os.makedirs(os.path.dirname(PLOT), exist_ok=True)
        plt.savefig(PLOT, dpi=120)
        print(f"wrote {PLOT}")
        if cut:
            print(f"{len(cut)} frames cut a lit body at their edge, their light short: widen projection.side")
        if sys.platform == "win32":
            os.startfile(PLOT)
        else:
            subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", PLOT])
        plotted = True

    if app.simulation.state.is_paused:
        app.step()
        continue

    et = et0 + DT * sim.state.iteration
    date = spice.et2utc(et, 'ISOC', 0)

    if et > etf:
        app.simulation.state.toggle_pause()
        app.step()
        continue

    # Where the system is from the observatory, and when its light left it.
    state, light_time = spice.spkcpo("DIDYMOS_BARYCENTER", et, "J2000", "OBSERVER", "CN", station, "EARTH", "IAU_EARTH")
    te = et - light_time
    delta = numpy.linalg.norm(state[:3])
    to_site = -numpy.array(state[:3]) / delta

    # The bodies about the system's barycentre. DART's kernel turns Didymos
    # at 2.2600 h; its true period is 2.2603891 h before the impact and
    # 2.260440 h after (Durech et al. 2025).
    hours = (te - impact) / 3600
    spin = 2 * numpy.pi * hours * (1 / (2.2603891 if hours < 0 else 2.260440) - 1 / 2.26)
    turns = [
        numpy.array(spice.pxform("DIDYMOS_FIXED", "J2000", te)) @ spice.axisar([0.0, 0.0, 1.0], spin),
        numpy.array(spice.pxform("DIMORPHOS_FIXED", "J2000", te)),
    ]
    for body, name, turn, axes in zip(sim.bodies, ("DIDYMOS", "DIMORPHOS"), turns, stretch):
        body.mat[:3, :3] = turn @ numpy.diag(axes)
        body.mat[:3, 3] = spice.spkpos(name, te, "J2000", "NONE", "DIDYMOS_BARYCENTER")[0]
        if SHAPES == "meshes" and name == "DIDYMOS":
            body.mat[:3, 3] -= turn @ CENTRE
    to_sun = numpy.array(spice.spkpos("SUN", te, "J2000", "NONE", "DIDYMOS_BARYCENTER")[0])
    sim.sun.pos = to_sun.tolist()

    # This frame's light, measured as it is drawn; its distances, and a
    # sphere's light under the same law, the law's phase curve.
    times[sim.state.iteration] = et
    phase = flux(sphere.positions, sphere.indices, to_sun, to_site, LAW, shadowing=False, visibility=False).flux
    seen_from[sim.state.iteration] = (numpy.linalg.norm(to_sun) / AU, delta, phase)

    # The camera on the line to the observatory, celestial north up.
    sim.camera.pos = (to_site * DISTANCE).tolist()
    sim.camera.dir = (-to_site).tolist()
    sim.camera.up = [0.0, 0.0, 1.0]
    sim.huds[0].text = f"TRAPPIST-North  {date} UTC  {SHAPES}"

    app.step()

spice.kclear()
