use std::{cell::RefCell, rc::Rc};

use image::GenericImageView;
use numpy::ToPyArray;
use pyo3::prelude::*;

use crate::{Float, Vec3};

#[pyclass(from_py_object, unsendable)]
#[derive(Clone)]
pub struct Vertex {
    pub inner: Rc<RefCell<crate::mesh::Vertex>>,
}

#[pymethods]
impl Vertex {
    #[new]
    #[pyo3(signature = (
        pos=None,
        normal=None,
        color=None,
        color_mode=None,
    ))]
    pub fn new(
        pos: Option<[Float; 3]>,
        normal: Option<[Float; 3]>,
        color: Option<[Float; 3]>,
        color_mode: Option<u32>,
    ) -> Self {
        let mut vertex = crate::mesh::Vertex::default();

        if let Some(pos) = pos {
            vertex.pos = pos.into();
        }
        if let Some(normal) = normal {
            vertex.normal = normal.into();
        }
        if let Some(color) = color {
            vertex.color = color.into();
        }
        if let Some(color_mode) = color_mode {
            vertex.color_mode = color_mode.into();
        }

        Self {
            inner: Rc::new(RefCell::new(vertex)),
        }
    }

    #[getter]
    fn pos<'py>(slf: pyo3::Bound<'py, Self>) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().pos;
        let arr = ndarray::ArrayView1::from(slice.as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    #[setter]
    fn set_pos(&self, arr: [Float; 3]) {
        self.inner.borrow_mut().pos = arr.into();
    }

    #[getter]
    fn normal<'py>(slf: pyo3::Bound<'py, Self>) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().normal;
        let arr = ndarray::ArrayView1::from(slice.as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    #[setter]
    fn set_normal(&self, arr: [Float; 3]) {
        self.inner.borrow_mut().normal = arr.into();
    }


    #[getter]
    fn color<'py>(slf: pyo3::Bound<'py, Self>) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().color;
        let arr = ndarray::ArrayView1::from(slice.as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    #[setter]
    fn set_color(&self, arr: [Float; 3]) {
        self.inner.borrow_mut().color = arr.into();
    }

    #[getter]
    fn color_mode(&self) -> u32 {
        self.inner.borrow().color_mode
    }

    #[setter]
    fn set_color_mode(&self, mode: u32) {
        self.inner.borrow_mut().color_mode = mode;
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.inner.borrow())
    }
}

impl std::fmt::Debug for Vertex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.inner.borrow())
    }
}

#[pyclass(from_py_object, unsendable)]
#[derive(Clone)]
pub struct Facet {
    pub inner: Rc<RefCell<crate::mesh::Facet>>,
}

#[pymethods]
impl Facet {
    #[new]
    #[pyo3(signature = (
        pos=None,
        normal=None,
        area=None,
    ))]
    pub fn new(pos: Option<[Float; 3]>, normal: Option<[Float; 3]>, area: Option<Float>) -> Self {
        let mut facet = crate::mesh::Facet::default();

        if let Some(pos) = pos {
            facet.pos = pos.into();
        }
        if let Some(normal) = normal {
            facet.normal = normal.into();
        }
        if let Some(area) = area {
            facet.area = area.into();
        }

        Self {
            inner: Rc::new(RefCell::new(facet)),
        }
    }

    #[getter]
    fn pos<'py>(slf: pyo3::Bound<'py, Self>) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().pos;
        let arr = ndarray::ArrayView1::from(slice.as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    #[setter]
    fn set_pos(&self, arr: [Float; 3]) {
        self.inner.borrow_mut().pos = arr.into();
    }

    #[getter]
    fn normal<'py>(slf: pyo3::Bound<'py, Self>) -> pyo3::Bound<'py, numpy::PyArray1<Float>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().normal;
        let arr = ndarray::ArrayView1::from(slice.as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    #[setter]
    fn set_normal(&self, arr: [Float; 3]) {
        self.inner.borrow_mut().normal = arr.into();
    }

    #[getter]
    fn area(&self) -> Float {
        self.inner.borrow().area
    }

    #[setter]
    fn set_area(&self, area: Float) {
        self.inner.borrow_mut().area = area;
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.inner.borrow())
    }
}

impl std::fmt::Debug for Facet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.inner.borrow())
    }
}

#[pyclass(from_py_object, unsendable)]
#[derive(Clone)]
pub struct Material {
    pub inner: Rc<RefCell<crate::mesh::Material>>,
}

#[pymethods]
impl Material {
    pub fn diffuse_bytes(&self) -> PyResult<Vec<u8>> {
        Ok(self.inner.borrow().diffuse.clone().into_bytes())
    }

    pub fn diffuse_dimensions(&self) -> PyResult<(u32, u32)> {
        Ok(self.inner.borrow().diffuse.dimensions())
    }

