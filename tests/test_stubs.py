"""The .pyi stubs must match the Rust source and the built module.

Stubs exist so an editor can complete `app.config.<tab>`; a compiled
extension tells a static analyser nothing. They are generated rather than
hand-written because hand-written ones rot -- this repo already carried a set
of .pyi files that had been commented out entirely and so completed nothing,
which is worse than having none, since it looks like the surface is covered.

Two failure modes, one test each.
"""

import ast
import pathlib
import subprocess
import sys

import kalast
import kalast.astro
import kalast.lightcurve
import kalast.mesh
import kalast.scattering
import kalast.telescope

ROOT = pathlib.Path(__file__).resolve().parent.parent


def test_stubs_are_regenerated():
    """Fails when a #[pyclass] changed and the stubs were not regenerated."""
    r = subprocess.run(
        [sys.executable, str(ROOT / "tools" / "gen_stubs.py"), "--check"],
        capture_output=True,
        text=True,
    )
    assert r.returncode == 0, r.stderr or r.stdout


def test_every_stub_is_valid_python():
    """A stub that does not parse is worse than none.

    A type checker discards the whole file on a syntax error and silently
    offers no completion, which looks identical to having no stub at all.
    This caught Rust `//` comments leaking into a generated argument list.
    """
    for pyi in sorted((ROOT / "kalast").rglob("*.pyi")):
        try:
            # compile(), not ast.parse(): parsing accepts duplicate argument
            # names, which is exactly what a bug in the generator produced --
            # `def load_mesh(self, object: str, object: list)`.
            compile(pyi.read_text(encoding="utf-8"), str(pyi), "exec")
        except SyntaxError as e:
            raise AssertionError(f"{pyi.relative_to(ROOT)}: {e}") from e


def test_every_annotation_resolves():
    """Names in annotations must be defined or imported in that file.

    An unresolved name makes a checker treat the attribute as an error, so
    `app.config` would complete nothing even though `Config` exists.
    """
    builtins_ = {"int", "float", "str", "bool", "object", "None", "list",
                 "tuple", "dict", "numpy", "Any"}
    problems = []
    for pyi in sorted((ROOT / "kalast").rglob("*.pyi")):
        tree = ast.parse(pyi.read_text(encoding="utf-8"))
        known = {n.name for n in tree.body if isinstance(n, ast.ClassDef)}
        known |= {a.name for n in tree.body if isinstance(n, ast.ImportFrom)
                  for a in n.names}
        known |= {n.names[0].name for n in tree.body if isinstance(n, ast.Import)}
        for cls in (n for n in tree.body if isinstance(n, ast.ClassDef)):
            for b in cls.body:
                if not isinstance(b, ast.AnnAssign):
                    continue
                for t in ast.walk(b.annotation):
                    if isinstance(t, ast.Name) and t.id not in known | builtins_:
                        problems.append(
                            f"{pyi.relative_to(ROOT)}: {cls.name}.{b.target.id}"
                            f" -> unresolved {t.id}"
                        )
    assert not problems, "\n".join(problems)


def _stub_members(pyi: str, cls: str) -> set[str]:
    """Public members a stub declares, by the same rule `dir()` is filtered by.

    Underscore names are dropped on *both* sides. `Mesh._vertices_before_flatten`
    -- since removed -- was real and correctly stubbed, but the comparison kept
    it from the stub while filtering it out of `dir()`, so a correct stub read
    as inventing an attribute. A visibility rule applied to one side of an
    equality is a bug in the equality.
    """
    tree = ast.parse((ROOT / pyi).read_text(encoding="utf-8"))
    for n in tree.body:
        if isinstance(n, ast.ClassDef) and n.name == cls:
            return {
                b.target.id
                for b in n.body
                if isinstance(b, ast.AnnAssign) and not b.target.id.startswith("_")
            } | {
                b.name
                for b in n.body
                if isinstance(b, ast.FunctionDef) and not b.name.startswith("_")
            }
    raise AssertionError(f"{cls} not found in {pyi}")


