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
//! The mark cannot see a compute pass cut short *before* a readback that then
//! runs, its results missing from data copied back faithfully. macOS does it:
//! a process that keeps the GPU from the screen has a command buffer aborted
//! ("Impacting Interactivity" in the system's log), the threads not reached
//! write nothing, the rest of the command buffer runs, and wgpu reports
//! nothing (`notes/2026-12-11_gpu_relief_profiles/mac/`). So the thermal
//! model's passes count their threads (`Tally`): each thread that ran to its
//! end adds itself to a count in workgroup memory, and after a barrier the
//! workgroup's first thread adds the workgroup's count to the tally (one
//! atomic in global memory a workgroup: one a thread cost a tenth of the time
//! of passes of cheap threads); the host records what it gave, and every
//! readback here also checks every tally kept on its context. A pass computed
//! again at no cost is given again until every thread of it has run
//! (`until_finished`); a shortfall in what a stepped state depends on is an
//! error at every readback until that state is given anew
//! (`notes/2026-12-11_gpu_passes_counted/`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use anyhow::{Result, anyhow, bail};

#[derive(Debug)]
pub struct Context {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// What the device said through its callbacks, until a readback says it.
    faults: Arc<Faults>,
    /// The readbacks' mark, one readback at a time on this context.
    mark: Mutex<Counter>,
    /// The tallies of the passes given on this context, checked at every readback.
    tallies: Mutex<Vec<Weak<TallyInner>>>,
    /// The submissions made through `submit` and not yet waited for, oldest first.
    pending: Mutex<std::collections::VecDeque<wgpu::SubmissionIndex>>,
}

