//! A headless GPU context, shared by the compute paths.
//!
//! Exists so the model's stages can be mixed freely. The thermophysical model
//! and the radiance conversion each run on the CPU or the GPU independently,
//! and all four combinations have to work:
//!
//! | TPM | radiance | how the temperatures cross |
//! |---|---|---|
//! | CPU | CPU | never leave numpy |
//! | GPU | CPU | `GpuTpm::surface`, one readback |
//! | CPU | GPU | `GpuRadiance::set_temperatures`, one upload |
//! | GPU | GPU | **nothing moves** -- radiance binds the TPM's own buffer |
//!
//! That last row only works if both were built on the *same* device, which is
//! what this type is for. Build one `Context` and hand it to both; construct
//! them separately and they each get their own device, which still works but
//! pays a round trip through host memory every step.
//!
//! # A GPU that fails its work
//!
//! A GPU can fail work without anyone being told. wgpu's Metal backend counts
//! a command buffer that ended in error as completed, so its readbacks map and
//! hand back whatever the staging buffer held -- zeros, or the values of the
//! readback before -- as if they were the answer; and after such a failure
//! macOS may ignore a process's next submissions for a while, all of them,
//! which on GitHub's Intel Mac turned every GPU test then running into
//! temperatures near 0 K (`notes/2026-12-04_gpu_failures`). So every readback
//! here is checked, and fails with an error rather than return values the GPU
//! never computed:
//!
//! - the result of mapping the buffers and of waiting for the GPU;
//! - a lost device, and on a device of its own the errors wgpu reports
//!   without anyone to catch them, kept as they arrive and said at the next
//!   readback;
//! - **a mark**: the host writes a new number to a small buffer before each
//!   readback and the GPU copies it back in the same command buffer as the
//!   data; a readback whose mark is not the number just written was not run.
//!
//! What this cannot see: a compute submission that failed *before* a readback
//! that then runs, its results missing from data copied back faithfully. On
//! the failures met so far the readback after was ignored too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};

#[derive(Debug)]
pub struct Context {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// What the device said through its callbacks, until a readback says it.
    faults: Arc<Faults>,
    /// The readbacks' mark, one readback at a time on this context.
    mark: Mutex<Counter>,
}

#[derive(Debug, Default)]
struct Faults {
    lost: AtomicBool,
    said: Mutex<Option<String>>,
}

impl Faults {
    fn record(&self, what: String, lost: bool) {
        if lost {
            self.lost.store(true, Ordering::Release);
        }
        let mut said = self.said.lock().unwrap_or_else(|p| p.into_inner());
        if said.is_none() || lost {
            *said = Some(what);
        }
    }

    /// What went wrong since the last look: a lost device every time, an error once.
    fn take(&self) -> Option<String> {
        let mut said = self.said.lock().unwrap_or_else(|p| p.into_inner());
        if self.lost.load(Ordering::Acquire) { said.clone() } else { said.take() }
    }
}

