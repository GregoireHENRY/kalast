//! The thermal model for the page's Python, past the first steps `python.rs` has: what `kalast._rs.tpm` holds on the
//! desktop besides them -- `core`'s `Stepper`, `flux_bc`, `bottom_flux` and `insolation`, a material's laws, and
//! `nodes`, `heating`, `exchange`, `emit`, `radiance` and `roughness` whole. Each is the engine's own function,
//! called as the desktop's bindings call it (the `py` modules of `src/tpm/*.rs`, `src/py/tpm/*.rs`): what those get
//! from pyo3 and numpy is `convert`'s here, on JavaScript's values, and `web/python/kalast/_rs/tpm/` gives the
//! arrays their shapes back.
//!
//! An object the engine keeps for a script -- a `Ground`, a `Stepper`, view factors, a band, craters -- is in a
//! store of its kind under the index Python's handle has, and is dropped when the handle is (`drop`).
//!
//! Not here: the GPU's thermal classes (`kalast._rs.tpm.gpu`). Their results are read back with a wait on the
//! device (`kalast::gpu::Context::read_f32`), which a page cannot make.

use std::cell::RefCell;

use kalast::Float;
use kalast::ndarray::{Array1, Array2, ArrayView1, ArrayView2, ArrayViewMut2};
use kalast::tpm::core::{self, Ground, Newton, Thermal};
use kalast::tpm::properties::Properties;
use kalast::tpm::stepper::{Scheme, Stepper, Surface};
use kalast::tpm::{craters, emit, exchange, heating, nodes, observe, radiance, roughness};
use wasm_bindgen::prelude::*;

use crate::convert::*;

// --- what the engine keeps for a script ---------------------------------------

/// The objects of one kind, each under the index Python knows it by; an index freed is given again.
pub struct Store<T> {
    items: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T> Store<T> {
    const fn new() -> Self {
        Self { items: Vec::new(), free: Vec::new() }
    }

    fn add(&mut self, value: T) -> usize {
        match self.free.pop() {
            Some(i) => {
                self.items[i] = Some(value);
                i
            }
            None => {
                self.items.push(Some(value));
                self.items.len() - 1
            }
        }
    }

    fn drop(&mut self, i: usize) {
        if let Some(slot) = self.items.get_mut(i) {
            if slot.take().is_some() {
                self.free.push(i);
            }
        }
    }
}

/// A kind of object kept for Python.
pub trait Kept: Sized + 'static {
    const KIND: &'static str;
    fn store<R>(f: impl FnOnce(&mut Store<Self>) -> R) -> R;
}

macro_rules! kept {
    ($($ty:ty => $name:ident, $kind:literal;)*) => {$(
        thread_local! {
            static $name: RefCell<Store<$ty>> = const { RefCell::new(Store::new()) };
        }
        impl Kept for $ty {
            const KIND: &'static str = $kind;
            fn store<R>(f: impl FnOnce(&mut Store<Self>) -> R) -> R {
                $name.with(|s| f(&mut s.borrow_mut()))
            }
        }
    )*};
}

kept! {
    Ground => GROUNDS, "Ground";
    Stepper => STEPPERS, "Stepper";
    exchange::ViewFactors => FACTORS, "ViewFactors";
    radiance::Band => BANDS, "Band";
    nodes::Explicit => EXPLICITS, "Explicit";
    nodes::Implicit => IMPLICITS, "Implicit";
    heating::FacetMap => FACET_MAPS, "FacetMap";
    roughness::Crater => CRATERS, "Crater";
    craters::CraterColumns => CRATER_COLUMNS, "CraterColumns";
}

/// Keep `value` for Python: its index.
pub fn keep<T: Kept>(value: T) -> usize {
    T::store(|s| s.add(value))
}

fn kept<T: Kept>(value: T) -> JsValue {
    JsValue::from_f64(keep(value) as f64)
}

/// The object of index `id`, for one call. Not to be nested for one kind: the store is held meanwhile.
pub fn with<T: Kept, R>(id: usize, f: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
    T::store(|s| match s.items.get_mut(id).and_then(|v| v.as_mut()) {
        Some(v) => f(v),
        None => Err(format!("IndexError: no {} {id}", T::KIND)),
    })
}

/// Several objects of one kind at once, in the order asked.
fn with_all<T: Kept, R>(ids: &[usize], f: impl FnOnce(&[&T]) -> Result<R, String>) -> Result<R, String> {
    T::store(|s| {
        let all: Vec<&T> = ids
            .iter()
            .map(|&id| s.items.get(id).and_then(|v| v.as_ref()).ok_or_else(|| format!("IndexError: no {} {id}", T::KIND)))
            .collect::<Result<_, _>>()?;
        f(&all)
    })
}

fn forget(kind: &str, id: usize) {
    match kind {
        "Ground" => {
            Ground::store(|s| s.drop(id));
            HELD.with(|h| h.borrow_mut().retain(|e| e.ground != id));
        }
        "Stepper" => Stepper::store(|s| s.drop(id)),
        "ViewFactors" => exchange::ViewFactors::store(|s| s.drop(id)),
        "Band" => radiance::Band::store(|s| s.drop(id)),
        "Explicit" => nodes::Explicit::store(|s| s.drop(id)),
        "Implicit" => nodes::Implicit::store(|s| s.drop(id)),
        "FacetMap" => heating::FacetMap::store(|s| s.drop(id)),
        "Crater" => roughness::Crater::store(|s| s.drop(id)),
        "CraterColumns" => craters::CraterColumns::store(|s| s.drop(id)),
        _ => {}
    }
}

// --- an array's own place ---------------------------------------------------------