/// The submissions of a context's `submit` that wait on its queue, between this and twice this: at twice, the
/// oldest half is waited for.
/// Each holds memory until it has run, about 3.8 MB a step of a crater body on an RTX 5080: a script stepping
/// faster than the GPU and reading back once a cycle of 5850 steps held 22 GB a process (the home PC, 11 December
/// 2026). And a long queue is what macOS cuts short (the module's text).
pub const IN_FLIGHT: usize = 32;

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
        Arc::new(Self {
            device,
            queue,
            faults,
            mark: Mutex::new(Counter { value: 0, source, read }),
            tallies: Mutex::new(Vec::new()),
            pending: Mutex::new(std::collections::VecDeque::new()),
        })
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

    /// `commands` submitted, at most `IN_FLIGHT` of the submissions made here waiting on the queue: past that,
    /// the oldest is waited for. A script may step a GPU faster than it runs; this keeps what waits, and the
    /// memory it holds, bounded. A wait that fails is said at the next readback.
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        let index = self.queue.submit([commands]);
        // In batches: at twice the bound, the oldest half waited for at once, so that the host stops once every
        // `IN_FLIGHT` submissions and the queue never runs dry (a wait at every submission past the bound cost
        // the GPU stepper 3 per cent on an M-series laptop).
        let wait_for = {
            let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            pending.push_back(index);
            if pending.len() >= 2 * IN_FLIGHT { pending.drain(..IN_FLIGHT).last() } else { None }
        };
        if let Some(i) = wait_for
            && let Err(e) = self.device.poll(wgpu::PollType::Wait { submission_index: Some(i), timeout: None })
        {
            self.faults.record(format!("waiting for the GPU failed ({e})"), false);
        }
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
        self.pending.lock().unwrap_or_else(|p| p.into_inner()).clear();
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
        // What the data came from: every pass counted on this context ran whole (the module's text).
        self.verify_all()?;
        Ok(out)
    }

    /// The tallies on this context that are still kept, the others forgotten.
    fn live_tallies(&self) -> Vec<Arc<TallyInner>> {
        let mut list = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        list.retain(|w| w.strong_count() > 0);
        list.iter().filter_map(Weak::upgrade).collect()
    }

    /// The counts of `tallies` read back, one `Vec` a tally. Blocking: what was given before is done when this
    /// returns. A GPU that ignores the copy leaves the counts at 0, which is short of anything given.
    fn read_counts(&self, tallies: &[Arc<TallyInner>]) -> Result<Vec<Vec<u32>>> {
        let total: u64 = tallies.iter().map(|t| t.blocks * t.lanes).sum();
        if total == 0 {
            return Ok(Vec::new());
        }
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tallies, read back"),
            size: 4 * total,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("tallies") });
        let mut at = 0;
        for t in tallies {
            encoder.copy_buffer_to_buffer(&t.buffer, 0, &staging, 4 * at, 4 * t.blocks * t.lanes);
            at += t.blocks * t.lanes;
        }
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if let Err(e) = self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }) {
            bail!("waiting for the GPU failed ({e}): its results are not read");
        }
        self.pending.lock().unwrap_or_else(|p| p.into_inner()).clear();
        match rx.try_recv() {
            Ok(Ok(())) => {}
            other => bail!("the GPU's counts of its threads could not be read back ({other:?})"),
        }
        let flat: Vec<u32> = match staging.slice(..).get_mapped_range() {
            Ok(view) => bytemuck::cast_slice::<u8, u32>(&view).to_vec(),
            Err(e) => {
                staging.unmap();
                bail!("the GPU's counts of its threads could not be read: {e}");
            }
        };
        staging.unmap();
        let mut out = Vec::with_capacity(tallies.len());
        let mut at = 0;
        for t in tallies {
            let (blocks, lanes) = (t.blocks as usize, t.lanes as usize);
            let rows = &flat[at..at + blocks * lanes];
            // A count's words summed, wrapping as the GPU's counts do.
            out.push((0..blocks).map(|b| (0..lanes).fold(0u32, |sum, l| sum.wrapping_add(rows[l * blocks + b]))).collect());
            at += blocks * lanes;
        }
        Ok(out)
    }

    /// Every tally kept on this context against what was given (a readback, a wait): an error naming those whose
    /// threads did not all run, which each keeps until it is cleared.
    pub fn verify_all(&self) -> Result<()> {
        let tallies = self.live_tallies();
        let known: Vec<String> = tallies.iter().filter_map(|t| t.state.lock().unwrap_or_else(|p| p.into_inner()).failed.clone()).collect();
        if !known.is_empty() {
            bail!("{}", known.join("; "));
        }
        let counts = self.read_counts(&tallies)?;
        let mut short = Vec::new();
        for (t, c) in tallies.iter().zip(&counts) {
            let found = t.short(c);
            let mut state = t.state.lock().unwrap_or_else(|p| p.into_inner());
            match found {
                Some(why) => {
                    state.failed = Some(why.clone());
                    short.push(why);
                }
                None => state.unchecked = false,
            }
        }
        if short.is_empty() { Ok(()) } else { bail!("{}", short.join("; ")) }
    }

    /// What is short of what was given on each of `tallies` since it was cleared (a readback, a wait): the index
    /// and the shortfall of each that is short. Not kept: the caller decides.
    fn shortfalls(&self, tallies: &[&Tally]) -> Result<Vec<(usize, String)>> {
        let inners: Vec<Arc<TallyInner>> = tallies.iter().map(|t| t.inner.clone()).collect();
        let counts = self.read_counts(&inners)?;
        let mut short = Vec::new();
        for (k, (t, c)) in inners.iter().zip(&counts).enumerate() {
            match t.short(c) {
                Some(why) => short.push((k, why)),
                None => t.state.lock().unwrap_or_else(|p| p.into_inner()).unchecked = false,
            }
        }
        Ok(short)
    }

    /// Whether every thread given on `tally` since it was cleared has run (a readback, a wait). A shortfall is
    /// not kept: the caller gives the passes again (`until_finished`).
    pub fn finished(&self, tally: &Tally) -> Result<bool> {
        Ok(self.shortfalls(&[tally])?.is_empty())
    }

    /// `give`'s passes, counted on `tallies`, given until every thread of them has run: the tallies cleared, the
    /// passes given (`give` records them on the tallies), the counts read back (a wait: what was given is done
    /// when this returns), and given again after a pause that grows where a thread did not run; an error after
    /// `TALLY_TRIES`. The number of tries past the first.
    pub fn until_finished(&self, tallies: &[&Tally], what: &str, mut give: impl FnMut() -> Result<()>) -> Result<usize> {
        // Passes given on them before and not checked (a stepping loop's, on a tally that serves both): checked
        // before their counts are cleared, and a shortfall kept, since what they computed was used.
        let unchecked: Vec<&Tally> = tallies.iter().copied().filter(|t| t.inner.state.lock().unwrap_or_else(|p| p.into_inner()).unchecked).collect();
        if !unchecked.is_empty() {
            let short = self.shortfalls(&unchecked)?;
            if !short.is_empty() {
                for (k, why) in &short {
                    unchecked[*k].inner.state.lock().unwrap_or_else(|p| p.into_inner()).failed = Some(why.clone());
                }
                bail!("{}", short.into_iter().map(|(_, why)| why).collect::<Vec<_>>().join("; "));
            }
        }
        for tries in 0..TALLY_TRIES {
            if tries > 0 {
                std::thread::sleep(std::time::Duration::from_millis(TALLY_PAUSE_MS * 3u64.pow(tries as u32 - 1)));
            }
            for t in tallies {
                t.clear();
            }
            give()?;
            if self.shortfalls(tallies)?.is_empty() {
                return Ok(tries);
            }
        }
        bail!(
            "the GPU did not finish {what} in {TALLY_TRIES} tries: something stops its passes before their end (on macOS, a \
             process that keeps the GPU from the screen has its work cut short)"
        )
    }
}

