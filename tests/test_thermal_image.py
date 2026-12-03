#!/usr/bin/env python
"""The thermal image and the disc-integrated thermal flux, on the CPU and on the GPU, and the band radiance they use.

- `kalast._rs.tpm.radiance.Band`: a band's radiance against temperature, the response integrated by the trapezium
  and tabulated; against the integral computed here, and against `GpuRadiance` reading the same table on the GPU,
  from uploaded temperatures and from a `GpuStepper`'s surfaces where they are.
- `sim.request_thermal_image` / `sim.thermal_image` (the GPU, in the renderer) against
  `kalast._rs.tpm.radiance.thermal_image` (the CPU, rays through each pixel), and both against
  `kalast._rs.tpm.radiance.disc_flux`, the sum over the facets: a sphere of radiance varying over it, seen from far.

Opens a window in the background.
"""

import sys
from pathlib import Path

import numpy

import kalast
from kalast._rs.tpm import radiance as rad
from kalast._rs.tpm.gpu import GpuRadiance, GpuStepper
from kalast.tpm import core, properties

failures: list[str] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    if ok:
        print(f"ok   {name}" + (f"  ({detail})" if detail else ""))
    else:
        print(f"FAIL {name}  {detail}")
        failures.append(name)


# ---- the band
wl = numpy.linspace(7e-6, 14e-6, 300)
resp = numpy.exp(-0.5 * ((wl - 10.3e-6) / 1.2e-6) ** 2)
band = rad.Band(wl, resp, emissivity=0.95, t_min=30.0, t_max=500.0, n_table=20000)
h, c, k = 6.62607015e-34, 2.99792458e8, 1.380649e-23


def planck(t, w):
    return 2 * h * c**2 / w**5 / numpy.expm1(h * c / (w * k * t))


t = numpy.array([40.0, 120.0, 233.3, 300.0, 412.7, 499.0])
want = 0.95 * numpy.array([numpy.trapezoid(planck(x, wl) * resp, wl) for x in t])
got = band.exact(t)
check("the band's integral, against numpy's", numpy.max(numpy.abs(got / want - 1)) < 1e-6, f"{numpy.max(numpy.abs(got / want - 1)):.1e}")
probe = numpy.linspace(31.0, 499.0, 997)
table = band.radiance(probe)
check("the table against the integral, between its nodes", numpy.max(numpy.abs(table / band.exact(probe) - 1)) < 1e-4, f"{numpy.max(numpy.abs(table / band.exact(probe) - 1)):.1e}")
check("brightness temperatures come back", numpy.max(numpy.abs(band.brightness_temperature(band.radiance(t)) - t)) < 1e-3)

ctx_alone = None
gpu_radiance = GpuRadiance(500, band.table[None, :].astype(numpy.float32), 30.0, 500.0)
temps = numpy.linspace(35.0, 495.0, 500).astype(numpy.float32)
gpu_radiance.set_temperatures(temps)
g = gpu_radiance.compute()[:, 0]
cpu = band.radiance(temps.astype(numpy.float64))
check("the band on the GPU, against the CPU, uploaded temperatures", numpy.max(numpy.abs(g / cpu - 1)) < 1e-5, f"{numpy.max(numpy.abs(g / cpu - 1)):.1e}")

# ---- the scene: a sphere whose radiance varies over it
MESH = Path(__file__).resolve().parents[1] / "res" / "ico5.obj"
app = kalast.app.App()
app.config.open_in_background = True
app.config.vsync = False
app.config.width = 320
app.config.height = 240
sim = app.simulation
sim.load_mesh(path=str(MESH), mat=numpy.eye(4))
distance = 12.0
sim.camera.pos = numpy.array([0.0, -distance, 3.0])
sim.camera.dir = -sim.camera.pos / numpy.linalg.norm(sim.camera.pos)
sim.camera.up = numpy.array([0.0, 0.0, 1.0])
app.step()

mesh = sim.bodies[0].mesh
positions = numpy.asarray(mesh.positions, dtype=numpy.float64)
indices = numpy.asarray(mesh.indices).reshape(-1, 3)
tris = positions[indices]
centres = tris.mean(axis=1)
n = len(indices)
# Hotter toward +x, as a dayside would be.
temperature = (200.0 + 120.0 * numpy.clip(centres[:, 0] / numpy.linalg.norm(centres, axis=1), -0.5, 1.0)).astype(numpy.float32)
radiance = band.radiance(temperature.astype(numpy.float64))