/// A copy of a script's temperatures, kept at one address in the engine's memory for as long as a ground steps
/// them.
///
/// A `Ground` carries, from one explicit step to the next, what a float cannot hold of each node's step, and keeps
/// it for each temperature array it steps by the address of the array's values (`core::Remainder`). On the desktop
/// that address is numpy's own. In the page numpy's memory reaches the engine as a copy made for the call, wherever
/// the allocator puts it -- the same place for every array of one size -- so that two arrays stepped in turn by one
/// ground shared their remainders (45 ulp off the desktop after 4,000 steps, measured), and an array of another
/// size lost them. So the steps that read the remainder go through a copy kept here by the script's array -- its
/// `token`, the address of its values in Python's memory, which is what the desktop takes for its identity -- and
/// by the ground.
struct Held {
    ground: usize,
    token: f64,
    data: Vec<f32>,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

/// The arrays one ground keeps a place for: as many as it keeps remainders for (`core::Remainder::SLOTS`).
const HELD_A_GROUND: usize = 4;

/// `f` on the temperatures `t` at the place kept for the script's array `token` under `ground`, and `t` as `f`
/// left them.
pub fn at_its_place<R>(ground: usize, token: f64, t: &mut [f32], f: impl FnOnce(&mut [f32]) -> R) -> R {
    // Taken out while the engine steps, so that nothing is held meanwhile; a `Vec` moved keeps its values where
    // they are.
    let mut data = HELD.with(|h| {
        let mut h = h.borrow_mut();
        match h.iter().position(|e| e.ground == ground && e.token == token && e.data.len() == t.len()) {
            Some(i) => h.remove(i).data,
            None => {
                // The one stepped longest ago makes room, as the ground drops the oldest of its remainders.
                let of_ground: Vec<usize> = h.iter().enumerate().filter(|(_, e)| e.ground == ground).map(|(i, _)| i).collect();
                if of_ground.len() >= HELD_A_GROUND {
                    h.remove(of_ground[0]);
                }
                vec![0.0; t.len()]
            }
        }
    });
    data.copy_from_slice(t);
    let r = f(&mut data);
    t.copy_from_slice(&data);
    HELD.with(|h| h.borrow_mut().push(Held { ground, token, data }));
    r
}

// --- values ---------------------------------------------------------------------

fn value_error(e: impl std::fmt::Display) -> String {
    format!("ValueError: {e}")
}

fn runtime_error(e: impl std::fmt::Display) -> String {
    format!("RuntimeError: {e}")
}

fn f32s(v: &JsValue, name: &str) -> Result<Vec<Float>, String> {
    // As they are where Python sent single precision: a large matrix is not widened on its way.
    if let Some(a) = v.dyn_ref::<js_sys::Float32Array>() {
        return Ok(a.to_vec());
    }
    Ok(float_vec(v, name)?.into_iter().map(|x| x as Float).collect())
}

fn some<T>(v: &JsValue, read: impl FnOnce(&JsValue) -> Result<T, String>) -> Result<Option<T>, String> {
    if absent(v) { Ok(None) } else { read(v).map(Some) }
}

/// `(n, 3)` numbers, given flat.
fn triples(v: &JsValue, name: &str) -> Result<Vec<[f64; 3]>, String> {
    let flat = float_vec(v, name)?;
    if flat.len() % 3 != 0 {
        return Err(format!("TypeError: {name} must be (n, 3) numbers: an array or a list of triples"));
    }
    Ok(flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
}

fn out_f32(values: &[Float]) -> JsValue {
    array_f32(values, &[values.len()], false)
}

fn out_f64(values: &[f64]) -> JsValue {
    array_f64(values, &[values.len()], false)
}

/// Whole numbers of either sign, which numpy is given as `int64`.
fn out_i64(values: &[i64], shape: &[usize]) -> JsValue {
    let wide: Vec<f64> = values.iter().map(|&i| i as f64).collect();
    let a = array_f64(&wide, shape, false);
    let _ = js_sys::Reflect::set(&a, &JsValue::from_str("y"), &JsValue::from_str("int64"));
    a
}

fn cast(a: JsValue, dtype: &str) -> JsValue {
    let _ = js_sys::Reflect::set(&a, &JsValue::from_str("y"), &JsValue::from_str(dtype));
    a
}

/// A body's `Properties` from their numbers: the seven of its fields, and after them, where the material has laws,
/// `radiative_conductivity`, how many coefficients `heat_capacity_polynomial` has (0 for none) and the five, and
/// `albedo_incidence`'s two.
pub fn props(v: &JsValue) -> Result<Properties, String> {
    let all = float_vec(v, "prop")?;
    if all.len() != 7 && all.len() != 16 {
        return Err(format!("ValueError: prop takes 7 numbers, or 16 with its laws, got {}", all.len()));
    }
    let p: Vec<Float> = all.iter().map(|&x| x as Float).collect();
    let mut prop = Properties::new(p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
    if p.len() == 16 {
        prop.laws.radiative = p[7];
        let n = all[8] as usize;
        prop.laws.heat_capacity = (n > 0).then(|| [p[9], p[10], p[11], p[12], p[13]]);
        prop.laws.albedo = [p[14], p[15]];
    }
    Ok(prop)
}

/// What a step is given as `prop`: a `Ground` by its index, or a body's `Properties` by their numbers.
pub fn with_thermal<R>(prop: &JsValue, f: impl FnOnce(Thermal<'_>) -> Result<R, String>) -> Result<R, String> {
    if let Some(id) = prop.as_f64() {
        return with::<Ground, R>(id as usize, |g| f(Thermal::from(&*g)));
    }
    let p = props(prop)?;
    f(Thermal::from(&p))
}

/// The temperatures `columns` made, `(layers, facets)` as numpy stores them, for a step to change in place.
pub fn columns(t: &mut [f32], layers: usize) -> Result<ArrayViewMut2<'_, f32>, String> {
    if layers == 0 || t.len() % layers != 0 {
        return Err(format!("ValueError: t has {} values, not {layers} layers of facets", t.len()));
    }
    let facets = t.len() / layers;
    ArrayViewMut2::from_shape((layers, facets), t).map_err(value_error)
}

fn fail(e: String) -> JsValue {
    js_sys::Error::new(&e).into()
}

// --- the steps on numpy's own memory ------------------------------------------------

/// `kalast.tpm.core.flux_bc(t, flux, prop, dz)`, `t` stepped in place: `prop` a `Ground`'s index or a body's
/// numbers.
#[wasm_bindgen]
pub fn py_tpm_flux_bc(t: &mut [f32], layers: usize, flux: &[f32], prop: JsValue, dz: f32) -> Result<(), JsValue> {
    let t = columns(t, layers).map_err(fail)?;
    with_thermal(&prop, |thermal| core::flux_bc(t, ArrayView1::from(flux), thermal, dz as Float).map_err(value_error)).map_err(fail)
}

/// `kalast.tpm.core.bottom_flux(t, q, prop, dz)`.
#[wasm_bindgen]
pub fn py_tpm_bottom_flux(t: &mut [f32], layers: usize, q: f32, prop: JsValue, dz: f32) -> Result<(), JsValue> {
    let t = columns(t, layers).map_err(fail)?;
    with_thermal(&prop, |thermal| core::bottom_flux(t, q as Float, thermal, dz as Float).map_err(value_error)).map_err(fail)
}

/// `Stepper.step` and `Stepper.step_surface`: `given` the flux each facet absorbs, or with `flux` false its
/// surface temperature. With a `Ground`, at the place kept for the script's array `token` (`at_its_place`): the
/// explicit scheme reads the ground's remainder.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments)]
pub fn py_tpm_stepper_step(
    t: &mut [f32],
    layers: usize,
    stepper: usize,
    given: &[f32],
    flux: bool,
    prop: JsValue,
    dt: f32,
    dz: f32,
    bottom: f32,
    token: f64,
) -> Result<(), JsValue> {
    let given = ArrayView1::from(given);
    let surface = if flux { Surface::Flux(given) } else { Surface::Temperature(given) };
    let step = |t: &mut [f32]| -> Result<(), String> {
        let t = columns(t, layers)?;
        with::<Stepper, ()>(stepper, |s| {
            with_thermal(&prop, |thermal| s.step(t, surface, thermal, dt as Float, dz as Float, bottom as Float).map_err(value_error))
        })
    };
    match prop.as_f64() {
        Some(ground) => at_its_place(ground as usize, token, t, step),
        None => step(t),
    }
    .map_err(fail)
}

// --- a ground --------------------------------------------------------------------

/// What `Ground` gained: its laws, read as the desktop's getters give them.
pub fn ground_get(g: &Ground, name: &str) -> Option<JsValue> {
    Some(match name {
        "radiative_conductivity" => JsValue::from_f64(g.laws.radiative as f64),
        "heat_capacity_polynomial" => g.laws.heat_capacity.map_or(JsValue::UNDEFINED, |a| floats_value(&a.map(|x| x as f64))),
        "albedo_incidence" => {
            if g.laws.albedo == [0.0, 0.0] {
                JsValue::UNDEFINED
            } else {
                floats_value(&g.laws.albedo.map(|x| x as f64))
            }
        }
        _ => return None,
    })
}

/// And set: `None` where the desktop takes one. Whether `name` was one of them.
pub fn ground_set(g: &mut Ground, name: &str, v: &JsValue) -> Result<bool, String> {
    set_law(&mut g.laws, name, v)
}

fn set_law(laws: &mut core::Laws, name: &str, v: &JsValue) -> Result<bool, String> {
    match name {
        "radiative_conductivity" => laws.set_radiative(number(v, name)? as Float).map_err(value_error)?,
        "heat_capacity_polynomial" => {
            let a = some(v, |v| f32s(v, name))?;
            laws.set_heat_capacity(a.as_deref()).map_err(value_error)?
        }
        "albedo_incidence" => {
            let ab = some(v, |v| floats::<2>(v, name))?;
            laws.set_albedo(ab.map(|ab| ab.map(|x| x as Float))).map_err(value_error)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn laws_value(laws: &core::Laws) -> JsValue {
    list([
        JsValue::from_f64(laws.radiative as f64),
        laws.heat_capacity.map_or(JsValue::UNDEFINED, |a| floats_value(&a.map(|x| x as f64))),
        if laws.albedo == [0.0, 0.0] { JsValue::UNDEFINED } else { floats_value(&laws.albedo.map(|x| x as f64)) },
    ])
}

fn props_seven(p: &Properties) -> JsValue {
    floats_value(&[
        p.albedo as f64,
        p.emissivity as f64,
        p.density as f64,
        p.heat_capacity as f64,
        p.thermal_inertia as f64,
        p.conductivity as f64,
        p.diffusivity as f64,
    ])
}

// --- the functions ---------------------------------------------------------------

/// Arguments that are each one value or one each: how many, or why not.
fn common(args: &[&[f64]]) -> Result<usize, String> {
    let n = args.iter().map(|a| a.len()).max().unwrap_or(0);
    if args.iter().any(|a| a.len() != 1 && a.len() != n) {
        return Err(format!("ValueError: arguments of {:?} values: one, or {n} each", args.iter().map(|a| a.len()).collect::<Vec<_>>()));
    }
    Ok(n)
}

fn one(v: &[f64], i: usize) -> f64 {
    if v.len() == 1 { v[0] } else { v[i] }
}

/// The surface of a step on node depths: given, or the radiative balance's three.
fn boundary(args: &js_sys::Array, first: u32) -> Result<(Vec<f64>, Vec<f64>, Vec<f64>, bool), String> {
    let surface = arg(args, first);
    if !absent(&surface) {
        return Ok((float_vec(&surface, "surface")?, Vec::new(), Vec::new(), true));
    }
    let need = |i: u32, name: &str| -> Result<Vec<f64>, String> {
        let v = arg(args, i);
        if absent(&v) { Err(format!("ValueError: {name} is needed for the radiative balance")) } else { float_vec(&v, name) }
    };
    Ok((need(first + 1, "flux")?, need(first + 2, "se")?, need(first + 3, "conductivity")?, false))
}

fn triangles_of(vertices: &JsValue, indices: &JsValue) -> Result<Vec<kalast::rays::Triangle>, String> {
    let v = triples(vertices, "vertices")?;
    let idx: Vec<usize> = float_vec(indices, "indices")?
        .into_iter()
        .map(|x| if x.fract() == 0.0 && x >= 0.0 { Ok(x as usize) } else { Err("TypeError: indices must be whole numbers, three a facet".to_string()) })
        .collect::<Result<_, _>>()?;
    if idx.len() % 3 != 0 {
        return Err("ValueError: indices must be three a facet".to_string());
    }
    idx.chunks_exact(3)
        .map(|c| {
            let at = |i: usize| v.get(i).copied().ok_or_else(|| format!("IndexError: vertex {i} of {}", v.len()));
            Ok([at(c[0])?, at(c[1])?, at(c[2])?])
        })
        .collect()
}

/// `(n, 3, 3)` corners, given flat, as the exchange's triangles.
fn corners(v: &JsValue) -> Result<Vec<kalast::tpm::view_factor::Triangle>, String> {
    let flat = f32s(v, "triangles")?;
    if flat.len() % 9 != 0 {
        return Err(format!("ValueError: triangles are an (n, 3, 3) array of vertices, got {} values", flat.len()));
    }
    let corner = |c: &[Float], k: usize| kalast::Vec3::new(c[3 * k], c[3 * k + 1], c[3 * k + 2]);
    Ok(flat.chunks_exact(9).map(|c| [corner(c, 0), corner(c, 1), corner(c, 2)]).collect())
}

/// Whole numbers, zero or more, as `ViewFactors.from_csr` takes its indices.
fn whole(v: &JsValue, name: &str) -> Result<Vec<usize>, String> {
    float_vec(v, name)?
        .into_iter()
        .map(|x| if x.fract() == 0.0 && x >= 0.0 { Ok(x as usize) } else { Err(format!("TypeError: {name} must be whole numbers, zero or more")) })
        .collect()
}

/// What `scattered` and `thermal` a crater's call was given: one of them alone leaves the other zero.
#[allow(clippy::type_complexity)]
fn incoming(scattered: &JsValue, thermal: &JsValue) -> Result<(Option<Array1<Float>>, Option<Array1<Float>>), String> {
    let s = some(scattered, |v| f32s(v, "scattered"))?.map(Array1::from);
    let t = some(thermal, |v| f32s(v, "thermal"))?.map(Array1::from);
    Ok(match (s, t) {
        (Some(s), None) => {
            let zeros = Array1::zeros(s.len());
            (Some(s), Some(zeros))
        }
        (None, Some(t)) => (Some(Array1::zeros(t.len())), Some(t)),
        both => both,
    })
}

/// The module-level functions and the kept objects' methods, by name: `None` for a name that is not one of them.
pub fn function(name: &str, args: &js_sys::Array) -> Result<Option<JsValue>, String> {
    let a = |i: u32| arg(args, i);
    let num = |i: u32, n: &str| number(&arg(args, i), n);
    let int = |i: u32, n: &str| -> Result<usize, String> { Ok(unsigned(&arg(args, i), n)? as usize) };
    let f64s = |i: u32, n: &str| float_vec(&arg(args, i), n);
    let flt = |i: u32, n: &str| -> Result<Float, String> { Ok(number(&arg(args, i), n)? as Float) };
    let dir = |i: u32, n: &str| floats::<3>(&arg(args, i), n).map_err(|_| format!("TypeError: {n} must be three numbers, a direction"));

    Ok(Some(match name {
        // Python dropped its handle on an object kept here.
        "drop" => {
            forget(&string(&a(0), "kind")?, int(1, "id")?);
            JsValue::UNDEFINED
        }

        // --- `kalast.tpm.properties.Properties`: its laws, as the engine takes them, and what it computes.
        "props_laws" => {
            let mut laws = core::Laws::NONE;
            set_law(&mut laws, "radiative_conductivity", &a(0))?;
            set_law(&mut laws, "heat_capacity_polynomial", &a(1))?;
            set_law(&mut laws, "albedo_incidence", &a(2))?;
            laws_value(&laws)
        }
        "props_stability_maxdt" => {
            let p = props(&a(0))?;
            let between = some(&a(3), |v| floats::<2>(v, "temperatures"))?.map(|t| (t[0] as Float, t[1] as Float));
            JsValue::from_f64(p.stability_maxdt(flt(1, "dz")?, flt(2, "s")?, between).map_err(value_error)? as f64)
        }
        "props_compute" => {
            let mut p = props(&a(1))?;
            match string(&a(0), "what")?.as_str() {
                "thermal_inertia" => p.compute_thermal_inertia(),
                "conductivity" => p.compute_conductivity(),
                "diffusivity" => p.compute_diffusivity(),
                _ => p.compute_conductivity_diffusivity(),
            }
            props_seven(&p)
        }
        "props_repr" => JsValue::from_str(&format!("{:?}", props(&a(0))?)),
        "props_round" => props_seven(&props(&a(0))?),

        // --- `kalast.tpm.core`
        "insolation" => {
            let cosi = Array1::from(f32s(&a(1), "cosi")?);
            let lit = some(&a(3), |v| f32s(v, "lit"))?.map(Array1::from);
            let dau = flt(0, "dau")?;
            let flux = with_thermal(&a(2), |thermal| core::insolation(dau, cosi.view(), lit.as_ref().map(|l| l.view()), thermal).map_err(value_error))?;
            out_f32(&flux.to_vec())
        }
        "albedo_at" => {
            let cosi = Array1::from(f32s(&a(0), "cosi")?);
            let albedo = with_thermal(&a(1), |thermal| core::albedo_at(cosi.view(), thermal).map_err(value_error))?;
            out_f32(&albedo.to_vec())
        }
        "ground_graded_depths" => out_f32(&Ground::graded_depths(flt(0, "dz")?, flt(1, "depth")?, flt(2, "ratio")?).map_err(value_error)?),
        "ground_graded_with" => {
            let p = props(&a(0))?;
            let (k, rho) = (some(&a(5), |v| f32s(v, "conductivity"))?, some(&a(6), |v| f32s(v, "density"))?);
            let (g, _) = Ground::graded_with(&p, int(1, "facets")?, flt(2, "dz")?, flt(3, "depth")?, flt(4, "ratio")?, k.as_deref(), rho.as_deref())
                .map_err(value_error)?;
            object("Ground", keep(g))
        }
        // A ground's array set whole, at the shape it is to be kept at: one value, one a facet, one a layer, or
        // one a layer and a facet, as the desktop keeps what it is assigned.
        "ground_set_array" => {
            let (name, rows, columns) = (string(&a(1), "name")?, int(3, "rows")?, int(4, "columns")?);
            let values = f32s(&a(2), &name)?;
            with::<Ground, JsValue>(int(0, "ground")?, |g| {
                let (layers, facets) = g.dim();
                match name.as_str() {
                    "albedo" | "emissivity" => {
                        if values.len() != 1 && values.len() != facets {
                            return Err(format!("ValueError: {name} is one value a facet, {facets} of them, or one for all: not [{}]", values.len()));
                        }
                        let v = Array1::from(values);
                        if name == "albedo" { g.albedo = v } else { g.emissivity = v }
                    }
                    "conductivity" | "density" | "heat_capacity" => {
                        if !((rows == layers || rows == 1) && (columns == facets || columns == 1)) {
                            return Err(format!("ValueError: {name} of shape [{rows}, {columns}] does not broadcast to ({layers}, {facets}), layers by facets"));
                        }
                        let v = Array2::from_shape_vec((rows, columns), values).map_err(value_error)?;
                        match name.as_str() {
                            "conductivity" => g.conductivity = v,
                            "density" => g.density = v,
                            _ => g.heat_capacity = v,
                        }
                    }
                    other => return Err(format!("AttributeError: 'Ground' object has no attribute {other:?} in the browser")),
                }
                Ok(JsValue::UNDEFINED)
            })?
        }
        "ground_stability_maxdt" => {
            let (dz, s) = (flt(1, "dz")?, flt(2, "s")?);
            let between = some(&a(3), |v| floats::<2>(v, "temperatures"))?;
            with::<Ground, JsValue>(int(0, "ground")?, |g| {
                let dt = match between {
                    Some(t) => g.stability_maxdt_between(dz, s, t[0] as Float, t[1] as Float),
                    None => g.stability_maxdt(dz, s),
                };
                Ok(JsValue::from_f64(dt.map_err(value_error)? as f64))
            })?
        }
        "Stepper.new" => {
            let scheme = Scheme::named(&string(&a(0), "scheme")?, int(1, "stages")?).map_err(value_error)?;
            let default = Newton::default();
            let newton = Newton {
                threshold: some(&a(2), |v| number(v, "newton_threshold"))?.map_or(default.threshold, |x| x as Float),
                iterations: some(&a(3), |v| unsigned(v, "newton_iterations"))?.map_or(default.iterations, |n| n as usize),
            };
            if !(newton.threshold > 0.0 && newton.threshold.is_finite() && newton.iterations >= 1) {
                return Err(format!(
                    "ValueError: Newton's method to {} K in {} iterations: a positive threshold, one iteration or more",
                    newton.threshold, newton.iterations
                ));
            }
            let mut stepper = Stepper::new(scheme);
            stepper.newton = newton;
            kept(stepper)
        }
        "Stepper.get" => {
            let what = string(&a(1), "name")?;
            with::<Stepper, JsValue>(int(0, "stepper")?, |s| {
                Ok(match what.as_str() {
                    "scheme" => JsValue::from_str(s.scheme.name()),
                    "stages" => JsValue::from_f64(match s.scheme {
                        Scheme::Rkc { stages } => stages as f64,
                        _ => 1.0,
                    }),
                    "newton_threshold" => JsValue::from_f64(s.newton.threshold as f64),
                    "newton_iterations" => JsValue::from_f64(s.newton.iterations as f64),
                    "__repr__" => JsValue::from_str(&match s.scheme {
                        Scheme::Rkc { stages } => format!("Stepper('rkc', stages={stages})"),
                        other => format!("Stepper('{}')", other.name()),
                    }),
                    other => return Err(format!("AttributeError: 'Stepper' object has no attribute {other:?}")),
                })
            })?
        }
        "Stepper.reset" => with::<Stepper, JsValue>(int(0, "stepper")?, |s| {
            s.reset();
            Ok(JsValue::UNDEFINED)
        })?,
        "Stepper.rkc_stability" => JsValue::from_f64(Scheme::rkc_stability(int(0, "stages")?).map_err(value_error)? as f64),
        "Stepper.rkc_stages" => JsValue::from_f64(Scheme::rkc_stages(flt(0, "speedup")?).map_err(value_error)? as f64),

        // --- `kalast.tpm.column.Column`: the engine's own words for it.
        "column_repr" => {
            let column = kalast::tpm::column::Column {
                z: Array1::from(f32s(&a(0), "z")?),
                t: Array1::from(f32s(&a(1), "t")?),
                d: Array1::from(f32s(&a(2), "d")?),
            };
            JsValue::from_str(&format!("{column:?}"))
        }

        // --- `kalast.tpm.emit`
        "emit.planck" => JsValue::from_f64(emit::planck(flt(0, "t")?, flt(1, "w")?) as f64),
        "emit.planck_photon_count" => JsValue::from_f64(emit::planck_photon_count(flt(0, "t")?, flt(1, "w")?) as f64),
        "emit.spectral_radiance" => JsValue::from_f64(emit::spectral_radiance(flt(0, "f")?, flt(1, "e")?, flt(2, "cose")?, flt(3, "r")?) as f64),
        "emit.steradian" => JsValue::from_f64(emit::steradian(flt(0, "a")?, flt(1, "d")?) as f64),
        "emit.irradiance" => JsValue::from_f64(emit::irradiance(flt(0, "f")?, flt(1, "sr")?) as f64),
        "emit.reflectance" => {
            JsValue::from_f64(emit::reflectance(flt(0, "w")?, flt(1, "a")?, flt(2, "area")?, flt(3, "cose")?, flt(4, "d")?, flt(5, "r")?) as f64)
        }
        "emit.radiance" => {
            let (r, w) = (Array1::from(f32s(&a(1), "r")?), Array1::from(f32s(&a(2), "w")?));
            JsValue::from_f64(emit::radiance(flt(0, "f")?, r.view(), w.view()) as f64)
        }
        "emit.planck_array" => {
            let (t, w) = (f32s(&a(0), "t")?, f32s(&a(1), "w")?);
            if t.len() != w.len() {
                return Err(format!(
                    "ValueError: planck_array: {} temperatures against {} wavelengths;                  broadcast them to a common shape first",
                    t.len(),
                    w.len()
                ));
            }
            out_f32(&t.iter().zip(&w).map(|(&t, &w)| emit::planck(t, w)).collect::<Vec<Float>>())
        }

        // --- `kalast._rs.tpm.nodes`: the older solvers on node depths, in double precision.
        "nodes.column" => out_f64(&nodes::column(num(0, "d")?, num(1, "m")?, num(2, "n")?, num(3, "b")?).map_err(value_error)?),
        "nodes.coefficients" => {
            let (lo, hi) = nodes::coefficients(&f64s(0, "z")?, num(1, "dt")?).map_err(value_error)?;
            list([out_f64(&lo), out_f64(&hi)])
        }
        "nodes.uniform_coefficients" => out_f64(&nodes::uniform_coefficients(&f64s(0, "z")?, num(1, "dt")?).map_err(value_error)?),
        "nodes.max_dt" => JsValue::from_f64(nodes::max_dt(&f64s(0, "z")?, num(1, "diffusivity")?, num(2, "s")?).map_err(value_error)?),
        // The temperatures `(facets, nodes)` flat; their first column back, which is what the balance changes.
        "nodes.surface_newton" => {
            let (mut t, nodes) = (f64s(0, "temperature")?, int(1, "nodes")?);
            let (flux, se, k) = (f64s(2, "flux")?, f64s(3, "se")?, f64s(4, "conductivity")?);
            nodes::surface_newton(&mut t, nodes, &flux, &se, &k, num(5, "twodz")?, int(6, "max_iter")?, num(7, "threshold")?).map_err(value_error)?;
            out_f64(&t.chunks_exact(nodes.max(1)).map(|c| c[0]).collect::<Vec<f64>>())
        }
        "nodes.conduction_step" => {
            let (mut t, nodes) = (f64s(0, "temperature")?, int(1, "nodes")?);
            let (d, lo) = (f64s(2, "diffusivity")?, f64s(3, "lo")?);
            let hi = some(&a(4), |v| float_vec(v, "hi"))?;
            nodes::conduction_step(&mut t, nodes, &d, &lo, hi.as_deref()).map_err(value_error)?;
            out_f64(&t)
        }
        "nodes.rkc_coefficients" => {
            let (first, mu, nu, tilde) = nodes::rkc_coefficients(int(0, "s")?, num(1, "damping")?).map_err(value_error)?;
            list([JsValue::from_f64(first), out_f64(&mu), out_f64(&nu), out_f64(&tilde)])
        }
        "nodes.rkc_stability_boundary" => {
            JsValue::from_f64(nodes::rkc_stability_boundary(int(0, "s")?, num(1, "damping")?, num(2, "tol")?).map_err(runtime_error)?)
        }
        "nodes.rkc_stages_for" => {
            let stages = nodes::rkc_stages_for(num(0, "speedup")?, num(1, "damping")?).map_err(|e| {
                let text = e.to_string();
                if text.starts_with("no stability boundary") { runtime_error(text) } else { value_error(text) }
            })?;
            JsValue::from_f64(stages as f64)
        }
        "nodes.transition_layers" => {
            let (p1, p2, h, z) = (f64s(0, "p1")?, f64s(1, "p2")?, f64s(2, "h")?, f64s(3, "z")?);
            let n = common(&[&p1, &p2, &h, &z])?;
            out_f64(&(0..n).map(|i| nodes::transition_layers(one(&p1, i), one(&p2, i), one(&h, i), one(&z, i))).collect::<Vec<_>>())
        }
        "nodes.conductivity_law" => {
            let (k, t, r) = (f64s(0, "k")?, f64s(1, "t")?, f64s(2, "r")?);
            let n = common(&[&k, &t, &r])?;
            out_f64(&(0..n).map(|i| nodes::conductivity_law(one(&k, i), one(&t, i), one(&r, i))).collect::<Vec<_>>())
        }
        "nodes.polynomial" => {
            let (c, t) = (f64s(0, "c")?, f64s(1, "t")?);
            out_f64(&t.iter().map(|&t| nodes::polynomial(&c, t)).collect::<Vec<_>>())
        }
        "nodes.heat1d_step" => out_f64(
            &nodes::heat1d_step(&f64s(0, "t")?, &f64s(1, "rho")?, &f64s(2, "cap")?, &f64s(3, "a")?, &f64s(4, "b")?, num(5, "dt")?).map_err(value_error)?,
        ),
        "nodes.newton_law_fn" => {
            let v: Vec<Vec<f64>> = (0..8).map(|i| f64s(i, "argument")).collect::<Result<_, _>>()?;
            let n = common(&v.iter().map(|x| x.as_slice()).collect::<Vec<_>>())?;
            let x = |j: usize, i: usize| one(&v[j], i);
            out_f64(&(0..n).map(|i| nodes::newton_law_fn(x(0, i), x(1, i), x(2, i), x(3, i), x(4, i), x(5, i), x(6, i), x(7, i))).collect::<Vec<_>>())
        }
        "nodes.newton_law_dfn" => {
            let v: Vec<Vec<f64>> = (0..7).map(|i| f64s(i, "argument")).collect::<Result<_, _>>()?;
            let n = common(&v.iter().map(|x| x.as_slice()).collect::<Vec<_>>())?;
            let x = |j: usize, i: usize| one(&v[j], i);
            out_f64(&(0..n).map(|i| nodes::newton_law_dfn(x(0, i), x(1, i), x(2, i), x(3, i), x(4, i), x(5, i), x(6, i))).collect::<Vec<_>>())
        }
        "Explicit.new" => {
            let stages = some(&a(4), |v| unsigned(v, "stages"))?.map(|n| n as usize);
            let made = nodes::Explicit::new(&f64s(0, "z")?, &f64s(1, "diffusivity")?, num(2, "dt")?, boolean(&a(3), "rkc")?, stages, num(5, "damping")?)
                .map_err(value_error)?;
            kept(made)
        }
        "Explicit.get" => {
            let what = string(&a(1), "name")?;
            with::<nodes::Explicit, JsValue>(int(0, "solver")?, |s| {
                Ok(match what.as_str() {
                    "spectral_radius" => JsValue::from_f64(s.spectral_radius),
                    "max_dt_forward_euler" => JsValue::from_f64(s.max_dt_forward_euler),
                    "stages" => JsValue::from_f64(s.stages as f64),
                    "beta" => JsValue::from_f64(s.beta),
                    "speedup" => JsValue::from_f64(s.speedup),
                    "a" => out_f64(s.stencil().0),
                    "c" => out_f64(s.stencil().1),
                    other => return Err(format!("AttributeError: 'Explicit' object has no attribute {other:?}")),
                })
            })?
        }
        // The temperatures flat; `(facets, nodes)` or `(nodes,)` is Python's to give back.
        "Explicit.step" => {
            let t = f64s(1, "temperature")?;
            let (x, y, z, given) = boundary(args, 2)?;
            let threshold = num(6, "threshold")?;
            let b = if given { nodes::Boundary::Given(&x) } else { nodes::Boundary::Radiative { flux: &x, se: &y, conductivity: &z, threshold, iterations: 100 } };
            with::<nodes::Explicit, JsValue>(int(0, "solver")?, |s| Ok(out_f64(&s.step(&t, b).map_err(value_error)?)))?
        }
        "Implicit.new" => {
            let scheme = string(&a(3), "scheme")?;
            let s = match scheme.as_str() {
                "backward-euler" => nodes::ImplicitScheme::BackwardEuler,
                "crank-nicolson" => nodes::ImplicitScheme::CrankNicolson,
                "bdf2" => nodes::ImplicitScheme::Bdf2,
                _ => return Err(format!("ValueError: scheme must be one of ('backward-euler', 'crank-nicolson', 'bdf2'), got {scheme:?}")),
            };
            kept(nodes::Implicit::new(&f64s(0, "z")?, &f64s(1, "diffusivity")?, num(2, "dt")?, s).map_err(value_error)?)
        }
        "Implicit.get" => {
            let what = string(&a(1), "name")?;
            with::<nodes::Implicit, JsValue>(int(0, "solver")?, |s| {
                Ok(match what.as_str() {
                    "theta" => JsValue::from_f64(s.theta),
                    "v" => out_f64(s.response()),
                    "a" => out_f64(s.stencil().0),
                    "c" => out_f64(s.stencil().1),
                    "history" => s.history().map_or(JsValue::UNDEFINED, out_f64),
                    other => return Err(format!("AttributeError: 'Implicit' object has no attribute {other:?}")),
                })
            })?
        }
        "Implicit.step" => {
            let t = f64s(1, "temperature")?;
            let (x, y, z, given) = boundary(args, 2)?;
            let (threshold, iterations) = (num(6, "threshold")?, int(7, "max_iter")?);
            let b = if given { nodes::Boundary::Given(&x) } else { nodes::Boundary::Radiative { flux: &x, se: &y, conductivity: &z, threshold, iterations } };
            with::<nodes::Implicit, JsValue>(int(0, "solver")?, |s| Ok(out_f64(&s.step(&t, b).map_err(value_error)?)))?
        }
        "Implicit.reset" => with::<nodes::Implicit, JsValue>(int(0, "solver")?, |s| {
            s.reset();
            Ok(JsValue::UNDEFINED)
        })?,
        "Implicit.set_history" => {
            let t = some(&a(1), |v| float_vec(v, "t"))?;
            with::<nodes::Implicit, JsValue>(int(0, "solver")?, |s| {
                s.set_history(t);
                Ok(JsValue::UNDEFINED)
            })?
        }

        // --- `kalast._rs.tpm.exchange`
        "ViewFactors.from_csr" => {
            let value = f32s(&a(0), "data")?;
            let column: Vec<u32> = whole(&a(1), "indices")?.into_iter().map(|c| c.min(u32::MAX as usize) as u32).collect();
            kept(exchange::ViewFactors::from_csr(int(3, "columns")?, whole(&a(2), "indptr")?, column, value).map_err(value_error)?)
        }
        "ViewFactors.from_dense" => {
            let (rows, columns) = (int(1, "rows")?, int(2, "columns")?);
            let flat = f32s(&a(0), "matrix")?;
            let m = ArrayView2::from_shape((rows, columns), &flat).map_err(value_error)?;
            kept(exchange::ViewFactors::from_dense(m, flt(3, "threshold")?).map_err(value_error)?)
        }
        "ViewFactors.hstack" | "ViewFactors.vstack" => {
            let ids = whole(&a(0), "parts")?;
            let made = with_all::<exchange::ViewFactors, _>(&ids, |parts| {
                if name == "ViewFactors.hstack" { exchange::ViewFactors::hstack(parts) } else { exchange::ViewFactors::vstack(parts) }.map_err(value_error)
            })?;
            kept(made)
        }
        "ViewFactors.block" => {
            let (first, count) = (int(1, "first")?, int(2, "count")?);
            let made = with::<exchange::ViewFactors, _>(int(0, "factors")?, |f| f.block(first, count).map_err(value_error))?;
            kept(made)
        }
        "ViewFactors.exact" => kept(exchange::ViewFactors::exact(&corners(&a(0))?)),
        "ViewFactors.visible" => kept(
            exchange::ViewFactors::visible(&corners(&a(0))?, int(1, "points")?, flt(2, "threshold")?, boolean(&a(3), "probe")?).map_err(value_error)?,
        ),
        "ViewFactors.get" => {
            let what = string(&a(1), "name")?;
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| {
                Ok(match what.as_str() {
                    "shape" => floats_value(&[f.rows() as f64, f.columns() as f64]),
                    "nnz" => JsValue::from_f64(f.nonzeros() as f64),
                    "__repr__" => JsValue::from_str(&format!("ViewFactors({} x {}, {} kept)", f.rows(), f.columns(), f.nonzeros())),
                    other => return Err(format!("AttributeError: 'ViewFactors' object has no attribute {other:?}")),
                })
            })?
        }
        "ViewFactors.csr" => with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| {
            let (start, column, value) = f.csr();
            let start: Vec<f64> = start.iter().map(|&s| s as f64).collect();
            Ok(list([out_f32(value), array_u32(column, &[column.len()]), cast(out_f64(&start), "uint64")]))
        })?,
        "ViewFactors.row_sums" => with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| Ok(out_f32(&f.row_sums())))?,
        "ViewFactors.dot" => {
            let x = f32s(&a(1), "x")?;
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| Ok(out_f32(&f.dot(&x).map_err(value_error)?)))?
        }
        "exchange.absorbed" => {
            let spread = |v: &JsValue, n: usize, name: &str| -> Result<Vec<Float>, String> {
                match v.as_f64() {
                    Some(x) => Ok(vec![x as Float; n]),
                    None => f32s(v, name),
                }
            };
            let incident = some(&a(3), |v| f32s(v, "incident"))?;
            let temperature = some(&a(4), |v| f32s(v, "temperature"))?;
            let bounces = exchange::Bounces { most: int(5, "bounces")?, tolerance: flt(6, "tolerance")? };
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| {
                let n = f.rows();
                let (albedo, emissivity) = (spread(&a(1), n, "albedo")?, spread(&a(2), n, "emissivity")?);
                let direct = some(&a(7), |v| spread(v, n, "incident_albedo"))?;
                let got = exchange::absorbed_with(f, &albedo, &emissivity, incident.as_deref(), direct.as_deref(), temperature.as_deref(), bounces).map_err(value_error)?;
                Ok(list([out_f32(&got.scattered), out_f32(&got.thermal)]))
            })?
        }

        // --- `kalast._rs.tpm.heating`, in double precision on the same rows.
        "heating.dot" => {
            let x = f64s(1, "x")?;
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| Ok(out_f64(&heating::dot(f, &x).map_err(value_error)?)))?
        }
        "heating.radiosity" => {
            let (source, reflectivity) = (f64s(1, "source")?, f64s(2, "reflectivity")?);
            let bounces = number(&a(3), "bounces")?.max(1.0) as usize;
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| Ok(out_f64(&heating::radiosity(f, &source, &reflectivity, bounces).map_err(value_error)?)))?
        }
        "heating.absorbed_rows" => {
            let emitted = some(&a(1), |v| float_vec(v, "emitted"))?;
            let reflected = some(&a(2), |v| float_vec(v, "reflected"))?;
            let (emissivity, albedo) = (f64s(3, "emissivity")?, f64s(4, "albedo")?);
            let bounces = number(&a(5), "bounces")?.max(0.0) as usize;
            let own = some(&a(6), |v| floats::<2>(v, "own"))?.map(|o| (o[0] as usize, o[1] as usize));
            with::<exchange::ViewFactors, JsValue>(int(0, "factors")?, |f| {
                Ok(out_f64(&heating::absorbed(f, emitted.as_deref(), reflected.as_deref(), &emissivity, &albedo, bounces, own).map_err(value_error)?))
            })?
        }
        "heating.emitted" => out_f64(&heating::emitted(&f64s(0, "temperature")?, &f64s(1, "emissivity")?).map_err(value_error)?),
        "heating.delta_t_estimate" => {
            out_f64(&heating::delta_t_estimate(&f64s(0, "flux")?, &f64s(1, "temperature")?, &f64s(2, "emissivity")?).map_err(value_error)?)
        }
        "heating.synodic_period" => JsValue::from_f64(heating::synodic_period(num(0, "a")?, num(1, "b")?).map_err(value_error)?),
        "FacetMap.new" => kept(heating::FacetMap::new(&triples(&a(0), "positions")?, &triples(&a(1), "proxy positions")?).map_err(value_error)?),
        "FacetMap.get" => {
            let what = string(&a(1), "name")?;
            with::<heating::FacetMap, JsValue>(int(0, "map")?, |m| {
                Ok(match what.as_str() {
                    "index" => out_i64(&m.index, &[m.index.len()]),
                    "n_proxy" => JsValue::from_f64(m.proxies as f64),
                    other => return Err(format!("AttributeError: 'FacetMap' object has no attribute {other:?}")),
                })
            })?
        }
        "FacetMap.aggregate" => {
            let (values, areas) = (f64s(1, "values")?, f64s(2, "areas")?);
            with::<heating::FacetMap, JsValue>(int(0, "map")?, |m| Ok(out_f64(&m.aggregate(&values, &areas).map_err(value_error)?)))?
        }
        "FacetMap.counts" => with::<heating::FacetMap, JsValue>(int(0, "map")?, |m| {
            let c = m.counts();
            Ok(out_i64(&c, &[c.len()]))
        })?,

        // --- `kalast._rs.tpm.radiance`
        "Band.new" => kept(
            radiance::Band::new(&f64s(0, "wavelength")?, &f64s(1, "response")?, num(2, "emissivity")?, num(3, "t_min")?, num(4, "t_max")?, int(5, "n_table")?)
                .map_err(value_error)?,
        ),
        "Band.radiance" | "Band.exact" | "Band.brightness_temperature" => {
            let x = f64s(1, "values")?;
            with::<radiance::Band, JsValue>(int(0, "band")?, |b| {
                Ok(out_f64(
                    &x.iter()
                        .map(|&x| match name {
                            "Band.radiance" => b.radiance(x),
                            "Band.exact" => b.exact(x),
                            _ => b.brightness_temperature(x),
                        })
                        .collect::<Vec<f64>>(),
                ))
            })?
        }
        "Band.solar_irradiance" => {
            let (dau, temperature) = (num(1, "dau")?, num(2, "temperature")?);
            with::<radiance::Band, JsValue>(int(0, "band")?, |b| Ok(JsValue::from_f64(b.solar_irradiance(dau, temperature).map_err(value_error)?)))?
        }
        "Band.get" => {
            let what = string(&a(1), "name")?;
            with::<radiance::Band, JsValue>(int(0, "band")?, |b| {
                Ok(match what.as_str() {
                    "table" => out_f64(b.table()),
                    "range" => floats_value(&[b.range().0, b.range().1]),
                    "norm" => JsValue::from_f64(b.norm()),
                    "effective_wavelength" => JsValue::from_f64(b.effective_wavelength()),
                    "emissivity" => JsValue::from_f64(b.emissivity),
                    other => return Err(format!("AttributeError: 'Band' object has no attribute {other:?}")),
                })
            })?
        }
        "radiance.thermal_image" => {
            let tris = triangles_of(&a(0), &a(1))?;
            let r = f64s(2, "radiance")?;
            let (width, height) = (int(6, "width")?, int(7, "height")?);
            let projection = match (some(&a(8), |v| number(v, "fovy"))?, some(&a(9), |v| number(v, "half_height"))?) {
                (Some(fovy), None) => observe::Projection::Perspective { fovy },
                (None, Some(half_height)) => observe::Projection::Orthographic { half_height },
                _ => return Err("ValueError: one of fovy (perspective) or half_height (orthographic)".to_string()),
            };
            let camera = observe::Camera { pos: floats::<3>(&a(3), "pos")?, dir: floats::<3>(&a(4), "dir")?, up: floats::<3>(&a(5), "up")?, projection, width, height };
            let (values, facets, flux) = observe::image(&tris, &r, &camera, num(10, "distance")?).map_err(value_error)?;
            list([array_f64(&values, &[height, width], false), out_i64(&facets, &[height, width]), JsValue::from_f64(flux)])
        }
        "radiance.disc_flux" => {
            let tris = triangles_of(&a(0), &a(1))?;
            JsValue::from_f64(observe::disc_flux(&tris, &f64s(2, "seen")?, floats::<3>(&a(3), "observer")?, boolean(&a(4), "lambert")?).map_err(value_error)?)
        }
        "radiance.observed" => {
            let normals = triples(&a(0), "normals")?;
            let thermal = f64s(1, "thermal")?;
            let (sun, det) = (floats::<3>(&a(2), "sun")?, floats::<3>(&a(3), "det")?);
            let crater = some(&a(4), |v| unsigned(v, "crater"))?.map(|id| with::<roughness::Crater, _>(id as usize, |c| Ok(*c))).transpose()?;
            let irradiance = num(5, "irradiance")?;
            let reflectance = some(&a(6), |v| float_vec(v, "reflectance"))?.unwrap_or_default();
            let lit = some(&a(7), |v| float_vec(v, "lit"))?;
            let rough = crater.as_ref().map(|crater| observe::Rough {
                crater,
                max_emission: num(8, "max_emission_deg").map(f64::to_radians).unwrap_or(observe::Rough::MAX_EMISSION),
                max_incidence: num(9, "max_incidence_deg").map(f64::to_radians).unwrap_or(observe::Rough::MAX_INCIDENCE),
                lit: lit.as_deref(),
            });
            let sunlight = if irradiance != 0.0 {
                if reflectance.is_empty() {
                    return Err("ValueError: irradiance needs the surface's reflectance in the band: 1 - emissivity for a grey surface".to_string());
                }
                Some(observe::Sunlight { irradiance, reflectance: &reflectance, lit: lit.as_deref() })
            } else {
                None
            };
            out_f64(&observe::observed(&normals, &thermal, sun, det, rough, sunlight).map_err(value_error)?)
        }

        // --- `kalast._rs.tpm.roughness`
        "Crater.new" => kept(roughness::Crater {
            gamma: num(0, "gamma_deg")?.to_radians(),
            density: num(1, "density")?,
            emissivity: num(2, "emissivity")?,
            albedo: num(3, "albedo")?,
            rh: num(4, "rh")?,
            wavelength: num(5, "wavelength")?,
            ntheta: int(6, "ntheta")?,
            nphi: int(7, "nphi")?,
            solar_constant: num(8, "solar_constant")?,
        }),
        "Crater.correction" => {
            let (sun, det, psi) = (num(1, "sun")?, num(2, "det")?, num(3, "psi")?);
            with::<roughness::Crater, JsValue>(int(0, "crater")?, |c| {
                let (r, flat, rough) = c.correction(sun, det, psi);
                Ok(floats_value(&[r, flat, rough]))
            })?
        }
        "Crater.correction_many" => {
            let (s, d, p) = (f64s(1, "sun")?, f64s(2, "det")?, f64s(3, "psi")?);
            if s.len() != d.len() || s.len() != p.len() {
                return Err("ValueError: sun, det and psi must be the same length".to_string());
            }
            with::<roughness::Crater, JsValue>(int(0, "crater")?, |c| Ok(out_f64(&(0..s.len()).map(|i| c.correction(s[i], d[i], p[i]).0).collect::<Vec<f64>>())))?
        }
        "Crater.corrections" => {
            let normals = triples(&a(1), "normals")?;
            let (sun, det) = (floats::<3>(&a(2), "sun")?, floats::<3>(&a(3), "det")?);
            with::<roughness::Crater, JsValue>(int(0, "crater")?, |c| Ok(out_f64(&c.corrections(&normals, sun, det))))?
        }
        "Crater.angles" => {
            let (i, e, psi) = roughness::Crater::angles(floats::<3>(&a(0), "normal")?, floats::<3>(&a(1), "sun")?, floats::<3>(&a(2), "det")?);
            floats_value(&[i, e, psi])
        }
        "Crater.table" => {
            let (s, d, p) = (f64s(1, "sun_deg")?, f64s(2, "det_deg")?, f64s(3, "psi_deg")?);
            with::<roughness::Crater, JsValue>(int(0, "crater")?, |c| {
                let mut out = Vec::with_capacity(s.len() * d.len() * p.len());
                for &si in &s {
                    for &di in &d {
                        for &pi in &p {
                            out.push(c.correction(si.to_radians(), di.to_radians(), pi.to_radians()).0);
                        }
                    }
                }
                Ok(array_f64(&out, &[s.len(), d.len(), p.len()], false))
            })?
        }
        "roughness.rms_slope_deg" => JsValue::from_f64(roughness::rms_slope_from_opening(num(0, "coverage")?, num(1, "opening_deg")?.to_radians()).to_degrees()),
        "roughness.coverage_for_rms_slope_deg" => {
            roughness::coverage_for_rms_slope(num(0, "rms_deg")?.to_radians(), num(1, "opening_deg")?.to_radians()).map_or(JsValue::UNDEFINED, JsValue::from_f64)
        }
        "CraterColumns.new" => kept(
            craters::CraterColumns::new(&triples(&a(0), "normals")?, num(1, "gamma_deg")?.to_radians(), num(2, "density")?, int(3, "rings")?).map_err(value_error)?,
        ),
        "CraterColumns.get" => {
            let what = string(&a(1), "name")?;
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| {
                Ok(match what.as_str() {
                    "gamma_deg" => JsValue::from_f64(c.gamma().to_degrees()),
                    "density" => JsValue::from_f64(c.density),
                    "rings" => JsValue::from_f64(c.rings() as f64),
                    "elements" => JsValue::from_f64(c.elements() as f64),
                    "facets" => JsValue::from_f64(c.facets() as f64),
                    "columns" => JsValue::from_f64(c.columns() as f64),
                    "self_view" => JsValue::from_f64(c.self_view()),
                    "centres" => {
                        let centres = c.centres();
                        let flat: Vec<f64> = centres.iter().flatten().copied().collect();
                        array_f64(&flat, &[centres.len(), 3], false)
                    }
                    "frames" => {
                        let frames = c.frames();
                        let flat: Vec<f64> = frames.iter().flatten().flatten().copied().collect();
                        array_f64(&flat, &[frames.len(), 3, 3], false)
                    }
                    "__repr__" => JsValue::from_str(&format!(
                        "CraterColumns({} facets, opening {} deg, density {}, {} elements a crater)",
                        c.facets(),
                        c.gamma().to_degrees(),
                        c.density,
                        c.elements()
                    )),
                    other => return Err(format!("AttributeError: 'CraterColumns' object has no attribute {other:?}")),
                })
            })?
        }
        "CraterColumns.set_density" => {
            let v = num(1, "density")?;
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("ValueError: craters covering {v} of a facet: a share from 0 to 1"));
            }
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| {
                c.density = v;
                Ok(JsValue::UNDEFINED)
            })?
        }
        // The ground of the elements' columns, from a `Ground`'s: a new one.
        "CraterColumns.ground" => {
            let ground = int(1, "ground")?;
            let made = with::<craters::CraterColumns, _>(int(0, "craters")?, |c| {
                with::<Ground, _>(ground, |g| {
                    let view = core::GroundView { remainder: None, ..g.view() };
                    c.ground(view, g.dim().0).map_err(value_error)
                })
            })?;
            object("Ground", keep(made))
        }
        "CraterColumns.seen" => {
            let d = dir(1, "direction")?;
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| Ok(out_f64(&c.seen(d).map_err(value_error)?)))?
        }
        "CraterColumns.absorbed" => {
            let (sun, flux) = (dir(1, "sun")?, num(2, "flux")?);
            let temperature = Array1::from(f32s(&a(3), "temperature")?);
            let lit = some(&a(5), |v| f32s(v, "lit"))?.map(Array1::from);
            let (scattered, thermal) = incoming(&a(6), &a(7))?;
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| {
                let mut out = vec![0.0 as Float; c.columns()];
                with_thermal(&a(4), |th| {
                    let inc = scattered.as_ref().zip(thermal.as_ref()).map(|(s, t)| (s.view(), t.view()));
                    c.absorbed(sun, flux, lit.as_ref().map(|l| l.view()), temperature.view(), th, inc, &mut out).map_err(value_error)
                })?;
                Ok(out_f32(&out))
            })?
        }
        "CraterColumns.equilibrium" => {
            let (sun, flux) = (dir(1, "sun")?, num(2, "flux")?);
            let lit = some(&a(4), |v| f32s(v, "lit"))?.map(Array1::from);
            let (scattered, thermal) = incoming(&a(5), &a(6))?;
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| {
                let (mut flat, mut out) = (vec![0.0 as Float; c.facets()], vec![0.0 as Float; c.columns()]);
                with_thermal(&a(3), |th| {
                    let inc = scattered.as_ref().zip(thermal.as_ref()).map(|(s, t)| (s.view(), t.view()));
                    c.equilibrium(sun, flux, lit.as_ref().map(|l| l.view()), th, inc, &mut flat, &mut out).map_err(value_error)
                })?;
                Ok(list([out_f32(&flat), out_f32(&out)]))
            })?
        }
        "CraterColumns.radiance" => {
            let observer = dir(1, "observer")?;
            let (surface, temperature) = (Array1::from(f32s(&a(2), "surface")?), Array1::from(f32s(&a(3), "temperature")?));
            let wavelength = some(&a(5), |v| number(v, "wavelength"))?;
            with::<craters::CraterColumns, JsValue>(int(0, "craters")?, |c| {
                let mut out = vec![0.0 as Float; c.facets()];
                with_thermal(&a(4), |th| c.radiance(observer, surface.view(), temperature.view(), th, wavelength, &mut out).map_err(value_error))?;
                Ok(out_f32(&out))
            })?
        }
        _ => return Ok(None),
    }))
}