/// Threads a count of a `Tally`: the shaders' `>> 10u`.
pub const TALLY_BLOCK: u64 = 1 << 10;
/// The words a count of a tally made by `Tally::by_thread` is spread over, for passes whose threads each add
/// themselves: thread `i` adds to `tally[((i >> 5u) & 31u) * (arrayLength(&tally) >> 5u) + (i >> 10u)]`, so that each
/// run of 32 threads of a count shares one word, each word on its own line, and the host sums them. On an RTX 5080
/// that costs the GPU stepper nothing measurable (14.75 ms a step against 14.79 without counts). One word for a
/// count's 1024 threads cost it 3.6 to 5.1 per cent of a step there, and a word a thread 7.8 to 9.3; on an M-series
/// GPU all three are within 0.4 per cent. A pass that counts a workgroup at a time adds to the first word of its
/// count, `tally[w >> 4u]`, on such a tally as on any other.
pub const TALLY_LANES: u64 = 32;
/// Times `until_finished` gives a pass before its not finishing is an error, and the pause before the first new
/// try (ms), three times longer before each next: 5 ms to 3.6 s, 5.5 s in all. Three tries at once were seen cut
/// short within a fifth of a second; with the pauses, a burst of three was mended at the fourth.
pub const TALLY_TRIES: usize = 8;
const TALLY_PAUSE_MS: u64 = 5;

/// The threads of a set of passes that ran to their end, counted on the GPU, against those given (the module's
/// text). A shader binds `buffer()` as `array<atomic<u32>>`; each of its threads that ran to its end, after its
/// last store, adds itself to a count of its workgroup, and the workgroup's first thread then adds that count to
/// `tally[w >> 4u]`, `w` the workgroup's index in its dispatch (16 workgroups of 64: 1024 threads a count). Where
/// a workgroup's barrier costs more than the atomics it saves (the stepper's columns), each thread adds itself, to
/// a tally made by `by_thread`, whose counts are spread over `TALLY_LANES` words. A dispatch counts its own threads
/// from 0; the host records each pass with `given` (all the tally's threads) or `given_range(0, n)` (a dispatch of
/// `n`). Its context checks it at every readback while it is kept.
#[derive(Debug)]
pub struct Tally {
    inner: Arc<TallyInner>,
}

#[derive(Debug)]
struct TallyInner {
    what: String,
    threads: u64,
    blocks: u64,
    /// The words a count is spread over (`TALLY_LANES` for `Tally::by_thread`, else 1), the buffer `lanes` rows of
    /// `blocks` words.
    lanes: u64,
    buffer: wgpu::Buffer,
    queue: wgpu::Queue,
    state: Mutex<TallyState>,
}

#[derive(Debug, Default)]
struct TallyState {
    /// Passes over every thread given since the last clearing; the counts wrap as the GPU's do.
    full: u32,
    /// Threads given in passes over part of them, a count a block, where there were such passes.
    partial: Vec<u32>,
    /// What a check found short, kept until `clear`: what was computed after depends on it.
    failed: Option<String>,
    /// Passes given since the counts were last found whole.
    unchecked: bool,
}

impl TallyInner {
    /// The count each block should have reached.
    fn expected(&self, s: &TallyState, b: usize) -> u32 {
        let len = TALLY_BLOCK.min(self.threads - b as u64 * TALLY_BLOCK) as u32;
        s.full.wrapping_mul(len).wrapping_add(s.partial.get(b).copied().unwrap_or(0))
    }