# Classes in a generated stub that no case below looks at, and why that is
# tolerated: each needs a live object this test cannot cheaply build. It is a
# backlog, not a design -- `test_every_generated_stub_class_is_covered` fails
# when a class is added to a stub without being added here or to `_cases`, so
# it can shrink but not grow silently.
UNCOVERED = {
    ("kalast/app/body.pyi", "Body"),
    ("kalast/app/gpu.pyi", "InstanceInput"),
    ("kalast/entity.pyi", "Entity"),
    ("kalast/entity.pyi", "Spacecraft"),
    # `Material` alone of the mesh classes: it needs a loaded model that has
    # one, where the other four build from nothing -- see `_a_mesh`.
    ("kalast/mesh.pyi", "Material"),
    ("kalast/routines/setup.pyi", "Body"),
    ("kalast/routines/setup.pyi", "ProgressDebug"),
    ("kalast/routines/setup.pyi", "Time"),
    ("kalast/routines/setup.pyi", "BodyDataMap"),
    ("kalast/routines/setup.pyi", "Setup"),
    ("kalast/tpm/column.pyi", "Column"),
}

_CASES = None


def _a_shape():
    """A `View`, a `Maplet`, a `ViewReport`, a `Report`, a `Surface` and a
    `Hull`: a small hill rendered under three Suns from straight above, and a
    flat maplet solved once from those three images."""
    import numpy as np

    import kalast.scattering
    import kalast.shape

    size = 17
    j, i = np.mgrid[0:size, 0:size]
    hill = (0.4 * np.exp(-((i - 8) ** 2 + (j - 8) ** 2) / 18.0)).astype(np.float32)
    maplet = kalast.shape.Maplet([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0, hill)
    law = kalast.scattering.LommelSeeligerLambert()
    position, focal = [0.0, 0.0, 200.0], 400.0
    axes = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]
    views = []
    for k, sun in enumerate(([0.6, 0.0, 0.8], [0.0, 0.6, 0.8], [-0.6, 0.0, 0.8])):
        blank = kalast.shape.View(np.zeros((48, 48), np.float32), position, axes, focal, sun)
        image = maplet.render(blank, law)
        views.append(
            kalast.shape.View(
                np.nan_to_num(image).astype(np.float32), position, axes, focal, sun,
                valid=np.isfinite(image), name=f"sun {k}",
            )
        )
    flat = kalast.shape.Maplet([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0, np.zeros_like(hill))
    report = flat.solve(views, law, iterations=1)
    assert len(report.views) == 3 and all(v.used for v in report.views), report.views
    surface = kalast.shape.Surface(*maplet.mesh())
    return views[0], maplet, report.views[0], report, surface, kalast.shape.Hull(20.0)


def _a_ground():
    """A small `Ground`, from properties whose conductivity is computed."""
    import kalast.tpm.core

    prop = kalast.tpm.properties.Properties(
        albedo=0.1, emissivity=0.9, density=2000.0, heat_capacity=600.0, thermal_inertia=200.0
    )
    prop.compute_conductivity_diffusivity()
    return kalast.tpm.core.Ground(prop, 3, 2)


def _a_reduction():
    """A small frame of a target among comparison stars, and its reduction:
    the two `kalast.telescope` classes no constructor makes."""
    import kalast.telescope as t

    stars = [
        t.Source(124.6 + dx / 3600, 15.2 + dy / 3600, 13.5, comparison=True)
        for dx, dy in ((-60, -50), (55, -45), (-50, 60), (65, 55))
    ]
    frame = t.expose(
        t.Telescope(width=256, height=256), t.Band(), t.Sky(), t.Effects(),
        t.Exposure("2022-11-18T03:30:00", 60.0, 124.6, 15.2), t.Source(124.6, 15.2, 14.0), stars,
    )
    return frame, t.reduce(frame, stars, t.Aperture(7.0, 13.0, 23.0))


def _a_tetrahedron():
    """A closed mesh of four triangles turned outward, `(4, 3, 3)`, in the engine's single precision."""
    import numpy

    v = numpy.array([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], dtype=numpy.float32)
    return numpy.ascontiguousarray(v[numpy.array([[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]])])


def _a_relief():
    """A relief of 32 triangles with its view factors, the columns of one facet under it, and its profiles at the
    equator over one turn: the three classes of `src/tpm/relief.rs`, as small as they go."""
    import math

    import numpy

    from kalast.tpm import properties, roughness

    heights = numpy.array([[0.0, 0.1, 0.0, -0.1], [0.1, 0.0, -0.1, 0.0], [0.0, -0.1, 0.0, 0.1], [-0.1, 0.0, 0.1, 0.0]])
    relief = roughness.Relief.from_heights(heights, spacing=1.0, samples=1, azimuths=24)
    relief.compute_views(method="disc")
    prop = properties.Properties(albedo=0.1, emissivity=0.9, density=1500.0, heat_capacity=600.0, thermal_inertia=200.0)
    prop.compute_conductivity_diffusivity()
    hours = -2.0 * math.pi * numpy.arange(24) / 24
    suns = numpy.stack([numpy.cos(hours), numpy.sin(hours), numpy.zeros(24)], axis=1)
    profiles = roughness.ReliefProfiles(relief, [0.0], prop, suns, 1361.0, 21600.0, rotations=1, layers=8, dz=0.005)
    return relief, roughness.ReliefColumns([[0.0, 0.0, 1.0]], relief), profiles


def _cases():
    """`(stub, class, live object)` triples, built once.

    Once, because a second `kalast.app.App()` panics with
    `RecreationAttempt` -- so the two tests below share one list rather than
    each building their own.
    """
    global _CASES
    if _CASES is not None:
        return _CASES
    app = kalast.app.App()
    app.config.open_in_background = True
    _mesh = _a_mesh()
    _reduced = _a_reduction()
    _shape = _a_shape()
    relief, relief_columns, relief_profiles = _a_relief()
    _CASES = [
        # App first: `app.simulation.config.<tab>` is the whole point, and it
        # was the one class this test did not cover when the stubs first
        # shipped -- so a `get_simulation` that pyo3 exposes as `simulation`,
        # and three setter-only attributes that were missing outright, both
        # slipped past.
        ("kalast/app/_core.pyi", "App", app),
        ("kalast/app/config.pyi", "Config", app.simulation.config),
        ("kalast/app/config.pyi", "Hud", kalast.app.Hud("x")),
        ("kalast/app/config.pyi", "AppConfig", app.config),
        # One live view per config group. Generated bindings, generated stubs:
        # this is the check that the two generators agree with each other.
        ("kalast/app/config.pyi", "ShadingConfig", app.simulation.config.shading),
        ("kalast/app/config.pyi", "LightConfig", app.simulation.config.light),
        ("kalast/app/config.pyi", "ShadowsConfig", app.simulation.config.shadows),
        ("kalast/app/config.pyi", "ReferenceConfig", app.simulation.config.reference),
        ("kalast/app/config.pyi", "WireframeConfig", app.simulation.config.wireframe),
        ("kalast/app/config.pyi", "SelectionConfig", app.simulation.config.selection),
        ("kalast/app/config.pyi", "DataConfig", app.simulation.config.data),
        ("kalast/app/config.pyi", "ColorbarConfig", app.simulation.config.colorbar),
        ("kalast/app/config.pyi", "AxesConfig", app.simulation.config.axes),
        ("kalast/app/config.pyi", "GridConfig", app.simulation.config.grid),
        ("kalast/app/config.pyi", "HudConfig", app.simulation.config.hud),
        ("kalast/app/config.pyi", "ExportConfig", app.simulation.config.export),
        ("kalast/app/config.pyi", "ControlsConfig", app.simulation.config.controls),
        ("kalast/app/config.pyi", "ImageConfig", app.simulation.config.image),
        ("kalast/app/config.pyi", "ResponseConfig", app.simulation.config.response),
        ("kalast/app/config.pyi", "StretchConfig", app.simulation.config.stretch),
        ("kalast/app/config.pyi", "PhotometryConfig", app.simulation.config.photometry),
        ("kalast/telescope.pyi", "Telescope", kalast.telescope.Telescope()),
        ("kalast/telescope.pyi", "Band", kalast.telescope.Band()),
        ("kalast/telescope.pyi", "Sky", kalast.telescope.Sky()),
        ("kalast/telescope.pyi", "Effects", kalast.telescope.Effects()),
        ("kalast/telescope.pyi", "Source", kalast.telescope.Source(0.0, 0.0, 10.0)),
        ("kalast/telescope.pyi", "Exposure", kalast.telescope.Exposure("2022-11-18T03:30:00", 1.0, 0.0, 0.0)),
        ("kalast/telescope.pyi", "Aperture", kalast.telescope.Aperture(1.0, 2.0, 3.0)),
        ("kalast/telescope.pyi", "Frame", _reduced[0]),
        ("kalast/telescope.pyi", "Reduction", _reduced[1]),
        ("kalast/app/config.pyi", "DebugConfig", app.simulation.config.debug),
        ("kalast/app/config.pyi", "TelescopeConfig", app.simulation.config.telescope),
        # The shape module's six, from a hill of 17 points seen three times:
        # they stood outside this list, so the coverage check below failed.
        ("kalast/shape.pyi", "View", _shape[0]),
        ("kalast/shape.pyi", "Maplet", _shape[1]),
        ("kalast/shape.pyi", "ViewReport", _shape[2]),
        ("kalast/shape.pyi", "Report", _shape[3]),
        ("kalast/shape.pyi", "Surface", _shape[4]),
        ("kalast/shape.pyi", "Hull", _shape[5]),
        ("kalast/app/simulation.pyi", "Simulation", app.simulation),
        ("kalast/app/simulation.pyi", "State", app.simulation.state),
        ("kalast/app/frame.pyi", "Eye", app.simulation.camera),
        ("kalast/app/frame.pyi", "Projection", app.simulation.camera.projection),
        ("kalast/entity.pyi", "Body", kalast.entity.DEIMOS),
        ("kalast/entity.pyi", "Camera", kalast.entity.TIRI),
        ("kalast/tpm/properties.pyi", "Properties", kalast.tpm.properties.DEIMOS),
        ("kalast/tpm/core.pyi", "Ground", _a_ground()),
        ("kalast/tpm/core.pyi", "SolarConstant", kalast.tpm.core.SolarConstant.cycle(1361.4, 0.6, 3.47e8, 0.0)),
        ("kalast/tpm/core.pyi", "Stepper", kalast.tpm.core.Stepper("bdf2")),
        ("kalast/tpm/exchange.pyi", "ViewFactors", kalast.tpm.exchange.ViewFactors.from_csr([0.5], [0], [0, 1], 1)),
        # The three classes of 9 December 2026 (a reflectance law in the exchange; the recoil of the radiation),
        # which this list did not hold until the test said so on 11 December.
        ("kalast/tpm/exchange.pyi", "Scattering", kalast.tpm.exchange.Scattering(_a_tetrahedron(), "lommel-seeliger")),
        ("kalast/tpm/forces.pyi", "Mass", kalast.tpm.forces.mass(_a_tetrahedron(), density=2000.0)),
        ("kalast/tpm/forces.pyi", "Recoil", kalast.tpm.forces.Recoil(_a_tetrahedron())),
        ("kalast/tpm/roughness.pyi", "CraterColumns", kalast.tpm.roughness.CraterColumns([[0.0, 0.0, 1.0]], rings=2)),
        ("kalast/tpm/roughness.pyi", "Crater", kalast.tpm.roughness.Crater()),
        # The relief's three classes: stubbed as `Any` until `src/tpm/relief.rs` was put in the generator's table on
        # 11 December 2026 (a script then gave `ReliefProfiles` its latitudes in radians).
        ("kalast/tpm/roughness.pyi", "Relief", relief),
        ("kalast/tpm/roughness.pyi", "ReliefColumns", relief_columns),
        ("kalast/tpm/roughness.pyi", "ReliefProfiles", relief_profiles),
        ("kalast/astro.pyi", "Orbit", kalast.astro.Orbit(a=1.6426, e=0.3832)),
        # Added after this list let a broken stub through. `Hapke` shipped
        # advertising `py_reflectance` -- the Rust name, because the generator
        # ignored `#[pyo3(name = ...)]` -- and every check here passed, since
        # a class absent from this list is simply not looked at. The list is
        # hand-maintained, which makes it the weakest thing in the file: a new
        # `#[pyclass]` is covered only if somebody remembers to add it.
        ("kalast/scattering.pyi", "Hapke", kalast.scattering.Hapke()),
        ("kalast/scattering.pyi", "LommelSeeligerLambert",
         kalast.scattering.LommelSeeligerLambert()),
        ("kalast/scattering.pyi", "Atmosphere", kalast.scattering.Atmosphere()),
        ("kalast/lightcurve.pyi", "Spin", kalast.lightcurve.Spin()),
        ("kalast/lightcurve.pyi", "Point", _a_point()),
        ("kalast/lightcurve.pyi", "Curve", _a_curve()),
        # The four the deleted `examples/mesh/simple.py` was the only exercise
        # of. `FacetVerticesView` has no public members on either side, so it
        # checks only that the class still exists and still exports nothing.
        ("kalast/mesh.pyi", "Vertex",
         kalast.mesh.Vertex(pos=[0.0, 0.0, 0.0], normal=[0.0, 0.0, 1.0])),
        ("kalast/mesh.pyi", "Facet",
         kalast.mesh.Facet(pos=[0.0, 0.0, 0.0], normal=[0.0, 0.0, 1.0], area=0.05)),
        ("kalast/mesh.pyi", "Mesh", _mesh),
        ("kalast/mesh.pyi", "FacetVerticesView", _mesh.get_facet_vertices(0)),
        ("kalast/mesh.pyi", "VerticesView", _mesh.vertices),
        ("kalast/mesh.pyi", "VertexView", _mesh.vertices[0]),
    ]
    return _CASES


def _a_mesh():
    """A triangle built from scratch, as `examples/mesh/simple.py` used to show.

    That example existed to demonstrate `kalast.mesh`'s constructors. `docs/
    API.md` and the generated `kalast/mesh.pyi` document the surface far better
    -- but neither *runs*, and these classes sat in `UNCOVERED` precisely
    because nothing in the repo built one. So the example's content lives here
    now, where it is checked instead of merely read.
    """
    corners = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    return kalast.mesh.Mesh(
        vertices=[
            kalast.mesh.Vertex(pos=list(p), normal=[0.0, 0.0, 1.0]) for p in corners
        ],
        indices=[0, 1, 2],
    )


def test_a_mesh_can_be_built_without_data_or_a_window():
    """The cheapest check that the build works at all.

    `CLAUDE.md` points first-time setup at this: no data paths, no GPU, no
    window, so it separates "the extension module is broken" from "the data
    paths are wrong" before anything data-dependent is tried. It asserts, which
    the example it replaces did not -- that one only proved nothing raised.
    """
    m = _a_mesh()
    m.recompute_facets()
    assert m.positions.shape == (3, 3), m.positions.shape
    assert list(m.indices) == [0, 1, 2], list(m.indices)
    f = m.facets[0]
    # Unit right triangle in the z = 0 plane.
    assert abs(f.area - 0.5) < 1e-6, f.area
    assert abs(abs(f.normal[2]) - 1.0) < 1e-6, list(f.normal)

    # And moving a vertex has to reach the facets, which is the one thing a
    # caller must remember to ask for.
    m.vertices[0].pos[:] = [-1.0, 0.0, 0.0]
    m.recompute_facets()
    assert abs(m.facets[0].area - 1.0) < 1e-6, m.facets[0].area


def _tetrahedron():
    """The smallest closed mesh, so the two lightcurve cases cost nothing."""
    import numpy

    v = numpy.array(
        [[1, 1, 1], [1, -1, -1], [-1, 1, -1], [-1, -1, 1]], numpy.float32
    )
    f = numpy.array([[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]], numpy.uint32)
    return v, f


def _a_point():
    v, f = _tetrahedron()
    return kalast.lightcurve.flux(
        v, f, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], kalast.scattering.Hapke()
    )