/// The context's own mark: a number per readback and its two small buffers.
#[derive(Debug)]
struct Counter {
    value: u32,
    source: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Context {
    /// Not in the browser, which does not let a page wait for its GPU.
    #[cfg(target_arch = "wasm32")]
    pub fn new() -> Result<Arc<Self>, String> {
        Err("a headless GPU context cannot be waited for in the browser".to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new() -> Result<Arc<Self>, String> {
        Self::open().map(|(context, _)| context)
    }

    /// A context on a device made elsewhere, the UI app's window's: its
    /// readbacks are checked as on a device of its own, and a lost device is
    /// said, but the device's errors are left to whoever made it.
    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue) -> Arc<Self> {
        Self::build(device, queue, false)
    }

    fn build(device: wgpu::Device, queue: wgpu::Queue, catch_errors: bool) -> Arc<Self> {
        let faults = Arc::new(Faults::default());
        let lost = faults.clone();
        device.set_device_lost_callback(move |reason, message| lost.record(format!("the GPU device was lost ({reason:?}): {message}"), true));
        if catch_errors {
            let error = faults.clone();
            device.on_uncaptured_error(Arc::new(move |e| error.record(format!("the GPU reported an error: {e}"), false)));
        }
        let buffer = |label, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 4, usage, mapped_at_creation: false });
        let source = buffer("readback mark", wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
        let read = buffer("readback mark, read back", wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        Arc::new(Self { device, queue, faults, mark: Mutex::new(Counter { value: 0, source, read }) })
    }

    /// For a test that holds the GPU to the CPU through a shader's own
    /// functions (`sin`, `acos`, `pow`) or across a shadow's edge: none
    /// without a GPU, and none on a software adapter (Mesa's llvmpipe,
    /// Windows' WARP), which is what a build machine without a GPU offers.
    /// Their functions are approximations, a thousandth off where a GPU's
    /// are a rounding off, and nobody computes on them: on GitHub's Linux
    /// runner the albedo's law was 0.011 K from the CPU, 0.00006 K on a GPU.
    /// The tests that add, multiply and divide run there as anywhere.
    /// The test process's one device, its turn held (`testing`).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn with_functions_of_its_own() -> Option<Arc<Self>> {
        testing::gpu(false)
    }

    /// The test process's one device, its turn held, on any adapter
    /// (`testing`); `Err` where there is none.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn for_tests() -> Result<Arc<Self>, String> {
        testing::gpu(true).ok_or_else(|| "no GPU adapter".to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open() -> Result<(Arc<Self>, wgpu::AdapterInfo), String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;

        // The adapter's real limits, not the conservative cross-backend
        // defaults: a 3.1M-facet column set is a 0.43 GB buffer, well past the
        // 256 MiB the default allows.
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU device: {e}"))?;

        Ok((Self::build(device, queue, true), adapter.get_info()))
    }

    /// Whether the device has said something went wrong since the last look:
    /// a lost device, or an error nobody caught.
    pub fn check(&self) -> Result<()> {
        match self.faults.take() {
            Some(what) => Err(anyhow!("{what}")),
            None => Ok(()),
        }
    }

    /// Split a linear invocation count into a dispatch respecting the 65,535
    /// workgroups-per-dimension cap. Returns `(groups_x, groups_y, stride)`,
    /// `stride` being the width in invocations so a shader can rebuild a
    /// linear index.
    pub fn dispatch_2d(total: u64) -> (u32, u32, u32) {
        const WG: u64 = 64;
        const MAX: u64 = 65_535;
        let groups = total.div_ceil(WG).max(1);
        let gx = groups.min(MAX);
        let gy = groups.div_ceil(gx);
        (gx as u32, gy as u32, (gx * WG) as u32)
    }

    /// Read a storage buffer back into a `Vec<f32>`. Blocking. An error, and
    /// no values, where the GPU did not run the work or said it failed (the
    /// module's text).
    pub fn read_f32(&self, src: &wgpu::Buffer, staging: &wgpu::Buffer, len: u64) -> Result<Vec<f32>> {
        self.check()?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let mut mark = self.mark.lock().unwrap_or_else(|p| p.into_inner());
        mark.value = mark.value.wrapping_add(1).max(1);
        let expected = mark.value;
        self.queue.write_buffer(&mark.source, 0, &expected.to_le_bytes());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("readback") });
        encoder.copy_buffer_to_buffer(src, 0, staging, 0, len * 4);
        encoder.copy_buffer_to_buffer(&mark.source, 0, &mark.read, 0, 4);
        self.queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel::<(bool, Result<(), wgpu::BufferAsyncError>)>();
        let data = staging.slice(..len * 4);
        let to = tx.clone();
        data.map_async(wgpu::MapMode::Read, move |r| {
            let _ = to.send((true, r));
        });
        mark.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send((false, r));
        });
        let waited = self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
        let (mut of_data, mut of_mark) = (None, None);
        for (is_data, r) in rx.try_iter() {
            if is_data { of_data = Some(r) } else { of_mark = Some(r) }
        }
        let (data_mapped, mark_mapped) = (matches!(of_data, Some(Ok(()))), matches!(of_mark, Some(Ok(()))));
        let give_back = || {
            if data_mapped {
                staging.unmap();
            }
            if mark_mapped {
                mark.read.unmap();
            }
        };
        if let Err(e) = waited {
            give_back();
            bail!("waiting for the GPU failed ({e}): its results are not read");
        }
        if !(data_mapped && mark_mapped) {
            give_back();
            let said = self.check().err().map(|e| format!(": {e}")).unwrap_or_default();
            bail!("the GPU's results could not be read back (the data {:?}, the mark {:?}){said}", of_data, of_mark);
        }
        let seen = match mark.read.slice(..).get_mapped_range() {
            Ok(view) => u32::from_le_bytes([view[0], view[1], view[2], view[3]]),
            Err(e) => {
                give_back();
                bail!("the readback's mark could not be read: {e}");
            }
        };
        mark.read.unmap();
        if seen != expected {
            staging.unmap();
            let said = self.check().err().map(|e| format!("; the device said: {e}")).unwrap_or_default();
            bail!(
                "the GPU did not run the work it was given: the copy back that came with this readback never \
                 happened (its mark reads {seen} where {expected} was written), so its values are not read. \
                 A GPU that failed earlier work can ignore what follows (on macOS, without telling){said}"
            );
        }
        let out = match data.get_mapped_range() {
            Ok(view) => bytemuck::cast_slice::<u8, f32>(&view).to_vec(),
            Err(e) => {
                staging.unmap();
                bail!("the GPU's results could not be read: {e}");
            }
        };
        staging.unmap();
        drop(mark);
        self.check()?;
        Ok(out)
    }
}