    pub fn normal_bytes(&self) -> PyResult<Vec<u8>> {
        Ok(self.inner.borrow().normal.clone().into_bytes())
    }

    pub fn normal_dimensions(&self) -> PyResult<(u32, u32)> {
        Ok(self.inner.borrow().normal.dimensions())
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.inner.borrow())
    }
}

impl std::fmt::Debug for Material {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.inner.borrow())
    }
}

#[pyclass(from_py_object, unsendable)]
#[derive(Clone)]
pub struct Mesh {
    pub inner: crate::locked::Locked<crate::mesh::Mesh>,
}

impl Mesh {
    fn _load(path: &str, update_pos: Option<Bound<'_, PyAny>>) -> Self {
        let update_pos = |v: Vec3| {
            Python::attach(|py| {
                if let Some(update_pos) = update_pos.as_ref() {
                    update_pos
                        .call1((v.to_array().to_pyarray(py),))
                        .unwrap()
                        .extract::<[Float; 3]>()
                        .unwrap()
                        .into()
                } else {
                    v
                }
            })
        };

        let mesh = crate::mesh::Mesh::load(path, update_pos);

        Self {
            inner: crate::locked::Locked::new(mesh),
        }
    }
}

#[pymethods]
impl Mesh {
    /// Indices of facets whose normal points into the body.
    ///
    /// A quick shape-model sanity check. Reversed winding on a few triangles
    /// is common in decimated models and is quietly destructive: such a facet
    /// is permanently dark in the thermophysical model, and a hemicube placed
    /// on it reports a self view factor near 1. Assumes a roughly star-shaped
    /// body, so inspect the result rather than trusting it blindly.
    fn inward_facing_facets<'py>(
        slf: pyo3::Bound<'py, Self>,
    ) -> pyo3::Bound<'py, numpy::PyArray1<u32>> {
        let py = slf.py();
        let self_ = slf.borrow();
        let mesh = self_.inner.borrow();
        numpy::PyArray1::from_slice(py, &mesh.inward_facing_facets())
    }

    /// Reverse the winding of the given facets. Returns how many were flipped.
    ///
    /// Call before `app.start()`: the GPU buffers are built once when the
    /// window opens, so a later flip would fix the physics and leave the
    /// shadow map and hemicube drawing the old winding.
    fn flip_facets(slf: pyo3::Bound<'_, Self>, facets: numpy::PyReadonlyArray1<'_, u32>) -> usize {
        let self_ = slf.borrow();
        let mut mesh = self_.inner.borrow_mut();
        mesh.flip_facets(facets.as_slice().unwrap())
    }

    #[new]
    #[pyo3(signature = (
        path=None,
        update_pos=None,
        vertices=None,
        facets=None,
        indices=None,
        material_id=None,
    ))]
    pub fn new(
        path: Option<&str>,
        update_pos: Option<Bound<'_, PyAny>>,
        vertices: Option<Vec<Vertex>>,
        facets: Option<Vec<Facet>>,
        indices: Option<Vec<u32>>,
        material_id: Option<usize>,
    ) -> Self {
        if let Some(path) = path {
            Self::_load(path, update_pos)
        } else {
            let mut mesh = crate::mesh::Mesh::new();

            if let Some(vs) = vertices {
                // A `Vertex` is a value handed in, not how a mesh is stored:
                // it is unpacked into the three arrays that are.
                for v in vs {
                    let v = *v.inner.borrow();
                    mesh.positions.push(v.pos);
                    mesh.normals.push(v.normal);
                    mesh.attrs.push(crate::mesh::Attr {
                        color: v.color,
                        color_mode: v.color_mode,
                        #[cfg(feature = "use_f64")]
                        _pad: 0,
                    });
                }
            }

            if let Some(fs) = facets {
                mesh.facets = fs.into_iter().map(|f| f.inner.borrow().clone()).collect();
            }

            if let (true, Some(idx)) = (!mesh.positions.is_empty(), indices.as_ref()) {
                mesh.facets = crate::mesh::compute_facets(&mesh.positions, idx);
            }

            if let Some(idx) = indices {
                mesh.indices = idx.clone();
            }

            if let Some(id) = material_id {
                mesh.material_id = Some(id);
            }

            Self {
                inner: crate::locked::Locked::new(mesh),
            }
        }
    }

    /// A mesh of `positions` `(n, 3)` and `indices` `(m, 3)` or flat, as a
    /// file of them would load: flat, each facet its own three vertices, or
    /// shaded smoothly with `smooth`. For `sim.add_mesh`: a shape model with
    /// maplets in it (`kalast.shape.compose`), which no file need hold.
    #[classmethod]
    #[pyo3(signature = (positions, indices, smooth=false))]
    pub fn from_arrays(
        _cls: Bound<'_, pyo3::types::PyType>,
        py: Python<'_>,
        positions: numpy::PyArrayLike2<'_, Float, numpy::AllowTypeChange>,
        indices: numpy::PyReadonlyArrayDyn<'_, u32>,
        smooth: bool,
    ) -> PyResult<Self> {
        let p = positions.as_array();
        if p.ncols() != 3 {
            return Err(pyo3::exceptions::PyValueError::new_err("positions are (n, 3)"));
        }
        let positions: Vec<Vec3> = p.rows().into_iter().map(|r| Vec3::new(r[0], r[1], r[2])).collect();
        // In the array's order, whatever its memory's: rust-numpy's slice takes a Fortran-ordered `(m, 3)` too, in
        // its memory's order, and read in threes that joins the wrong vertices.
        let indices: Vec<u32> = indices.as_array().iter().copied().collect();
        if indices.len() % 3 != 0 || indices.iter().any(|&i| i as usize >= positions.len()) {
            return Err(pyo3::exceptions::PyValueError::new_err("indices come in threes, each a position"));
        }
        let mesh = py.detach(|| crate::mesh::Mesh::from_arrays(positions, indices, smooth));
        Ok(Self { inner: crate::locked::Locked::new(mesh) })
    }

    #[classmethod]
    #[pyo3(signature = (path, update_pos=None))]
    pub fn load(
        _cls: Bound<'_, pyo3::types::PyType>,
        path: &str,
        update_pos: Option<Bound<'_, PyAny>>,
    ) -> Self {
        Self::_load(path, update_pos)
    }

    #[getter]
    fn vertices(&self) -> VerticesView {
        VerticesView {
            mesh: self.inner.clone(),
        }
    }

    #[getter]
    fn indices(slf: Bound<'_, Self>) -> Bound<'_, numpy::PyArray1<u32>> {
        let inner = &slf.borrow().inner;
        let slice = &inner.borrow().indices;
        let arr = ndarray::ArrayView1::from(slice);
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    /// The facets, each one's position, normal and area, as a live view:
    /// `len(mesh.facets)`, `mesh.facets[i].area`.
    ///
    /// The view's class comes from `impl_mesh_view!`, which the stub
    /// generator cannot read, so its type is written here.
    ///
    /// :pytype: Sequence[Facet]
    #[getter]
    fn facets(&self) -> FacetsView {
        FacetsView {
            mesh: self.inner.clone(),
        }
    }

    #[getter]
    fn material_id(&self) -> Option<usize> {
        self.inner.borrow().material_id
    }

    #[setter]
    fn set_material_id(&mut self, id: Option<usize>) {
        self.inner.borrow_mut().material_id = id;
    }


    /// `(v, 3)` — one row per vertex the file describes, shared between the
    /// facets that meet there whether the mesh is flat or smooth.
    #[getter]
    fn positions(slf: Bound<'_, Self>) -> Bound<'_, numpy::PyArray2<Float>> {
        vec3_array(slf, |m| &m.positions)
    }

    /// `(v, 3)` for a smooth mesh, and **empty** for a flat one, where every
    /// corner takes its facet's normal — `mesh.facets[i].normal`, or
    /// `get_facet_normals(i)`.
    #[getter]
    fn normals(slf: Bound<'_, Self>) -> Bound<'_, numpy::PyArray2<Float>> {
        vec3_array(slf, |m| &m.normals)
    }

    /// `(n, 3)`: one row per **facet** on a flat mesh, one per vertex on a
    /// smooth one — the granularity the shading actually has.
    #[getter]
    fn colors(slf: Bound<'_, Self>) -> Bound<'_, numpy::PyArray2<Float>> {
        attr_array(slf, crate::mesh::ATTR_COLOR_OFFSET, 3)
    }

    #[getter]
    fn color_modes(slf: Bound<'_, Self>) -> Bound<'_, numpy::PyArray1<u32>> {
        let start = crate::mesh::ATTR_MODE_OFFSET;
        let stride = crate::mesh::ATTR_STRIDE;

        #[cfg(feature = "use_f64")]
        let start = start * 2;

        #[cfg(feature = "use_f64")]
        let stride = stride * 2;

        let size = 1;

        let mesh = slf.borrow();
        let mesh = mesh.inner.borrow();

        let slice: &[u32] = bytemuck::cast_slice(&mesh.attrs);
        let arr = ndarray::ArrayView1::from(slice)
            .into_shape_with_order((mesh.attrs.len(), stride))
            .unwrap();

        let arr = arr.slice(ndarray::s![.., start..start + size]);
        let arr = arr.flatten();
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    fn flatten(&mut self) {
        self.inner.borrow_mut().flatten();
    }

    /// Shade smoothly: a normal per vertex, averaged over the facets around
    /// it, and a colour per vertex.
    ///
    /// Always possible, on any mesh. It used to depend on a copy of the
    /// shared vertices that `flatten` kept, so a mesh loaded flat could not
    /// go back; the shared vertices never go away now.
    fn smoothen(&mut self) {
        self.inner.borrow_mut().smoothen();
    }

    /// The facets' centres, normals and areas again, from the positions:
    /// after `positions` is changed in place -- `mesh.positions[:] *= [1, 1,
    /// 0.7]`, the body flattened along z. Before the first frame, which
    /// builds the GPU buffers from them.
    fn recompute_facets(&mut self) {
        self.inner.borrow_mut().recompute_facets();
    }

    /// Per-facet scalars to colour by, one per facet.
    ///
    /// Set `config.value_mode = True` to use them. Pair with `config.colormap`
    /// and, for anything comparative, a pinned `config.value_min`/`value_max`
    /// -- an automatic range rescales between frames, so two images of the
    /// same scene end up on different colour scales.
    ///
    /// Setting these marks the mesh dirty, so the change reaches the GPU on
    /// the next frame without a separate call.
    #[getter]
    fn values<'py>(slf: Bound<'py, Self>, py: Python<'py>) -> Bound<'py, numpy::PyArray1<Float>> {
        let v = slf.borrow().inner.borrow().values.clone();
        numpy::PyArray1::from_vec(py, v)
    }

    /// :pytype: numpy.ndarray | Sequence[float]
    #[setter]
    fn set_values(&mut self, values: &Bound<'_, PyAny>) -> PyResult<()> {
        let mesh = self.inner.borrow();
        let n_facets = mesh.facets.len();
        drop(mesh);

        // Either float width, and a plain sequence. `Float` is f32 unless the
        // `use_f64` feature is on, so extracting it directly rejected the
        // float64 that `numpy.linspace` and every other numpy default
        // produces -- with `'ndarray' object is not an instance of 'ndarray'`,
        // which says nothing about dtype.
        let v: Vec<Float> = if let Ok(a) = values.extract::<numpy::borrow::PyReadonlyArray1<f64>>()
        {
            a.as_slice()?.iter().map(|x| *x as Float).collect()
        } else if let Ok(a) = values.extract::<numpy::borrow::PyReadonlyArray1<f32>>() {
            a.as_slice()?.iter().map(|x| *x as Float).collect()
        } else {
            values.extract::<Vec<Float>>().map_err(|_| {
                pyo3::exceptions::PyTypeError::new_err(
                    "values must be a 1-D float array or a sequence of floats",
                )
            })?
        };
        let v = &v[..];
        if v.len() != n_facets {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "values has {} entries but the mesh has {n_facets} facets",
                v.len()
            )));
        }

        let mut mesh = self.inner.borrow_mut();
        mesh.values = v.to_vec();
        // Values ride the colour buffer, so they go up on the same flag.
        mesh.colors_dirty = true;
        Ok(())
    }

    /// Send the colours to the GPU again, on the next frame. `colors` is a
    /// view onto the mesh's own memory, so writing into it in place changes
    /// the mesh without anything noticing, and the GPU keeps drawing its old
    /// copy until this is called. Not needed before the mesh is added to a
    /// simulation, nor after assigning `values`, which does it itself.
    fn update_gpu_colors(&mut self) {
        self.inner.borrow_mut().colors_dirty = true;
    }

    /// Colour the mesh from a latitude-longitude map of its whole body -- an
    /// albedo map, a colour mosaic: each facet takes the map's mean over its
    /// area, each vertex of a smooth mesh the map where it lies. Sends the
    /// colours to the GPU itself.
    ///
    /// The mean is over `k * k` equal triangles the facet is cut into, `k` the
    /// map pixels across it, up to 32: the middle alone for a facet within a
    /// pixel.
    ///
    /// `map` is `(rows, columns)` for a grey value, or `(rows, columns, 3)`,
    /// floats -- an 8-bit image divided by 255 first. Simple cylindrical: the
    /// first row at 90 deg north and the last at 90 south, the columns 360
    /// deg eastward from `west` -- -180 for USGS's mosaics, 0 for PDS's MOLA
    /// grids. Latitude is planetocentric and longitude east, about the mesh's
    /// own origin with `z` north and `x` at longitude 0: the body-fixed frame
    /// SPICE calls IAU_MARS for Mars. Bilinear, across the 180 deg seam too.
    /// NaN marks where the map has no data: a facet with nothing else keeps
    /// its colour.
    ///
    /// ```python
    /// from PIL import Image
    /// tes = numpy.asarray(Image.open("Mars_MGS_TES_Albedo_mosaic_global_7410m.tif"))
    /// mars.colors_from_map(tes)
    /// ```
    #[pyo3(signature = (map: "numpy.ndarray", west = -180.0))]
    fn colors_from_map(&mut self, map: &Bound<'_, PyAny>, west: f64) -> PyResult<()> {
        let mut mesh = self.inner.borrow_mut();
        // Either float width: PIL hands a float32 GeoTIFF over as float32, and
        // numpy's default is float64.
        let done = if let Ok(a) = map.extract::<numpy::PyReadonlyArrayDyn<'_, f64>>() {
            mesh.colors_from_map(map_as_3d(a.as_array())?, west)
        } else if let Ok(a) = map.extract::<numpy::PyReadonlyArrayDyn<'_, f32>>() {
            mesh.colors_from_map(map_as_3d(a.as_array())?, west)
        } else {
            return Err(pyo3::exceptions::PyTypeError::new_err(
                "map must be a float array: divide an 8-bit image by 255 first",
            ));
        };
        done.map_err(pyo3::exceptions::PyValueError::new_err)
    }

    /// `update_gpu_colors` by its old name, renamed on 7 October 2026 for
    /// saying what it does: kept for one release, with a `DeprecationWarning`.
    fn mark_colors_dirty(&mut self, py: Python<'_>) -> PyResult<()> {
        PyErr::warn(
            py,
            &py.get_type::<pyo3::exceptions::PyDeprecationWarning>(),
            c"mesh.mark_colors_dirty() is deprecated: use mesh.update_gpu_colors()",
            1,
        )?;
        self.update_gpu_colors();
        Ok(())
    }

    fn is_flat(&self) -> bool {
        self.inner.borrow().is_flat()
    }

    fn get_facet_vertices(&self, facet: isize) -> FacetVerticesView {
        let n = self.inner.borrow().facets.len();
        let facet = super::util::isize_to_usize(facet, n).unwrap();
        FacetVerticesView {
            mesh: self.inner.clone(),
            index: facet,
        }
    }

    fn get_facet_indices(&self, facet: isize) -> [u32; 3] {
        let n = self.inner.borrow().facets.len();
        let facet = super::util::isize_to_usize(facet, n).unwrap();
        self.inner.borrow().get_facet_indices(facet)
    }

    /// The facet's three corner positions.
    ///
    /// Copies, where these used to be views into the vertex array: a flat
    /// mesh's corners are shared entries now, so writing one through here
    /// would move it for every facet that meets there. Write
    /// `mesh.positions` if that is what you mean.
    fn get_facet_positions(
        slf: Bound<'_, Self>,
        facet: isize,
    ) -> [Bound<'_, numpy::PyArray1<Float>>; 3] {
        let py = slf.py();
        let mesh = slf.borrow();
        let mesh = mesh.inner.borrow();
        let facet = super::util::isize_to_usize(facet, mesh.facets.len()).unwrap();
        mesh.get_facet_positions(facet)
            .map(|v| v.to_array().to_pyarray(py))
    }

    /// The normal at each corner: the facet's own, three times over, when the
    /// mesh is flat; the vertex normals when it is smooth.
    fn get_facet_normals(
        slf: Bound<'_, Self>,
        facet: isize,
    ) -> [Bound<'_, numpy::PyArray1<Float>>; 3] {
        let py = slf.py();
        let mesh = slf.borrow();
        let mesh = mesh.inner.borrow();
        let facet = super::util::isize_to_usize(facet, mesh.facets.len()).unwrap();
        mesh.get_facet_normals(facet)
            .map(|v| v.to_array().to_pyarray(py))
    }

    /// The colour at each corner: the facet's own when flat, the vertices'
    /// when smooth.
    fn get_facet_colors(
        slf: Bound<'_, Self>,
        facet: isize,
    ) -> [Bound<'_, numpy::PyArray1<Float>>; 3] {
        let py = slf.py();
        let mesh = slf.borrow();
        let mesh = mesh.inner.borrow();
        let facet = super::util::isize_to_usize(facet, mesh.facets.len()).unwrap();
        mesh.get_facet_colors(facet)
            .map(|v| v.to_array().to_pyarray(py))
    }

    fn update_all_vertices_colors(&mut self, mode: u32, color: [Float; 3]) {
        self.inner
            .borrow_mut()
            .update_all_vertices_colors(mode, color.into());
    }

    #[pyo3(signature = (p, u, exit_first=false))]
    fn intersect(
        &self,
        p: [Float; 3],
        u: [Float; 3],
        exit_first: bool,
    ) -> Option<(usize, [Float; 3])> {
        self.inner
            .borrow()
            .intersect(&p.into(), &u.into(), exit_first)
            .map(|(i, x)| (i, x.into()))
    }

    /// A summary, not the data: the full `Debug` listed every position and
    /// facet -- 16 MB of text at 100k facets -- and printing a full-resolution
    /// model froze the UI app's console.
    fn __repr__(&self) -> String {
        let m = self.inner.borrow();
        format!(
            "Mesh({} facets, {} vertices, {})",
            m.facets.len(),
            m.positions.len(),
            if m.is_flat() { "flat" } else { "shared vertices" },
        )
    }
}

crate::impl_mesh_view!(FacetsView, FacetView, Facet, facets);

/// A map as `colors_from_map` takes it: `(rows, columns)` given a channel
/// axis of one, `(rows, columns, channels)` as it is.
fn map_as_3d<T>(a: ndarray::ArrayViewD<'_, T>) -> PyResult<ndarray::ArrayView3<'_, T>> {
    match a.ndim() {
        2 => Ok(a.into_dimensionality::<ndarray::Ix2>().unwrap().insert_axis(ndarray::Axis(2))),
        3 => Ok(a.into_dimensionality::<ndarray::Ix3>().unwrap()),
        n => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "map must be (rows, columns) or (rows, columns, 3), not {n}-D"
        ))),
    }
}