    /// What is short in `counts`, if anything.
    fn short(&self, counts: &[u32]) -> Option<String> {
        let s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let (mut missing, mut given) = (0u64, 0u64);
        for (b, &c) in counts.iter().enumerate().take(self.blocks as usize) {
            let e = self.expected(&s, b);
            if c != e {
                missing += (e.wrapping_sub(c)) as u64;
            }
            given += e as u64;
        }
        (missing > 0).then(|| {
            format!(
                "the GPU did not finish {}: {missing} of the {given} threads given did not run (on macOS, a process that keeps \
                 the GPU from the screen has its work cut short, and nothing else says so); its results are not read",
                self.what
            )
        })
    }
}

impl Tally {
    /// A tally of `threads` threads, the index space of the passes it counts, named `what` in the errors, kept
    /// with `ctx` and checked at its readbacks.
    pub fn new(ctx: &Context, what: impl Into<String>, threads: u64) -> Self {
        Self::with_lanes(ctx, what, threads, 1)
    }

    /// A tally for passes whose threads each count themselves: each count spread over `TALLY_LANES` words, which
    /// its shaders address as the constant says. Passes counted a workgroup at a time can share it.
    pub fn by_thread(ctx: &Context, what: impl Into<String>, threads: u64) -> Self {
        Self::with_lanes(ctx, what, threads, TALLY_LANES)
    }

    fn with_lanes(ctx: &Context, what: impl Into<String>, threads: u64, lanes: u64) -> Self {
        let blocks = threads.div_ceil(TALLY_BLOCK).max(1);
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tally"),
            size: 4 * blocks * lanes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let inner = Arc::new(TallyInner { what: what.into(), threads, blocks, lanes, buffer, queue: ctx.queue.clone(), state: Mutex::default() });
        ctx.tallies.lock().unwrap_or_else(|p| p.into_inner()).push(Arc::downgrade(&inner));
        Self { inner }
    }