/// A readback's mark where there is no `Context`, the UI app's own passes on
/// the window's device: `new` writes a number the GPU copies back in the
/// command buffer `copy` adds it to, the data's own, and `map_and_check`
/// maps the data, waits, and says whether that command buffer ran (the
/// module's text).
#[derive(Debug)]
pub struct Mark {
    expected: u32,
    source: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Mark {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let expected = NEXT.fetch_add(1, Ordering::Relaxed).max(1);
        let buffer = |label, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 4, usage, mapped_at_creation: false });
        let source = buffer("readback mark", wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
        let read = buffer("readback mark, read back", wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        queue.write_buffer(&source, 0, &expected.to_le_bytes());
        Self { expected, source, read }
    }

    /// Into the encoder that copies the data back, before it is submitted.
    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_buffer_to_buffer(&self.source, 0, &self.read, 0, 4);
    }

    /// Map `data` (whose copy was submitted with this mark), wait for the
    /// device, and check both: `Ok` once `data` is mapped and the mark
    /// arrived, the caller then reading `data` and unmapping it; an error,
    /// `data` left unmapped, where the GPU did not run that work.
    pub fn map_and_check(&self, device: &wgpu::Device, data: &wgpu::BufferSlice<'_>) -> Result<()> {
        let (tx, rx) = std::sync::mpsc::channel::<(bool, Result<(), wgpu::BufferAsyncError>)>();
        let to = tx.clone();
        data.map_async(wgpu::MapMode::Read, move |r| {
            let _ = to.send((true, r));
        });
        self.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send((false, r));
        });
        let waited = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
        let (mut of_data, mut of_mark) = (None, None);
        for (is_data, r) in rx.try_iter() {
            if is_data { of_data = Some(r) } else { of_mark = Some(r) }
        }
        let (data_mapped, mark_mapped) = (matches!(of_data, Some(Ok(()))), matches!(of_mark, Some(Ok(()))));
        let seen = if mark_mapped {
            let seen = self.read.slice(..).get_mapped_range().ok().map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
            self.read.unmap();
            seen
        } else {
            None
        };
        let failed = |why: String| {
            if data_mapped {
                data.buffer().unmap();
            }
            Err(anyhow!(why))
        };
        if let Err(e) = waited {
            return failed(format!("waiting for the GPU failed ({e}): its results are not read"));
        }
        if !(data_mapped && mark_mapped) {
            return failed(format!("the GPU's results could not be read back (the data {of_data:?}, the mark {of_mark:?})"));
        }
        if seen != Some(self.expected) {
            return failed(format!(
                "the GPU did not run the work it was given: the copy back that came with this readback never happened \
                 (its mark reads {seen:?} where {} was written), so its values are not read. A GPU that failed earlier \
                 work can ignore what follows (on macOS, without telling)",
                self.expected
            ));
        }
        Ok(())
    }
}