/// The mesh's vertices, as a sequence of cursors.
///
/// Only a position: normals and colours are arrays of their own now, at the
/// granularity the shading has -- per facet on a flat mesh -- and a shared
/// vertex has no single one of either to give. `mesh.normals`,
/// `mesh.colors` and `get_facet_normals` are where they live.
#[pyclass(unsendable)]
pub struct VerticesView {
    mesh: crate::locked::Locked<crate::mesh::Mesh>,
}

#[pymethods]
impl VerticesView {
    fn __len__(&self) -> usize {
        self.mesh.borrow().positions.len()
    }

    fn __getitem__(&self, index: isize) -> PyResult<VertexView> {
        let index = super::util::isize_to_usize(index, self.mesh.borrow().positions.len())?;
        Ok(VertexView {
            mesh: self.mesh.clone(),
            index,
        })
    }

    pub fn append(&mut self, element: Vertex) {
        let v = *element.inner.borrow();
        let mut mesh = self.mesh.borrow_mut();
        mesh.positions.push(v.pos);
        mesh.normals.push(v.normal);
        mesh.attrs.push(crate::mesh::Attr {
            color: v.color,
            color_mode: v.color_mode,
            #[cfg(feature = "use_f64")]
            _pad: 0,
        });
    }

    pub fn clear(&mut self) {
        let mut mesh = self.mesh.borrow_mut();
        mesh.positions.clear();
        mesh.normals.clear();
        mesh.attrs.clear();
    }

