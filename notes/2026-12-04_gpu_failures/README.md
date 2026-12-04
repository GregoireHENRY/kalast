# A GPU that fails its work without saying so

4 December 2026. Greg, of the v0.5.16 release's failed Intel-Mac job: "please find the issue and fix it".

## In short

- **The runner's GPU is an "Apple Paravirtualized Graphics Device"**, Metal 2, 64 MB of VRAM, in a virtual machine
  (GitHub's `macos-15-intel`, an i7-8700B); wgpu takes it for a discrete GPU with buffers up to 1 GiB. **On it the
  failure is rare.** Twelve runs of the same tests on a fresh runner all passed: the library as the release runs it
  three times, the GPU tests three times side by side and three times one at a time, the relief alone, the stepper
  alone, and once under Metal's API validation, which found no misuse. macOS logged nothing about the GPU in them
  but compiler warnings. The failed attempt's machine and its log are gone, so what its GPU did cannot be read.
  Its signature, every GPU test still running slowing at once and reading zeros, and a fresh runner passing, is a GPU
  that stopped running the process's work, not a shader that fails by itself: the relief's day test, the last to
  pass before it, steps 6,144 columns of 24 layers in under 10 MB of buffers, and the relief's two GPU tests take
  3 s alone on that GPU and passed in every run among the rest.

- **kalast read back values the GPU never computed, and gave them as results.** wgpu 30's Metal backend counts a
  command buffer that ended in error as completed (`wgpu-hal-30.0.1/src/metal/mod.rs`, `Fence::get_latest`:
  `MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error`), so nothing reports it; and
  `gpu::Context::read_f32` ignored the map's result and the wait's result. A copy back the GPU never ran mapped
  fine and returned the staging buffer as it stood: zeros, or the previous readback's values. That is what the
  release's tests read: temperatures near 0 K.
- **Now every readback is checked, and fails with an error rather than give such values** (a `RuntimeError` in
  Python). The map's and the wait's results are taken; a lost device and, on a device kalast opens itself, the
  errors wgpu reports with nobody to catch them are kept and said at the next readback; and each readback carries
  a mark: the host writes a new number, the GPU copies it back in the same command buffer as the data, and a
  readback whose mark is not that number was not run. The same check is in the UI app's blocking readbacks
  (`gpu::Mark`): the facets' lit fractions, the hemicube's view factors, the ray-traced shadows, the horizon, the
  thermal image, the facet ids, the response and the reference.
- **The tests share one GPU device and take turns on it.** Each test opened a device of its own, and cargo ran
  them side by side: on the runner up to four devices on one GPU at once, as many as its cores.
- **With the fix, on the same runner** (run 47377402094): the release's tests three times, the GPU tests four
  times, the library once under Metal's API validation, all passed, and macOS logged nothing about the GPU.
- **Cost:** a readback carries one more copy of 4 bytes and its map, in the same command buffer and the same wait.
  Timed here it is lost in the readback's own spread: `GpuStepper.surface()` of 40 × 200,000 temperatures (32 MB)
  2.5 to 3.3 ms with the module before the fix and 2.9 to 3.6 ms with it, of 24 × 1,000 0.21 to 0.31 ms both
  (medians of 20 and 200 calls, three pairs of processes in turn, the laptop's load varying). The GPU loop reads
  nothing back between its steps, so a run's pace is unchanged. The library's tests take 13 s here in single
  precision and 14 s in double, the GPU's taking turns. On the runner they took 89 to 125 s, against 72 to 78 s
  before (other machines, so partly their spread): there the GPU's tests run one after the other, 46 s in all,
  and while one runs those waiting for their turn hold cargo's other test threads. If that time matters more
  than the precaution, the turns can go and the shared device stay; the test that provokes an error would then
  need a device of its own.

## The release's failed job

Release run 47359622709, attempt 1, `executable macos-x86_64`, runner image macos-15-intel 20260824.0482.1, the
same image as the rehearsal that passed an hour before (run 47353119406):

- 525 tests passed and 9 failed, all of `tpm::gpu_stepper`'s stepping tests and `gpu_craters::a_turn_on_the_gpu_is_the_cpus`:
  the GPU's temperatures near 0 K ("explicit: 368.5629 K between the GPU and the CPU"; "rkc: -270 K on the GPU for
  0.0054016113 K on the CPU").
- The 15 GPU tests before them passed at the rehearsal's pace (15:24:38 to 15:24:46). From 15:24:46, just after
  `gpu_relief::a_day_on_the_gpu_is_the_cpus` passed, every GPU test still running crawled (over 60 s each, where
  the rehearsal's took 2 to 44 s) and read zeros. The suite took 320 s against 76 s.
- Attempt 2, on another runner, passed, and the release went out.

## On the runner (diagnosis run 47370418875)

A temporary workflow (`.github/workflows/gpu-diagnose.yml`, on GitHub's main from `4212352` to `f2fde37`, then
with the fix from `34ef609` to `ed51a5c`, removed) on `macos-15-intel`, image 20260824.0482.1 as the release's:

| Run | What | Result | Time |
|---|---|---|--:|
| A1 to A3 | `cargo test --release --lib --no-default-features`, as the release | 534 of 534 each | 78, 75, 72 s |
| B1 to B3 | the GPU tests (`tpm::gpu`), cargo's threads | 24 of 24 each | 40, 41, 43 s |
| C1 to C3 | the GPU tests, one thread | 24 of 24 each | 49, 52, 46 s |
| D | the relief's GPU tests alone | 2 of 2 | 3 s |
| E | the stepper's GPU tests alone | 9 of 9 | 34 s |
| F | the GPU tests with `MTL_DEBUG_LAYER=1` (Metal's API validation) | 24 of 24, no validation message | 45 s |

After each run: `log show` since its start on Metal, IOGPU, the GPU drivers and the test process's errors. Only
Metal compiler warnings (37, their text private) and, once, `libCoreFSCache` failing to open a cache file.

The machine: macOS 15.7.9, Intel Core i7-8700B, `system_profiler`: "Apple Paravirtualized Graphics Device", VRAM
(Total) 64 MB, vendor Apple (0x106b), device 0xeeee, Metal 2; wgpu 30: `Apple Paravirtual device`, `DiscreteGpu`,
Metal, `max_buffer_size` and `max_storage_buffer_binding_size` 1,073,741,824.

So the failure could not be made to come back, and what triggered it on the failed machine stays unknown. The fix
does not need it: a GPU that stops running work must not pass for one that ran it. The tests' turns are a
precaution, not a cure: cargo ran up to four GPU tests at once on the runner's four cores, each on a device of its
own, which is load no user's run puts on a GPU; but in the failed attempt the stop reached every test then running,
each on a device of its own, so a stop is not confined to a device, and sharing one changes nothing there.

## With the fix, on the runner (run 47377402094)

The same workflow, the fix applied on top of GitHub's main from a patch inside it (`git apply`, 18 files), on a
fresh `macos-15-intel` runner. `-- gpu` now also takes the two new tests in `gpu::tests` and four of the app's:

| Run | What | Result | Time |
|---|---|---|--:|
| A1 to A3 | `cargo test --release --lib --no-default-features`, as the release | 536 of 536 each | 125, 107, 89 s |
| B1 to B3 | the GPU tests (`-- gpu`), cargo's threads | 30 of 30 each | 43, 48, 49 s |
| C | the GPU tests, one thread, each line timed as its test ends | 30 of 30 | 46 s |
| F | the library with `MTL_DEBUG_LAYER=1` (Metal's API validation) | 536 of 536, no validation message | 90 s |

After each run, macOS logged nothing about the GPU but compiler warnings (left out by the workflow).

Where the GPU's time goes there (run C): two of the stepper's tests, 19.2 s and 12.1 s of the 46 s,
`changes_under_a_floats_spacing_add_up_on_the_gpu` (four schemes, 6,000 steps each, of 2 columns of 24 layers) and
`a_deep_layer_does_not_drift_on_the_gpu` (two schemes, 6,400 steps each, of 1 column of 81 layers); then the
craters' turn 3.0 s, the stepper on a ground with laws 2.0 s, the relief's day 1.8 s, the rest under 1.7 s each.

## The relief's tests and the dispatches

Neither changed. The relief's day test is not heavy for that GPU: 6,144 columns of 24 layers (12 facets, each a
periodic lattice of 512 triangles), under 10 MB of buffers, 1.8 s. The heaviest GPU work in the tests is the
stepper's two tests above: 24,000 and 12,800 submissions of a few cells, about 0.8 ms each there. Many short
command buffers, none long enough for a watchdog, and their number is what the tests measure (what a layer gains
in 6,000 steps under a float's spacing; a base's drift over 6,400), so they were left as they are. In the failed
attempt the GPU stopped as the stepper's tests began, these two among them, beside other GPU tests on devices of
their own; now they run one after the other on one device. Whether that load was the trigger, the runs cannot say.

## The fix

`src/gpu.rs`:

- `Context::read_f32` returns `Result`: the map's result, the wait's result, the mark, and what the device said.
  `GpuStepper::download` and `surface`, `GpuTpm::download` and `surface`, `GpuRadiance::compute`, and the
  craters', relief's, exchange's, observation's and roughness's readbacks pass it on; the Python bindings raise
  `RuntimeError` with the message.
- `Context::from_device` for a device made elsewhere (the window's, `sim.gpu_context()`): readbacks checked and a
  lost device said, the device's errors left to the app.
- `gpu::Mark` for readbacks without a `Context`: `Mark::new`, `copy` into the data's encoder, `map_and_check`.
  In the app's functions that return values and not `Result`, a failure is a panic with the message, not values:
  winit 0.30 on macOS catches a panic in the app's handler, stops its loop and raises it again once
  `pump_app_events` returns (`platform_impl/macos/event_loop.rs`, `stop_app_on_panic`, `resume_unwind`), and pyo3
  raises it in the script as `PanicException` from `app.step()`: the script stops with the message rather than
  the process aborting (read from winit's and pyo3's code, not provoked here).
- `gpu::testing`: one device for the test process, opened once, and a turn each test takes with it and keeps until
  its thread ends; the tests' `device()` helpers go through it.
- Two tests: a readback whose mark's copy did not run is refused (the data's copy runs, the mark's is left out, as
  a skipped command buffer leaves it); an error wgpu reports with nobody to catch it (a buffer mapped both ways)
  is said at the next readback, once.

Checked here: the library's tests 536 of 536 in single and in double precision (`--no-default-features`, one
ignored as before), the web crate on wasm32, the Python suite 67 of 67 against a copy of the package with the
new module (`tests/test_stubs.py` among them: no signature changed in Python).

## What is still not caught

- **A compute submission that failed before a readback that then ran.** The mark vouches for the readback's own
  command buffer. A step that failed earlier, its results missing, followed by work the GPU ran, reads back
  faithfully what is there. In the failed attempt the readbacks gave zeros, buffers the GPU never wrote: the later
  work went unrun as well, which is what the mark catches (`a_readback_the_gpu_did_not_run_is_refused`).
  Something cheap would be a mark per step, checked at the readback (a counter the last dispatch of each step
  increments); not done.
- **The app's readbacks that wait across frames** (the ray tracer's pending passes, the penumbra's frame-to-frame
  answer, photometry, the telescope, occlusion, the stretch, GPU timings): they keep the map's result already but
  carry no mark.
- **What made the runner's GPU stop**: its machine and log are gone, and twenty runs on two fresh runners, twelve
  before the fix and eight with it, did not bring it back.