    /// The counts, for a shader's binding.
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.inner.buffer
    }

    pub fn threads(&self) -> u64 {
        self.inner.threads
    }

    /// One pass over every thread given.
    pub fn given(&self) {
        let mut s = self.inner.state.lock().unwrap_or_else(|p| p.into_inner());
        s.full = s.full.wrapping_add(1);
        s.unchecked = true;
    }

    /// One pass over the threads `first..end` given.
    pub fn given_range(&self, first: u64, end: u64) {
        let end = end.min(self.inner.threads);
        if first == 0 && end == self.inner.threads {
            return self.given();
        }
        let mut s = self.inner.state.lock().unwrap_or_else(|p| p.into_inner());
        s.unchecked = true;
        if s.partial.is_empty() {
            s.partial = vec![0; self.inner.blocks as usize];
        }
        let mut at = first;
        while at < end {
            let b = at / TALLY_BLOCK;
            let next = ((b + 1) * TALLY_BLOCK).min(end);
            s.partial[b as usize] = s.partial[b as usize].wrapping_add((next - at) as u32);
            at = next;
        }
    }

    /// The counts and what was given set to 0, a failure forgotten: before a pass that is given again, or when the
    /// state a stepper's passes change is given anew. The counts are cleared before the next submission.
    pub fn clear(&self) {
        self.inner.queue.write_buffer(&self.inner.buffer, 0, &vec![0u8; 4 * (self.inner.blocks * self.inner.lanes) as usize]);
        *self.inner.state.lock().unwrap_or_else(|p| p.into_inner()) = TallyState::default();
    }

    /// Whether a check found it short since it was last cleared.
    pub fn failed(&self) -> bool {
        self.inner.state.lock().unwrap_or_else(|p| p.into_inner()).failed.is_some()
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

    /// A pass of `threads` threads that writes `i + 1` at each and counts itself, given `groups` workgroups of 64.
    fn counting_pass(ctx: &Context, tally: &Tally, out: &wgpu::Buffer, threads: u32, groups: u32) {
        counting_pass_as(ctx, tally, out, threads, groups, Counted::Thread)
    }

    /// How a test pass counts its threads.
    #[derive(Clone, Copy)]
    enum Counted {
        /// A thread at a time, on one word a count.
        Thread,
        /// A thread at a time, on the words a count of a `Tally::by_thread` is spread over (as the stepper's).
        ThreadSpread,
        /// A workgroup at a time (as the other passes of the thermal model: a count in workgroup memory, added to the
        /// tally by the workgroup's first thread after a barrier).
        Workgroup,
    }

    /// `counting_pass`, its threads counted as `counted` says.
    fn counting_pass_as(ctx: &Context, tally: &Tally, out: &wgpu::Buffer, threads: u32, groups: u32, counted: Counted) {
        let by_thread = "@group(0) @binding(0) var<storage, read_write> out: array<f32>;
             @group(0) @binding(1) var<storage, read_write> tally: array<atomic<u32>>;
             @group(0) @binding(2) var<uniform> n: vec4<u32>;
             @compute @workgroup_size(64)
             fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
                 let i = gid.x;
                 if (i >= n.x) { return; }
                 out[i] = f32(i + 1u);
                 atomicAdd(&tally[i >> 10u], 1u);
             }";
        let by_thread_spread = by_thread.replace("atomicAdd(&tally[i >> 10u], 1u);", "atomicAdd(&tally[((i >> 5u) & 31u) * (arrayLength(&tally) >> 5u) + (i >> 10u)], 1u);");
        let by_group = "@group(0) @binding(0) var<storage, read_write> out: array<f32>;
             @group(0) @binding(1) var<storage, read_write> tally: array<atomic<u32>>;
             @group(0) @binding(2) var<uniform> n: vec4<u32>;
             var<workgroup> tally_here: atomic<u32>;
             fn main_counted(gid: vec3<u32>) -> bool {
                 let i = gid.x;
                 if (i >= n.x) { return false; }
                 out[i] = f32(i + 1u);
                 return true;
             }
             @compute @workgroup_size(64)
             fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) tally_li: u32,
                     @builtin(workgroup_id) tally_wid: vec3<u32>, @builtin(num_workgroups) tally_nwg: vec3<u32>) {
                 if (main_counted(gid)) {
                     atomicAdd(&tally_here, 1u);
                 }
                 workgroupBarrier();
                 if (tally_li == 0u) {
                     let ran = atomicLoad(&tally_here);
                     if (ran > 0u) {
                         atomicAdd(&tally[(tally_wid.y * tally_nwg.x + tally_wid.x) >> 4u], ran);
                     }
                 }
             }";
        let module = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("counting"),
            source: wgpu::ShaderSource::Wgsl(match counted {
                Counted::Thread => by_thread.into(),
                Counted::ThreadSpread => by_thread_spread.into(),
                Counted::Workgroup => by_group.into(),
            }),
        });
        let pipeline = ctx.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("counting"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let n = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("n"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue.write_buffer(&n, 0, bytemuck::cast_slice(&[threads, 0, 0, 0]));
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("counting"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tally.buffer().as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: n.as_entire_binding() },
            ],
        });
        let mut encoder = ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, Some(&bind), &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        ctx.queue.submit([encoder.finish()]);
    }

    /// A pass cut short, as macOS cuts one (`notes/2026-12-11_gpu_relief_profiles/mac/`): its threads past where it
    /// stopped write nothing and nothing says so; here it is given fewer workgroups than its threads need. Its
    /// count is short: `finished` says so, and every readback on the context is refused, also of data the pass
    /// did not touch, until the tally is cleared. A whole pass, a partial one recorded as such, and passes given
    /// again by `until_finished` are not.
    #[test]
    fn a_pass_cut_short_is_told_by_its_count() {
        let Some(ctx) = testing::gpu(true) else { return };
        let (src, staging) = buffers(&ctx);
        let threads = 2500u32;
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out"),
            size: 4 * threads as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let back = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out, read back"),
            size: 4 * threads as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let tally = Tally::new(&ctx, "the counting pass", threads as u64);
        let whole = (threads as u64).div_ceil(64) as u32;

        // Whole, twice: the counts are what was given.
        for _ in 0..2 {
            counting_pass(&ctx, &tally, &out, threads, whole);
            tally.given();
        }
        assert!(ctx.finished(&tally).unwrap());
        let got = ctx.read_f32(&out, &back, threads as u64).unwrap();
        assert!(got.iter().enumerate().all(|(i, v)| *v == (i + 1) as f32));

        // Cut short: 20 workgroups of the 40 its 2500 threads need, counted a thread at a time.
        counting_pass(&ctx, &tally, &out, threads, 20);
        tally.given();
        assert!(!ctx.finished(&tally).unwrap());
        let e = ctx.read_f32(&src, &staging, 4).unwrap_err();
        assert!(e.to_string().contains("the GPU did not finish the counting pass") && e.to_string().contains("1220 of the 7500 threads"), "{e}");
        // Kept: refused again without a new pass, until cleared.
        assert!(ctx.read_f32(&src, &staging, 4).is_err());
        assert!(tally.failed());
        tally.clear();
        assert_eq!(ctx.read_f32(&src, &staging, 4).unwrap(), vec![1.5, 2.5, 3.5, 4.5]);

        // Counted a workgroup at a time, as most passes are: whole, whole over part of the threads, and cut short.
        counting_pass_as(&ctx, &tally, &out, threads, whole, Counted::Workgroup);
        tally.given();
        counting_pass_as(&ctx, &tally, &out, 1100, 18, Counted::Workgroup);
        tally.given_range(0, 1100);
        assert!(ctx.finished(&tally).unwrap());
        counting_pass_as(&ctx, &tally, &out, threads, 20, Counted::Workgroup);
        tally.given();
        assert!(!ctx.finished(&tally).unwrap());
        let e = ctx.read_f32(&src, &staging, 4).unwrap_err();
        assert!(e.to_string().contains("1220 of the 6100 threads"), "{e}");
        tally.clear();

        // A tally whose counts are spread over words, as the stepper's: its threads counted a thread at a time on
        // the spread words, and a workgroup at a time on the first word of each count, as the stepper's sunlight
        // pass shares it; whole, over part of the threads, and cut short.
        let spread = Tally::by_thread(&ctx, "the spread counting pass", threads as u64);
        counting_pass_as(&ctx, &spread, &out, threads, whole, Counted::ThreadSpread);
        spread.given();
        counting_pass_as(&ctx, &spread, &out, threads, whole, Counted::Workgroup);
        spread.given();
        counting_pass_as(&ctx, &spread, &out, 1100, 18, Counted::ThreadSpread);
        spread.given_range(0, 1100);
        assert!(ctx.finished(&spread).unwrap());
        counting_pass_as(&ctx, &spread, &out, threads, 20, Counted::ThreadSpread);
        spread.given();
        assert!(!ctx.finished(&spread).unwrap());
        let e = ctx.read_f32(&src, &staging, 4).unwrap_err();
        assert!(e.to_string().contains("the GPU did not finish the spread counting pass") && e.to_string().contains("1220 of the 8600 threads"), "{e}");
        spread.clear();
        drop(spread);

        // A pass over part of the threads, recorded as such, is whole.
        counting_pass(&ctx, &tally, &out, 1100, 18);
        tally.given_range(0, 1100);
        assert!(ctx.finished(&tally).unwrap());
        ctx.verify_all().unwrap();

        // Given again until whole: a first try cut short, the second whole.
        let mut tries = 0;
        let redone = ctx
            .until_finished(&[&tally], "the counting pass", || {
                counting_pass(&ctx, &tally, &out, threads, if tries == 0 { 7 } else { whole });
                tally.given();
                tries += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!((redone, tries), (1, 2));
        ctx.verify_all().unwrap();
        // Never whole: an error, not values.
        let e = ctx
            .until_finished(&[&tally], "the counting pass", || {
                counting_pass(&ctx, &tally, &out, threads, 1);
                tally.given();
                Ok(())
            })
            .unwrap_err();
        assert!(e.to_string().contains("did not finish the counting pass in 8 tries"), "{e}");
        tally.clear();
        // Passes given in a loop and not checked, one of them cut short, then the same tally used for a pass given
        // until whole: the shortfall is said, not cleared away with the counts.
        counting_pass(&ctx, &tally, &out, threads, whole);
        tally.given();
        counting_pass(&ctx, &tally, &out, threads, 3);
        tally.given();
        let e = ctx.until_finished(&[&tally], "the counting pass", || Ok(())).unwrap_err();
        assert!(e.to_string().contains("the GPU did not finish the counting pass"), "{e}");
        assert!(tally.failed());
        tally.clear();
        // A tally no longer kept is no longer checked.
        let gone = Tally::new(&ctx, "a pass no longer kept", 64);
        gone.given();
        drop(gone);
        ctx.verify_all().unwrap();
    }
}
