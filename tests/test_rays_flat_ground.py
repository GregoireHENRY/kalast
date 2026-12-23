#!/usr/bin/env python
"""Flat sunlit ground that nothing shades has no shadow on it, whatever its
size, with `shadows.method = "rays"`.

A ray starts a little off the surface, or it hits the ground it leaves
(`ray_lift` in `shaders/sun_rays.wgsl`). Up to v0.5.17 that was a few units in
the last place of each of the point's coordinates: next to nothing at a height
of 0, beside an x of 100. On an M1 Pro up to 92 % of the pixels of a sunlit
plate 200 units wide came out black, of one 2,000 wide up to 72 %, and every
facet of that one was in shadow for the thermophysical model.

1. The image: a plate of 2 and of 8,192 facets, 2 to 20,000 units wide, at a
   height of 0 and a little above, seen from above, aslant, and from so far
   that it is 30 pixels wide, the Sun a point 5, 20 and 60 deg up: not one dark
   pixel.
2. The plate's facets as the thermophysical model asks for them
   (`request_facet_shadow`): none hidden.
3. What stands on the ground still casts its shadow: a step 1/5,000 of the
   plate's half width high, at its far end, where the rays start farthest off.

Skipped on a GPU without ray queries. Opens a window, in the background.
"""

import glob
import math
import os
import sys
import tempfile

import numpy
from _png import read_png

from kalast.app import App

failures: list[str] = []

SIZE = 300  # pixels
SUNS = (5.0, 20.0, 60.0)
AZIMUTH = math.radians(30.0)


def check(name: str, ok: bool, detail: str = "") -> None:
    if ok:
        print(f"ok   {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"FAIL {name}  {detail}")
        failures.append(name)


def plate(path: str, half: float, height: float, n: int, step: tuple[float, float] | None = None) -> str:
    """A square of `n` x `n` cells of two facets; with `step`, a box from the
    first number to its end across x, as high as the second."""
    at = numpy.linspace(-half, half, n + 1)
    lines = ["v %.9g %.9g %.9g" % (x, y, height) for y in at for x in at]
    for j in range(n):
        for i in range(n):
            a = j * (n + 1) + i + 1
            lines += [f"f {a} {a + 1} {a + n + 2}", f"f {a} {a + n + 2} {a + n + 1}"]
    if step:
        x, top = step
        b = (n + 1) ** 2 + 1
        lines += ["v %.9g %.9g %.9g" % (px, py, pz) for pz in (height, height + top) for px, py in ((x, -half), (half, -half), (half, half), (x, half))]
        lines += [f"f {b + i} {b + j} {b + k}" for i, j, k in
                  ((4, 5, 6), (4, 6, 7), (0, 1, 5), (0, 5, 4), (1, 2, 6), (1, 6, 5), (2, 3, 7), (2, 7, 6), (3, 0, 4), (3, 4, 7))]
    with open(path, "w") as fh:
        fh.write("\n".join(lines) + "\n")
    return path


def main() -> int:
    folder = tempfile.mkdtemp(prefix="kalast_flat_ground_")
    app = App()
    app.config.open_in_background = True
    sim = app.simulation
    c = sim.config
    c.image.width = c.image.height = SIZE
    c.axes.style, c.wireframe.mode, c.shading.srgb_mode, c.light.exposure, c.shading.msaa = "off", 0, "linear", 1.0, 1
    c.light.sun_as_point, c.shadows.method = True, "rays"
    c.export.dir, c.export.sync, c.export.hud = folder, True, False

    def load(*args) -> None:
        while len(sim.bodies):
            sim.remove_body(0)
        sim.load_mesh(path=plate(os.path.join(folder, "plate.obj"), *args))
        app.step()

    def look(eye, target, field: float, up) -> None:
        d = numpy.subtract(target, eye)
        sim.camera.pos, sim.camera.dir, sim.camera.up = list(map(float, eye)), (d / numpy.linalg.norm(d)).tolist(), up
        sim.camera.projection.fovy = 2.0 * math.atan(field / float(numpy.linalg.norm(d)))

    def sun(half: float, up: float, azimuth: float = AZIMUTH) -> None:
        e = math.radians(up)
        sim.sun.pos = [1e6 * half * math.cos(e) * math.cos(azimuth), 1e6 * half * math.cos(e) * math.sin(azimuth), 1e6 * half * math.sin(e)]

    def grab() -> numpy.ndarray:
        for _ in range(3):
            app.step()
        sim.export_once()
        app.step()
        name, = glob.glob(os.path.join(folder, "*.png"))
        image = read_png(name).astype(int).max(axis=2)
        os.remove(name)
        return image

    load(1.0, 0.0, 1)
    if not sim.rays:
        print("skip: this GPU traces no rays here (sim.rays is False)")
        app.close()
        return 0

    for half in (1.0, 10.0, 100.0, 1000.0, 10000.0):
        dark, hidden, views = [], [], 0
        for height in (0.0, 0.003 * half):
            for n in (1, 64):
                load(half, height, n)
                for up in SUNS:
                    sun(half, up)
                    # The ground fills the image, or `part` of it about the middle.
                    for eye, field, top, part in (((0, 0, 8), 0.99, [0.0, 1.0, 0.0], 1.0), ((4, -4, 5.7), 0.45, [0.0, 0.0, 1.0], 1.0),
                                                  ((0, 0, 80), 10.0, [0.0, 1.0, 0.0], 0.08)):
                        look(half * numpy.array(eye) + [0, 0, height], (0.0, 0.0, height), field * half, top)
                        a, b = round(SIZE * (0.5 - part / 2)), round(SIZE * (0.5 + part / 2))
                        image = grab()[a:b, a:b]
                        dark.append(float((image < 0.5 * 255 * math.sin(math.radians(up))).mean()))
                        views += 1
                    for _ in range(4):
                        sim.request_facet_shadow(0)
                        app.step()
                        got = sim.facet_shadow(0)
                    hidden.append(math.nan if got is None else float((numpy.asarray(got, float) > 0).mean()))
        check(f"a plate {2 * half:g} units wide: no dark pixel", max(dark) == 0.0, f"up to {100 * max(dark):.3g} % of an image dark, {views} images")
        check(f"a plate {2 * half:g} units wide: no facet hidden", max(hidden) == 0.0, f"up to {100 * max(hidden):.3g} % of the facets hidden in part")

    # The step at the plate's end, its shadow 11 times as long as it is high
    # with the Sun 5 deg up behind it, seen from above over 30 times its height.
    for half in (1.0, 1000.0):
        top = half / 5000.0
        load(half, 0.0, 64, (0.9 * half, top))
        sun(half, 5.0, 0.0)
        length = top / math.tan(math.radians(5.0))
        look((0.9 * half - length / 2, 0.0, 100.0 * top), (0.9 * half - length / 2, 0.0, 0.0), 1.5 * length, [0.0, 1.0, 0.0])
        row = grab()[SIZE // 2]
        x = (numpy.arange(SIZE) + 0.5 - SIZE / 2) / (SIZE / 2) * 1.5 * length - length / 2
        shaded = row < 0.5 * 255 * math.sin(math.radians(5.0))
        got = float(-x[shaded].min()) if shaded.any() else 0.0
        check(f"a step {top:g} high on a plate {2 * half:g} units wide casts its shadow", abs(got - length) < 0.05 * length, f"{got / length:.3f} of its length")
    app.close()
    print(f"\n{len(failures)} failure(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