    pub fn extend(&mut self, elements: Vec<Vertex>) {
        for e in elements {
            self.append(e);
        }
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.mesh.borrow().positions)
    }
}

#[pyclass(unsendable)]
pub struct VertexView {
    pub mesh: crate::locked::Locked<crate::mesh::Mesh>,
    pub index: usize,
}

#[pymethods]
impl VertexView {
    #[getter]
    fn pos<'py>(slf: Bound<'py, Self>) -> Bound<'py, numpy::PyArray1<Float>> {
        let this = slf.borrow();
        let mesh = this.mesh.borrow();
        let arr = ndarray::ArrayView1::from(mesh.positions[this.index].as_ref());
        unsafe { numpy::PyArray1::borrow_from_array(&arr, slf.into_any()) }
    }

    pub fn __repr__(&self) -> String {
        format!("{:?}", self.mesh.borrow().positions[self.index])
    }
}

crate::impl_mesh_field_vec!(FacetView, facets, pos);
crate::impl_mesh_field_vec!(FacetView, facets, normal);
crate::impl_mesh_field_scalar!(FacetView, facets, area, Float);

#[pyclass(unsendable)]
pub struct FacetVerticesView {
    pub mesh: crate::locked::Locked<crate::mesh::Mesh>,
    pub index: usize,
}

