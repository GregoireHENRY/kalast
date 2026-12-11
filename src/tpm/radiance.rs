//! Band-integrated radiance from facet temperatures, on the GPU.
//!
//! Deliberately separable from `GpuTpm`. The model's two stages each run on
//! the CPU or the GPU independently, and all four combinations work:
//!
//! | TPM | radiance | temperatures |
//! |---|---|---|
//! | CPU | CPU | never leave numpy |
//! | GPU | CPU | one readback, `GpuTpm::surface` |
//! | CPU | GPU | one upload, `set_temperatures` |
//! | GPU | GPU | **nothing moves** -- `bind_tpm` reads the column buffer directly |
//!
//! The last row needs both built on one `Context`. Because `GpuTpm`
//! ping-pongs between two state buffers, `bind_tpm` builds a bind group for
//! each and `compute` picks by the TPM's current front, so no bind group is
//! created per call.

use crate::gpu::{Context, Tally};
use std::sync::Arc;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n_facets: u32,
    n_bands: u32,
    n_table: u32,
    temp_stride: u32,
    t_min: f32,
    t_inv_step: f32,
    stride_x: u32,
    _pad: u32,
}

/// A band's radiance against temperature on the CPU: `e int B(T, lambda) R(lambda) dlambda` (W/m2/sr), the
/// response `R` at the given wavelengths, by the trapezium, tabulated at `n_table` temperatures from `t_min` to
/// `t_max` and read between them by straight lines, as `GpuRadiance` reads the same table on the GPU.
#[derive(Clone, Debug)]
pub struct Band {
    wavelength: Vec<f64>,
    response: Vec<f64>,
    pub emissivity: f64,
    t_min: f64,
    t_max: f64,
    table: Vec<f64>,
    norm: f64,
    effective: f64,
}

/// Planck's radiance (W/m2/m/sr) in double precision, with the defined constants: `emit::planck`'s, wider.
fn planck(t: f64, w: f64) -> f64 {
    const H: f64 = 6.626_070_15e-34;
    const C: f64 = 299_792_458.0;
    const K: f64 = 1.380_649e-23;
    if !(t > 0.0) {
        return 0.0;
    }
    2.0 * H * C * C / (w.powi(5) * (H * C / (K * t * w)).exp_m1())
}

fn trapezium(x: &[f64], y: impl Fn(usize) -> f64) -> f64 {
    (1..x.len()).map(|i| 0.5 * (x[i] - x[i - 1]) * (y(i) + y(i - 1))).sum()
}

impl Band {
    /// `wavelength` in metres, increasing, `response` of any scale, `emissivity` grey.
    pub fn new(wavelength: &[f64], response: &[f64], emissivity: f64, t_min: f64, t_max: f64, n_table: usize) -> anyhow::Result<Self> {
        if wavelength.len() != response.len() || wavelength.len() < 2 {
            anyhow::bail!("{} wavelengths and {} responses: two or more of each, as many", wavelength.len(), response.len());
        }
        if wavelength.windows(2).any(|w| !(w[1] > w[0])) || wavelength.iter().any(|w| !(*w > 0.0)) {
            anyhow::bail!("the wavelengths must be positive and increasing");
        }
        if !(t_min > 0.0 && t_max > t_min && n_table >= 2) {
            anyhow::bail!("a table from {t_min} K to {t_max} K at {n_table} temperatures: 0 < t_min < t_max, two or more");
        }
        if !(emissivity > 0.0 && emissivity <= 1.0) {
            anyhow::bail!("an emissivity of {emissivity}: more than 0, up to 1");
        }
        let norm = trapezium(wavelength, |i| response[i]);
        if !(norm > 0.0) {
            anyhow::bail!("the response integrates to {norm}: it must be positive");
        }
        let effective = trapezium(wavelength, |i| response[i] * wavelength[i]) / norm;
        let mut band = Self { wavelength: wavelength.to_vec(), response: response.to_vec(), emissivity, t_min, t_max, table: Vec::new(), norm, effective };
        band.table = (0..n_table).map(|k| band.exact(t_min + (t_max - t_min) * k as f64 / (n_table - 1) as f64)).collect();
        Ok(band)
    }

    /// The radiance at `t` (K) without the table: the integral itself.
    pub fn exact(&self, t: f64) -> f64 {
        self.emissivity * trapezium(&self.wavelength, |i| planck(t, self.wavelength[i]) * self.response[i])
    }