sim.request_thermal_image(radiance.astype(numpy.float32))
app.step()
res = sim.thermal_image()
check("the GPU's thermal image is drawn", res is not None)
if res is not None:
    image, flux_gpu = res
    hh, ww = image.shape
    proj = sim.camera.projection
    fovy = proj.fovy
    img_cpu, facets, flux_cpu = rad.thermal_image(positions, indices, radiance, sim.camera.pos, sim.camera.dir, sim.camera.up, ww, hh, fovy=fovy)
    sum_flux = rad.disc_flux(positions, indices, radiance, sim.camera.pos, lambert=True)
    seen = img_cpu > 0
    same = numpy.mean(numpy.isclose(image[seen], img_cpu[seen], rtol=1e-5))
    check("pixel by pixel, the GPU's image against the CPU's rays", same > 0.97, f"{same:.1%} of {seen.sum()} pixels the same, the rest on edges between facets")
    check("the image's flux, GPU against CPU", abs(flux_gpu / flux_cpu - 1) < 0.01, f"{flux_gpu:.4e} and {flux_cpu:.4e}")
    check("the image's flux against the sum over the facets", abs(flux_cpu / sum_flux - 1) < 0.01, f"{flux_cpu:.4e} and {sum_flux:.4e}")

# ---- the radiance from a stepper's surfaces, on the window's GPU
ctx = sim.gpu_context()
prop = properties.Properties(albedo=0.1, emissivity=0.95, density=1500.0, heat_capacity=600.0, thermal_inertia=100.0)
prop.compute_conductivity_diffusivity()
gpu = GpuStepper(prop, 10, n, 0.002, scheme="crank-nicolson", context=ctx)
cols = core.columns(10, n, 0.0)
cols[:] = temperature[None, :]
gpu.upload(cols)
radiance_gpu = GpuRadiance(n, band.table[None, :].astype(numpy.float32), 30.0, 500.0, context=ctx)
radiance_gpu.bind_stepper(gpu)
radiance_gpu.run()
sim.request_thermal_image([radiance_gpu])
app.step()
res2 = sim.thermal_image()
if res is not None and res2 is not None:
    image2, flux2 = res2
    check("the image from a stepper's surfaces, nothing crossing to the host, the same", numpy.max(numpy.abs(image2 - image)) <= 1e-5 * image.max() and abs(flux2 / flux_gpu - 1) < 1e-5, f"{numpy.max(numpy.abs(image2 - image)) / image.max():.1e} of the largest")
    g2 = radiance_gpu.compute()[:, 0]
    check("the band from a stepper's surfaces, against the CPU", numpy.max(numpy.abs(g2 / radiance - 1)) < 1e-5)

# ---- what an observer receives: a rough surface's correction and the sunlight sent back, CPU and GPU
from kalast._rs.tpm.gpu import GpuObserved  # noqa: E402
from kalast.tpm import roughness  # noqa: E402

normals = numpy.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
normals /= numpy.linalg.norm(normals, axis=1)[:, None]
sun_dir = numpy.array([1.0, -0.4, 0.2])
det_dir = numpy.asarray(sim.camera.pos, dtype=numpy.float64)
crater = roughness.Crater(gamma_deg=180.0, density=0.6, emissivity=0.95, albedo=0.1, rh=1.2, wavelength=10.3e-6)
irradiance = band.solar_irradiance(1.2)
lit = numpy.where(numpy.arange(n) % 4 == 0, 0.4, 1.0)
check("the Sun's light in the band, a small share of the solar constant", 0.0 < irradiance < 2.0 and abs(band.solar_irradiance(2.4) / irradiance - 0.25) < 1e-12, f"{irradiance:.3f} W/m2 at 1.2 au in a band {band.norm * 1e6:.2f} um wide")