#[pymethods]
impl FacetVerticesView {
    fn __len__(&self) -> usize {
        self.mesh.borrow().facets.len()
    }

    fn __getitem__(&self, index: isize) -> PyResult<VertexView> {
        let indices = self.mesh.borrow().get_facet_indices(self.index);
        let index = super::util::isize_to_usize(index, 3)?;

        Ok(VertexView {
            mesh: self.mesh.clone(),
            index: indices[index] as usize,
        })
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.mesh.borrow().get_facet_positions(self.index))
    }
}

/// An `(n, 3)` view straight onto a `Vec<Vec3>` -- contiguous, so no stride
/// arithmetic, unlike the array-of-structs this used to read.
fn vec3_array<'py>(
    slf: Bound<'py, Mesh>,
    pick: impl Fn(&crate::mesh::Mesh) -> &Vec<crate::Vec3>,
) -> Bound<'py, numpy::PyArray2<Float>> {
    let mesh = slf.borrow();
    let mesh = mesh.inner.borrow();
    let v = pick(&mesh);
    let slice: &[Float] = bytemuck::cast_slice(v.as_slice());
    let arr = ndarray::ArrayView1::from(slice)
        .into_shape_with_order((v.len(), 3))
        .unwrap();
    unsafe { numpy::PyArray2::borrow_from_array(&arr, slf.into_any()) }
}