def _a_curve():
    v, f = _tetrahedron()
    return kalast.lightcurve.lightcurve(
        v, f, kalast.lightcurve.Spin(), [1.0, 0.0, 0.0], [0.0, 0.0, 1.0],
        [0.0, 0.5], kalast.scattering.Hapke(),
    )


def test_every_generated_stub_class_is_covered():
    """Fails when a new #[pyclass] is checked by nothing.

    The case list below is hand-maintained, which used to make it the weakest
    thing in this file: `Hapke` shipped with a stub naming a method it does
    not have, past every green check, because a class absent from the list is
    simply not looked at. This makes that absence loud instead of silent.
    """
    sys.path.insert(0, str(ROOT / "tools"))
    import gen_stubs

    known = {(pyi, cls) for pyi, cls, _ in _cases()} | UNCOVERED
    missing = [
        f"{pyi}: {n.name}"
        for pyi in sorted(set(gen_stubs.TARGETS.values()))
        for n in ast.parse((ROOT / pyi).read_text(encoding="utf-8")).body
        if isinstance(n, ast.ClassDef) and (pyi, n.name) not in known
    ]
    assert not missing, (
        "stub classes checked by nothing -- add a case to `_cases` with a live "
        "object, or to `UNCOVERED` with a reason:\n" + "\n".join(missing)
    )


def test_stubs_match_the_built_module():
    """Fails when a stub promises something the module does not have.

    The generator reads the Rust source, so it can drift from what pyo3
    actually exports -- a `#[new]` it failed to recognise, say, which would
    offer a `new()` that does not exist. Comparing against `dir()` on real
    objects catches that.
    """
    problems = []
    for pyi, cls, obj in _cases():
        real = {m for m in dir(obj) if not m.startswith("_")}
        stub = _stub_members(pyi, cls)
        if missing := real - stub:
            problems.append(f"{cls}: stub is missing {sorted(missing)}")
        if extra := stub - real:
            problems.append(f"{cls}: stub invents {sorted(extra)}")
    assert not problems, "\n".join(problems)


if __name__ == "__main__":
    # Runnable without pytest, which is not installed here.
    failures = 0
    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            try:
                fn()
                print(f"ok   {name}")
            except AssertionError as e:
                failures += 1
                print(f"FAIL {name}\n     {e}")
    raise SystemExit(failures)