plain = rad.observed(normals, radiance, sun_dir, det_dir)
check("nothing asked, the thermal radiance itself", numpy.array_equal(plain, radiance))
with_sun = rad.observed(normals, radiance, sun_dir, det_dir, irradiance=irradiance, reflectance=0.05, lit=lit)
mu0 = numpy.clip(normals @ (sun_dir / numpy.linalg.norm(sun_dir)), 0.0, None)
check("the sunlight a facet sends back, rho E cos(i) lit / pi", numpy.allclose(with_sun - radiance, 0.05 * irradiance * mu0 * lit / numpy.pi, rtol=1e-9, atol=1e-15))
rough = rad.observed(normals, radiance, sun_dir, det_dir, crater=crater, irradiance=irradiance, reflectance=0.05, lit=lit, max_emission_deg=75.0, max_incidence_deg=85.0)
ratio = crater.corrections(normals, sun_dir, det_dir)
emission = numpy.degrees(numpy.arccos(numpy.clip(normals @ (det_dir / numpy.linalg.norm(det_dir)), -1.0, 1.0)))
incidence = numpy.degrees(numpy.arccos(numpy.clip(normals @ (sun_dir / numpy.linalg.norm(sun_dir)), -1.0, 1.0)))
applied = (emission < 75.0) & (incidence < 85.0)
# The correction is a crater's in sunlight: a facet of lit share s takes 1 + s (C - 1) of it.
expected = numpy.where(applied, 1.0 + lit * (ratio - 1.0), 1.0) * radiance + 0.05 * irradiance * mu0 * lit / numpy.pi
check("a rough surface: Kuehrt's correction under 75 degrees of emission and 85 of incidence, 1 beyond", numpy.allclose(rough, expected, rtol=1e-9),
      f"the correction from {ratio[applied].min():.3f} to {ratio[applied].max():.3f} where applied; up to {ratio[emission < 75.0].max():.0f} near the terminator, left out")
disc_smooth = rad.disc_flux(positions, indices, plain, sim.camera.pos, lambert=True)
disc_rough = rad.disc_flux(positions, indices, rough, sim.camera.pos, lambert=True)
check("the disc's flux with the rough surface and the sunlight", disc_rough != disc_smooth and disc_rough > 0.0, f"{disc_rough / disc_smooth:.4f} of the smooth surface's")

radiance_gpu.run()
seen_gpu = GpuObserved(radiance_gpu, normals)
seen_gpu.set_reflectance(0.05)
seen_gpu.set_lit(lit)
got = seen_gpu.compute(sun_dir, det_dir, crater=crater, irradiance=irradiance, max_emission_deg=75.0)
want = rad.observed(normals, band.radiance(temperature.astype(numpy.float64)), sun_dir, det_dir, crater=crater, irradiance=irradiance, reflectance=0.05, lit=lit)
# Within a tenth of a degree of a bound the two sides cut the model off a rounding apart.
inside = (numpy.abs(emission - 75.0) > 0.1) & (numpy.abs(incidence - 85.0) > 0.1)
worst = numpy.max(numpy.abs(got[inside] - want[inside])) / want.max()
check("GpuObserved against the CPU, a rough surface with shadows and sunlight", worst < 1e-3, f"{worst:.1e} of the largest radiance, {numpy.median(numpy.abs(got[inside] - want[inside])) / want.max():.1e} at the median")

seen_gpu.bind_stepper(gpu)                   # the stepper's lit shares, all 1 as it was made
seen_gpu.run(sun_dir, det_dir, crater=crater, irradiance=irradiance)
sim.request_thermal_image([seen_gpu])
app.step()
res3 = sim.thermal_image()
check("the GPU's thermal image from GpuObserved", res3 is not None)
if res3 is not None:
    image3, flux3 = res3
    cpu_seen = rad.observed(normals, band.radiance(temperature.astype(numpy.float64)), sun_dir, det_dir, crater=crater, irradiance=irradiance, reflectance=0.05)
    img3_cpu, _, flux3_cpu = rad.thermal_image(positions, indices, cpu_seen, sim.camera.pos, sim.camera.dir, sim.camera.up, ww, hh, fovy=fovy)
    drawn = img3_cpu > 0
    same = numpy.mean(numpy.isclose(image3[drawn], img3_cpu[drawn], rtol=2e-3))
    check("the rough image with sunlight, GPU against the CPU's rays", same > 0.97 and abs(flux3 / flux3_cpu - 1) < 0.01, f"{same:.1%} of {drawn.sum()} pixels within 0.2 %, fluxes {flux3:.4e} and {flux3_cpu:.4e}; {flux3 / flux_gpu:.3f} of the smooth image's")

sys.exit(1 if failures else 0)