    /// What tells this band's table from another's: the bits of its range and of its values, folded (FNV-1a).
    pub(crate) fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for v in [self.t_min, self.t_max].iter().chain(self.table.iter()) {
            for b in v.to_bits().to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        h
    }

    /// The radiance at `t` (K) from the table, held at its ends outside it, as on the GPU.
    pub fn radiance(&self, t: f64) -> f64 {
        let n = self.table.len();
        let x = ((t - self.t_min) / (self.t_max - self.t_min) * (n - 1) as f64).clamp(0.0, (n - 1) as f64 - 1e-9);
        let i = x.floor() as usize;
        let f = x - i as f64;
        self.table[i] + f * (self.table[i + 1] - self.table[i])
    }

    /// The temperature (K) that gives the radiance `l`, read back from the table.
    pub fn brightness_temperature(&self, l: f64) -> f64 {
        let n = self.table.len();
        let k = self.table.partition_point(|&v| v < l).clamp(1, n - 1);
        let (a, b) = (self.table[k - 1], self.table[k]);
        let f = if b > a { ((l - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 };
        self.t_min + (self.t_max - self.t_min) * ((k - 1) as f64 + f) / (n - 1) as f64
    }

    /// The Sun's irradiance in the band at `dau` (AU) from it (W/m2), `int F(lambda) R(lambda) dlambda` with
    /// the response as it is given: the Sun a black body at `temperature` (K) of its nominal radius, 5772 K
    /// its effective temperature (IAU 2015), which over every wavelength is the solar constant. In the thermal
    /// infrared the Sun is some 5000 K bright (about 13 % less light than at 5772 K): give that for such a band.
    /// The band's emissivity is not in it. What a facet sends back of it: `observe::observed`.
    pub fn solar_irradiance(&self, dau: f64, temperature: f64) -> anyhow::Result<f64> {
        /// The Sun's nominal radius and the astronomical unit (m), IAU 2015 and 2012.
        const SUN_RADIUS: f64 = 6.957e8;
        const AU: f64 = 1.495_978_707e11;
        if !(dau > 0.0 && dau.is_finite() && temperature > 0.0 && temperature.is_finite()) {
            anyhow::bail!("the Sun at {dau} au and {temperature} K: both must be positive");
        }
        let seen = (SUN_RADIUS / (dau * AU)).powi(2);
        Ok(std::f64::consts::PI * seen * trapezium(&self.wavelength, |i| planck(temperature, self.wavelength[i]) * self.response[i]))
    }

    pub fn table(&self) -> &[f64] {
        &self.table
    }

    pub fn range(&self) -> (f64, f64) {
        (self.t_min, self.t_max)
    }

    /// The response's integral (m).
    pub fn norm(&self) -> f64 {
        self.norm
    }

    /// The response-weighted wavelength (m).
    pub fn effective_wavelength(&self) -> f64 {
        self.effective
    }
}

#[cfg(feature = "python")]
pub(crate) mod py {
    use numpy::{IntoPyArray, PyArray1};
    use pyo3::prelude::*;

    use super::super::core::py::value_error;

    /// A band's radiance against temperature: `e int B(T, lambda) R(lambda) dlambda` (W/m2/sr), the response at
    /// the given wavelengths (m) by the trapezium, tabulated from `t_min` to `t_max` at `n_table` temperatures and
    /// read by straight lines between them, as `GpuRadiance` reads the same table on the GPU.
    #[pyclass(module = "kalast._rs.tpm.radiance")]
    pub struct Band {
        pub(crate) inner: super::Band,
    }

    #[pymethods]
    impl Band {
        #[new]
        #[pyo3(signature = (wavelength, response, emissivity=1.0, t_min=30.0, t_max=500.0, n_table=20000))]
        fn new(wavelength: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>, response: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>, emissivity: f64, t_min: f64, t_max: f64, n_table: usize) -> PyResult<Self> {
            super::Band::new(wavelength.as_slice()?, response.as_slice()?, emissivity, t_min, t_max, n_table).map(|inner| Self { inner }).map_err(value_error)
        }

        /// The radiance (W/m2/sr) at each temperature, from the table.
        fn radiance<'py>(&self, py: Python<'py>, t: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>) -> PyResult<Bound<'py, PyArray1<f64>>> {
            Ok(t.as_slice()?.iter().map(|&t| self.inner.radiance(t)).collect::<Vec<_>>().into_pyarray(py))
        }

        /// The same without the table: the integral itself.
        fn exact<'py>(&self, py: Python<'py>, t: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>) -> PyResult<Bound<'py, PyArray1<f64>>> {
            Ok(t.as_slice()?.iter().map(|&t| self.inner.exact(t)).collect::<Vec<_>>().into_pyarray(py))
        }

        /// The temperature (K) of each radiance, read back from the table.
        fn brightness_temperature<'py>(&self, py: Python<'py>, l: numpy::PyArrayLike1<'_, f64, numpy::AllowTypeChange>) -> PyResult<Bound<'py, PyArray1<f64>>> {
            Ok(l.as_slice()?.iter().map(|&l| self.inner.brightness_temperature(l)).collect::<Vec<_>>().into_pyarray(py))
        }

        /// The Sun's irradiance in the band at `dau` (AU) from it (W/m2), the response as it is given: the Sun a
        /// black body at `temperature` (K), 5772 its effective temperature; in the thermal infrared it is some
        /// 5000 K bright. For the sunlight a surface reflects in the band (`kalast.tpm.radiance.observed`).
        #[pyo3(signature = (dau, temperature=5772.0))]
        fn solar_irradiance(&self, dau: f64, temperature: f64) -> PyResult<f64> {
            self.inner.solar_irradiance(dau, temperature).map_err(value_error)
        }

        /// The table, `(n_table,)`, as `GpuRadiance` takes it.
        #[getter]
        fn table<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<f64>> {
            self.inner.table().to_vec().into_pyarray(py)
        }

        /// `(t_min, t_max)` (K).
        #[getter]
        fn range(&self) -> (f64, f64) {
            self.inner.range()
        }

        /// The response's integral (m).
        #[getter]
        fn norm(&self) -> f64 {
            self.inner.norm()
        }

        /// The response-weighted wavelength (m).
        #[getter]
        fn effective_wavelength(&self) -> f64 {
            self.inner.effective_wavelength()
        }

        #[getter]
        fn emissivity(&self) -> f64 {
            self.inner.emissivity
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Band;

    /// Over every wavelength the Sun's irradiance at 1 au is the solar constant; it falls as the distance
    /// squared, and a thermal band holds a small share of it.
    #[test]
    fn the_suns_light_in_a_band() {
        // 0.1 to 1000 micrometres, even in the logarithm, a response of 1.
        let n = 4000;
        let wavelength: Vec<f64> = (0..n).map(|i| 1e-7 * 1e4f64.powf(i as f64 / (n - 1) as f64)).collect();
        let all = Band::new(&wavelength, &vec![1.0; n], 1.0, 30.0, 500.0, 16).unwrap();
        let constant = all.solar_irradiance(1.0, 5772.0).unwrap();
        assert!((constant / 1361.0 - 1.0).abs() < 2e-3, "{constant} W/m2");
        assert!((all.solar_irradiance(2.0, 5772.0).unwrap() / constant - 0.25).abs() < 1e-12);
        // 8 to 14 micrometres: a thousandth of it, and less from a cooler Sun.
        let w: Vec<f64> = (0..200).map(|i| 8e-6 + 6e-6 * i as f64 / 199.0).collect();
        let band = Band::new(&w, &vec![1.0; 200], 0.9, 30.0, 500.0, 16).unwrap();
        let thermal = band.solar_irradiance(1.0, 5772.0).unwrap();
        assert!(thermal > 0.5 && thermal < 2.0, "{thermal} W/m2 from 8 to 14 micrometres");
        let cooler = band.solar_irradiance(1.0, 5000.0).unwrap();
        assert!(cooler < thermal && cooler > 0.8 * thermal, "{cooler} against {thermal}");
        assert!(all.solar_irradiance(0.0, 5772.0).is_err() && all.solar_irradiance(1.0, 0.0).is_err());
    }
}