/// The tests' GPU: one device for the whole test process, and its work one
/// test at a time.
///
/// Each test opened a device of its own, and cargo runs tests side by side,
/// so a dozen devices worked one GPU at once. On a strong GPU that is only
/// slow; on a weak one (GitHub's Intel Mac) a failure in one test's work
/// spilled into every test then running (`notes/2026-12-04_gpu_failures`).
/// A test takes the turn with its device and keeps it until its thread ends
/// (cargo runs each test on a thread of its own), so the other GPU tests wait
/// while the CPU's tests go on.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

    use super::Context;

    static TURN: Mutex<()> = Mutex::new(());
    static OPENED: OnceLock<Result<(Arc<Context>, wgpu::AdapterInfo), String>> = OnceLock::new();

    thread_local! {
        static HELD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
    }

    /// The device and the turn, held until this test's thread ends: `None`
    /// without a GPU, or on a software adapter unless `software` (see
    /// `Context::with_functions_of_its_own`).
    pub(crate) fn gpu(software: bool) -> Option<Arc<Context>> {
        HELD.with(|held| {
            if held.borrow().is_none() {
                *held.borrow_mut() = Some(TURN.lock().unwrap_or_else(|p| p.into_inner()));
            }
        });
        match OPENED.get_or_init(Context::open) {
            Ok((context, info)) if software || info.device_type != wgpu::DeviceType::Cpu => {
                // What one test left unsaid is not the next one's.
                let _ = context.check();
                Some(context.clone())
            }
            Ok((_, info)) => {
                eprintln!("a software adapter ({}): its shader functions are approximations, nothing compared", info.name);
                None
            }
            Err(e) => {
                eprintln!("no GPU, skipped: {e}");
                None
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn buffers(ctx: &Context) -> (wgpu::Buffer, wgpu::Buffer) {
        let src = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("data"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue.write_buffer(&src, 0, bytemuck::cast_slice(&[1.5f32, 2.5, 3.5, 4.5]));
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("data, read back"),
            size: 16,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (src, staging)
    }

    /// A readback whose copy the GPU did not run is refused, not read: here the
    /// data's copy runs and the mark's is left out, as a skipped command
    /// buffer would leave it; with both, the data comes back.
    #[test]
    fn a_readback_the_gpu_did_not_run_is_refused() {
        let Some(ctx) = testing::gpu(true) else { return };
        let (src, staging) = buffers(&ctx);
        let mark = Mark::new(&ctx.device, &ctx.queue);
        let mut encoder = ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&src, 0, &staging, 0, 16);
        ctx.queue.submit([encoder.finish()]);
        let e = mark.map_and_check(&ctx.device, &staging.slice(..)).unwrap_err();
        assert!(e.to_string().contains("did not run"), "{e}");

        let mark = Mark::new(&ctx.device, &ctx.queue);
        let mut encoder = ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&src, 0, &staging, 0, 16);
        mark.copy(&mut encoder);
        ctx.queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        mark.map_and_check(&ctx.device, &slice).unwrap();
        let got = bytemuck::cast_slice::<u8, f32>(&slice.get_mapped_range().unwrap()).to_vec();
        staging.unmap();
        assert_eq!(got, vec![1.5, 2.5, 3.5, 4.5]);
        assert_eq!(ctx.read_f32(&src, &staging, 4).unwrap(), vec![1.5, 2.5, 3.5, 4.5]);
    }

    /// An error the GPU reports with nobody to catch it is said by the next
    /// readback, once, and the readback's values are not given.
    #[test]
    fn an_error_the_gpu_reports_is_said_at_the_next_readback() {
        let Some(ctx) = testing::gpu(true) else { return };
        let (src, staging) = buffers(&ctx);
        // Mapped both ways: wgpu refuses it, and nobody asked to be told.
        let _refused = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("refused"),
            size: 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE,
            mapped_at_creation: false,
        });
        let e = ctx.read_f32(&src, &staging, 4).unwrap_err();
        assert!(e.to_string().contains("the GPU reported an error"), "{e}");
        assert_eq!(ctx.read_f32(&src, &staging, 4).unwrap(), vec![1.5, 2.5, 3.5, 4.5]);
    }
}