fn attr_matrix<'a>(mesh: &'a crate::mesh::Mesh) -> ndarray::ArrayView2<'a, Float> {
    let slice: &[Float] = bytemuck::cast_slice(&mesh.attrs);
    ndarray::ArrayView1::from(slice)
        .into_shape_with_order((mesh.attrs.len(), crate::mesh::ATTR_STRIDE))
        .unwrap()
}

fn attr_array<'a>(
    slf: Bound<'_, Mesh>,
    start: usize,
    size: usize,
) -> Bound<'_, numpy::PyArray2<Float>> {
    let mesh = slf.borrow();
    let mesh = mesh.inner.borrow();
    let arr = attr_matrix(&mesh);
    let arr = arr.slice(ndarray::s![.., start..start + size]);
    unsafe { numpy::PyArray2::borrow_from_array(&arr, slf.into_any()) }
}


#[pyfunction]
pub fn load_image(path: &str) -> ((u32, u32), Vec<u8>) {
    let img = crate::mesh::load_image(path);
    (img.dimensions(), img.into_bytes())
}

#[pyfunction]
pub fn normal_facet<'py>(
    py: Python<'py>,
    ab: [Float; 3],
    ac: [Float; 3],
) -> Bound<'py, numpy::PyArray1<Float>> {
    crate::mesh::normal_facet(&Vec3::from_slice(&ab), &Vec3::from_slice(&ac))
        .to_array()
        .to_pyarray(py)
}