pub struct GpuRadiance {
    ctx: Arc<Context>,
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    tables: wgpu::Buffer,
    out: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// Temperatures uploaded from the host, used when no TPM is bound.
    own_temps: wgpu::Buffer,
    /// Held for `own_bind`, which was built from it.
    #[allow(dead_code)]
    own_params: wgpu::Buffer,
    own_bind: wgpu::BindGroup,
    /// The threads of the pass, a facet and band each, that ran to their end.
    tally: Tally,
    /// One bind group per TPM state buffer, or none if none is bound.
    tpm_binds: Option<[wgpu::BindGroup; 2]>,
    n_facets: u32,
    n_bands: u32,
    n_table: u32,
    t_min: f32,
    t_inv_step: f32,
    stride_x: u32,
    dispatch: (u32, u32),
    /// Kept alive: the bind groups in `tpm_binds` reference it.
    tpm_params: Option<wgpu::Buffer>,
}

impl GpuRadiance {
    /// `tables` is `n_bands * n_table` of band-integrated radiance, laid out
    /// band-major, over temperatures `t_min .. t_max` inclusive.
    pub fn new(
        ctx: Arc<Context>,
        n_facets: u32,
        n_bands: u32,
        tables: &[f32],
        t_min: f32,
        t_max: f32,
    ) -> Result<Self, String> {
        if n_bands == 0 || tables.is_empty() || tables.len() % n_bands as usize != 0 {
            return Err("tables must be n_bands * n_table long".into());
        }
        let n_table = (tables.len() / n_bands as usize) as u32;
        if n_table < 2 {
            return Err("need at least 2 table entries".into());
        }
        if !(t_max > t_min) {
            return Err("t_max must exceed t_min".into());
        }
        let device = &ctx.device;
        let t_inv_step = (n_table - 1) as f32 / (t_max - t_min);
        let (gx, gy, stride_x) = Context::dispatch_2d((n_facets as u64) * (n_bands as u64));

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("radiance"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/radiance.wgsl").into()),
        });

