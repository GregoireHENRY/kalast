pub mod app;
pub mod entity;
pub mod mesh;
pub mod routines;
pub mod spice;
pub mod tpm;
pub mod util;

use pyo3::prelude::*;

use crate::{pyadd_c, pyadd_f};

/// The bindings, as a module.
///
/// `pub` so a Rust front door can register these same bindings with an
/// interpreter it embeds -- `append_to_inittab!` needs the item the macro
/// generated here. Without that, an embedded interpreter would import the
/// installed `.so` instead and get a *second* copy of the engine, with the
/// script's app in one and the window in the other.
#[pymodule]
#[pyo3(name = "_rs")]
pub fn python_module(py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    let util = PyModule::new(m.py(), "util")?;
    pyadd_c!(util, crate::util::EPSILON);
    pyadd_c!(util, crate::util::FLOAT_BITS);
    pyadd_c!(util, crate::util::HOUR);
    pyadd_c!(util, crate::util::DAY);
    pyadd_c!(util, crate::util::PI);
    pyadd_c!(util, crate::util::DPR);
    pyadd_c!(util, crate::util::RPD);
    pyadd_c!(util, crate::util::AU);
    pyadd_c!(util, crate::util::AU_KM);
    pyadd_c!(util, crate::util::SOLAR_CONSTANT);
    pyadd_c!(util, crate::util::STEFAN_BOLTZMANN);
    pyadd_c!(util, crate::util::PLANK_CONSTANT);
    pyadd_c!(util, crate::util::SPEED_LIGHT);
    pyadd_c!(util, crate::util::BOLTZMANN_CONSTANT);
    pyadd_c!(util, crate::util::TWO_C);
    pyadd_c!(util, crate::util::HC);
    pyadd_c!(util, crate::util::HC2);
    pyadd_c!(util, crate::util::HC_PER_K);
    pyadd_c!(util, crate::util::TWO_HC2);
    pyadd_c!(util, crate::util::TEMP_SUN);
    pyadd_c!(util, crate::util::RADIUS_SUN);
    pyadd_c!(util, crate::util::JANSKY);
    pyadd_c!(util, crate::util::BAND_V0);
    pyadd_c!(util, crate::util::GRAVITATIONAL_CONSTANT);
    pyadd_c!(util, crate::util::MASS_SUN);
    pyadd_c!(util, crate::util::NEWTON_METHOD_MAX_ITERATION);
    pyadd_c!(util, crate::util::NEWTON_METHOD_THRESHOLD);
    pyadd_c!(util, crate::util::SPICE_PICTUR_1);
    pyadd_c!(util, crate::util::SPICE_PICTUR_2);
    pyadd_c!(util, crate::util::SPICE_PICTUR_3);
    pyadd_c!(util, crate::util::SFLUX_545);
    m.add_submodule(&util)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.util", util)?;

    let math = PyModule::new(m.py(), "math")?;
    pyadd_f!(math, crate::math::py::cosine_angle_vectors);
    pyadd_f!(math, crate::math::py::cosine_incidence);
    pyadd_f!(math, crate::math::py::flattening_radius);
    pyadd_f!(math, crate::math::py::cart2sph);
    pyadd_f!(math, crate::math::py::sph2cart);
    pyadd_f!(math, crate::math::py::trapez);
    pyadd_f!(math, crate::math::py::simpson_1_3);
    pyadd_f!(math, crate::math::py::simpson_3_8);
    pyadd_f!(math, crate::math::py::boole);
    m.add_submodule(&math)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.math", math)?;

    let spice = PyModule::new(m.py(), "spice")?;
    m.add_submodule(&spice)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.spice", spice)?;

    let entity = PyModule::new(m.py(), "entity")?;

    let r = |x| entity::Body::from_raw(x);
    entity.add("EARTH", r(crate::entity::EARTH.clone()))?;
    entity.add("MOON", r(crate::entity::MOON.clone()))?;
    entity.add("MARS", r(crate::entity::MARS.clone()))?;
    entity.add("PHOBOS", r(crate::entity::PHOBOS.clone()))?;
    entity.add("DEIMOS", r(crate::entity::DEIMOS.clone()))?;
    entity.add("DIDYMOS", r(crate::entity::DIDYMOS.clone()))?;
    entity.add("DIMORPHOS", r(crate::entity::DIMORPHOS.clone()))?;
    entity.add("DIMORPHOS_PRE", r(crate::entity::DIMORPHOS_PRE.clone()))?;

    let r = |x| entity::Camera::from_raw(x);
    entity.add("TIRI", r(crate::entity::TIRI.clone()))?;
    entity.add("AFC", r(crate::entity::AFC.clone()))?;

    let r = |x| entity::Spacecraft::from_raw(entity.py(), x);
    entity.add("HERA", r(crate::entity::HERA.clone()))?;
    entity.add("HALCA", r(crate::entity::HALCA.clone()))?;
    entity.add("MEX", r(crate::entity::MEX.clone()))?;
    entity.add("TGO", r(crate::entity::TGO.clone()))?;

    entity.add_class::<entity::Body>()?;
    entity.add_class::<entity::Camera>()?;
    entity.add_class::<entity::Spacecraft>()?;
    m.add_submodule(&entity)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.entity", entity)?;

    let mesh = PyModule::new(m.py(), "mesh")?;

    mesh.add_class::<mesh::Vertex>()?;
    mesh.add_class::<mesh::Facet>()?;
    mesh.add_class::<mesh::Material>()?;
    mesh.add_class::<mesh::Mesh>()?;
    // mesh.add_class::<crate::mesh::Model>()?;

    pyadd_f!(mesh, mesh::load_image);
    pyadd_f!(mesh, mesh::compute_facets);
    pyadd_f!(mesh, mesh::normal_facet);
    pyadd_f!(mesh, mesh::area_facet);
    pyadd_f!(mesh, mesh::is_point_in_or_on);
    pyadd_f!(mesh, mesh::is_point_in_or_on_triangle);
    pyadd_f!(mesh, mesh::is_facing_plane);
    pyadd_f!(mesh, mesh::is_not_parallel_to_plane);
    pyadd_f!(mesh, mesh::intersect_plane);
    pyadd_f!(mesh, mesh::intersect_triangle);
    pyadd_f!(mesh, mesh::intersect_triangle_moller_trumblore);
    pyadd_f!(mesh, mesh::intersect_mesh);
    pyadd_f!(mesh, crate::mesh::view_factor_scalar_with_area);
    pyadd_f!(mesh, crate::mesh::view_factor_scalar);
    pyadd_f!(mesh, mesh::view_factor_facets);
    pyadd_f!(mesh, mesh::view_factor_triangles);
    pyadd_f!(mesh, mesh::view_factor_exact);
    pyadd_f!(mesh, crate::mesh::largest_slope_angle_sphere);
    pyadd_f!(mesh, crate::mesh::curvature_radius);
    pyadd_f!(mesh, crate::mesh::curvature_diameter_from_radius);
    pyadd_f!(mesh, crate::mesh::curvature_diameter_sphere);
    pyadd_f!(mesh, crate::mesh::z_in_crater);
    pyadd_f!(mesh, crate::mesh::rms_slope);
    pyadd_f!(mesh, crate::mesh::rms_slope_hemisphere);
    pyadd_f!(mesh, mesh::rms_slope_terrain);
    pyadd_f!(mesh, crate::mesh::distribution_slope_angles);

    m.add_submodule(&mesh)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.mesh", mesh)?;

    let astro = PyModule::new(m.py(), "astro")?;
    astro.add_class::<crate::astro::Orbit>()?;
    m.add_submodule(&astro)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.astro", astro)?;

    let tpm = PyModule::new(m.py(), "tpm")?;
    m.add_submodule(&tpm)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm", &tpm)?;

    let core = PyModule::new(tpm.py(), "core")?;
    pyadd_f!(core, crate::tpm::core::stability);
    pyadd_f!(core, crate::tpm::core::stability_maxdt);
    pyadd_f!(core, crate::tpm::core::conduction);
    pyadd_f!(core, crate::tpm::core::py::effective_temperature);
    pyadd_f!(core, crate::tpm::core::py::mean_incidence);
    pyadd_f!(core, crate::tpm::core::radiation_sun);
    pyadd_f!(core, crate::tpm::core::radiation_sun_reflected);
    pyadd_f!(core, crate::tpm::core::radiation_sun_reflected_reuse);
    pyadd_f!(core, crate::tpm::core::radiation_emitted);
    pyadd_f!(core, crate::tpm::core::newton_method_fn);
    pyadd_f!(core, crate::tpm::core::newton_method_dfn);
    pyadd_f!(core, crate::tpm::core::py::newton_method);
    pyadd_f!(core, crate::tpm::core::py::conduction_1d);
    pyadd_f!(core, crate::tpm::core::py::conduction_1d_nonuniform);
    pyadd_f!(core, crate::tpm::core::py::columns);
    pyadd_f!(core, crate::tpm::core::py::solar_bc);
    pyadd_f!(core, crate::tpm::core::py::flux_bc);
    pyadd_f!(core, crate::tpm::core::py::insolation);
    pyadd_f!(core, crate::tpm::core::py::albedo_at);
    pyadd_f!(core, crate::tpm::core::py::bottom_flux);
    pyadd_f!(core, crate::tpm::core::py::bottom_adiabatic);
    pyadd_f!(core, crate::tpm::core::py::heat_conduction);
    core.add_class::<crate::tpm::core::py::Ground>()?;
    core.add_class::<crate::tpm::core::py::SolarConstant>()?;
    core.add_class::<crate::tpm::stepper::py::Stepper>()?;
    tpm.add_submodule(&core)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.core", core)?;

    let exchange = PyModule::new(tpm.py(), "exchange")?;
    exchange.add_class::<crate::tpm::exchange::py::ViewFactors>()?;
    exchange.add_class::<crate::tpm::directional::py::Scattering>()?;
    pyadd_f!(exchange, crate::tpm::exchange::py::absorbed);
    pyadd_f!(exchange, crate::tpm::exchange::py::leaving);
    tpm.add_submodule(&exchange)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.exchange", exchange)?;

    let forces = PyModule::new(tpm.py(), "forces")?;
    forces.add_class::<crate::tpm::forces::py::Recoil>()?;
    forces.add_class::<crate::tpm::forces::py::Mass>()?;
    pyadd_f!(forces, crate::tpm::forces::py::mass);
    pyadd_f!(forces, crate::tpm::forces::py::spin_change);
    pyadd_f!(forces, crate::tpm::forces::py::drift);
    pyadd_f!(forces, crate::tpm::forces::py::byorp);
    tpm.add_submodule(&forces)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.forces", forces)?;

    let radiance = PyModule::new(tpm.py(), "radiance")?;
    radiance.add_class::<crate::tpm::radiance::py::Band>()?;
    pyadd_f!(radiance, crate::tpm::observe::py::thermal_image);
    pyadd_f!(radiance, crate::tpm::observe::py::disc_flux);
    pyadd_f!(radiance, crate::tpm::observe::py::observed);
    tpm.add_submodule(&radiance)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.radiance", radiance)?;

    let nodes = PyModule::new(tpm.py(), "nodes")?;
    nodes.add_class::<crate::tpm::nodes::py::Explicit>()?;
    nodes.add_class::<crate::tpm::nodes::py::Implicit>()?;
    pyadd_f!(nodes, crate::tpm::nodes::py::column);
    pyadd_f!(nodes, crate::tpm::nodes::py::coefficients);
    pyadd_f!(nodes, crate::tpm::nodes::py::uniform_coefficients);
    pyadd_f!(nodes, crate::tpm::nodes::py::max_dt);
    pyadd_f!(nodes, crate::tpm::nodes::py::surface_newton);
    pyadd_f!(nodes, crate::tpm::nodes::py::conduction_step);
    pyadd_f!(nodes, crate::tpm::nodes::py::rkc_coefficients);
    pyadd_f!(nodes, crate::tpm::nodes::py::rkc_stability_boundary);
    pyadd_f!(nodes, crate::tpm::nodes::py::rkc_stages_for);
    pyadd_f!(nodes, crate::tpm::nodes::py::transition_layers);
    pyadd_f!(nodes, crate::tpm::nodes::py::conductivity_law);
    pyadd_f!(nodes, crate::tpm::nodes::py::polynomial);
    pyadd_f!(nodes, crate::tpm::nodes::py::heat1d_step);
    pyadd_f!(nodes, crate::tpm::nodes::py::newton_law_fn);
    pyadd_f!(nodes, crate::tpm::nodes::py::newton_law_dfn);
    tpm.add_submodule(&nodes)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.nodes", &nodes)?;

    let heating = PyModule::new(tpm.py(), "heating")?;
    heating.add_class::<crate::tpm::heating::py::FacetMap>()?;
    pyadd_f!(heating, crate::tpm::heating::py::dot);
    pyadd_f!(heating, crate::tpm::heating::py::radiosity);
    pyadd_f!(heating, crate::tpm::heating::py::absorbed_rows);
    pyadd_f!(heating, crate::tpm::heating::py::emitted);
    pyadd_f!(heating, crate::tpm::heating::py::delta_t_estimate);
    pyadd_f!(heating, crate::tpm::heating::py::synodic_period);
    tpm.add_submodule(&heating)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.heating", heating)?;

    let rough = PyModule::new(tpm.py(), "roughness")?;
    rough.add_class::<tpm::roughness::Crater>()?;
    rough.add_class::<crate::tpm::craters::py::CraterColumns>()?;
    rough.add_class::<crate::tpm::relief::py::Relief>()?;
    rough.add_class::<crate::tpm::relief::py::ReliefColumns>()?;
    rough.add_class::<crate::tpm::relief::py::ReliefProfiles>()?;
    pyadd_f!(rough, tpm::roughness::rms_slope_deg);
    pyadd_f!(rough, tpm::roughness::coverage_for_rms_slope_deg);
    tpm.add_submodule(&rough)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.roughness", rough)?;

    let gpu = PyModule::new(tpm.py(), "gpu")?;
    gpu.add_class::<tpm::gpu::GpuContext>()?;
    gpu.add_class::<tpm::gpu::GpuTpm>()?;
    gpu.add_class::<tpm::gpu::GpuStepper>()?;
    gpu.add_class::<tpm::gpu::GpuExchange>()?;
    gpu.add_class::<tpm::gpu::GpuRecoil>()?;
    gpu.add_class::<tpm::gpu::GpuCraterColumns>()?;
    gpu.add_class::<tpm::gpu::GpuReliefColumns>()?;
    gpu.add_class::<tpm::gpu::GpuReliefProfiles>()?;
    gpu.add_class::<tpm::gpu::GpuCrater>()?;
    gpu.add_class::<tpm::gpu::GpuRadiance>()?;
    gpu.add_class::<tpm::gpu::GpuObserved>()?;
    tpm.add_submodule(&gpu)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.gpu", gpu)?;

    let properties = PyModule::new(tpm.py(), "properties")?;
    let r = |x| tpm::properties::Properties::from_raw(x);
    properties.add("DIDYMOS", r(crate::tpm::properties::DIDYMOS))?;
    properties.add("DIMORPHOS", r(crate::tpm::properties::DIMORPHOS))?;
    properties.add("MOON", r(crate::tpm::properties::MOON))?;
    properties.add("PHOBOS", r(crate::tpm::properties::PHOBOS))?;
    properties.add("DEIMOS", r(crate::tpm::properties::DEIMOS))?;
    pyadd_f!(properties, crate::tpm::properties::conductivity);
    pyadd_f!(properties, crate::tpm::properties::diffusivity);
    pyadd_f!(properties, crate::tpm::properties::thermal_inertia);
    pyadd_f!(properties, crate::tpm::properties::skin_depth_1);
    pyadd_f!(properties, crate::tpm::properties::skin_depth_2pi);
    properties.add_class::<tpm::properties::Properties>()?;
    tpm.add_submodule(&properties)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.properties", properties)?;

    let column = PyModule::new(tpm.py(), "column")?;
    column.add_class::<tpm::column::Column>()?;
    tpm.add_submodule(&column)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.column", column)?;

    let emit = PyModule::new(tpm.py(), "emit")?;
    pyadd_f!(emit, crate::tpm::emit::planck);
    pyadd_f!(emit, crate::tpm::emit::planck_photon_count);
    pyadd_f!(emit, crate::tpm::emit::spectral_radiance);
    pyadd_f!(emit, crate::tpm::emit::steradian);
    pyadd_f!(emit, crate::tpm::emit::irradiance);
    pyadd_f!(emit, crate::tpm::emit::reflectance);
    pyadd_f!(emit, crate::tpm::emit::py::radiance);
    pyadd_f!(emit, crate::tpm::emit::py::planck_array);
    tpm.add_submodule(&emit)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.emit", emit)?;

    let shadowing = PyModule::new(m.py(), "shadowing")?;
    pyadd_f!(shadowing, crate::shadowing::py::py_lit_fractions);
    pyadd_f!(shadowing, crate::shadowing::py::py_lit_fractions_disc);
    m.add_submodule(&shadowing)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.shadowing", shadowing)?;

    let shape = PyModule::new(m.py(), "shape")?;
    shape.add_class::<crate::shape::py::View>()?;
    shape.add_class::<crate::shape::py::Maplet>()?;
    shape.add_class::<crate::shape::py::Report>()?;
    shape.add_class::<crate::shape::py::ViewReport>()?;
    shape.add_class::<crate::shape::py::Surface>()?;
    shape.add_class::<crate::shape::py::Hull>()?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::compose, &shape)?)?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::choose, &shape)?)?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::pointing, &shape)?)?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::align, &shape)?)?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::fuse, &shape)?)?;
    shape.add_function(wrap_pyfunction!(crate::shape::py::merge, &shape)?)?;
    m.add_submodule(&shape)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.shape", shape)?;

    let lightcurve = PyModule::new(m.py(), "lightcurve")?;
    pyadd_f!(lightcurve, crate::lightcurve::py::py_flux);
    pyadd_f!(lightcurve, crate::lightcurve::py::py_lightcurve);
    lightcurve.add_class::<crate::lightcurve::Spin>()?;
    lightcurve.add_class::<crate::lightcurve::Point>()?;
    lightcurve.add_class::<crate::lightcurve::py::Curve>()?;
    m.add_submodule(&lightcurve)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.lightcurve", lightcurve)?;

    let telescope = PyModule::new(m.py(), "telescope")?;
    crate::telescope::py::register(&telescope)?;
    m.add_submodule(&telescope)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.telescope", telescope)?;

    let scattering = PyModule::new(m.py(), "scattering")?;
    pyadd_f!(scattering, crate::scattering::lambert);
    pyadd_f!(scattering, crate::scattering::lommel_seeliger);
    pyadd_f!(scattering, crate::scattering::lommel_seeliger_lambert);
    pyadd_f!(scattering, crate::scattering::h_function);
    pyadd_f!(scattering, crate::scattering::henyey_greenstein);
    pyadd_f!(scattering, crate::scattering::opposition_surge);
    scattering.add_class::<crate::scattering::Hapke>()?;
    scattering.add_class::<crate::scattering::LommelSeeligerLambert>()?;
    scattering.add_class::<crate::atmosphere::Atmosphere>()?;
    m.add_submodule(&scattering)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.scattering", scattering)?;

    let routine = PyModule::new(tpm.py(), "routine")?;
    pyadd_f!(routine, crate::tpm::routine::py::update_thermal_state);
    tpm.add_submodule(&routine)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.tpm.routine", routine)?;

    let app = PyModule::new(m.py(), "app")?;
    m.add_submodule(&app)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app", &app)?;

    let core = PyModule::new(app.py(), "_core")?;
    core.add_class::<app::App>()?;
    pyadd_f!(core, app::script_write);
    pyadd_f!(core, app::console_submit);
    pyadd_f!(core, app::console_take);
    pyadd_f!(core, app::console_ask_completion);
    pyadd_f!(core, app::console_take_completion);
    pyadd_f!(core, app::console_take_interrupt);
    pyadd_f!(core, app::editor_set_python);
    pyadd_f!(core, app::console_offer);
    pyadd_f!(core, app::console_write);
    pyadd_f!(core, app::console_greet);
    pyadd_f!(core, app::console_set_more);
    app.add_submodule(&core)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app._core", &core)?;

    let body = PyModule::new(app.py(), "body")?;
    body.add_class::<app::body::Body>()?;
    app.add_submodule(&body)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app.body", &body)?;

    let frame = PyModule::new(app.py(), "frame")?;
    frame.add_class::<app::frame::Eye>()?;
    frame.add_class::<app::frame::Projection>()?;
    app.add_submodule(&frame)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app.frame", &frame)?;

    let config = PyModule::new(app.py(), "config")?;
    config.add_class::<app::config::Config>()?;
    config.add_class::<app::config::AppConfig>()?;
    config.add_class::<app::config::Hud>()?;
    // The group views, so their types are importable and inspectable.
    config.add_class::<app::config_gen::ShadingConfig>()?;
    config.add_class::<app::config_gen::LightConfig>()?;
    config.add_class::<app::config_gen::ShadowsConfig>()?;
    config.add_class::<app::config_gen::WireframeConfig>()?;
    config.add_class::<app::config_gen::SelectionConfig>()?;
    config.add_class::<app::config_gen::DataConfig>()?;
    config.add_class::<app::config_gen::ColorbarConfig>()?;
    config.add_class::<app::config_gen::AxesConfig>()?;
    config.add_class::<app::config_gen::GridConfig>()?;
    config.add_class::<app::config_gen::HudConfig>()?;
    config.add_class::<app::config_gen::ExportConfig>()?;
    config.add_class::<app::config_gen::ControlsConfig>()?;
    config.add_class::<app::config_gen::ImageConfig>()?;
    config.add_class::<app::config_gen::DebugConfig>()?;
    pyadd_f!(config, app::config::colormap_by_name);
    pyadd_f!(config, app::config::colormap_names);
    app.add_submodule(&config)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app.config", &config)?;

    let gpu = PyModule::new(app.py(), "gpu")?;
    gpu.add_class::<app::gpu::InstanceInput>()?;
    app.add_submodule(&gpu)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app.gpu", &gpu)?;

    let simulation = PyModule::new(app.py(), "simulation")?;
    simulation.add_class::<app::simulation::Simulation>()?;
    simulation.add_class::<app::simulation::State>()?;
    app.add_submodule(&simulation)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("kalast._rs.app.simulation", &simulation)?;

    // let routines = PyModule::new(m.py(), "routines")?;
    // m.add_submodule(&routines)?;
    // py.import("sys")?
    //     .getattr("modules")?
    //     .set_item("kalast._rs.routines", &routines)?;

    // let setup = PyModule::new(routines.py(), "setup")?;
    // setup.add_class::<routines::setup::ProgressDebug>()?;
    // setup.add_class::<routines::setup::Time>()?;
    // setup.add_class::<crate::routines::setup::SkinDepthParams>()?;
    // setup.add_class::<routines::setup::BodyDataMap>()?;
    // setup.add_class::<routines::setup::Body>()?;
    // setup.add_class::<routines::setup::Setup>()?;
    // routines.add_submodule(&routines)?;
    // py.import("sys")?
    //     .getattr("modules")?
    //     .set_item("kalast._rs.routines.setup", setup)?;

    Ok(())
}