#[pyfunction]
pub fn area_facet(ab: [Float; 3], ac: [Float; 3]) -> PyResult<Float> {
    Ok(crate::mesh::area_facet(&Vec3::from_slice(&ab), &Vec3::from_slice(&ac)) as _)
}

#[pyfunction]
pub fn is_point_in_or_on(
    p1: [Float; 3],
    p2: [Float; 3],
    a: [Float; 3],
    b: [Float; 3],
) -> PyResult<bool> {
    Ok(crate::mesh::is_point_in_or_on(
        &p1.into(),
        &p2.into(),
        &a.into(),
        &b.into(),
    ))
}

#[pyfunction]
pub fn is_point_in_or_on_triangle(
    p: [Float; 3],
    a: [Float; 3],
    b: [Float; 3],
    c: [Float; 3],
) -> PyResult<bool> {
    Ok(crate::mesh::is_point_in_or_on_triangle(
        &p.into(),
        &a.into(),
        &b.into(),
        &c.into(),
    ))
}

#[pyfunction]
pub fn is_facing_plane<'py>(u: [Float; 3], n: [Float; 3]) -> PyResult<bool> {
    Ok(crate::mesh::is_facing_plane(&u.into(), &n.into()))
}

#[pyfunction]
pub fn is_not_parallel_to_plane<'py>(u: [Float; 3], n: [Float; 3]) -> PyResult<bool> {
    Ok(crate::mesh::is_not_parallel_to_plane(&u.into(), &n.into()))
}

#[pyfunction]
#[pyo3(signature = (p, u, a, n))]
pub fn intersect_plane<'py>(
    py: Python<'py>,
    p: [Float; 3],
    u: [Float; 3],
    a: [Float; 3],
    n: [Float; 3],
) -> Option<Bound<'py, numpy::PyArray1<Float>>> {
    crate::mesh::intersect_plane(&p.into(), &u.into(), &a.into(), &n.into())
        .map(|v| v.to_array().to_pyarray(py))
}

#[pyfunction]
#[pyo3(signature = (p, u, a, b, c, n))]
pub fn intersect_triangle<'py>(
    py: Python<'py>,
    p: [Float; 3],
    u: [Float; 3],
    a: [Float; 3],
    b: [Float; 3],
    c: [Float; 3],
    n: [Float; 3],
) -> Option<Bound<'py, numpy::PyArray1<Float>>> {
    crate::mesh::intersect_triangle(
        &p.into(),
        &u.into(),
        &a.into(),
        &b.into(),
        &c.into(),
        &n.into(),
    )
    .map(|v| v.to_array().to_pyarray(py))
}

#[pyfunction]
#[pyo3(signature = (p, u, a, b, c))]
pub fn intersect_triangle_moller_trumblore<'py>(
    py: Python<'py>,
    p: [Float; 3],
    u: [Float; 3],
    a: [Float; 3],
    b: [Float; 3],
    c: [Float; 3],
) -> Option<Bound<'py, numpy::PyArray1<Float>>> {
    crate::mesh::intersect_triangle_moller_trumbore(
        &p.into(),
        &u.into(),
        &a.into(),
        &b.into(),
        &c.into(),
    )
    .map(|v| v.to_array().to_pyarray(py))
}