        let mk_params = |temp_stride: u32| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("radiance params"),
                contents: bytemuck::bytes_of(&Params {
                    n_facets,
                    n_bands,
                    n_table,
                    temp_stride,
                    t_min,
                    t_inv_step,
                    stride_x,
                    _pad: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };

        let tables_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("radiance tables"),
            contents: bytemuck::cast_slice(tables),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let n_out = (n_facets as u64) * (n_bands as u64);
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("radiance out"),
            size: n_out * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("radiance readback"),
            size: n_out * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let own_temps = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("radiance temps"),
            size: (n_facets as u64) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let entry = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radiance"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                entry(1, true),
                entry(2, true),
                entry(3, false),
                entry(4, false),
            ],
        });
        let tally = Tally::new(&ctx, format!("the band radiance of {n_facets} facets"), n_facets as u64 * n_bands as u64);

        let own_params = mk_params(1);
        let own_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radiance own"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: own_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: own_temps.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tables_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: out.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: tally.buffer().as_entire_binding(),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("radiance"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("radiance"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("band_radiance"),
            compilation_options: Default::default(),
            cache: None,
        });

        Ok(Self {
            ctx,
            pipeline,
            layout,
            tables: tables_buf,
            out,
            readback,
            own_temps,
            own_params,
            own_bind,
            tally,
            tpm_binds: None,
            n_facets,
            n_bands,
            n_table,
            t_min,
            t_inv_step,
            stride_x,
            dispatch: (gx, gy),
            tpm_params: None,
        })
    }

    /// Read temperatures straight out of a `GpuTpm`'s column buffers.
    ///
    /// Zero copy, and the reason to build both on one `Context`. The TPM
    /// ping-pongs between two state buffers, so a bind group is made for each
    /// here and `compute` selects by the TPM's front -- nothing is created per
    /// call.
    ///
    /// The only difference from the uploaded path is `temp_stride`: a column
    /// buffer holds `n_nodes` values per facet and the surface is the first of
    /// each, so the shader strides rather than reading consecutively.
    pub fn bind_tpm(&mut self, tpm: &super::gpu::GpuTpm) -> Result<(), String> {
        if !Arc::ptr_eq(&self.ctx, tpm.context()) {
            return Err("the TPM was built on a different GPU context, so its \
                        buffers cannot be read here -- build both from one \
                        Context, or use set_temperatures"
                .into());
        }
        if tpm.n_facets() != self.n_facets {
            return Err(format!(
                "TPM has {} facets, radiance was built for {}",
                tpm.n_facets(),
                self.n_facets
            ));
        }
        let device = &self.ctx.device;
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("radiance params (tpm)"),
            contents: bytemuck::bytes_of(&Params {
                n_facets: self.n_facets,
                n_bands: self.n_bands,
                n_table: self.n_table,
                temp_stride: tpm.n_nodes(),
                t_min: self.t_min,
                t_inv_step: self.t_inv_step,
                stride_x: self.stride_x,
                _pad: 0,
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let (a, b) = tpm.state_buffers();
        let mk = |temps: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("radiance tpm"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: temps.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.tables.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.out.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: self.tally.buffer().as_entire_binding(),
                    },
                ],
            })
        };
        self.tpm_binds = Some([mk(a), mk(b)]);
        self.tpm_params = Some(params);
        Ok(())
    }

    /// Read the surfaces straight out of a `GpuStepper` on the same context:
    /// its column buffer holds a facet's column in one stretch, the surface
    /// first, so the shader strides by its layers. One bind group, both for
    /// the stepper's one buffer: `compute`'s `front` is then ignored.
    pub fn bind_stepper(&mut self, stepper: &super::gpu_stepper::GpuStepper) -> Result<(), String> {
        if !Arc::ptr_eq(&self.ctx, stepper.context()) {
            return Err("the stepper was built on a different GPU context: build both from one Context, or use set_temperatures".into());
        }
        let (layers, facets) = stepper.dim();
        if facets != self.n_facets as usize {
            return Err(format!("the stepper has {facets} facets, radiance was built for {}", self.n_facets));
        }
        let device = &self.ctx.device;
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("radiance params (stepper)"),
            contents: bytemuck::bytes_of(&Params {
                n_facets: self.n_facets,
                n_bands: self.n_bands,
                n_table: self.n_table,
                temp_stride: layers as u32,
                t_min: self.t_min,
                t_inv_step: self.t_inv_step,
                stride_x: self.stride_x,
                _pad: 0,
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radiance stepper"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: stepper.temperatures_buffer().as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: self.tally.buffer().as_entire_binding() },
            ],
        });
        self.tpm_binds = Some([bind.clone(), bind]);
        self.tpm_params = Some(params);
        Ok(())
    }

    /// The radiance buffer `compute` fills, `(n_facets, n_bands)` flat: for a
    /// pass on the same context that reads it (the thermal image).
    pub(crate) fn out_buffer(&self) -> &wgpu::Buffer {
        &self.out
    }

    /// Upload surface temperatures, one per facet. Use when the TPM ran on
    /// the CPU, or on another device.
    pub fn set_temperatures(&mut self, t: &[f32]) -> Result<(), String> {
        if t.len() != self.n_facets as usize {
            return Err(format!(
                "expected {} temperatures, got {}",
                self.n_facets,
                t.len()
            ));
        }
        self.tpm_binds = None;
        self.ctx
            .queue
            .write_buffer(&self.own_temps, 0, bytemuck::cast_slice(t));
        Ok(())
    }

    /// Radiance for every facet and band, `(n_facets, n_bands)` flattened.
    /// `compute` without the readback: the radiance written where a pass of the same context reads it (the
    /// thermal image, `sim.request_thermal_image`).
    pub fn run(&self, front: usize) {
        let bind = match &self.tpm_binds {
            Some(b) => &b[front & 1],
            None => &self.own_bind,
        };
        let mut encoder = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("radiance") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("radiance"), timestamp_writes: None });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, Some(bind), &[]);
            pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
        }
        self.ctx.submit(encoder.finish());
        self.tally.given();
    }

    /// The device and queue it runs on.
    pub fn context(&self) -> &Arc<Context> {
        &self.ctx
    }

    /// `run`, read back, the pass given again until every thread of it ran (`gpu::Tally`).
    pub fn compute(&self, front: usize) -> anyhow::Result<Vec<f32>> {
        self.ctx.until_finished(&[&self.tally], "the band radiance", || {
            self.run(front);
            Ok(())
        })?;
        let n_out = (self.n_facets as u64) * (self.n_bands as u64);
        self.ctx.read_f32(&self.out, &self.readback, n_out)
    }

    pub fn n_facets(&self) -> u32 {
        self.n_facets
    }

    pub fn n_bands(&self) -> u32 {
        self.n_bands
    }
}
