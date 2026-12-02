// kalast's own `println!` and `eprintln!`, shadowing std's in every module
// declared below them: straight into the UI app's log capture while one runs,
// rather than through the process's stdout, which is not kalast's alone. See
// `app::gui::engine_write`. Without a capture they print as std does.
macro_rules! println {
    () => {
        $crate::app::gui::engine_write(::std::format_args!("\n"), false)
    };
    ($($arg:tt)*) => {
        $crate::app::gui::engine_write(::std::format_args!("{}\n", ::std::format_args!($($arg)*)), false)
    };
}
macro_rules! eprintln {
    () => {
        $crate::app::gui::engine_write(::std::format_args!("\n"), true)
    };
    ($($arg:tt)*) => {
        $crate::app::gui::engine_write(::std::format_args!("{}\n", ::std::format_args!($($arg)*)), true)
    };
}

pub mod astro;
pub mod atmosphere;
pub mod entity;
pub mod fs;
pub mod gpu;
pub mod app;
pub mod lightcurve;
pub mod locked;
pub mod math;
pub mod mesh;
#[cfg(feature = "python")]
pub mod py;
pub mod rays;
// Python-facing setup types only -- nothing in the engine constructs them,
// and their `#[pyclass]` fields cannot be feature-gated individually because
// the class macro expands before the field attributes do.
#[cfg(feature = "python")]
pub mod routines;
pub mod scattering;
pub mod shadowing;
pub mod shape;
pub mod spice;
pub mod telescope;
pub mod tpm;
pub mod util;
pub mod meshes;

/// Re-exported for examples, which are compiled against kalast alone when
/// the editor hosts one -- `wgpu::Color` in a config assignment has to be
/// reachable without the example depending on wgpu itself.
pub use wgpu;

/// Re-exported for the same reason: the thermophysical model's steps take
/// `ndarray` arrays, which an example has to be able to name.
pub use ndarray;

pub type UVec2 = glam::USizeVec2;

/// Between the engine's precision and the GPU's single precision. A GPU
/// computes and draws in `f32`, so uniforms, vertex and instance buffers are
/// always single; the scene (places, poses, the Sun, the thermal model on the
/// CPU) is in the engine's `Float`. `single()` crosses to the GPU's side and
/// `of_single()` comes back: both are the identity unless the crate is built
/// with `use_f64`.
pub trait Precision: Sized {
    /// The same in single precision.
    type Single;
    fn single(self) -> Self::Single;
    fn of_single(v: Self::Single) -> Self;
}

#[cfg(feature = "use_f64")]
pub mod float {
    pub type Float = f64;
    pub type Vec2 = glam::DVec2;
    pub type Vec3 = glam::DVec3;
    pub type Vec4 = glam::DVec4;
    pub type Mat3 = glam::DMat3;
    pub type Mat4 = glam::DMat4;
    pub type Quat = glam::DQuat;

    pub use fmod::consts;
    pub use std::f64 as fmod;

    macro_rules! precision {
        ($($double:ty => $single:ty, $down:ident, $up:ident;)*) => {$(
            impl super::Precision for $double {
                type Single = $single;
                fn single(self) -> $single {
                    self.$down()
                }
                fn of_single(v: $single) -> Self {
                    v.$up()
                }
            }
        )*};
    }
    precision! {
        Vec2 => glam::Vec2, as_vec2, as_dvec2;
        Vec3 => glam::Vec3, as_vec3, as_dvec3;
        Vec4 => glam::Vec4, as_vec4, as_dvec4;
        Mat3 => glam::Mat3, as_mat3, as_dmat3;
        Mat4 => glam::Mat4, as_mat4, as_dmat4;
        Quat => glam::Quat, as_quat, as_dquat;
    }
    impl super::Precision for Float {
        type Single = f32;
        fn single(self) -> f32 {
            self as f32
        }
        fn of_single(v: f32) -> Self {
            v as f64
        }
    }
}

#[cfg(not(feature = "use_f64"))]
pub mod float {
    pub type Float = f32;
    pub type Vec2 = glam::Vec2;
    pub type Vec3 = glam::Vec3;
    pub type Vec4 = glam::Vec4;
    pub type Mat3 = glam::Mat3;
    pub type Mat4 = glam::Mat4;
    pub type Quat = glam::Quat;

    pub use fmod::consts;
    pub use std::f32 as fmod;

    macro_rules! precision {
        ($($t:ty),*) => {$(
            impl super::Precision for $t {
                type Single = $t;
                fn single(self) -> $t {
                    self
                }
                fn of_single(v: $t) -> Self {
                    v
                }
            }
        )*};
    }
    precision!(Float, Vec2, Vec3, Vec4, Mat3, Mat4, Quat);
}

pub use float::*;