#[pyfunction]
#[pyo3(signature = (mesh, p, u, exit_first=false))]
pub fn intersect_mesh<'py>(
    mesh: Bound<'py, Mesh>,
    p: [Float; 3],
    u: [Float; 3],
    exit_first: bool,
) -> Option<(usize, Bound<'py, numpy::PyArray1<Float>>)> {
    crate::mesh::intersect_mesh(
        &mesh.borrow().inner.borrow(),
        &p.into(),
        &u.into(),
        exit_first,
    )
    .map(|(ii, v)| (ii, v.to_array().to_pyarray(mesh.py())))
}

#[pyfunction]
pub fn compute_facets(vertices: Vec<Vertex>, indices: Vec<u32>) -> Vec<Facet> {
    let positions: Vec<crate::Vec3> = vertices.iter().map(|v| v.inner.borrow().pos).collect();

    crate::mesh::compute_facets(&positions, &indices)
        .into_iter()
        .map(|f| Facet {
            inner: Rc::new(RefCell::new(f)),
        })
        .collect()
}

#[pyfunction]
pub fn view_factor_facets(
    face_a: Bound<'_, Facet>,
    face_b: Bound<'_, Facet>,
    trans_b2a: numpy::PyReadonlyArray2<'_, Float>,
) -> Float {
    // Row by row whatever the memory's order: the slice took a Fortran-ordered matrix (`m.T`) in its memory's.
    let m: Vec<Float> = trans_b2a.as_array().iter().copied().collect();
    crate::mesh::view_factor_facets(
        &face_a.borrow().inner.borrow(),
        &face_b.borrow().inner.borrow(),
        &crate::Mat4::from_cols_slice(&m).transpose(),
    )
}

/// View factor `F(A->B)` between two triangles given as (3, 3) arrays of
/// vertices, one row per vertex.
///
/// Subdivides when the pair is closer than `ratio` times its own size, so
/// unlike `view_factor_facets` it stays valid for neighbouring facets --
/// which is where self-heating actually happens. Returns the dimensionless
/// fraction of energy leaving A that reaches B.
#[pyfunction]
#[pyo3(signature = (tri_a, tri_b, ratio=6.0, max_level=4))]
pub fn view_factor_triangles(
    tri_a: numpy::PyReadonlyArray2<'_, Float>,
    tri_b: numpy::PyReadonlyArray2<'_, Float>,
    ratio: Float,
    max_level: u32,
) -> Float {
    let read = |t: &numpy::PyReadonlyArray2<'_, Float>| -> crate::mesh::Triangle {
        let a = t.as_array();
        [
            crate::Vec3::new(a[[0, 0]], a[[0, 1]], a[[0, 2]]),
            crate::Vec3::new(a[[1, 0]], a[[1, 1]], a[[1, 2]]),
            crate::Vec3::new(a[[2, 0]], a[[2, 1]], a[[2, 2]]),
        ]
    };
    crate::mesh::view_factor_triangles(&read(&tri_a), &read(&tri_b), ratio, max_level)
}

/// The exact view factor `F(A->B)` between two triangles given as (3, 3)
/// arrays of vertices, one row per vertex, counter-clockwise seen from the
/// side the normal points to.
///
/// The double contour integral of Sparrow (1963) as Lagerros (1998, appendix
/// A.1) writes it for triangles: exact for neighbours that share a side or a
/// corner, where the formula of two points fails. A triangle crossing the
/// other's plane counts for its part in front. Computed in double precision.
/// Nothing between the two is looked for: visibility is another question.
#[pyfunction]
pub fn view_factor_exact(
    tri_a: numpy::PyArrayLike2<'_, Float, numpy::AllowTypeChange>,
    tri_b: numpy::PyArrayLike2<'_, Float, numpy::AllowTypeChange>,
) -> PyResult<Float> {
    // Vertices of any float type, or lists: numpy's default is float64, and
    // an array of it was refused with "'ndarray' object is not an instance
    // of 'ndarray'".
    let read = |t: &numpy::PyArrayLike2<'_, Float, numpy::AllowTypeChange>| -> PyResult<crate::mesh::Triangle> {
        let a = t.as_array();
        if a.dim() != (3, 3) {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "a triangle is a (3, 3) array of vertices, got {:?}",
                a.dim()
            )));
        }
        Ok([
            crate::Vec3::new(a[[0, 0]], a[[0, 1]], a[[0, 2]]),
            crate::Vec3::new(a[[1, 0]], a[[1, 1]], a[[1, 2]]),
            crate::Vec3::new(a[[2, 0]], a[[2, 1]], a[[2, 2]]),
        ])
    };
    Ok(crate::tpm::view_factor::exact(&read(&tri_a)?, &read(&tri_b)?))
}

#[pyfunction]
pub fn rms_slope_terrain(
    theta: numpy::PyReadonlyArray1<'_, Float>,
    a: numpy::PyReadonlyArray1<'_, Float>,
) -> PyResult<Float> {
    Ok(crate::mesh::rms_slope_terrain(
        theta.as_array(),
        a.as_array(),
    ))
}
