# Python API reference

Everything a script touches outside `app.simulation.config`, which has its own reference
in `CONFIG.md`. Undated in the filename because it is a living document — add
to it whenever something is exposed to Python.

Editor completion comes from the generated stubs in `kalast/**.pyi`; run
`python tools/gen_stubs.py` after changing any `#[pyclass]`, and
`python tests/test_stubs.py` to check they are current.

**Annotate callback parameters, or completion stops at the callback
boundary.** A stub can say what `App` has, but nothing tells an editor what
gets *passed* to a plain `def` — the assignment `app.before_render = f` is
checked against the declared type, it does not flow back into `f`'s
parameters. So `sim.` inside an unannotated `def before_render(sim, dt)`
offers nothing, no matter how complete the stubs are:

```python
from kalast.app.simulation import Simulation

def before_render(sim: Simulation, dt: float) -> None:
    sim.config.        # completes only because of the `: Simulation`
```

All the examples are written this way.

Defined in `src/py/app/`. Rust types map to Python as `bool` → `bool`,
`u32`/`usize` → `int`, `f32`/`Float` → `float`, `String` → `str`, `Vec3`/`Mat4`
→ `numpy` arrays.

**Precision.** kalast computes in single precision unless it is built with
the `use_f64` feature (`maturin develop --release --features ext,use_f64`;
`cargo run --release --features use_f64 --bin kalast` for the UI app).
`kalast.Float` is the build's numpy type, `numpy.float32` or `numpy.float64`,
and `kalast.FLOAT_BITS` its width, 32 or 64. The arrays the engine returns,
and those it changes in place (the temperatures `core.columns` makes), have
that type: make your own with `dtype=kalast.Float` and a script runs on both
builds. What a GPU computes is `numpy.float32` in both: `kalast._rs.tpm.gpu`'s
arrays, the renderer's buffers and what is read back from them.

**Everything here is a binding, not an implementation.** The engine is Rust;
this reference describes the door into it. Every entry below should be a thin
call onto something a Rust program could call just as directly — if a feature
only works when driven from Python, it is in the wrong language. See
"Rust core, Python wrapper" in `CLAUDE.md` for why, and for the two ways it
has slipped in practice.

The one honest exception is running a `.py` script, which needs CPython to
`exec` it. Even there the rule is that Rust owns the loop and calls Python for
the interpreter, rather than Python owning a loop Rust cannot enter.

```python
app = kalast.app.App()
app.simulation.config...                 # see CONFIG.md
app.simulation.load_mesh(...)
app.before_render = before_render
app.start()                   # blocks until the window closes
```

## `App`

| | |
|---|---|
| `app.config` | the **application**: window size now, panels and colours later |
| `app.simulation` | the simulation: bodies, camera, sun, state, HUDs |
| `app.simulation.config` | the **simulation's** settings — `CONFIG.md` |
| `app.log(line)` | append a line to the editor's log panel |
| `app.start_editor()` | open the editor shell; **blocks** |
| `app.before_render` | callback run before the frame is drawn |
| `app.after_render` | callback run after it is drawn |
| `app.tick` | alias for `before_render` |
| `app.start()` | creates the window and runs the loop; **blocks** |
| `app.step()` | draws one frame; `False` once the window has closed |
| `app.close()` | asks the window to close; acts on the next `step()` |
| `app.running` | whether the window is still open |

**`print` reaches the log panel, in its own tab.** In the UI app the log has
two tabs, kalast's shown first, and everything also goes on to the terminal:

| tab | what |
|---|---|
| kalast | everything on stdout and stderr that is not the script's: loading, the update check, cargo builds, `debug_*` output, C libraries -- and `paused after iteration N` and `resumed at iteration N` whenever the simulation pauses or runs again, and a file opened or saved in the UI app |
| script | the script's `print` and tracebacks -- `sys.stdout` and `sys.stderr` -- and `app.log(line)`, which writes to the panel alone; each run starts with `script log started` |
| python | a Python console: each line runs between frames among the running script's variables, and what it prints lands here -- see `CONTROLS.md` |

They are split a level up: the engine's output and a script's `print` are
the same bytes on descriptor 1, so the UI app replaces `sys.stdout` and
`sys.stderr` with a writer of its own (`kalast.editor.capture_output`) and
catches the descriptors for the rest. Both start with the UI app, before a
script named on the command line runs, so its first line is caught too; a
thread empties the descriptors' pipe, so printing a lot before the first
frame does not block. A Rust example's `println!` is indistinguishable from
the engine's and lands in the kalast tab -- `app.log` reaches the script tab
from Rust. On Windows the catch is the process's standard handles
(`SetStdHandle`) rather than its descriptors, which takes everything Rust
and child processes print; C code writing through the C runtime's own
`printf` is not caught there, and nothing kalast runs does that. kalast's
own lines -- its `println!`, a hosted Rust example's, cargo's -- do not go
through stdout at all while the UI app runs: they are written into the
log's pipe directly, so nothing else in the process moving stdout can lose
them. A double-clicked kalast.exe is handed the monitor to open on in place
of stdout, and Windows then answers that it has no stdout
(`STARTF_HASSHELLDATA`); the catch clears that while it holds stdout and
puts it back after. If stdout cannot be caught at all, the kalast tab says
so when it opens.

Each line shows the local time it was written, to the millisecond,
`17:42:10.123`, dimmed in front of it -- the time it was printed, not the
frame that showed it. The kalast tab opens on a line saying when the UI app
started, `17:42:10.123 kalast v0.5.10 started`. The script tab says
`script log started` when a run starts -- Play, Restart, a script opened, a
Rust example loaded -- and says it again at every run, since the log is not
cleared between them, so one run's output reads apart from the last; opened
with nothing to run, it stays empty. The terminal's copy has no stamps. The
tab not shown gets a small dot while lines have come into it that it has not
shown -- not for the python tab's banner, which is there from the start.

Two configs, and `width`/`height` exist on both without meaning the same
thing: `app.config.width` is the OS window, `app.simulation.config.image.width` is
the image inside it and defaults to following the window. See the top of
`CONFIG.md`.

There are two ways to run: `start()`, which owns the loop and calls back into
the script, and `step()`, which hands the loop to the script. See **Driving
the loop yourself** below.

Both callbacks take **`(sim, dt)`** -- the app's `Simulation` -- and are
optional. `dt` is the **wall-clock
time since the last frame**, in seconds — it is `(now - last).as_secs_f64()`
at `src/app/mod.rs:353`, not a simulation step, so integrating physics with it
ties the answer to the frame rate. Step the physics on `sim.state.iteration`
instead.

```python
def before_render(sim: Simulation, dt: float) -> None:
    sim = app.simulation          # the scene
    app.simulation.config.colorbar.enabled = True    # settings, changeable per frame
```

They receive the **simulation**, which carries its own config, so a frame can
place a body and change a setting through one handle.

This is the second answer to that question, and the first was not wrong at the
time. While `App` meant "the renderer and the scene", `config` and
`simulation` really were siblings and a callback needed both, so it got the
app. `App` now means the *application* — the window, the editor, the loop, the
script runner — and settings belong to the thing they configure, not to the
shell around it. Hence `app.simulation.config`, and a callback that takes the
simulation alone.

**`start()` blocks until the window closes**, so everything else is set before
it, and everything per-frame happens inside the callbacks.

### Which callback to use

| | when it runs | for |
|---|---|---|
| `before_render` | before the frame is drawn | placing bodies, sun and camera; *requesting* GPU results |
| `after_render` | after it is drawn | *reading* GPU results for that frame |

The split exists because a GPU result only exists once the frame has been
drawn. Request in `before_render`, read in `after_render` — reading in
`before_render` gives you the **previous** frame's answer, silently.

Both see the same `state.iteration`: the counter advances only once both have
run, so a loop deriving an epoch from it cannot see two different times within
one frame.

**Neither runs while paused** (`P`), so a script needs no `is_paused` check of
its own — it simply is not called. Heavy CPU work in either blocks the render
loop.

`app.simulation.config` works inside a callback: it is a handle held beside the app, not
fetched through it, so it does not hit the borrow `start()` holds for the
whole run loop. Nearly every option is live now, including the ones baked into
GPU resources — each frame diffs the config against what the window was built
with and rebuilds only what changed. See the legend at the top of `CONFIG.md`
for which cost what.

## The editor

`app.start_editor()` opens the renderer as one panel of a layout, in the shape
of Blender or Unity: a toolbar, the viewport, a config panel and a log.
`python -m kalast` opens it on an empty scene, or with meshes named on the
command line.

**It does not change how scripts run.** `start()` and `step()` draw the scene
straight to the swapchain exactly as before; the editor is a second entry
point, not a mode the other two acquired. A script run from a terminal is
unaffected.

A script that drives `while app.step():` keeps driving it here too --
`start()` and `close()` are the calls that become no-ops, because those ask to
own a loop the script is already inside.

**Scripts run on a thread of their own** in the UI app (`python -m kalast`
and the `kalast` program): the script, its `before_render` and
`after_render`, and the python tab. The window -- its panels, the mouse, the
camera's keys -- goes on while a script works. `step()` asks the window for a
frame and waits for it; between two steps the panels are drawn over the last
image. A callback is called on that thread too, and its frame waits for it.
What a script makes is its thread's: handed to a thread of the script's own,
it raises. There, matplotlib draws to files (`agg`) unless the script chooses
another backend -- a window of its own opened off the main thread takes the
process down on macOS.

**A run starts as the first did:** a namespace of its own, and matplotlib
with no figure and its settings as read at start. The modules a script
imports stay loaded from one run to the next, so another library's state
carries over -- SPICE's kernels, unless the script clears them.

What differs inside is only where the scene lands. It has always been rendered
into `render_texture` and blitted to the swapchain at the end — the editor
skips the blit and lets egui sample that texture into the centre of the
layout instead. `render(None, …)` is the call for that, and it is the same
path an occluded window already takes: a full frame minus the blit and the
present.

### Both front doors run both kinds of example

`python -m kalast` and `cargo run --bin kalast` are the same loop --
`App::run_editor` in the engine -- and each runs a `.py` and a `.rs`:

| | `.py` | `.rs` |
|---|---|---|
| `python -m kalast` | in this process, between frames | compile, then hand the window over |
| `cargo run --bin kalast` | hand over to `python -m kalast <script>` | compile, then hand the window over |

Only one of those four is hosted in the window you started; the rest hand over,
because they need a process this one is not. The Rust binary does not link
CPython on purpose -- that is what `pyo3` being an off-by-default feature buys
-- so it spawns an interpreter rather than embedding one. `KALAST_PYTHON`
names which, for a virtualenv that is not on `PATH`.

**A `.rs` runs in the window you are looking at**, and nothing has to be
written in it to make that true. An example keeps its `fn main`, its own
`App::new()`, and its own loop if it has one; `cargo run --example` runs it
from a terminal exactly as before.

The editor compiles it into a dynamic library through a wrapper it generates
under `target/kalast-hosted/`, loads that, and calls the example's `main`. The
library is named after the example -- `libcrater_self_shadow_main.dylib` -- so
the log says which one is loaded, and so two examples both called `main.rs`
cannot be mistaken for each other's build.

It has **its own build directory**, one per feature set
(`target/kalast-hosted/{python,plain}/`). Sharing the repo's was tried, to
avoid compiling kalast twice, and it broke `cargo run --bin kalast`: the
wrapper builds kalast *with* `python`, those artifacts landed beside the plain
ones, and the next plain build linked against them and failed on `library
'python3.14' not found` -- in the binary whose whole point is not needing it.
The cost is a first build per feature set; after that it is incremental.
Three things make the example *this* window rather than a second one:

- **The host drives the loop.** The guest is its own copy of the crate, with
  its own copy of winit's state. `step()`, `start()`, `close()` and
  `is_running()` detect that they are hosted and cross back to the host
  through function pointers, so the loop is always turned by the code that
  owns the window. A guest pumping the event loop from its own copy would be
  a second winit talking to the same platform.
- **The host adopts the guest's scene.** `App::new()` in the example builds a
  real `App`; what matters of it is the simulation -- bodies, camera, config
  -- and the callbacks. Those are handed over on the first call that needs a
  frame, and the host renders them from then on. The `App` around them was
  scaffolding: a window it never opened, an event loop it will never pump.
- **A loaded example is held at iteration 0**, like a `.py` named on the
  command line (which also runs *before* the window opens, so the width,
  title or `open_in_background` it sets is what the window comes up with,
  rather than the defaults for one black frame and then a resize): one iteration so the callbacks fire and the scene is where
  iteration 0 puts it, then stop. That is applied when the host *adopts* the
  scene, not after the call that loaded it -- a driven example does not return
  until its loop ends, so anything set afterwards is set when the run is
  already over. Play resumes it and Restart loads it again.
- **Restart interrupts a driven example** by reporting the run over.
  `step()` and `is_running()` both return `false` once another load is
  pending, so the example's own `while` ends the way it ends when the window
  closes, and the flow comes back. Unwinding it with a panic was tried first
  and is wrong twice over: a panic crossing `extern "C"` aborts, and the
  sentinel's `TypeId` differs between the two copies of the crate, so the
  host cannot even recognise its own payload.
- **Loading happens between frames.** An example's `main` may call `step()`,
  and stepping from inside a frame re-enters the event loop -- which killed
  the process the first time this ran. `editor_tick` picks the request up
  after a frame ends and hands it out as `EditorTick::Example`, the way it
  hands out a Python script as `Run`. A front door that shares the app runs
  it with `App::run_example`, which borrows the app for each call the example
  makes and never across one, and runs a closure of the front door's after
  each of its frames. `python -m kalast` and the bundle serve the python tab
  there, since a driven example holds the flow until its loop ends.
- **The app's own scene comes back.** A script run after an example, Reset,
  or another example shows the simulation the app was made with again, the
  one Python's handles on the app hold.

The wrapper *copies* the example rather than including or moduling it, and
both of those were tried: a module puts `fn main` out of reach, because an
example's main is private and privacy does not reach outwards; and `include!`
cannot carry a file whose header is `//!`, since inner attributes may not come
from a macro expansion, and every example here starts with one. Copying costs
a rewrite of those header lines and buys a file where `main` is an ordinary
private function beside the exports.

**The ABI fingerprint is not ceremony.** Rust has no stable ABI, and this
crate's `python` feature genuinely changes layout -- it adds a field to
`Shared` and a variant to `Tick`. A library built without it, handed an `App`
from a Python-hosted editor that has it, reads the wrong bytes and keeps
going. The host checks a number the guest exports before calling anything, and
the build passes its own feature set to cargo so the two agree.

**A stale library rebuilds itself.** Switching between `python -m kalast` and
`cargo run --bin kalast` needs a different one, and so does any change to the
engine; the editor compiles it and loads it rather than asking for a button to
be pressed.

Staleness is a timestamp against the example **and against `src/`,
`shaders/` and the manifest** -- not the fingerprint alone. The fingerprint
cannot see every change that matters: a `bool` added to `Shared` fit in
existing padding, changed no size and no offset, and a library built before it
loaded happily, running the old `hosted::step` against the new host. A
timestamp does not care whether the change was visible.

The number covers sizes *and* the offsets of the fields reached across the
boundary. Sizes alone proved too coarse -- a `bool` added to `Shared` fit in
existing padding, left every size unchanged, and a library from before that
change loaded anyway.

**A `.py` runs in the window you are looking at too**, from either door. The
Rust binary embeds an interpreter, registers *its own* bindings with it
through `append_to_inittab`, and calls `kalast.editor.run_toplevel` -- the
same call `python -m kalast` makes, against the same app.

Registering its own matters: letting the embedded interpreter import the
installed `kalast/_rs` extension would put a **second copy of the engine** in
the process, with the script's `App` in one and the window in the other, so
the script would configure a simulation nothing draws.

That interpreter is why `python` is a **default** feature rather than an
optional one. The engine without it is a build away, and that is the shape
`notes/2026-09-09_rust_core_audit/` was written for:

```sh
cargo build --no-default-features        # engine alone, no pyo3, no libpython
cargo test  --lib --no-default-features  # tests with no Python install
```

Built that way, the binary hands a `.py` to `python -m kalast` instead, and
says so.

**A file named on the command line opens by running**, whichever door and
whichever kind:

| named on the command line | what happens |
|---|---|
| `.py`, either door | built and rendered at iteration 0, then held |
| `.rs`, library current | loaded and shown at iteration 0, then held |
| `.rs`, library stale or missing | compiled, then the same |

"Current" means the binary exists **and is newer than the source**. Built is
not enough on its own: launching a binary older than the file in the panel
would run code the panel is not displaying, which is a worse lie than an empty
viewport.

**Named nothing, a release bundle works from its own folder.** Its examples,
`res/` and precompiled `.rs` libraries are all found from the working
directory, and a double-click does not start it there -- the macOS Finder
starts a program in the home folder -- so a bundle started with no file from
anywhere else moves into its folder first and says so on the terminal
(`kalast::app::bundle_working_dir`). A file named on the command line keeps
the directory it was named from.

"Current" is checked against the **dylib**, which is what gets loaded.

### Rust examples

The editor opens `.rs` as well as `.py`, but it cannot host one: a Rust
example is a separate program that links kalast as a library, so it is
compiled and launched and opens a window of its own.

The Script panel grows a row for one — a `debug`/`release` choice and a
`compile` button. Until a binary exists for the selected profile, **Play**,
`Restart` and `Step` are all grey: there is nothing to run and nothing in this
window to step. Once it is compiled, Play launches it.

**Play hands over.** The example carries the editor UI, and the editor that
launched it closes, so there is one kalast window at a time: what opens is the
same thing that closed, with a scene in it. Its toolbar controls *its*
simulation — Play pauses and resumes, Step steps, `Restart` does not apply
because the program is the run. Its left panel is headed **Running** and holds
the `.rs` it was built from, so the window says what it is; the compile row is
not there, since Play is its pause button and there is nothing left to launch.
To edit and recompile, run `python -m kalast <file>.rs` again.

The launcher passes both facts in the environment: `KALAST_EDITOR=1` for the
UI, `KALAST_SCRIPT=<path>` for the source. Neither is set by anything else, so
`cargo run --example ...` is untouched.

It has to be a second process: an example has its own `main`, links kalast as
a library, and creates its own window and event loop, so it cannot be hosted
in the editor's window the way a Python script is. Handing over is as close to
one window as that allows. The launched example writes to the terminal rather
than the editor's log pipe -- it outlives the editor, and a child holding the
write end of a pipe nobody reads takes a `SIGPIPE` on its next line.

That is switched on by `KALAST_EDITOR=1`, which the launcher sets and nothing
else does, so `cargo run --example ...` from a terminal is exactly as it was.
It also raises the default window to 2000×1300, since four panels in an
800×600 window leave the scene in a corner; an example that sets its own size
still wins.

cargo and the example both inherit this process's redirected stdout, so their
output arrives in the Log beside everything else, and the command is echoed
there as it was run:

```
$ cargo build --color=never --example crater_main --release
built target/release/examples/crater_main
$ target/release/examples/crater_main
```

Examples are named explicitly in `Cargo.toml` rather than auto-discovered,
because each sits beside a Python script of the same name in a directory
cargo does not look into. That table is also what maps an opened file back to
the `--example` that builds it, so a `.rs` with no entry gets a message
saying to add one:

```toml
[[example]]
name = "crater_main"
path = "examples/crater_self_shadow/main.rs"
```

Release by default, because a debug build of this renderer is 2-15x slower
and an example run for its numbers wants the fast one.

### What the panel reaches

The editor is a front end for the API in this document, and it does not cover
all of it. Roughly six of every seven members that a panel could sensibly
carry have a widget; what follows is the rest, and why.

**The config is complete by construction.** Its panel is generated from the
Rust struct and guarded by a test, so an option cannot be added without a
widget appearing. See the top of `CONFIG.md`.

**The simulation is covered except for one cluster.** State, bodies, camera,
Sun, HUDs, selection and export all have sections. Bodies can be added,
removed, reloaded, reshaded and transformed there; HUDs added, removed,
shaped and pinned; facets selected by clicking the scene or by index. Not
covered:

| | |
|---|---|
| `facet_shadow`, `facet_id_map`, `hemicube` and their `request_*` | a query is only half of it -- a result needs somewhere to be looked at, and a per-facet array is not a side panel |
| the camera's control mode and aiming helpers | bound to keys already (`T` cycles the mode), and `view_along` belongs to a figure being composed, not to a settings list |
| `flip_facets`, `inward_facing_facets`, `recompute_facets`, `update_gpu_colors`, `update_all_vertices_colors` | surgery on a mesh, done once when a shape model turns out to be wrong, not while a run is going. `intersect` is no longer among them -- it is what a click uses to pick a facet |

**Some members are not panel-shaped at all** and are excluded from that count:
program entry points (`start`, `start_editor`, `tick`), the editor's own
plumbing (`set_script`, `take_script_request`, `script_runner`, `pointer`,
`ui_size`, `panels_shown`, `flush_output`), matrices derived from state the
panel already shows (`mat`, `view_proj`, `right`) and the image positions
computed from them (`project`, `project_body`, `project_facet`,
`image_size`), and the bulk per-vertex
arrays -- 3.1M rows is not something to put in a side panel.

### Who wins, the panel or the script

They write the same fields, and the script writes last: a callback that
assigns something every iteration owns it, and a panel edit lasts until the
next assignment. That is not a race to be fixed -- it is what a script
assigning every frame means -- but it does mean an edit can look like it was
refused.

Where it bites, and what to do:

| | |
|---|---|
| `hud.text` | `hud.pin` overrides it outright; the HUDs section sets that when you type. The only field with an override |
| `body.mat` | an edit lasts one frame against a script that places bodies per iteration. Fine for a scene placed once |
| `camera.pos`/`dir`/`up` | same, and the same for a camera driven from SPICE |
| `config.*` | no contention in practice: scripts set these once at the top |

Pausing stops callbacks, so an edit holds -- **except against a driven
script**, whose `while app.step():` keeps running while paused. Pausing stops
the iteration counter, not a loop the script owns.

### Driving the editor from a script

The editor's own loop lives in `kalast/__main__.py` rather than inside
`start_editor()`, because a script has to run *between* frames — one with its
own `while app.step():` cannot run inside the frame that is drawing it. These
are what that loop is built from, and what a custom launcher would use:

| | |
|---|---|
| `set_script(path, source)` | show a script in the editor, the one shown kept, and make it the renderer's -- what Play runs -- without running it |
| `run_script()` | Play: build the renderer's script's scene and start |
| `restart_script()` | Restart: rebuild it and hold at the start |
| `open_script()` | read the file at `script_path` again and send it to the renderer, as the editor's render button does |
| `take_script_request()` | `(path, source, paused)` when a button asked for a run, else `None`; clears it |
| `script_requested` | the same, as a peek that does not clear |
| `script_runner` | the callable the launcher installs to execute a script |
| `script_ran` | whether what is on screen came from the current source |
| `drawn_iteration` | the iteration the frame on screen was drawn for — `{drawn}` in a template |
| `log` | the captured stdout/stderr the Log panel shows |
| `flush_output` | push buffered output into it; `atexit` calls this |
| `pointer` | where the UI last saw the pointer, in egui points, or `None` |
| `ui_size` | the size that is measured against |
| `panels_shown` | `(top, bottom, left, right)` — all but `left` normally, which has held nothing since the script became the editor tab; only the summoned ones in `focus` |

`pointer` is `None` for an unfocused window on macOS, which delivers
mouse-moved events only to the front application.

### Two sizes, not one

`Window::render_size` is the *scene* target; `surface_config` stays the
window. They are equal for every terminal run and differ in the editor, where
the viewport is a panel:

| | follows |
|---|---|
| aspect ratio, frustum fits, axis tick projection | `render_size` |
| where the colour bar sits, what an exported frame measures | `render_size` |
| the swapchain, the UI drawn on it, cursor centring | `surface_config` |

So an exported frame in the editor measures the viewport, not the window —
which is the check that the layout is real rather than a full-window render
with panels painted over it. At a 1280×800 window on a 2× display the viewport
came out 680×514: 640 − 300 points of config panel, 400 − 120 of log − 23 of
toolbar.

The viewport is sized from the *previous* frame's layout, because the scene
must be rendered before egui runs. On a resize the image is one frame stale,
which is invisible; the alternative is a blank frame at every new size.

## Driving the loop yourself

`app.step()` draws one frame and returns `False` once the window has closed,
so the loop can stay in the script. **`step()` goes in the middle of the body,
not in the `while` line:**

```python
app = App()
app.simulation.load_mesh(path=..., mat=numpy.eye(4))
sim = app.simulation

while app.running:
    it = sim.state.iteration

    sim.bodies[0].mat = pose(et0 + it * dt)     # the before_render half
    sim.request_facet_shadow(0)

    if not app.step():
        break

    lit = sim.facet_shadow(0)                   # the after_render half
    if it >= 2000:
        app.close()
```

`examples/crater_self_shadow/main.py` is a complete one — the same scene as
that example's `fn.py`, run the other way round — on `res/` data only.

**Where the code goes.** Work written *before* `step()` is what
`before_render` did — it lands in the frame about to be drawn. Work written
*after* it is what `after_render` did: that frame has rendered, so
`facet_shadow()`, `facet_id_map()` and `hemicube()` answer for the scene just
drawn.

**`while app.step():` is wrong**, and wrong silently. It puts every line
*after* the draw, so the pose you set applies to the next frame while the
result you read describes the previous one — the two are a frame apart and
nothing says so. Measured on the crater with a sun alternating between two
elevations, against the callback path as ground truth:

| | sun set this pass | `facet_shadow` read this pass |
|---|---|---|
| `before_render`/`after_render` | `y = 20` | `lit = 0.741` |
| `step()` in the middle | `y = 20` | `lit = 0.741` — matches |
| `step()` in the `while` line | `y = 20` | `lit = 1.000` — a frame late |

`while app.running:` with `if not app.step(): break` is the shape that
reproduces the callbacks exactly. `while True:` does not work either: once the
window closes `step()` returns immediately without drawing, `state.iteration`
stops advancing, and a loop keyed on it spins forever.

**Both modes work together.** Callbacks still run inside the frame if set, so
nothing existing changes. Pick one per script; there is no reason to mix.

### What it does not do

- **A paused frame still draws.** `step()` returns `True` as usual — the
  window has to stay responsive to the key that unpauses it — but
  `state.iteration` does not advance and the callbacks do not run. A driven
  loop that should also idle when paused must check `sim.state.is_paused`
  itself. Under `state.rate_limited` nothing is held: the frame itself waits
  for its turn, so `step()` simply returns at the cap's pace.
- **Restart ends the loop.** Once another run is pending -- Restart, or a
  file opened -- `step()` returns `False` and `app.running` reads `False`, so
  a `while app.running:` loop exits the way it does when the window closes,
  and the editor runs the script again from the top over a cleared scene.
  Anything a script must do on the way out (flush a file, `kclear`) goes
  after the loop, where it already had to go for the close.
- **Not usable after `start()`.** A platform event loop cannot be created
  twice in one process and `start()` consumes it. `step()` afterwards reports
  the app as stopped rather than panicking.
- **Not on the web or iOS.** It is `winit`'s `pump_app_events`, unsupported
  there. macOS, Windows, X11 and Wayland are fine.

### What it costs

A little more than `start()`, consistently, and not by much.

400 frames a run, release, `app.config.vsync = False`, on the 2048-facet crater, the two
modes run back to back so each pair meets the same machine conditions. Medians
of per-frame time, the quiet pairs:

| `start()` | `step()` | |
|---|---|---|
| 0.556 ms | 0.584 ms | +5 % |
| 0.489 ms | 0.537 ms | +10 % |
| 0.471 ms | 0.505 ms | +7 % |
| 0.519 ms | 0.681 ms | +31 % |

`step()` was the slower of every pair. Under load both inflate and the gap
widens (1.39 → 2.11 ms in one), so read the *pairs*, not the absolute numbers:
unpaired, `start()` alone ranged 0.33–8.30 ms on this machine, which says more
about the machine than about either mode. The window was not frontmost, which
per `CLAUDE.md` makes any figure here a lower bound.

The overhead is what winit documents for `pump_app_events` on macOS, where
pumping stops and restarts the `NSApplication` rather than polling.

Irrelevant for interactive work. Worth knowing for a long export run, where
`start()` stays the cheaper way to spend a few hours.

Rendering still happens inside winit's handler either way — the caller's code
runs *between* frames, never inside one. That is what `pump_app_events`
requires: macOS drives drawing from `drawRect` and expects it finished before
the callback returns.

## `sim.state`

| | |
|---|---|
| `iteration` | frames advanced so far; readable and writable |
| `is_paused` | `P` toggles it; readable and writable |
| `pause_after_iteration` | `int` or `None` — the run's length: pause once this iteration has run, `0` holding the run after its first, which the log calls "paused after iteration 0". `None` runs on, the UI app's hold at the start included. Step, `K` and the iteration an opened script shows stop apart from it, so they neither end a run early nor lose its length. `pause_at`, one more, is the old name, accepted for a release with a `DeprecationWarning` |
| `rate_limited` | `bool` — cap the frame rate at `rate_limit`: the frame waits for its turn, and since one step is one frame the iteration rate is the same number. A paused run is not paced. The Run header's checkbox |
| `rate_limit` | `float`, frames per second while `rate_limited`; kept while the cap is off. The Run header's slider |
| `toggle_pause()` | flips `is_paused`, returns the new value |

`pause_after_iteration` plus one is also what `{nit}` reads in a HUD
template -- the number of iterations in the run -- since it is the only thing
that tells the engine how long a run is meant to be.

## `sim.huds`

The live HUD list — **the same objects as `app.simulation.config.huds`**, not copies.
Declare them once at setup, edit them per frame:

```python
app.simulation.config.huds = [kalast.app.Hud("{it}/{nit}"), kalast.app.Hud("")]

def before_render(sim: Simulation, dt: float) -> None:
    app.simulation.huds[1].text = f"epoch {utc}"
```

Text written here is still a template. A HUD left untouched keeps its text.
See `CONFIG.md` for the placeholders and the font.

Each `Hud` carries:

| | |
|---|---|
| `text` | the template |
| `pin` | used instead of `text` while set — see below |
| `anchor` | which corner `x`/`y` are measured from |
| `x`, `y` | inset from the anchor, in pixels |
| `size` | font size in pixels |
| `color` | `(r, g, b, a)`, each 0–1 |

All of them are editable in the editor's HUDs section, which can also add and
remove HUDs.

**A callback that assigns `text` every iteration owns it**, and an edit made
anywhere else is gone by the next frame. Pausing does not help a *driven*
script: pausing stops the iteration counter, not a `while` loop the script
owns, so `sim.huds[0].text = ...` keeps firing.

`hud.pin` is where an edit can stand. While it is set it is used in place of
`text`, whatever `text` says, and the script goes on writing `text`
harmlessly. Typing in the editor's HUDs section sets it; its release button,
or `hud.pin = None`, hands the HUD back.

```python
app.simulation.huds[0].pin = "lit {paused}"   # mine now
app.simulation.huds[0].pin = None             # the script's again
```

## `sim.bodies`

A list, in load order. Each `Body` has:

| | |
|---|---|
| `mat` | 4×4 model matrix as a numpy array — position and orientation |
| `mesh` | the `Mesh` |
| `scattering` | how the surface reflects sunlight in the image: `None` (Lambert) or a law from `kalast.scattering`, below |
| `atmosphere` | a dusty atmosphere over the surface in the image: `None` or `kalast.scattering.Atmosphere`, below |

```python
sim.bodies[0].mat[:3, :3] = spice.pxform("IAU_MARS", "HERA_TIRI", et)
sim.bodies[0].mat[:3, 3] = position_km
```

`bodies` hands back fresh wrappers each time, so removing from the list it
returns removes from a copy. `sim.remove_body(i)` is the real thing:

```python
sim.remove_body(1)          # IndexError if there is no body 1
```

The bodies after it shift down, so an index held across the call means a
different body — `camera.anchor_body` included, which follows by index and
will quietly follow the neighbour.

### `body.scattering` — the reflectance law the image is shaded with

`None`, the default, is Lambert: a lit pixel is `light.exposure * colour *
cos(i)`, the facet's colour standing for its albedo. A law from
`kalast.scattering` makes it `light.exposure * colour * pi * r(i, e, alpha) *
cos(i)` — the I/F the law gives, scaled by the colour — with `e` and `alpha`
from where the camera is:

```python
from kalast.scattering import Hapke

deimos = sim.bodies[1]
deimos.scattering = Hapke(w=0.068, b=0.275, c=1.0, b0=2.14, h=0.065,
                          theta_bar=math.radians(19.4), k=1.21)
deimos.mesh.colors[:] = 1.0      # the law's own albedo
deimos.mesh.update_gpu_colors()
```

So with a law, leave the colours at 1, or make them a map relative to the
law's albedo. `Hapke(...)` and `LommelSeeligerLambert(...)` are taken, the
same objects the light curves use; reading `scattering` gives a copy. The
shader writes each law again in f32, held to the CPU one within 0.3 % by
`tests/test_scattering_render.py`. A shadow is from the Sun's centre, a point,
unless `light.sun_as_point = False` makes the Sun a disc (`docs/CONFIG.md`).

Deimos above is Wargnier et al. (2025), Hapke 2012 with a 1T-HG phase function
fitted to Mars Express images; it puts Deimos within 2 % of AFC's images at 4-6°
phase, where Lambert is 25 % short. Phobos, Fornasier et al. (2024) at 655 nm:
`Hapke(w=0.0743, b=0.252, c=1.0, b0=2.283, h=0.0573, theta_bar=math.radians(22.9), k=1.19)`.

### `body.atmosphere` — a dusty atmosphere over the surface

`None`, the default, is the bare surface. `kalast.scattering.Atmosphere` makes
a pixel the I/F of the dust and of the surface seen through it:
`light.exposure * (dust + surface)`, where the dust scatters sunlight back once
and many times, and the surface -- Lambert, the facet's colour its albedo -- is
lit by the beam that got through the dust (where the shadow map lets it) and by
the sky, and seen directly and through the dust. With `scattering` set, the law
reflects the beam, and the sky's light and the surroundings' are reflected by
the colour times the law's albedo for a diffuse sky. In the UI app, the
simulation panel switches it on and off per body, Mars's at first, and edits
its numbers.

```python
from kalast.scattering import Atmosphere

mars = sim.bodies[0]
mars.atmosphere = Atmosphere(tau=0.45)     # Mars, clear season, km
```

| | default | |
|---|---|---|
| `tau` | 0.45 | vertical optical depth at the level |
| `scale_height` | 11.0 | of the dust, scene units |
| `radius`, `polar_radius` | 3396.19, 3376.20 | the level: an ellipsoid about the body's own z axis, scene units; `polar_radius=None` a sphere |
| `omega` | 0.975 | the dust's single-scattering albedo |
| `g1`, `g2`, `q` | 0.889, 0.094, 0.743 | its phase function: `q HG(g1) + (1 - q) HG(g2)`, two forward lobes |
| `albedo` | `None` | the surface's mean albedo round about, for the light it and the air send each other; `None` each facet's own |

The planet is taken as the ellipsoid, the air thinning with height above it as
the pressure does: `tau * exp(-height / scale_height)`, twice as much dust over
Hellas as over the uplands. Paths through the air are Chapman's over a sphere,
22 airmasses at Mars's horizon rather than a slab's infinity, and past the
terminator the dust fades as twilight does. The defaults are Mars at 655 nm in
km. `Atmosphere.iof(mu0_facet, mu0, mu, alpha, albedo, lit=1.0, height=0.0)`
gives the model's I/F at a point; the shader's agrees with it within one
8-bit count (`tests/test_atmosphere_render.py`).

Such a body shadows the others by its ellipsoid and its dust, not through their
shadow maps: each ray toward the Sun (16 points of its disc, with
`light.sun_as_point = False`) passing the ellipsoid is stopped, and one passing
above it is dimmed by the dust's slant optical depth there, `tau exp(-z / H)
sqrt(2 pi r / H)`. Phobos leaving Mars's shadow at the swing-by: a minute early
with a bare Mars, about as late as AFC saw it with `scale_height=8`, 15-20 s
late with the default 11.

On the Hera swing-by's AFC images, against the bare surface with TES albedos:
the limb went from 4.7 times too dark to within 10 %, and the spread of AFC over
kalast, pixel by pixel, narrowed by a third. A Hapke law for Mars's surface and
the dust's phase function fitted to AFC's 43 Mars images of the day bring
every image within 7 % of AFC's brightness from 5 to 66 deg of phase, AFC
over kalast 0.93-1.07 for 16-84 % of the pixels; with a published law alone
it read 0.68-0.89 past 15 deg:

```python
law = Hapke(w=0.70, b=0.141, c=1.0, b0=1.0, h=0.052, theta_bar=math.radians(21.5), k=1.0)
mars.scattering = law
mars.atmosphere = Atmosphere(tau=0.36, scale_height=8.7, g2=-0.248, q=0.929)
ref = math.pi * law.reflectance(math.cos(math.radians(45)), 1.0, math.radians(45))
mars.mesh.colors_from_map(0.799 * (0.19 + 0.754 * (tes - 0.19)) / ref)  # TES at 0.75 of its contrast
```

The dust there has a small backward lobe (`g2 < 0`) and its depth matches
Phobos's egress; it is an effective phase function for this model, not a
retrieval of the dust's. Fit and its limits in
`notes/2026-10-08_mars_phase_fit/`.

### `body.horizon_map` — a body's own shadows from its horizons

`False` by default: a body's own shadows come from drawing it into its own
shadow layer every frame. `True` works out, once, on the GPU, how high its
terrain rises from each facet in 32 directions, and its own shadows come from
that: a facet is lit where the Sun stands above its horizon, and with
`light.sun_as_point = False` by the part of the limb-darkened disc above it.
Its shadow layer then holds only the other bodies that can shadow it, and is
drawn empty when there are none.

```python
mars = sim.bodies[0]
mars.horizon_map = True     # about 8 s for 12.9M facets, 825 MB on the GPU
```

On Mars at the Hera swing-by (12.9M facets, 1020 x 1020, an M1 Pro), a frame
on the GPU:

| | shadow map | horizon map |
|---|---|---|
| 12:08:31, closest approach, point Sun | 4.7 ms | 2.8 ms |
| the same, the Sun a disc | 8.9 ms | 4.2 ms |
| 12:45, the terminator in view, point Sun | 7.0 ms | 4.5 ms |
| the same, the Sun a disc | 12.2 ms | 5.9 ms |

It is closer to rays than the shadow map, whose bias lights what a ray says is
dark: over a sphere of hills and craters under a low Sun, 0.7 % of facets
wrongly lit or dark against 2.0 %, and with the Sun a disc 70 % of the facets
in a penumbra within 0.05 of the rays against 40 % (`tests/test_horizon_map.py`).
Its misses are a hill narrower than the 11 degrees between two directions,
seen between them.

What it is not: a shadow edge is a facet's, lit or not as its centre is, where
the shadow map's edges cross facets -- fine at a facet a pixel, blocky up
close. It is for a body each direction from whose centre crosses its surface
once -- a planet, most asteroids -- in its own frame, z its spin axis; an
overhang is said on the console. With `shadows.per_body = False` it is not
used. The per-facet shadow query takes it too.

`sim.reset()` empties the scene entirely: bodies, HUDs, the iteration counter
and any pending GPU request. The config survives, deliberately — it is what a
script sets on its way through *and* what the editor's panel edits by hand.
The editor calls it before running a script, because `load_mesh` appends and a
script run twice would otherwise load its meshes twice.

## `sim.camera` and `sim.sun`

Both are an `Eye`.

| | |
|---|---|
| `pos`, `dir`, `up`, `up_world` | placement; `dir`, `up` and `up_world` are directions, made unit vectors when set, and a zero one is refused |
| `anchor` | the point the arcball orbits |
| `anchor_body` | body index to track, or `None` — an anchor that follows a body instead of snapshotting where it was |
| `projection` | see below |
| `look_anchor()` | point `dir` at `anchor` |
| `set_target(p)` | set `anchor` to `p` *and* look at it |
| `target()`, `right()`, `distance_anchor()` | derived quantities |
| `set_control_arcball()` / `set_control_wasd()` / `set_control_none()` | input mode |
| `control_toggle()`, `is_control_*()` | same, from a script |
| `view_along(axis, orthographic=True, positive=True)` | look down `+x`/`-x`/`+y`/`-y`/`+z`/`-z` |

`view_along` is for the plane views a figure wants. It switches to an
**orthographic** projection by default, because a perspective view of a plane
is not measurable — the near and far sides of a crater are at different
scales, which is why published figures of this kind are orthographic. Pass
`orthographic=False` to keep perspective and just take the viewpoint.

`positive=False` puts the eye on the other end of the axis, so
`view_along("z", positive=False)` looks *up* at the scene from underneath.
Those are the other three of the six views the navigation gizmo's balls stand
for; see `CONTROLS.md`.

Framing is left to the automatic frustum fit, so the eye's distance is not
something to tune: four radii of the bodies' bounding sphere, each body's
sphere carried through its `mat`, so a spinning body is framed the same at
any point of its turn. It clears `anchor_body` if set: a plane view is about the
scene, not one body. It does nothing if no geometry is loaded, so call it
after the meshes.

**The Sun ignores `dir` and `anchor`.** Since per-body shadow layers landed,
each layer aims itself from `sun.pos` at the body it covers, so `sun.pos`
alone determines the lighting. Older scripts calling `sun.look_anchor()` still
run; the call simply has no effect.

**`sun.pos` can be the real thing.** Put the Sun at its true distance --
`p_sun` from SPICE, 1.5e8 km -- and the lighting and shadows are the same as
with a Sun brought in close. Only its direction is used: each shadow layer's
eye sits just outside the scene on the line from the Sun, because a matrix
carrying a 1.5e8 km translation, applied by the GPU in f32, has a precision of
about 9 km and turned a 2 km scene into one black quantum. Until 17 September
the Hera examples worked around that with `p_sun / AU_KM * 500.0`; they no
longer need to.

Use `set_control_none()` for a scripted render whose camera is placed from
SPICE, so a stray drag cannot move an instrument pointing. Note `T` still
switches out of it — see `CONTROLS.md`.

### `sim.frame_all()`

Point the camera and the Sun at everything loaded. The camera stands where
Blender's default view stands, backed off until the bounding sphere of every
body -- taken through its `mat`, so where it *is*, and the same however it
has turned -- fits the field of view;
the Sun stands where Blender's default light stands, high and to the
camera's right. Both look at the centre. This is what `./kalast some.obj`
does after loading, and what a script wants when it has placed bodies and
has no camera of its own in mind.

```python
app.simulation.load_mesh(path="res/ico1.obj")
app.simulation.frame_all()
```

### Control mode

Which mouse and key bindings drive an `Eye`. `CONTROLS.md` has the bindings
themselves.

| | |
|---|---|
| `set_control_arcball()` | orbit the anchor — the default |
| `set_control_wasd()` | fly |
| `set_control_none()` | frozen, for a camera a script places every frame |
| `control_toggle()` | cycle |
| `is_control_arcball()`, `is_control_wasd()`, `is_control_none()` | which it is |

And the aiming helpers, which move `pos`/`dir`/`up` together rather than one
at a time:

| | |
|---|---|
| `look_anchor()` | point `dir` at `anchor`, leaving `pos` alone. No effect on the Sun, whose layers aim themselves from `pos` |
| `set_target(p)` | set `anchor` to a point *and* look at it |
| `view_along(axis, orthographic=True, positive=True)` | look straight down an axis at the whole scene, the way a plot does. `"z"` and `"xy"` are the same call. Orthographic by default, because a profile read off a perspective view is not measurable. `positive=False` views from the far side. Needs geometry loaded |
| `fix_up()` | re-orthogonalise `up` against `dir`. An `up` parallel to `dir` normalises a zero vector, and the NaN freezes the camera for good |
| `up_world` | the reference up an arcball keeps the camera aligned to |

Read-only, derived from the above:

| | |
|---|---|
| `target()` | `pos + dir` |
| `right()` | unit vector pointing right in the image plane |
| `distance_anchor()` | how far the eye is from `anchor` |
| `mat()`, `lookto()`, `view_proj()` | the rotation, the view matrix, and view × projection |

These are **methods, not properties** — `cam.target()`, not `cam.target`.
`pos`, `dir`, `up`, `anchor`, `anchor_body` and `up_world` are properties.

### `Eye.projection`

| | |
|---|---|
| `fovy`, `near`, `far`, `side` | `None` means *fitted automatically each frame* |
| `resolved_near`, `resolved_far`, `resolved_side` | what the fit actually chose |
| `set_perspective()`, `set_orthographic()` | projection mode; `is_perspective()`, `is_orthographic()` read it |

Assigning any of `near`/`far`/`side` **pins** it and defeats the automatic fit
for that plane; assigning `None` restores automatic. `fovy` is never automatic
— it is a real instrument property, not a scene-derived one.

In the UI app, `fovy` spans the **window's** height, and the viewport shows
its share of it: the toolbar and the log panel cover the scene, as the side
panel does, instead of zooming it when they fold. An image that is the whole
window -- panels folded, or no UI app -- has exactly `fovy`, so a data
product rendered that way is unchanged. So is an orthographic `side`, by the
same ratio.

## Meshes

```python
sim.load_mesh(path=..., mat=numpy.eye(4), smooth=False, shadow_path=None)
sim.add_mesh(mesh, mat=None)
mesh = kalast.mesh.Mesh.from_arrays(positions, indices, smooth=False)   # one made in the script
```

Meshes load **flat**: each facet owns its three vertices, which is what
per-facet data, the wireframe overlay and the facet index map need. Flat is
built *as* flat -- the file's positions and triangles parsed in parallel and
the corners laid out straight from them, a 3M-facet model in 0.2 s -- with
nothing kept to smoothen back to. `smooth=True` returns the shared mesh the
file describes instead, for a smooth-shaded surface, built the same way and
as fast; neither is made from the other.
`KALAST_TIMING=1` prints each load's phases. `flatten=` was the argument until 17 September, default off, so every
script had to say `flatten=True`; it is accepted for a release, inverted, with
a `DeprecationWarning`.

`shadow_path` names a coarser mesh to render into the shadow map in place of
`path`. Nothing facet-indexed is disturbed — unlike loading a coarser `path`,
which would invalidate any per-facet array.

`mat` is the body's starting pose, its `mat`, and leaves the vertices as the
file has them: a loop that sets `bod.mat` replaces it. To reshape a body --
flattened along its pole, say -- scale its vertices and recompute its facets,
before the first frame:

```python
mesh = sim.bodies[0].mesh
mesh.positions[:] *= [1.0, 1.0, 0.7]
mesh.recompute_facets()     # centres, normals and areas from the new shape
```

Or keep the shape in the pose: `bod.mat[:3, :3] = turn @ numpy.diag([1.0,
1.0, 0.7])` each step, the mesh as loaded, nothing recomputed. The renderer
and `facet_incidence` both turn a normal by the inverse transpose of the
pose, which keeps it normal to the flattened surface.

**But it does change the illumination, including `facet_shadow`.** This
paragraph used to claim it bought performance "without touching per-facet
science data", and that was measured on 18 September and is wrong: the shadow
map decides which fragments are lit, and `facet_shadow` reads that same map.
A body rendered at 100k is then depth-tested against a 10k version of itself,
and the bias constants are fitted for a body against its own geometry.

Measured on the Didymos pair, 100k rendered with a 10k proxy, against the same
pair with no proxy:

| | |
|---|---|
| speed | **1062 → 1656 it/s, a factor 1.56** |
| facets whose `facet_shadow` differs | 2.90 % |
| facets flipped by ≥ 0.5 | 0.69 % |
| shadowed fraction | 0.4651 → 0.4715, a **1.4 % relative bias** |

The image difference is speckle on the self-shadowed limb — self-shadowing
acne — not a displaced mutual shadow.

So: **take it for interactive work and figures**, where 1.56x is worth
speckle on a limb. **Do not take it for anything reading `facet_shadow`**
without measuring: a 1.4 % bias in the illuminated fraction goes into the
surface energy balance, and it is a bias rather than noise, so it does not
average out over a rotation. A proxy used for *other* bodies only, keeping the
full mesh in each body's own layer, would keep the saving and drop the acne;
the shadow array is already per-body, and that is not implemented yet. See
`notes/2026-09-18_shadow_proxy_measured/`.

### `sim.rebuild_meshes()` — after changing a mesh's *shape*

The GPU buffers are built from the meshes once and thereafter only the
transforms are re-uploaded. So a change of **placement** needs nothing —
`body.mat` goes up every frame — but a change of **shape** is invisible until
the buffers are rebuilt, with no error to say so:

```python
mesh.smoothen()             # or flatten(), or replacing vertices
sim.rebuild_meshes()        # ...or the render keeps the old geometry
```

`sim.remove_body` does it for you, since removing from the middle changes what
every later index means. Colours have their own, cheaper route in
`mesh.update_gpu_colors()`.

### What a `Mesh` carries

Per-vertex arrays, one row per vertex, in the order the buffers hold them —
whose rows are the vertices the file describes, shared between the facets that
meet there:

| | |
|---|---|
| `positions` | `(v, 3)`, one row per shared vertex |
| `normals` | `(v, 3)` on a smooth mesh, empty on a flat one |
| `colors` | `(f, 3)` on a flat mesh, `(v, 3)` on a smooth one |
| `color_modes` | `(n,)`, per-vertex selector for what the shader outputs |
| `vertices`, `facets` | views over the rows themselves, as `Vertex` / `Facet` objects |
| `indices` | `(3f,)` triangle indices — after `flatten` these are `0..3f`, one per row |
| `values` | `(f,)` per-facet scalar to colour by; see below |
| `material_id` | index into the model's materials, or `None` |

**A mesh is its shared vertices, and flat is a shading flag.** `positions` is
one row per vertex *the file describes* — a corner where several facets meet
is one row — whether the mesh is flat or smooth, and `indices` addresses them.
Flat used to be a second representation, one vertex per corner with the
indices renumbered to `0..3f`; the corners are expanded when the GPU buffers
are built and nowhere else, which took a 3M-facet model from 480 MB to 187 MB.

So `flatten()` and `smoothen()` change what is shaded, not what is there, and
either works on any mesh, any number of times — a mesh loaded flat used to
have nothing to go back to.

| array | flat | smooth |
|---|---|---|
| `positions` | `(v, 3)` — shared | `(v, 3)` — shared |
| `indices` | `(3f,)` into `positions` | the same |
| `normals` | **empty**: every corner takes its facet's, `facets[i].normal` | `(v, 3)` |
| `colors`, `color_modes` | `(f, …)` — **one per facet** | `(v, …)` — one per vertex |

Colour is per facet on a flat mesh because that is the granularity flat
shading has: a facet shaded three different colours is not something it can
express. Writing whole facets — the selection, a colormap,
`update_all_vertices_colors`, every script here — is unchanged in effect;
`colors[3 * f + k]` is not, and becomes `colors[f]`.

If you hash `positions` to fingerprint a shape model, hash
`positions[indices]` instead: that is corner-major and so is invariant to all
of this. The TPM examples do, and their digests are unchanged.

A vertex carries a position and nothing else. It used to carry a normal, a
colour and a mode as well — per corner, three times over on a flat mesh — plus
a texture coordinate, a tangent and a bitangent for normal mapping, which no
shader here does, and an unread `extra` word. `mesh.textures`, `.tangents` and
`.bitangents` are gone with them, and a textured `.obj` still loads, its
texture coordinates simply not kept.

And the operations on one:

| | |
|---|---|
| `is_flat()` | whether each facet owns its vertices — a method, not a property |
| `flatten()`, `smoothen()` | switch the shading between per facet and per vertex. The geometry does not move, so either works on any mesh, any number of times. Follow with `sim.rebuild_meshes()` |
| `recompute_facets()` | recompute centres, normals and areas after moving vertices |
| `update_gpu_colors()` | send the colours to the GPU again next frame, after writing `colors` in place: `colors` is a view onto the mesh's memory, and the GPU keeps its old copy until then. `mark_colors_dirty()`, its old name, works for one more release with a `DeprecationWarning` |
| `update_all_vertices_colors(mode, color)` | set every vertex to one colour and mode |
| `colors_from_map(map, west=-180.0)` | colour from a latitude-longitude map of the body, below |
| `get_facet_positions(i)` | the three corners of one facet |
| `get_facet_normals(i)`, `get_facet_colors(i)` | the same three, other attributes |
| `get_facet_indices(i)`, `get_facet_vertices(i)` | its indices, and its `Vertex` rows |
| `inward_facing_facets()` | indices whose normal points into the body — a shape-model sanity check |
| `flip_facets(indices)` | reverse their winding; returns how many. Before `start()`, since the buffers are built once |
| `intersect(p, u, exit_first)` | ray cast: `(facet, point)` or `None` |

A facet whose winding is reversed is permanently dark in the thermophysical
model, and a hemicube placed on it reports a self view factor near 1 — which
is what `inward_facing_facets` is for. It assumes a roughly star-shaped body,
so read the result rather than trusting it.

### `mesh.colors_from_map(map, west=-180.0)` — colours from a map of the body

An albedo map or a colour mosaic of the whole body, read where each facet
lies: a facet of a flat mesh takes the map's mean over its area, a vertex of a
smooth mesh the map where it lies. The colours go to the GPU by themselves.
The mean is over `k * k` equal triangles the facet is cut into, `k` the map
pixels across it, up to 32: the middle alone for a facet within a pixel.

```python
from PIL import Image

tes = numpy.asarray(Image.open("Mars_MGS_TES_Albedo_mosaic_global_7410m.tif"))
mars.colors_from_map(tes)
```

- `map`: floats, `(rows, columns)` for a grey value or `(rows, columns, 3)`.
  Divide an 8-bit image by 255 first.
- Simple cylindrical over the whole body: the first row at 90° N and the
  last at 90° S, the columns 360° eastward from `west` — `-180` for USGS's
  mosaics, `0` for PDS's MOLA grids. Bilinear, across the 180° seam too.
- Planetocentric latitude and east longitude, about the mesh's own origin
  with `z` north and `x` at longitude 0: the body-fixed frame, IAU_MARS for
  Mars.
- NaN marks where the map has no data; a facet with nothing else keeps its
  colour.

With lit shading the colour is the albedo: a lit pixel is
`light.exposure * albedo * cos(i)`.

### `mesh.values` — colouring facets from data

One float per facet, in `Mesh.facets` order:

```python
sim.bodies[0].mesh.values = temperatures      # numpy array, one per facet
app.simulation.config.shading.color_mode = "data"                # unlit: this *is* the data map
app.simulation.config.data.colormap = "inferno"
app.simulation.config.data.value_min, app.simulation.config.data.value_max = 90.0, 290.0
```

Assigning marks the mesh dirty, so the change reaches the GPU on the next
frame with no separate call.

**Pin `data.value_min`/`data.value_max` for anything comparative.** Left automatic the
range refits every frame, so two images of the same scene sit on different
colour scales and the difference between them reads as physics rather than as
bookkeeping.

`shading.color_mode = "data"` is what shows them: the unlit mode *is* the data map for any
mesh carrying values, and a mesh without values falls back to its vertex
colours. There is no separate switch, because unlit is what a quantitative
figure wants anyway — shading a data map makes one value read as two colours.
The colour bar follows the same setting; see `CONFIG.md`.

## Frame export

| | |
|---|---|
| `sim.export` | `bool`, export every frame |
| `sim.export_once()` | export the next frame only |
| `sim.toggle_export()` | flip continuous export |

Destination and behaviour are config: `export.dir`, `export.sync`,
`export.max_queued`, `export.hud`. **Redirect `export.dir` for any test run** —
the default `out/frames` is shared, and two exporters pointed at one directory
race. See CLAUDE.md.

## GPU results

The per-facet queries follow the same rule: **request in `before_render`,
read in `after_render`.** The flux of what the camera sees arrives a frame
or two later, tagged with its iteration.

A result the GPU did not compute (a lost device, an error, work it skipped)
is not handed back: the frame stops with an error saying so, raised from the
call that ran it (`app.step()`, `app.start()`). This holds for `facet_shadow`,
`facet_id_map`, the thermal image, `hemicube` and the horizon map; not yet
for the results gathered over several frames (the ray tracer's lit fractions
with several bands, the flux of what the camera sees).

### Per-facet occlusion — feeds the TPM

```python
sim.request_facet_shadow(body)      # before_render
frac = sim.facet_shadow(body)       # after_render -> array or None
```

One entry per facet in `Mesh.facets` order: `0.0` nothing in the way, `1.0`
fully blocked, the mean over its corners and centre, each looked up as the
image's pixels are -- the same shadow maps and lookups, `shadows.pcf`'s
kernel included -- so the model takes the shadows the image shows. With the
Sun a disc (`light.sun_as_point = False`), the fraction of the limb-darkened
disc they do not see, the penumbrae graded. With `body.horizon_map`, the
horizon from the facet's centre, the disc's light above it with the Sun a
disc. `1.0` where the facet faces away from the Sun.

Set `config.shadows.access_shadow_map = True` to have every body computed every frame
instead of requesting per body.

With `config.shadows.method = "rays"`, on a GPU with ray queries, the same points
are traced with rays against every body's full-resolution mesh instead:
exact geometry, no texel or bias, the disc sampled by `shadows.ray_samples`
rays a point. Same array, same meaning. The image is traced too, its pixels
the same way. `sim.rays` is `True` while they are -- `False` before the first
frame, and on a GPU without ray queries, where the shadow maps answer.

With `config.shadows.method = "none"`, no shadows: `0.0` for each point facing
the Sun, `1.0` for each facing away, as the image has it.

### The flux of what the camera sees — a light curve from the frames

```python
sim.config.photometry.enabled = True     # each frame that advances, measured
sim.camera.projection.set_orthographic()
...
app.step()
for iteration, flux, clipped in sim.fluxes():   # what has come back since the last call
    ...
```

**The image is drawn for photometry, once, and summed.** While it is on,
the frame's bodies are drawn by the main pass's own shader built for
photometry:
- the frame's poses, shadow maps or rays, and the bodies' scattering laws,
  nothing recomputed on the CPU;
- the full meshes, not their levels of detail, with their own normals: a
  mesh loaded smooth is shaded smooth, as in the image -- against `flux`,
  which sums flat facets, the agreement is the same either way, 0.125 mmag
  rms smooth against 0.128 with the facets' normals;
- single-sampled floats, each pixel its I/F times the Sun it sees;
- nothing of the ambient light, the bodies' colours or the wireframe.

That image is the frame. It is shown at the exposure as the main pass would
store it, through the camera's response and the stretch when they are on,
and the overlays are drawn over it. Each frame that advances, it is summed
too: every pixel's I/F times its area, over pi, is the **disc integral
`kalast.lightcurve.flux` gives**, in the scene's units squared per steradian
per unit irradiance, so the two are compared as they are.

Off, the image is drawn as always, quickly: levels of detail, multisampling,
smooth normals.

- **One flux an iteration**, tagged with the iteration the frame was drawn
  at -- the poses a script set before the step that drew it. None while
  paused.
- **A frame or two late.** Read back without waiting: `sim.fluxes()` returns
  what has arrived and empties the queue; at a run's end, step on, paused,
  until `sim.fluxes_pending` is 0.
- **An orthographic camera**, whose pixels are all one area: a perspective
  camera's frames are not measured, said once. `clipped` is a lit body cut
  by the frame's edge, its light short.

Against `kalast.lightcurve.flux` over Didymos's night of 2022-11-18, a frame
every 30 s at 2116 x 1376 pixels (`notes/2026-10-23_photometry/`): the light
curves 0.13 to 0.23 mmag apart rms, 0.8 at most, with the shadow maps or
rays, the spheroids or DART's shapes; the absolute flux within 1.3e-4.
What remains is each pixel deciding at a limb or a shadow's edge, all in or
all out, where the CPU clips each facet exactly. It falls as the pixels
shrink, a halving dividing it by 2.8 -- with rays, the spheroids:

| image height | pixel | rendered against `flux`, rms (max) |
|---|---|---|
| 688 | 3.5 m | 0.394 mmag (1.08) |
| 1376 | 1.7 m | 0.128 (0.41) |
| 2752 | 0.87 m | 0.046 (0.16) |

`sim.config.image.height` sets it apart from the window. DART's finest
shapes, 3.1M facets each, drawn for photometry in 5.1 ms a frame on an M1
Pro, against 3.9 by their levels of detail.

**An orthographic camera shades as an observer far off**: every point seen
along its axis. Toward the camera's position, a body's shading tilted with
the camera's distance -- 0.02 rad over Didymos from 20 km.

### A reference image

```python
sim.config.shadows.method = "reference" # a still scene, integrated
while not sim.reference_done:
    app.step()
mean = sim.reference_image()            # (height, width, 3) float32
error = sim.reference_error_image()     # (height, width): each pixel's standard error
```

`sim.reference_samples` counts the samples summed, `sim.reference_error` is
the 99.9th percentile of the pixels' standard error last measured (every
sixteen samples), as a share of the image's brightest value -- the same at
any exposure -- and `sim.reference_done` turns true once it is under
`config.reference.error` or the samples reach `max_samples`.

```python
sim.stop_reference()     # the mean so far is the image, done, after this frame
sim.reference_stopped    # True: stopped by hand
sim.resume_reference()   # sum on from where it was stopped
```

The editor's toolbar has the same as buttons, beside how far the sum has got
and, once it has stopped, why: converged, at its limit, or by hand. Each end
is printed too.

The mean is the values the image stores, before they are rounded to 8 bits:
radiance, linear, with `shading.srgb_mode` `"screen"` or `"linear"` alike -- through the
camera's response when `config.response` is on (`CONFIG.md`, "Camera
response"), the error image the mean's own; never through `config.stretch`,
which only shows it. Both arrays are `None` until the image is done; exporting
a frame then (`sim.export_once()`) writes the mean as a PNG, as shown. See
`CONFIG.md`, "Reference image".

After changing anything -- a setting, the camera, `reference.bounces` --
step once before reading `sim.reference_done`: the change is seen, and the
sum begun again, when the next frame is drawn, and until then
`reference_done` still speaks of the last sum. `config.light.exposure`,
`shading.srgb_mode`, `config.response` and
`config.stretch` are the exceptions: they change how the mean is shown, done
or not, and the sum goes on.

### A stretch's limits

```python
sim.config.stretch.scale, sim.config.stretch.limits = "sqrt", "percent"
app.step(); app.step()
low, high = sim.stretch_limits          # the values shown black and white
```

`sim.stretch_limits` is `(low, high)`, in the image's values -- `exposure *
I/F` before `srgb_mode` stores them -- as the GPU found them for a frame
(`CONFIG.md`, "Stretch"): read back without waiting, so a frame or two after
the stretch changes. `None` without a stretch.

**`1.0 - frac` is not the lit fraction**, which is what it looks like and what
this document used to say. It is the *unblocked* fraction. A facet with
nothing between it and the Sun is still dark if it faces away, and nothing in
this array knows which way a facet points.

**This is the TPM's occlusion term, not a rendering detail.** It is read back
from the shadow map, so it inherits the shadow bias — see the calibration note
in `notes/2026-09-04_shadow_fixes/` before trusting absolute values.

### Per-facet insolation — what "lit" means

```python
illum = sim.facet_illumination(body)     # after_render -> array or None
lit = float((illum > 0).mean())          # fraction receiving any sun
mean = float(illum.mean())               # and how much, on average
```

`max(0, cos i) * (1 - occluded)`, one entry per facet -- `facet_incidence` times
the unblocked fraction: **0 is dark, 1 is facing
the Sun with nothing in the way.** The same quantity the shader shades with,
without the `light.ambient` floor — the `Lighting` colour bar is this plus
ambient. The cosine is clamped at zero for the reason `tpm::core::radiation_sun`
gives: a facet tilted away receives nothing, it does not radiate into the Sun.

Available exactly when `facet_shadow` is, and derived from it rather than read
back separately — the occlusion comes from the GPU, the cosine is geometry
already to hand, and computing it here keeps the per-frame readback the size
it was, which matters at 3.1M facets.

**Use this and not `facet_shadow` to answer "how much of the body is lit".**
The crater example used the occlusion alone and was wrong by a lot; with the
Sun swung to the far side of the plane it read 99.2 % lit where the true
figure is 0.0 %, because nothing was blocking facets that were all facing
away:

| Sun angle | occlusion alone | insolation |
|---|---|---|
| 0° | 100.0 % | 100.0 % |
| 69° | 60.9 % | 49.6 % |
| 92° | 25.5 % | 0.5 % |
| 183° | 99.2 % | 0.0 % |

### Selecting facets

```python
sim.toggle_facet(body, facet)      # select, or deselect if already selected
sim.selected_facets                # [(body, facet), ...]
sim.clear_selection()              # put them all back
sim.pick_facet(origin, direction)  # (body, facet, world_point, body_point) or None
```

What a click in the viewport does, so the pointer and a script cannot get out
of step. `toggle_facet` returns whether the facet is selected afterwards.

Selecting writes `config.selection.color` onto the facet's own vertices and
marks them colour-mode 1, which the shader honours **for that facet alone** —
the rest of the body keeps its shading. Deselecting restores what was there,
so a script that repaints the mesh while a facet is selected will have that
overwritten on deselect; there is no way to tell an intervening change from
the selection's own.

`pick_facet` carries the ray into each body's own frame before intersecting,
so `body_point` is in the coordinates the shape model is defined in — which is
what a latitude and longitude have to come from. It returns the nearest hit
across every body.

**Indexed meshes bleed**: the three vertices are shared with neighbouring
facets. Load flat (the default), not `smooth=True`.

### Facet index map — feeds the FITS products

```python
sim.request_facet_id()              # before_render
ids, offsets = sim.facet_id_map()   # after_render -> tuple or None
```

`ids` is `(height, width)` `uint32`: 0 where nothing was drawn, otherwise
`1 + offsets[body] + facet`. For body `b`:

```python
mask  = (ids > offsets[b]) & (ids <= offsets[b] + n_facets_b)
facet = ids[mask] - offsets[b] - 1
```

Depth is resolved by the rasteriser, so a facet missing from the map is one
the camera genuinely cannot see. **Only flattened meshes are drawn**, since
the facet index comes from the vertex index.

There is deliberately no config flag to leave this on: it renders the scene a
second time and blocks on a readback, so it is for the frames a data product
comes from, not for every frame of a long run.

### What the camera saw, and what actually appeared

```python
sim.visibility()
# {'bodies': 2, 'visible': 2, 'clipped_near': 0, 'clipped_far': 0,
#  'outside_sides': 0, 'drawn': 1, 'frame': 412}
```

The first five keys are always there and come from a CPU test of each body's
bounding box against the frustum, so **`visible` means "could be seen"**, not
"did appear": a body wholly behind another still counts. The four outcomes sum
to `bodies`.

`drawn` and `frame` appear only when [`config.debug.occlusion_queries`](CONFIG.md) is
on. `drawn` is how many bodies actually put samples on screen, from occlusion
queries against the finished depth buffer. It **lags the current iteration** by
a frame or two — quote `frame`, not `sim.state.iteration`.

A bounding box stands in for its body, so `drawn` can overcount where only the
box is visible. `visible - drawn` is the number hidden behind something else.

### Picking one pixel — the same pass, one texel back

```python
sim.request_facet_pick(x, y)        # before_render, (0, 0) top-left
hit = sim.facet_pick()              # after_render -> tuple or None
body, facet, world_point, body_point = hit
```

The same answer and the same shape as `pick_facet`, and the same second
geometry pass `facet_id_map` costs — but **one texel** comes back instead of
the whole framebuffer, which is the difference between a data product and
something a click can afford. The facet comes from the rasteriser; the point
still comes from a ray, one triangle test against the facet the pixel named.

`None` where nothing was drawn under the pixel. **Only flattened meshes are
drawn** — the facet index comes from the vertex index — so use `pick_facet`
for an indexed mesh, or for a ray that does not start at the camera, such as
an instrument boresight.

**Which one to use is a question of mesh size**, measured on one Didymos body
at 800x600:

| facets | frame + `facet_pick` | `pick_facet` |
|---|---|---|
| 81,708 | +1.09 ms | 0.83 ms |
| 2,621,156 | +3.74 ms | 23.08 ms |

The GPU cost is a geometry pass and a blocking sync, nearly flat in the mesh;
the ray is O(facets). They cross around 100k. Below that both are well under a
millisecond and it does not matter; above it the ray is what makes a click on a
full-resolution shape model feel slow. Shrinking the readback from the whole
target to one texel is worth 1.7–2.2 ms of that; the second geometry pass is
the rest, and is why this is per *click* and not per frame.

The render window's own click-to-select uses this automatically when every
body is flattened, and falls back to `pick_facet` otherwise.

### Where a point lands in the image — the inverse of a pick

```python
sim.image_size                  # (width, height) of the last frame drawn
sim.project(point)              # a world point -> (x, y), or None
sim.project_body(body)          # the body's centre
sim.project_facet(body, facet)  # the facet's centre
```

Pixels from the image's top-left corner, `x` right and `y` down, through the
camera, at the size the last frame was drawn at: the image spans `(0, 0)` to
`image_size`, which is also what an exported frame measures. Pixel `(i, j)`
covers `i..i+1` by `j..j+1`, so `int(x), int(y)` is the pixel a point falls in
-- `png[int(y), int(x)]`, `ids[int(y), int(x)]` for `facet_id_map` -- and the
top-left pixel's centre is `(0.5, 0.5)`. Subtract 0.5 for the convention where
pixel centres are integers. A mirrored image (`config.image.flip_x`,
`flip_y`) is measured as it is drawn: the point lands where the mirror puts
it.

- A body's centre is the origin of its own frame, where `mat` puts it: the
  SPICE position, for a body placed from SPICE.
- A facet's centre is the mean of its three corners, where `selection.labels`
  writes its index.
- A point outside the field of view still gets a position, outside that range.
  `None` means behind the camera; a bad index raises `IndexError`.

**A projection, not a visibility test.** A facet on the far side of the body,
or behind the other one, lands on the disc that hides it. `facet_id_map` says
what was drawn.

No request: it is geometry, computed on the CPU when asked and free
otherwise. Read it after the frame is drawn -- `after_render`, or after
`step()` returns -- and before moving anything, since the camera and the
bodies are taken as they stand. `image_size` is the size actually drawn, not
`config.image`: in the editor that is the viewport's.

Checked against the rasteriser's facet-id map (facet centres fall on their own
pixel, mean offset under 0.05 px) and, in the AFC example, against a pinhole
model built from the SPICE vectors (body centres within 1e-4 px).
`examples/landmark_tracking/main.py` uses `project_facet` for 3000 facets
and writes their pixels, beside their positions, to `track.csv`. See
`notes/2026-09-24_image_positions/`.

### View factors — a precompute, not a per-frame query

```python
sim.request_hemicube(body=0, facets=None, resolution=128, batch=64)
vf, offsets = sim.hemicube()
```

`vf` has shape `(len(facets), n_total)` over a facet index space shared by
every loaded body, so one array carries self *and* mutual view factors;
`vf[:, offsets[b]:offsets[b] + n_b]` is body `b`'s block. Rows sum to at most
1, the shortfall being what is radiated to space. Occlusion is included, by
the other body as well as by the body's own terrain.

A full 10,000-facet matrix is minutes of GPU work and 400 MB dense. For a
rigid body the self view factors are fixed in the body frame, so compute once
per shape model and reuse. Delta form factors close to unity as
`1/resolution²`, reaching 3e-5 at 128.

**Between two triangles, exactly, on the CPU:**

```python
f = kalast.mesh.view_factor_exact(tri_a, tri_b)   # (3, 3) arrays, one vertex a row
```

The share of the radiation leaving `tri_a` that reaches `tri_b`, each seen from the side its
normal points to (vertices counter-clockwise from there): the double contour integral of Sparrow
(1963) as Lagerros (1998, appendix A.1) writes it for triangles, computed in double precision.
It is exact for neighbours that share a side or a corner, where the formula of two points fails
(`view_factor_facets` is 37.8 % low on two squares sharing a side, `view_factor_triangles` 3.7 %
high at its default setting); a triangle crossing the other's plane counts for its part in
front. It does not look for a third surface between the two: for a whole body, or two, use
`exchange.ViewFactors.visible` on the CPU or the hemicube on the GPU, and this as the reference for a pair.
See `notes/2026-11-23_tpm_view_factor_exact/`.

## `sim.gpu_timings()` — where a frame's GPU time went

Milliseconds per pass, once `config.debug.gpu_timing = True`:

```python
app.simulation.config.debug.gpu_timing = True
...
t = app.simulation.gpu_timings()
# {'shadow': 1.51, 'render': 1.74, 'depth': 0.0, 'text': 0.0, 'gui': 0.0,
#  'penumbra': 0.0, 'facet_shadow': 0.0, 'span': 1.77, 'frame': 412.0}
```

`{}` when the option is off, and `{}` on an adapter without timestamp
queries — so a script can tell "not measured" from "measured as zero".

Two things to hold on to, both measured rather than assumed:

- **The per-pass numbers overlap; do not add them.** Each is how long that
  pass was resident on the GPU, queue wait included. Four bodies report 4.6 ms
  of shadow passes inside a frame that took 3.9 ms. Use `span` — first
  timestamp to last — against a frame time, and the per-pass numbers for what
  *moves* when something changes.
- **They lag by a few frames.** Reading them back without blocking means
  reading what has already finished, so `frame` carries the iteration they
  were measured on. Quote that, not `sim.state.iteration`.

`penumbra` is the Sun's disc's own pass (`light.sun_as_point = False`), 0
with a point Sun. `facet_shadow` is what gives each facet its lit fraction for the
thermal model (`sim.shadows_into`, `sim.facet_shadow`): the facet pass of the
maps or of the rays, the rays' guide and the copies into each stepper, 0 when
no body asks. `shadow` and `penumbra` are the image's passes; the maps that
`shadow` draws serve both. The same figures reach a HUD as `{gpu}` (the span)
and `{gpu_shadow}`, `{gpu_render}`, `{gpu_depth}`, `{gpu_text}`, `{gpu_gui}`,
`{gpu_penumbra}`, `{gpu_facet_shadow}`. Background in `notes/2026-09-09_gpu_pass_timings/`.

## `sim.update()`

Advances `state.iteration`. The app calls it once per frame; a script does not
normally need it.

## `kalast.tpm.core` — a thermophysical model, every facet at once

A column of layers under each facet, as one `(layers, facets)` array, and one
call per physical step over all of them: the surface balance, the bottom, the
conduction in between.

```python
from kalast.tpm import core, properties

prop = properties.Properties(albedo=0.1, emissivity=0.9, density=2000.0,
                             heat_capacity=600.0, thermal_inertia=200.0)
prop.compute_conductivity_diffusivity()

t = core.columns(layers, len(mesh.facets), 280.0)   # K, t[0] the surface

while app.running:
    ...                                             # pose the body, move the Sun
    cosi = sim.facet_incidence(0)
    core.solar_bc(t, dau, cosi, prop, dz)
    core.bottom_adiabatic(t)
    core.heat_conduction(t, prop, dt, dz)
    sim.bodies[0].mesh.values = t[0]
    app.step()
```

| | |
|---|---|
| `columns(layers, facets, t)` | the temperatures, starting at `t` (K) -- one for the body, or one a facet, each column at its own: `t[0]` the surface, `t[-1]` the bottom, `t[:, i]` the ground under facet `i` -- of the float type kalast was built with, which the four below change in place |
| `solar_bc(t, dau, cosi, prop, dz, solar_constant=None)` | each surface temperature solved for `S (1-A) max(cos i, 0) / dau^2 = e sigma T0^4 - k dT/dz`: the sunlight absorbed, radiated, and conducted into the column. `dau` in AU, `cosi` one per facet, `dz` the layer thickness (m) |
| `flux_bc(t, flux, prop, dz)` | the same balance from the flux each facet absorbs, `flux` in W/m2, one per facet: `Q = e sigma T0^4 - k dT/dz`. For what a surface absorbs besides the direct sunlight -- sunlight scattered by other surfaces, their thermal radiation -- added to `radiation_sun(dau, cosi, albedo)`. `solar_bc` is this for the sunlight alone. A flux that is negative or not finite is an error |
| `insolation(dau, cosi, prop, lit=None, solar_constant=None)` | the sunlight each facet absorbs (W/m2), `S (1-A) max(cos i, 0) lit / dau^2`, `lit` each facet's lit share where something shadows it: what `solar_bc` balances, for `flux_bc` or `Stepper.step` once a script has added what the surface receives from others. `A` is the albedo of `prop`, at the facet's incidence where `albedo_incidence` is set |
| `albedo_at(cosi, prop)` | each facet's albedo for the direct sunlight at its cosine of incidence: the albedo, grown with the angle where `albedo_incidence` is set. What the facet scatters of the sunlight falling on it: `exchange.absorbed(..., incident_albedo=...)` |
| `SolarConstant.fixed(value=None)`, `.series(epochs, values)`, `.cycle(mean, amplitude, period, minimum)`; `sc.at(epoch)` | the solar constant (W/m2 at 1 au) through time, for the solar cycle: one value (`SOLAR_CONSTANT` without one), a measured series read linearly between its epochs (s) and held beyond them, or `mean - amplitude cos(2 pi (epoch - minimum) / period)`. `at` takes a number or an array of epochs; its value goes to `solar_constant=` above or to `GpuStepper.solar_constant` |
| `bottom_adiabatic(t)` | no heat through the base: the last layer at the temperature of the one above |
| `bottom_flux(t, q, prop, dz)` | a heat flow `q` (W/m2) through the base, from below: `t[-1] = t[-2] + q dz / k`. `q = 0` is `bottom_adiabatic`. The Moon's is 0.018 W/m2. On the GPU: `GpuTpm.set_bottom_flux(q, spacing)`, once |
| `heat_conduction(t, prop, dt, dz)` | one explicit step of `dt` (s) through each column's interior, layers `dz` apart |

The scheme is explicit finite differences at a fixed step: forward Euler in
time and centred second differences in depth (FTCS) on equal layers `dz` --
first-order in time, second in depth. The surface balance is solved for its
temperature by Newton's method, the gradient into the column a second-order
one-sided difference; the bottom's zero flux is `t[-1] = t[-2]`.

`heat_conduction` refuses a step past the scheme's stability, `D dt / dz^2 >
1/2`, where it would blow up rather than merely lose accuracy --
`stability_maxdt(D, dz**2, 0.5)` is the largest `dt` -- and a `Properties`
whose diffusivity was never computed. A column deep enough for the adiabatic
bottom is `properties.skin_depth_2pi(D, period)`, where the rotation's wave is
0.2 % of its swing at the surface; eight layers per `skin_depth_1` put the
surface within 0.6 K of a converged grid.

### Where the columns start

A column settles into its daily cycle from wherever it starts, the sooner
the nearer. The effective temperature is near, and costs nothing: where the
surface radiates what it absorbs on average.

| | |
|---|---|
| `effective_temperature(dau, r, a, e)` | `e sigma T^4 = S (1-A) r / dau^2`, `r` the mean cosine of incidence -- 1/4 over a whole sphere |
| `sim.facet_mean_incidence(body, spin_axis=None)` | `r` for each facet over a spin about the body's own axis (`z` unless given), from its pose and the Sun as they stand |
| `mean_incidence(lat, dec)` | the same for ground facing latitude `lat`, the Sun at latitude `dec` (radians; the obliquity at a solstice): 0 in the polar night, `sin(lat) sin(dec)` in the polar day, `1/pi` on the equator at an equinox |

They take and give numbers or arrays, broadcast as numpy does, and `columns`
takes one start a facet -- so each column can start at its latitude's, in
place of the sphere's 1/4:

```python
t = core.columns(layers, facets, core.effective_temperature(dau, sim.facet_mean_incidence(0), prop.albedo, prop.emissivity))
```

The Sun's latitude is read from the pose as it stands: with the spin axis
tilted, set the tilt first (`bod.mat[:3, :3] = tilt`). A scale in the pose,
a flattened body, is taken as the renderer takes it.

On the sphere tilted 45 degrees at its solstice and spun in 6 h, every
column is then within 1 K of its settled bottom after at most 18 spins. From
1/4's one start for the body, the polar night is still 96 K off after 50,
and some columns near it are not settled after 200. The polar night starts
at 0 K, where it settles: nothing reaches it, the columns exchanging no heat
sideways. A lit column starts a little warm, up to 14 K, the mean of `T^4`
being above the mean of `T` it settles to at depth. The latitude is the
normal's, so on other shapes too; shadows cast by the rest of the body are
not counted.

### `core.Ground` — properties per facet and per layer

One `Properties` is the whole body. Where that is not enough -- a darker
patch, bare rock under a crater, a fluffy layer over a denser one -- a
`Ground` holds them facet by facet and layer by layer, and goes where the
`Properties` went:

```python
ground = core.Ground(prop, layers, facets)   # every node as prop has it
ground.albedo[dark] = 0.05                   # per facet
ground.conductivity[:6] = 0.002              # the top 6 layers, every facet
ground.conductivity[:, rock] = 0.5           # every layer under some facets
dt = ground.stability_maxdt(dz)              # once: a pass over every node

core.solar_bc(t, dau, cosi, ground, dz)
core.bottom_adiabatic(t)
core.heat_conduction(t, ground, dt, dz)
```

| | |
|---|---|
| `albedo`, `emissivity` | `(facets,)` -- the surface's balance, per facet |
| `conductivity`, `density`, `heat_capacity` | `(layers, facets)`, as the temperatures |
| `radiative_conductivity` | `chi` in `k(T) = k_c (1 + chi (T / 350)**3)`, `k_c` being `conductivity`: 0 by default, 2.7 for the Moon |
| `heat_capacity_polynomial` | `c(T) = a[0] + a[1] T + ... + a[4] T**4` (J/kg/K) in place of `heat_capacity`: up to five coefficients, `None` by default |
| `albedo_incidence` | `(a, b)` in `A(i) = albedo + a (i / 45 deg)**3 + b (i / 90 deg)**8`, the albedo growing with the Sun's angle of incidence `i`: `None` by default, `(0.06, 0.25)` for the Moon |
| `albedo_lommel_seeliger`, `albedo_hapke` | the albedo growing with the angle of incidence by the Lommel-Seeliger law or by Hapke's, in place of `albedo_incidence`, one at a time: `False` by default (below) |
| `stability_maxdt(dz, s=0.5, temperatures=None)` | the largest stable `dt` over every interior node; with `temperatures=(lowest, highest)` in K, the one that holds at any of them for a ground that changes with temperature |
| `layers`, `facets` | the shape the arrays broadcast to |
| `Ground.graded(prop, facets, dz, depth, ratio=1.2, conductivity=None, density=None)` | a column graded with depth: three layers `dz` thick, then each `ratio` times the one above, down past `depth`. For a material that changes with depth, `conductivity` and `density` one a layer, the material's own at each layer's depth |
| `Ground.graded_depths(dz, depth, ratio=1.2)` | those layers' depths (m), the surface at 0 |

The arrays are numpy's, changed in place. Assigned whole, any shape that
broadcasts is kept as it is: a number for the body, `(facets,)` the same all
the way down, `(layers, 1)` the same across the body at each depth -- the
memory of a value, a row or a column, not of the whole array. One value a
layer is `(layers, 1)` (`profile[:, None]`): a flat `(layers,)` is taken as
numpy takes it, one a facet, and refused unless the counts match. An array
assigned smaller than its full shape changes in place only within that shape.

A day's wave wants thin layers at the surface, a year's a column metres
deep: `Ground.graded` gives both in a few tens of layers -- 36 from 8 mm to
20 m at `ratio` 1.2, where equal 8 mm layers would take 2,500 -- for a body
spun through its seasons:

```python
dz = properties.skin_depth_1(prop.diffusivity, day) / 4
ground = core.Ground.graded(prop, facets, dz, properties.skin_depth_2pi(prop.diffusivity, year))
t = core.columns(ground.layers, facets, 0.0)
dt = ground.stability_maxdt(dz)                     # the thinnest layers'
```

It is a `Ground` of layers `dz` apart, as the steps take one, each layer's
width `w` carried by its properties: the conductivity times `dz / w`, the
density times `w / dz`. That is the conservative scheme on the graded layers
exactly -- `rho c w_i dT_i/dt = k (T_{i+1} - T_i) / d_{i+1/2} - k (T_i -
T_{i-1}) / d_{i-1/2}`, `d` the mean of two widths -- and the top three are
even for the surface's gradient. Checked against a column of equal layers
half as thick over twenty spins: within half a kelvin at the surface.

Its thick layers step by millionths of a kelvin once the column nears where
it settles, under what float32 holds there. A `Ground` carries the part of a
step the float cannot hold into the next one, in each layer stepping by less
than a sixteenth of the differences around it, so a graded column settles as
it would in float64, to a thousandth of a kelvin. It keeps that for each
temperature array it steps, four at most. Equal layers do not need it and
cost nothing more.

A regolith conducts better and holds more heat as it warms. Two laws say
how, for the whole `Ground`, and every step reads them at the temperatures
of the step before:

```python
ground.radiative_conductivity = 2.7                                    # the Moon (Hayne et al. 2017)
ground.heat_capacity_polynomial = [-3.6125, 2.7431, 2.3616e-3, -1.2340e-5, 8.9093e-9]
dt = ground.stability_maxdt(dz, temperatures=(40.0, 400.0))
```

The first is the part of the conduction that radiation between the grains
carries, which grows as `T**3`; `conductivity` is then the part that does
not change, layer by layer. The second replaces `heat_capacity`. The
conductivity at a boundary between two layers is the harmonic mean of the
two, each at its own temperature, and the surface's balance takes the
surface's. Checked on a heat flow through such a ground, which has a closed
form: within 0.011 K with 41 layers and 0.003 K with 81; and on a column that
radiates nothing, which gains the heat it absorbs within 0.03 %.

A body of one material takes the same laws on its `Properties`, without a
`Ground`: `prop.radiative_conductivity`, `prop.heat_capacity_polynomial`,
and `prop.stability_maxdt(dz, temperatures=(lowest, highest))`. It is then
stepped as the ground of one material that it is, to the bit, on the CPU and
on the GPU, and a `Ground` made from it has its laws.

A regolith also reflects more of a low Sun. `albedo_incidence = (a, b)`, on
a `Properties` or a `Ground`, makes the albedo grow with the Sun's angle of
incidence `i`, `A(i) = albedo + a (i / 45 deg)**3 + b (i / 90 deg)**8`
(Keihm 1984; Hayne et al. 2017): `(0.06, 0.25)` for the Moon, whose albedo of
0.12 at normal incidence is 0.18 at 45 degrees and 0.85 at the horizon. It is
read where the sunlight is computed from the Sun's direction: `solar_bc`,
`insolation`, and `GpuStepper.step_sun` and `insolate`.

Two laws of scattering take its place. `albedo_lommel_seeliger = True` makes
the albedo the share of the sunlight a Lommel-Seeliger surface sends back,
`A(i) = albedo (1 - mu ln(1 + 1/mu)) / (1 - ln 2)`, `mu = cos i`, 3.26 times
the albedo at grazing incidence (Senshu et al. 2022). `albedo_hapke = True`
makes it Hapke's directional-hemispherical reflectance of isotropic
scatterers, `A(i) = albedo (1 + 2 g) / (1 + 2 g mu)`, `g = (1 - albedo) /
(1 + 2 albedo)`, which is `1 - g` at grazing incidence, 2.5 times an albedo
of 0.1 (Hapke 2012). Both keep the albedo at normal incidence, and one of the
two at a time: setting the second while the first is on is an error. Each
is read where `albedo_incidence` is, on the CPU and on the GPU, and by the
random relief.

What a facet does not absorb of the sunlight it scatters, to the facets that
see it, so the exchange takes the same albedo for the direct sunlight:
`core.albedo_at(cosi, prop)` gives it, one a facet, and
`exchange.absorbed(..., incident_albedo=...)` scatters the sunlight by it.
What arrives from the other facets comes from every side and keeps the
albedo at normal incidence, absorbed and scattered alike. So the light a body
receives is absorbed or scattered, whatever its shape: let into a closed box
it is all absorbed, where 12 % of it went missing with the direct sunlight
scattered by the albedo at normal incidence.

```python
cosi = ...                                            # each facet's cosine of incidence
sunlight = SOLAR_CONSTANT * numpy.clip(cosi, 0, None) * lit / dau**2
scattered, thermal = exchange.absorbed(vf, prop.albedo, prop.emissivity, incident=sunlight, temperature=t[0],
                                       incident_albedo=core.albedo_at(cosi, prop))
flux = core.insolation(dau, cosi, prop, lit=lit) + scattered + thermal
```

Inside the GPU's loop the exchange does the same by itself: it takes what a
facet scatters as the sunlight falling on it less what it absorbs, both
written by `insolate`. Inside a crater of a rough surface the albedo is the
one at normal incidence.

The Sun itself changes a little: the total solar irradiance rises by 1 to 2
W/m2 from a minimum of the solar cycle to a maximum, about 0.1 per cent
(Dewitte & Nevens 2016). kalast takes the solar constant as 1361 W/m2
(`util.SOLAR_CONSTANT`) unless given another, which a run that follows the
cycle reads each step from a `SolarConstant`:

```python
sc = core.SolarConstant.series(epochs, tsi)            # a measured series (s, W/m2), or
sc = core.SolarConstant.cycle(1361.4, 0.6, 11 * year, et_of_a_minimum)
flux = core.insolation(dau, cosi, prop, lit=lit, solar_constant=sc.at(et))   # CPU
gpu.solar_constant = sc.at(et)                                               # GPU, before step_sun
```

The Moon's regolith is also denser and more conductive with depth. A graded
ground takes such a material by depth:

```python
z = core.Ground.graded_depths(dz, 2.0)                     # the layers' depths (m)
density = 1800.0 - 700.0 * numpy.exp(-z / 0.06)
conductivity = 3.4e-3 - (3.4e-3 - 7.4e-4) * (1800.0 - density) / 700.0
ground = core.Ground.graded(moon, facets, dz, 2.0, conductivity=conductivity, density=density)
```

`examples/moon/equator.py` is that ground through a lunar day, on the CPU or
the GPU, beside Diviner's temperatures.

The conduction keeps the heat flow continuous where the material changes:
the balance of what crosses the boundaries above and below each layer,
`rho c_i (T_i' - T_i) / dt = [k_{i+1/2} (T_{i+1} - T_i) - k_{i-1/2} (T_i - T_{i-1})] / dz^2`,
with `k` at a boundary the harmonic mean of the two layers -- a diffusivity
per layer in the uniform stencil would not conserve it. At the surface each
facet takes its own albedo, emissivity and top-layer conductivity. The cost:
at 5120 facets by 51 layers a step is 158 us, against 56 us for one
`Properties`.

### `core.Stepper` — a step by the scheme of one's choice

`flux_bc`, `heat_conduction` and `bottom_flux` are one explicit step in three
calls. A `Stepper` takes that step in one, or takes it by another scheme,
with the same columns, `Properties` or `Ground`:

```python
stepper = core.Stepper("crank-nicolson")
for _ in range(steps):
    stepper.step(t, flux, ground, dt, dz, bottom_flux=0.018)   # flux: W/m2 absorbed, one a facet
```

| `scheme` | order in time | stable | |
|---|---|---|---|
| `"explicit"` | 1 | while `D dt / dz**2 <= 1/2` | the three calls, with what a step cannot add to a temperature kept for the next (below) |
| `"rkc"` | 1 | about `stages**2` times further | `stages` explicit stages a step (Runge-Kutta-Chebyshev); `Stepper.rkc_stages(speedup)` gives the fewest for a step `speedup` times the explicit one's |
| `"backward-euler"` | 1 | at any step | damps what a step cannot resolve |
| `"crank-nicolson"` | 2 | at any step | the most accurate at a given step |
| `"bdf2"` | 2 | at any step | damps what a step cannot resolve; its first step is a backward-Euler one |

A `Stepper` keeps, for every scheme, the part of a step that a temperature
cannot hold: in single precision a temperature near 300 K is known to
3e-5 K, and a layer much thinner than the problem asks for changes by less
at each step. The three calls remember nothing between two steps, so with
one `Properties` such a column stands still under them: a slab of 1000
layers of 0.1 mm stepped at its limit was 2.5 K from its solution after
40 h. Stepped by `core.Stepper("explicit")` it is within one spacing of a
float of it (a `Ground` keeps the same for the three calls). Layers whose
steps are large against their temperatures are stepped as before, to the
bit. Or build kalast in double precision (`kalast.Float`).

| | |
|---|---|
| `Stepper(scheme="explicit", stages=1, newton_threshold=None, newton_iterations=None)` | `stages` for `"rkc"`. Newton's method solves the surface balance until a correction is under `newton_threshold` (K, 0.1 by default) in `newton_iterations` at most; one iteration is the balance linearised about the step before, the semi-implicit form |
| `step(t, flux, prop, dt, dz, bottom_flux=0.0)` | one step of `dt` (s): each surface from the flux it absorbs, the layers, the base from the heat flow entering it |
| `step_surface(t, temperature, prop, dt, dz, bottom_flux=0.0)` | the same with each surface's temperature given (K), for a test against a closed form |
| `reset()` | forget the steps before, after the temperatures were set from outside |
| `Stepper.rkc_stability(stages)`, `Stepper.rkc_stages(speedup)` | how far `stages` stages reach, the explicit limit being 2; the fewest stages for a step |

The explicit step is bound by the thinnest layer: with 8 mm at the top of a
graded column, a few tens of seconds. The implicit schemes are not, and take
the step that the day's curve needs. They solve each column as one system,
the surface with it: eliminated from the base up, the layers leave the
surface's balance as one equation in its temperature, which Newton's method
solves, and the layers follow from the top down. Surface and layers are at
the same time, where the explicit step solves the surface from the layers
of the step before.

Measured on the wave that a surface swinging by 100 K sends down, with ten
layers a skin depth: Crank-Nicolson and BDF2 at 200 steps a period, three
times the explicit limit, are within 0.044 K and 0.045 K, which is what the
layers themselves allow; backward Euler is within 0.45 K, and halves with
the step. On a day of sunlight they are within 0.04 K (0.41 K for backward
Euler) of the explicit scheme at sixteen times as many steps. An eclipse
that cuts the light at once is followed without ringing. One `Stepper` a
body: it keeps what its steps could not add to the temperatures in single
precision, so that a deep layer changing by less than float32 holds does not
drift.

The older solvers on node depths, `kalast.tpm.explicit.Solver` and
`kalast.tpm.implicit.Solver`, with `kalast.tpm.routine`'s coefficients and
stepping and `kalast.tpm.nonuniform`'s heat1d grid and laws, keep their names
and their numbers, computed in the core. They step nodes by the
variable-spacing second difference, where a `Stepper` steps layers by the
heat crossing between them. For new work, `Stepper`.

### `GpuStepper` — the same steps on the GPU

`kalast._rs.tpm.gpu.GpuStepper` is the `Stepper` on the GPU: the same five
schemes, the same `Properties` or `Ground` -- layered, graded, changing with
temperature -- and the heat flow at the base. The temperatures stay on the
GPU between steps.

Every GPU class of the thermal model checks that each of its passes ran whole.
Where the system cut one short (macOS can, on a GPU kept busy, without any
error), a pass computed from what it is given is given again, and otherwise
the next readback raises an error rather than return the values. At most 64
of a context's submissions wait on the GPU at once.

```python
from kalast._rs.tpm.gpu import GpuStepper

gpu = GpuStepper(ground, layers, facets, dz, scheme="bdf2")
gpu.set_bottom_flux(0.018)
gpu.upload(t)                          # (layers, facets), as core.columns makes them
for _ in range(steps):
    gpu.step(flux, dt)                 # W/m2 absorbed, one a facet, float32
t = gpu.download()                     # a readback: for a result, not every step
```

| | |
|---|---|
| `GpuStepper(prop, layers, facets, dz, scheme="explicit", stages=1, newton_threshold=None, newton_iterations=None, context=None)` | the columns and their ground; `context` a `GpuContext` to share a device with `GpuRadiance` |
| `upload(t)`, `download()`, `surface()` | the temperatures given and read back, `(layers, facets)`; the surface alone, one a facet |
| `step(flux, dt)` | one step from the flux each facet absorbs |
| `step_sun(sun_pos, au, dt)` | one step with the sunlight computed on the GPU, `S (1-A) cos(i) lit / r**2`, from the Sun's position in the body's frame (m); needs `set_geometry(positions, normals)` once, and takes `set_lit(lit)` for shadows |
| `solar_constant` | `S` of `step_sun` and `insolate` (W/m2 at 1 au): `SOLAR_CONSTANT` until set; set it each step from `core.SolarConstant.at(epoch)` to follow the solar cycle |
| `step_surface(temperature, dt)` | one step with each surface's temperature given |
| `set_bottom_flux(q)` | the heat flow entering the base (W/m2) |
| `set_properties(prop)` | the ground sent again after it was changed |
| `reset()` | forget the steps before |

A readback (`download()`, `surface()`, and every result a GPU class gives
back) raises `RuntimeError` when the GPU did not run the work or said it
failed (a lost device, an error, a command it skipped), rather than return
values it never computed.

The CPU and the GPU do the same arithmetic in float32 and differ by
rounding: within 0.0001 K on one material and 0.003 K on a graded ground
with the Moon's laws and its heat flow, by every scheme, over a day. Both
keep what a float cannot hold of each step, so that the thick layers of a
graded column, which move by less than a float's spacing a step, settle as
they would in float64. On the GPU that remainder is taken from the floats'
bits: written as a sum, Metal's compiler removed it (to 0.5.15), and the
deep layers stood still or moved by whole spacings.

The GPU cannot refuse a step. One past what the explicit scheme or RKC
reaches is refused before it is sent, from the ground as given; for a ground
that changes with temperature the limit is the script's to keep
(`ground.stability_maxdt(dz, temperatures=...)`).

`GpuTpm` is the earlier GPU model, for the explicit scheme on one material:
the scripts that use it are unchanged.

### The GPU loop on the GPU: shadows and exchange without a readback

Built on the window's own GPU, the thermal model's GPU parts take the
renderer's shadows where they are, and the exchange between bodies runs
inside the stepping; nothing is read back until a result is asked for:

```python
from kalast._rs.tpm.gpu import GpuExchange, GpuStepper
app.step()                                       # the window open
ctx = sim.gpu_context()
gpu = [GpuStepper(ground, layers, n, dz, scheme="bdf2", context=ctx) for n in facets]
for b, g in enumerate(gpu):
    g.set_geometry(centres[b], normals[b])
    sim.shadows_into(b, g)                       # each frame's lit fractions, into g on the GPU
exch = GpuExchange(vf, albedo, emissivity, context=ctx)   # vf over both bodies' facets
while app.running:
    ...                                          # pose the bodies, move the Sun
    app.step()                                   # the frame drawn, its shadows written
    for g, sun in zip(gpu, suns):                # the Sun in each body's frame
        g.insolate(sun, au)
    exch.exchange(gpu)                           # what each facet receives from the others, added
    for g in gpu:
        g.step_flux(dt)
t = gpu[0].download()                            # when a result is wanted
```

| | |
|---|---|
| `sim.gpu_context()` | the window's GPU as a `GpuContext`, after the first `step()`: a `GpuStepper`, `GpuExchange`, `GpuCraterColumns` built on it runs where the renderer's results are. In the browser, the only GPU a script has |
| `sim.shadows_into(body, target)` | each frame the window draws, `body`'s per-facet lit fractions written into `target` -- a `GpuStepper` or a `GpuCraterColumns` of that body, on `gpu_context()` -- on the GPU: what `set_lit` would be given, from the shadow maps or the ray mode as `config.shadows.method` says. `None` stops it |
| `GpuStepper.insolate(sun_pos, au)` | the sunlight each facet absorbs written where a step reads it, without the step |
| `GpuExchange.exchange(steppers, craters=None, bounces=0, tolerance=1e-6)` | each body's sunlight and surfaces gathered from its stepper, the reflections followed, and what each facet absorbs added to its stepper's flux; `craters`, one or `None` a body, given it as what other facets send |
| `GpuStepper.step_flux(dt)` | a step from the fluxes already on the GPU |

The same as the host's way within rounding: a stepper fed by `shadows_into`
against one fed by `facet_shadow` read back and `set_lit`, and two plates
warming each other through `exchange` against the exchange computed on the
CPU between steps (0.0001 K after 200 steps). See
`notes/2026-11-24_tpm_roughness/`.

### `sim.facet_incidence(body)` — the Sun on each facet, no shadow

```python
cosi = sim.facet_incidence(0)     # max(0, cos i) per facet
```

From the body's pose and the Sun's position as they stand -- the moment `mat`
or `sun.pos` is set, before `step()` draws anything. An `IndexError` for a
body that does not exist. Geometry alone: right for a convex body on its own. A body that shadows itself or another wants
`facet_illumination`, which is this times the unblocked fraction the shadow
map reads back. A pose that scales the body is taken as the renderer takes
it, each normal turned by the pose's inverse transpose.

`sim.facet_mean_incidence(body, spin_axis=None)` is its mean over a spin
about the body's own axis, from the same pose: what a column's start takes,
see "Where the columns start".

### `sim.meridian_facets(body, longitude=0.0, step=15.0)` — a meridian, pole to pole

```python
meridian, latitudes = sim.meridian_facets(0)   # facet indices, their latitudes (deg)
surface = temperature[0, meridian]             # pole to pole
```

For each latitude from -90 to 90 `step` degrees apart, the facet whose centre
lies nearest it in direction from the body's centre, on the meridian at
`longitude` -- each facet once, so a coarse mesh can give fewer -- and the
latitude each actually has. In the body's own frame, `z` its spin axis and
`x` longitude 0, on its shape as the pose stretches it: a spin or a tilt in
the pose changes nothing, a scale along the body's own axes counts, so set a
scaled pose first. Any shape centred on its origin; on a concave one, where a
direction crosses the surface twice, the facet pointing most nearly along it.
A `ValueError` for a `step` outside (0, 180] or a body with no mesh, an
`IndexError` for a body that does not exist.

### `kalast.tpm.exchange` — what facets send to one another

A facet in a concavity, or facing another body, receives beside the direct sunlight what the
facets it sees scatter and emit. The exchange is the Rust core's (`tpm::exchange`):

```python
from kalast.tpm import exchange

vf = exchange.ViewFactors.from_dense(rows)                 # a hemicube's rows, one a facet, over every facet
scattered, thermal = exchange.absorbed(vf, albedo, emissivity, incident=sunlight, temperature=t[0])
stepper.step(t, (1 - albedo) * sunlight + scattered + thermal, prop, dt, dz)
```

| | |
|---|---|
| `ViewFactors.from_dense(matrix, threshold=1e-7)` | from a full `(n, n)` matrix, leaving out what is at or under `threshold` |
| `ViewFactors.from_csr(data, indices, indptr, columns)` | from sparse rows, as `scipy.sparse.csr_matrix` holds them |
| `ViewFactors.exact(triangles)` | every pair of an `(n, 3, 3)` array of triangles by `mesh.view_factor_exact`, with nothing looked for between two of them: for surfaces that all see each other, and as a reference |
| `ViewFactors.visible(triangles, points=4, threshold=1e-7, probe=True)` | every pair that see each other, a third facet in the way counted -- the body's own relief or the other body: the exact factor times the share of the rays between `points` points on each (1, 4 or 16) that nothing crosses, each ray weighed by the factor's integrand. With `probe`, four rays first and the rest where they disagree. Every body's triangles in one frame. The CPU's twin of the hemicube |
| `.shape`, `.nnz`, `.row_sums()`, `.dot(x)`, `.csr()` | what it holds; a row's sum is the share of a facet's radiation that reaches another facet |
| `.block(first, count)`, `ViewFactors.hstack(parts)`, `ViewFactors.vstack(parts)` | the columns `first` to `first + count` (one body's), numbered from 0; parts side by side (the same rows) or one under the other (the same columns) |
| `absorbed(vf, albedo, emissivity, incident=None, temperature=None, bounces=0, tolerance=1e-6)` | `(scattered, thermal)`, W/m2 absorbed by each facet: the sunlight the others scatter, `(1 - A_i) sum_j F_ij J_j`, and their thermal radiation, `e_i sum_j F_ij J_j` |
| `leaving(vf, albedo, emissivity, incident=None, temperature=None, bounces=0, tolerance=1e-6)` | `(scattered, thermal)`, W/m2 that each facet sends out, its two radiosities `J`: what pushes the body (`kalast.tpm.forces`) |

**A reflectance law for the first scattering.** By default every facet scatters as Lambert. With
`exchange.Scattering(triangles, law, bodies=None, directions=64)`, `law` "lommel-seeliger" or
"hapke" (kalast's albedo laws, `albedo` their albedo at normal incidence), the sunlight's first
scattering follows the law:

```python
sc = exchange.Scattering(triangles, "lommel-seeliger")
scattered, thermal = exchange.absorbed(vf, albedo, emissivity, incident=s, temperature=t, scattering=sc, sun=sun_dir)
```

`sun` is the direction of the Sun in the triangles' frame. A facet lit at `mu0` scatters `A(mu0) E` (its
law's albedo), with the radiance `E f_r(mu0, mu)` toward a direction at `mu`:
`pi f_r = (w/4)/(mu0 + mu)` (Lommel–Seeliger), or `∝ H(mu0) H(mu)/(mu0 + mu)` scaled to the law
(Hapke). Within a body, what the facet's own body catches of it is counted by `directions` rays from four
points on the facet, so that a cavity keeps all it catches. What it catches is shared among the facets it
sees by `F_ij f_r(mu0, mu_ij)`, along the line between centres. Toward another body it is
`pi f_r(mu0, mu_ij) F_ij`. The later scatterings are Lambertian, as without a law; `"lambert"` is the
exchange as it is. On the GPU, `GpuExchange.set_scattering(sc)` and `set_sun(sun)` before each run, from the
host (`absorbed`) or inside the loop (`exchange`, each body's sunlight from its `insolate`): within 2e-5 of
the CPU's. Measured (`cargo test --lib tpm::directional`): each law scatters its albedo in all to
1e-6; a closed box keeps all the sunlight to 1e-5; two small facets far apart receive the point source's
`E a (pi f_r / pi) mu cos / d^2` to 2e-4.

`vf` has a row and a column for **each facet of every body**: what two bodies send to each other
and back is then in the answer, with no term of its own. `incident` is the sunlight falling on each
facet, before its albedo and with the shadows in it; `temperature` its surface temperature. `albedo`
and `emissivity` are a number or one a facet.

The radiation leaving a facet, its radiosity `J`, is `A (S + F J)` in the visible and
`e sigma T^4 + (1 - e) F J` in the thermal infrared. It is found by substitution, each pass one
reflection more: `bounces=1` keeps what the others send directly, `bounces=n` follows `n - 1`
reflections, and `bounces=0` goes on until a pass changes no radiosity by more than `tolerance`
times the largest source. A cavity that absorbs nothing never settles and is refused.

Measured: every facet of an isothermal closed box absorbs `e sigma T^4`, what it emits, within 1e-7
at any emissivity; sunlight let into a closed box is all absorbed, to five digits, after 10 passes
at albedo 0.1 and 403 at 0.95. See `notes/2026-11-23_tpm_view_factor_exact/`.

**On the GPU**, `kalast._rs.tpm.gpu.GpuExchange(vf, albedo, emissivity, context=None)` is the same
for one set of view factors and surfaces:

```python
from kalast._rs.tpm.gpu import GpuExchange
gpu = GpuExchange(vf, albedo, emissivity)
scattered, thermal = gpu.absorbed(incident=sunlight, temperature=surface)   # as exchange.absorbed
```

It agrees with the CPU within 3e-7 of the largest flux. A thread cannot tell that the reflections
have settled, so with `bounces=0` the passes are counted beforehand, enough to bring what is left
under `tolerance` (`gpu.passes(bounces, tolerance)` says how many). Pass `context` to share a device
with `GpuStepper`.

`ViewFactors.visible` on a crater in a plane (2,048 facets, `res/plane_crater_1024-5000_h=0.437.obj`):
2.8 s on the laptop's cores; each facet's share sent to the crater within 0.0003 of the GPU hemicube's at the
median and 0.004 at most, each factor over 1e-3 within 2 % at the median (the hemicube's are from each facet's
centre). Inside a box with a box in it, every facet sends all it radiates to some facet within 0.9 % at 16 points,
all rays traced. See `notes/2026-11-24_tpm_roughness/`.

`kalast.tpm.heating` keeps the older form of the same two terms, one body's rows over every body's
columns, the reflections followed on its own facets only. It computes in the core too, and gives the
same numbers where the two overlap.

### `kalast.tpm.forces` — the push of what a body sends out (Yarkovsky, YORP)

What a body emits and scatters carries momentum away: a force, which drifts its orbit (the Yarkovsky
effect), and a torque, which changes its spin (YORP). From the core's `tpm::forces`:

```python
from kalast.tpm import exchange, forces

r = forces.Recoil(triangles)                     # (n, 3, 3) in metres; one body, the torque about its centre of mass
force, torque = r.apply(emitted + scattered)     # W/m2 sent out by each facet -> (1, 3) in N, (1, 3) in N m

r = forces.Recoil(triangles, bodies=[(0, n1), (n1, n2)], factors=vf)      # a binary, every body in one frame
force, torque = r.apply(sum(exchange.leaving(vf, albedo, emissivity, incident=s, temperature=t)))

m = forces.mass(triangles, density=2170.0)       # .volume, .mass, .centre, .inertia (3, 3) about the centre
```

| | |
|---|---|
| `Recoil(triangles, bodies=None, factors=None, centres=None, directions=64)` | the push on each body of one W/m2 sent out by each facet, worked out once; `bodies` are `(first, count)` from facet 0 (one body by default); `centres` the points the torques are taken about (each body's centre of mass by default, which needs a closed mesh) |
| `.apply(sent)` | `(force, torque)`, `(bodies, 3)` each, N and N m, of what each facet sends out (W/m2) |
| `.bodies`, `.centres`, `.facets` | what it was made of |
| `mass(triangles, density=1.0)` | `.volume` (m3), `.mass` (kg), `.centre` and `.inertia`, the tensor about the centre of mass (kg m2), of a closed mesh of uniform density, its triangles turned outward |
| `spin_change(torques, axis, pole, rate, moment)` | YORP: `(d omega/dt, d gamma/dt, d psi/dt)` from torques (N m, `(n, 3)`) at even times over whole rotations and orbits, in a frame that does not turn; `rate` the spin rate (rad/s), `moment` the moment of inertia about `axis` (`axis @ m.inertia @ axis`) |
| `drift(accelerations, velocities, a, mu)` | da/dt (m/s) of an orbit, `2 a^2 <v . f> / mu`, from accelerations (a force over the mass; for a binary's mutual orbit `F2 / m2 - F1 / m1`) and velocities at even times over whole orbits: the Yarkovsky drift about the Sun, or BYORP's of the mutual orbit |
| `byorp(forces, along, pressure, radius)` | BYORP's coefficient `B = <F . t / P> / R^2` of a synchronous secondary (McMahon & Scheeres 2010; Sorli et al. 2025, eq. 7): the force along its motion over the solar pressure, averaged over a mutual orbit, over its radius squared |

A body is pushed by what **escapes** it. What a facet sends to another facet of the same body pushes
the two ends of one line, which cancel in the force and in the torque alike. So each facet recoils by
`-W a v / c`, with `v` its escape vector, `(1/pi) int cos(theta) w dOmega` over the directions in which
it does not see its own body: `(2/3) n` for a facet open to the sky, 0 inside a closed cavity. `v` is
found by `directions` rays from each of four points on the facet, spread evenly over the sky in pairs
about the normal, each with its share of the light, so that an open facet gets `(2/3) n` exactly;
`directions=0` takes every facet as open, which is right for a convex body. A YORP torque nearly cancels
over the body, so it needs more rays than a force: on two asteroids' shapes 64 gave it within 3 %, 1024
within 0.3 %. Between two bodies, `factors` give what one sends the other, along the
line between the facets' centres; the factors within a body are not used. Emission and scattering are
taken as Lambertian. The sunlight that arrives is left out: absorbed, it has no secular effect.

**On the GPU**, `kalast._rs.tpm.gpu.GpuRecoil(recoil, slots=1024, context=None)` adds each step's
force and torque into a slot on the device, and `read()` brings the slots back together, so that a
rotation's steps cost one readback:

```python
from kalast._rs.tpm.gpu import GpuRecoil
gpu = GpuRecoil(r, slots=360, context=ctx)
for step in range(360):
    ...                                         # the steppers stepped, the exchange run
    gpu.push_exchange(exchange)                 # or gpu.push_steppers(steppers, albedo, emissivity), or gpu.push(sent)
force, torque = gpu.read()                      # (steps, bodies, 3) each, N and N m
```

What each facet sends out is given from the host (`push`), made from the bodies' `GpuStepper`s
(`push_steppers`: `e sigma T^4` of each surface and the direct sunlight it scatters, from the
stepper's sunlight pass, whose flux has to be that sunlight alone), or read from a `GpuExchange`'s
radiosities after its last run, reflections included (`push_exchange`). The pushes are `Recoil`'s,
worked out once on the CPU. Each step is summed in single precision, pairwise: within 2e-6 of the CPU's
against the sum of the pushes' sizes, from the host, from steppers and from an exchange
(`cargo test --lib tpm::gpu_forces`).

Measured (`cargo test --lib tpm::forces`): a plate open to the sky recoils by `(2/3) W a / c` to
1e-12; a sphere sending out `W0 max(cos s, 0)` is pushed by `(4 pi / 9) R^2 W0 / c` within 3e-3 at
20,480 facets; a closed box looking inward, every facet sending out its own amount, is pushed by
exactly nothing; the bottom of a hemispherical bowl escapes by `(2/3)(1 - cos^3 45) n` within 3 %;
a cube's and a sphere's volume and inertia are theirs. On public shapes the YORP of (25143) Itokawa, (54509) YORP
and the secondary of 1999 KW4 against obliquity, with and without shadows and self-heating, is Rozitis & Green
(2013)'s to about 3 % of its range, and BYORP's coefficient of that secondary McMahon & Scheeres (2010)'s within 1 %.

### `kalast.tpm.roughness` — three ways of modelling roughness

Relief smaller than a facet makes a surface beam its heat back toward the Sun and keep it through the night. kalast
models it on a spherical crater two ways, and on a random relief of triangles a third (below). The crater ways (opening angle `gamma_deg`, 180 a hemisphere; `density`, the share
of each facet it covers), each on the CPU and the GPU:

| | `Crater` (Kuehrt) | `CraterColumns` |
|---|---|---|
| what | a ratio applied to what a smooth facet sends toward a detector | craters that are part of the ground, a column under each element |
| temperatures | the smooth surface's, the crater's at equilibrium | each element's, with its history |
| night, eclipses | no correction | the elements cool as columns do |
| GPU | `kalast._rs.tpm.gpu.GpuCrater` | `kalast._rs.tpm.gpu.GpuCraterColumns` |

**Kuehrt's correction** (Giese & Kuehrt 1990, Lagerros 1996, Mueller 2007):

```python
from kalast.tpm import roughness
crater = roughness.Crater(gamma_deg=180.0, density=0.5, emissivity=0.9, albedo=0.1, rh=1.5, wavelength=10.27e-6)
r = crater.corrections(normals, sun, det)       # one a facet: multiply the smooth radiance by it
r, crater_flux, flat_flux = crater.correction(incidence, emission, psi)
```

`Crater.angles(normal, sun, det)` gives the three angles `correction` takes. Beyond 75 degrees of emission the ratio
is not to be trusted (`notes/2026-08-27_conduction_solvers/`).

**Craters in the boundary condition:**

```python
craters = roughness.CraterColumns(normals, gamma_deg=180.0, density=0.5, rings=4)   # 64 elements a crater
t = core.columns(layers, facets, t0)                    # the facets' flat parts
tc = core.columns(layers, craters.columns, t0)          # the elements', element k of facet f at f * elements + k
ground_c = craters.ground(ground)                       # their ground: each facet's column for each element
for _ in range(steps):
    stepper.step(t, (1 - albedo) * flux * cosi * lit, ground, dt, dz)
    stepper_c.step(tc, craters.absorbed(sun, flux, tc[0], ground, lit=lit), ground_c, dt, dz)
seen = craters.radiance(observer, t[0], tc[0], ground, wavelength=10.27e-6)   # per facet, per unit area
```

| | |
|---|---|
| `CraterColumns(normals, gamma_deg=180.0, density=0.25, rings=4)` | a crater under each facet of `normals` (`(facets, 3)`, the body's frame), `4 rings**2` elements of equal area |
| `elements`, `columns`, `self_view`, `centres`, `frames` | its shape: `columns = facets * elements`; `self_view`, `S = sin(gamma / 4)**2`, the share of what an element radiates that the crater takes back |
| `ground(prop)` | the elements' `Ground`, or `prop` itself for one `Properties` |
| `absorbed(sun, flux, temperature, prop, lit=None, scattered=None, thermal=None)` | what each element absorbs (W/m2): the sunlight `flux` (W/m2 at the body) from the direction `sun`, past the rim, and the crater's scattered sunlight and thermal radiation, its reflections to every order; `temperature` the elements' surfaces; `lit` each facet's lit fraction; `scattered`, `thermal` what other facets send, as `exchange.absorbed` gives it |
| `equilibrium(sun, flux, prop, ...)` | `(flat, elements)` without conduction: Lagerros (1998, equation 18) |
| `radiance(observer, surface, temperature, prop, wavelength=None)` | what each facet sends toward `observer`, per unit of its area: `(1 - density)` of its flat part's `e B(T) cos(e)` and `density` of its crater's, seen through the opening; at `wavelength` (m) or over all of them. Times each facet's area over the distance squared, summed, it is the disc's flux |
| `seen(direction)` | each element's share of light from `direction` that the rim lets through, `(columns,)` |

Each element's share of the sunlight is integrated exactly over the part the rim leaves lit, whatever the number of
elements: together they take the sunlight crossing the opening, `cos(i) (1 - S)` a unit area of crater. What the
number of elements limits is how finely the temperatures vary: without conduction the columns come to Kuehrt's
integral at first order, 0.8 % at most at 8 rings and 0.2 % at 32. Over a settled turn with conduction the crater
sends out 0.999995 of what it takes. The crater's own light is that of the step before: a lag of 1.4 K at most at
400 steps a turn where the shadow moves, half at twice the steps. See `notes/2026-11-24_tpm_roughness/`.

**On the GPU**, the elements' columns step without crossing to the host:

```python
from kalast._rs.tpm.gpu import GpuContext, GpuCraterColumns, GpuStepper
ctx = GpuContext()
flat = GpuStepper(ground, layers, facets, dz, scheme="bdf2", context=ctx)
gpu = GpuCraterColumns(craters, ground, layers, dz, scheme="bdf2", context=ctx)
gpu.upload(tc)
for _ in range(steps):
    flat.step_sun(sun_pos, au, dt)
    gpu.step_sun(sun, flux, dt)                 # sun: a direction, flux: W/m2 at the body
seen = gpu.radiance(observer, flat, wavelength=10.27e-6)
```

`set_lit(lit)` and `set_incoming(scattered, thermal)` give it the shadows and what other facets send; `absorbed(sun,
flux)` reads back what the elements absorb, for a comparison. Within 3e-5 of the CPU's `absorbed`, and within
0.005 K of its columns after a turn. `GpuCrater(crater).corrections(normals, sun, det)` and `correction_many` are
`Crater`'s on the GPU: within 1e-4, but where one of its nodes lies on the rim's shadow to within the rounding,
by that node's share, up to a thousandth at its 32 by 32 nodes.

### The thermal image and the disc's thermal flux, CPU and GPU

What an observer sees of the bodies' thermal emission. Each facet sends
toward the observer, per unit of its area and of solid angle, `S`: a
Lambertian facet's radiance `L` times the cosine of its emission angle, or
what `CraterColumns.radiance` gives for a rough one. A pixel looking at a
facet sees `S / cos(e)`, which is `L` for a Lambertian facet.

```python
from kalast.tpm import radiance
band = radiance.BandRadiance(wavelength, response, emissivity=0.95)      # the table, from the Rust core
L = band(surface)                                                         # one a facet, W/m2/sr
F = radiance.disc_flux(vertices, indices, L, observer)                    # the sum over the facets, W/m2
img, facets, F = radiance.thermal_image(vertices, indices, L, pos, dir, up, width, height, fovy=fovy)   # CPU rays

sim.request_thermal_image(L)              # the GPU, through the camera, from the same render as facet_id
app.step()
img, F = sim.thermal_image()
```

**A random relief in the boundary condition** (Senshu et al. 2022; the TPM2 of Shimaki et al. 2020 on Ryugu):

```python
relief = roughness.Relief(sigma=0.4, level=2, divisions=2, seed=0)   # 2048 triangles, an rms slope of 47 degrees
relief.compute_views()                                  # the view factors between its triangles, by rays
rough = roughness.ReliefColumns(normals, relief, density=1.0)       # physics="kalast", or "senshu"
tr = core.columns(layers, rough.columns, t0)            # triangle k of facet f at f * elements + k
for _ in range(steps):
    stepper.step(tr, rough.absorbed(sun, flux, tr[0], prop, lit=lit), rough.ground(prop), dt, dz)
seen = rough.radiance(observer, t[0], tr[0], prop, band=band)      # per facet, per unit area
```

| | |
|---|---|
| `Relief(sigma=0.4, level=2, divisions=2, seed=0, spread="deviation", periodic=True, samples=4, azimuths=720)` | Senshu et al.'s relief: a patch of 32 x 32 x 2 unit triangles, the vertices of the lattice of side `2**level` moved up or down by a normal law of spread `sigma` times the side, then each triangle cut into four and the middles of its edges moved likewise, `divisions` times. Repeating across the plane, or the bare patch. `Relief.from_heights(heights, spacing, periodic)` takes a relief of one's own |
| `rms_slope_deg`, `slopes_deg`, `normals`, `areas`, `corners`, `heights`, `area_ratio` | its shape; the rms slope as kalast quotes it for craters: 30, 47 and 52 degrees for `sigma` 0.2, 0.4 and 0.5 |
| `compute_views(method="rays", rays=1024)`, `view_factors()` | the view factors between its triangles: rays over each one's hemisphere, made reciprocal, the rest to the sky; or `"disc"`, Senshu et al.'s factor between centroids, no sky |
| `lit(direction, exact=False)` | each triangle's share lit by (or in view of) a direction: from the table of its points' horizons, or by rays at the very azimuth |
| `reflectance_ratio(sun, observer)` | the relief's reflectance by the Lommel-Seeliger law over a flat surface's: their figure 12 |
| `ReliefColumns(normals, relief, density=1.0, physics="kalast", thermal=None, scattered=None, reflected=None)` | the relief under each facet, a column under each triangle: `absorbed`, `equilibrium`, `radiance`, `ground` as `CraterColumns`. `"kalast"`: the thermal exchange to every order, the scattered sunlight, what the triangles reflect in what is seen; `"senshu"`: what the others emit absorbed once, nothing scattered |
| `ReliefProfiles(relief, latitudes_deg, prop, suns, flux, period, rotations=10, layers=100, dz=0.001, scheme="crank-nicolson", physics="kalast")` | TPM2's way: the relief stepped through a day at each latitude (`suns` the Sun's directions over one turn, the body's frame), then `radiance(normals, sun, observer, band=...)` for a facet of any shape by its normal's latitude and local time, `observer` one direction or one a facet; the radiances of each latitude and step read are made once and kept for the next calls with the same wavelength or band |
| `kalast._rs.tpm.gpu.GpuReliefColumns(rough, prop, layers, dz, scheme, context)` | `ReliefColumns` on the GPU: `step_sun`, `absorbed`, `radiance`, `upload`, `download`, `set_lit`, `set_incoming` as `GpuCraterColumns` |
| `kalast._rs.tpm.gpu.GpuReliefProfiles(relief, latitudes_deg, prop, suns, flux, period, rotations=10, layers=100, dz=0.001, scheme="crank-nicolson", physics="kalast", t0=200.0, context=None)` | `ReliefProfiles` on the GPU, the same arguments and results to a float's rounding: the latitudes stepped and the facets' radiance summed on the GPU, `temperatures` read or set, `radiance(normals, sun, observer, wavelength=None, band=None)` keeping the last emission's radiances for the next calls; one `GpuContext` can serve several. Each pass's threads are counted and a pass the system cut short is run again (macOS aborts work that keeps the GPU from the screen): `redone` says how many were, 0 as a rule |

With `prop.albedo_lommel_seeliger = True` the triangles absorb by Senshu et al.'s Lommel-Seeliger law, each at its own
incidence, and with `prop.albedo_hapke = True` by Hapke's. Against their figures: the slopes' histogram and the bulk reflectance of their figures 10 and 12 come out
of the generator read as a standard deviation (`notes/2026-12-03_relief_columns/`).

A rough surface and the sunlight the surface reflects in the band go into
`L` before the image or the flux is made:

```python
E = band.solar_irradiance(dau)                                            # the Sun's in the band, W/m2
L = radiance.observed(normals, band(surface), sun, det, crater=roughness.Crater(...),
                      irradiance=E, reflectance=1 - emissivity, lit=lit)
```

`L = R L_T + rho E cos(i) lit / pi`: `R` is Kuehrt's correction for each
facet's incidence, emission and azimuth, `1 + lit (C - 1)` of a facet's
correction `C` in full sunlight, so that a facet in shadow takes none of it,
and the second term what a Lambertian facet of reflectance `rho` sends back. `sun` and `det` are the
directions of the Sun and of the observer in the normals' frame. The
correction is applied where the emission angle is under `max_emission_deg`
(75) and the incidence under `max_incidence_deg` (85), and left at 1 beyond:
near the limb a flat facet's projected area vanishes, and near the
terminator a flat facet at equilibrium goes cold while the ground of a
thermal model keeps its heat, so the ratio runs away (12 to 33 at 89.5
degrees of incidence).

On the GPU `GpuObserved` does the same where the data are:

```python
rad = GpuRadiance(facets, band.l_table[None].astype("f4"), 30.0, 500.0, context=ctx)
rad.bind_stepper(stepper)                    # the surfaces, where the stepper keeps them
seen = GpuObserved(rad, normals)
seen.bind_stepper(stepper)                   # its lit shares, as sim.shadows_into writes them
seen.set_reflectance(1 - emissivity)
rad.run()
seen.run(sun, det, crater=roughness.Crater(...), irradiance=E)
sim.request_thermal_image([seen])            # one a body, as GpuRadiance
```

| | |
|---|---|
| `radiance.disc_flux(vertices, indices, seen, observer, lambert=True)` | the flux at `observer`, `sum_f S_f A_f v_f / d_f**2`, `v_f` each facet's share in view (corners and centre, every facet hiding every other); with `lambert`, `seen` is `L` and `S = L cos(e)`, without it is `S` |
| `radiance.thermal_image(vertices, indices, radiance, pos, dir, up, width, height, fovy=None, half_height=None, distance=0)` | `(image, facets, flux)` on the CPU: a ray through each pixel to the nearest facet, as the renderer's camera has it, row 0 at the top; `fovy` for a perspective camera, `half_height` for an orthographic one, whose flux is over `distance**2` |
| `sim.request_thermal_image(radiance, band=0, distance=0)`, `sim.thermal_image()` | the same on the GPU, after the step: `radiance` one value a facet of every body, or one `GpuRadiance` a body on `sim.gpu_context()` (`run()` first, nothing crossing to the GPU). Flat meshes, as `facet_id` |
| `radiance.observed(normals, thermal, sun, det, crater=None, irradiance=0, reflectance=None, lit=None, max_emission_deg=75, max_incidence_deg=85)` | each facet's radiance as a pixel sees it, with a rough surface's correction and the reflected sunlight: for `thermal_image`, `disc_flux` (with `lambert`) and `sim.request_thermal_image` |
| `BandRadiance.solar_irradiance(dau, temperature=5772)` | the Sun's irradiance in the band at `dau` AU (W/m2), the Sun a black body at `temperature`; in the thermal infrared the Sun is some 5000 K bright |
| `GpuObserved(radiance, normals, band=0)` | `observed` on the GPU, from a `GpuRadiance` on the same context: `set_lit(lit)` or `bind_stepper(stepper)`, `set_reflectance(r)`, `run(sun, det, crater=None, irradiance=0, max_emission_deg=75, max_incidence_deg=85)`, and `compute(...)` for the values |
| `kalast._rs.tpm.radiance.Band(wavelength, response, emissivity, t_min, t_max, n_table)` | the band's table on the CPU, what `BandRadiance` wraps: `radiance`, `exact`, `brightness_temperature`, `solar_irradiance`, `table` |
| `GpuRadiance.bind_stepper(stepper)`, `GpuRadiance.run()` | the radiance from a `GpuStepper`'s surfaces where they are, and computed without a readback |

Measured on an icosphere of 5,120 facets, its radiance varying over it
(`tests/test_thermal_image.py`): the GPU's image the CPU's on 99.8 % of its
pixels (the rest on edges between facets), the two images' fluxes the same,
and both within 1e-4 of the sum over the facets. The band's integral is
numpy's to 1e-15, its table within 9e-5 of it between nodes, and the GPU's
reading of the table within 7e-7 of the CPU's. `GpuObserved` is within 3e-4
of `observed` at most (one node of Kuehrt's quadrature on the rim's shadow)
and 1e-8 at the median, and the rough image with sunlight has the CPU's flux.
See `notes/2026-11-24_tpm_roughness/` and `notes/2026-12-02_tpm_open_items/`.

## `kalast.astro` — an orbit about the Sun

For seasons: the Sun's distance and direction over a body's year.

```python
didymos = kalast.astro.Orbit(a=1.6426, e=0.3832)   # AU, eccentricity
year = didymos.period                                # s: a^1.5 sidereal years
pos = didymos.position(t)                            # AU, t s after perihelion
sim.sun.pos = -pos * kalast.util.AU                  # the body at the origin
dau = numpy.linalg.norm(pos)                         # for solar_bc
```

In the orbit's own plane: x toward perihelion, z along its angular momentum,
the body going round counter-clockwise seen from +z. A spin axis tilted in
that frame is the obliquity -- over 90 degrees, spinning backwards. Kepler's
equation is solved by Newton's method; tested against it round the orbit,
from perihelion to aphelion in half a year, and equal areas swept in equal
times. With `sim.facet_mean_incidence` for each latitude's daily-mean
sunlight, and a column for the yearly wave -- `skin_depth_1(D, year)` --
steps of a couple of days make a year a few hundred steps.

## `kalast.scattering` — reflected sunlight

The optical half of the photometry. `kalast.tpm.emit` answers how bright a
facet is from its *temperature*; this answers how bright it is from *reflected
sunlight*, which is what a ground-based visible-band light curve measures and
what the engine could not compute at all before.

Every law returns the bidirectional reflectance `r(i, e, alpha)` in one shared
convention:

```text
I = r * J * mu0          radiance leaving a facet
F = sum_f  r_f * J * mu0_f * mu_f * A_f * lit_f * vis_f / d^2
```

with `mu0 = cos i`, `mu = cos e`, `alpha` the phase angle in radians. **Note
this differs from Hapke's own `r`, which folds `mu0` in.** Factoring it out is
what lets a caller swap laws without the answer changing by `cos i`; the
reduction test in `tests/test_scattering.py` is what holds all four to it.

| | |
|---|---|
| `lambert(albedo)` | isotropic, `A / pi` |
| `lommel_seeliger(w, mu0, mu)` | single scattering off a dark regolith |
| `lommel_seeliger_lambert(w, c, mu0, mu)` | the `c LS + (1-c) L` mix of the inversion literature |
| `h_function(w, x)` | Chandrasekhar `H`, Hapke's 2002 approximation |
| `henyey_greenstein(b, c, alpha)` | two-lobe particle phase function, `c` = backward fraction |
| `opposition_surge(b0, h, alpha)` | shadow-hiding surge, `B0` at zero phase, half-width at `tan(a/2) = h` |
| `Hapke(w, b, c, b0, h, theta_bar, k)` | the full IMSA model; `k` Hapke's (2008) porosity factor, 1 for none |

```python
from kalast.scattering import Hapke, lommel_seeliger

h = Hapke(w=0.1, b=0.3, c=0.6, b0=1.0, h=0.05)
r = h.reflectance(mu0=0.8, mu=0.6, alpha=0.1)   # radians
a = h.bond_albedo()
```

**`bond_albedo()` is the spherical albedo**, the share a sphere of the surface
reflects of the sunlight that falls on it: the law integrated as it is, its
phase function, surge, roughness and porosity included.

**`k` is Hapke's (2008) porosity factor**, `1` by default, which is the IMSA
as it was: the reflectance is `k` times larger and the `H` functions are taken
at `mu / k`. From the filling factor `phi`, one minus the porosity,
`k = -ln(1 - 1.209 phi^(2/3)) / (1.209 phi^(2/3))`. Fits made with Hapke's 2012
model carry it: 1.19 for Phobos (87 % porous), 1.21 for Deimos (86 %).

**`b0` is the surge's amplitude**, `B0` in `B0 / (1 + tan(alpha / 2) / h)`. A
paper that gives `S(0)` instead (Hapke 1986) means `S(0) = B0 w p(0)`, `p(0)`
the phase function at zero phase, `henyey_greenstein(b, c, 0)`: Buratti et al.
(2024)'s 0.97 for Didymos is `b0 = 2.3`.

**`theta_bar` is Hapke's macroscopic roughness**, the mean slope angle of
relief the shape model does not resolve, in **radians** (the literature quotes
20–30° for most asteroids). It is implemented — Hapke (1984) — and must lie in
`[0, pi/2)`; anything else raises. `roughness_terms(mu0, mu, alpha)` returns
the `(mu0e, mue, S)` it works through, for comparing against another
implementation term by term.

What it is worth, measured: on a **disc-integrated sphere** it is 0.6 mmag at
opposition and 224 mmag at 60° phase for `theta_bar = 30°` — roughness is a
phase-curve effect. On a **normalised rotation curve** it is negligible at
opposition and 23 mmag rms at 20° phase, where it changes the *amplitude* by
15%, so it does not divide out and it maps straight onto a fitted axis ratio.

Do not confuse it with `kalast.tpm.roughness`, the crater models on the
*thermal* side.

**The other half is the lit and visible fractions**, which are quantised to
quarters today. `notes/2026-09-10_polygonal_shadowing_assessment/` measures
that at 0.7-40 mmag. Exact reflectance feeding a quantised area is still a
half-answer.

## `kalast._rs.shadowing` — exact partial shadowing

The other half of the photometry, beside `kalast.scattering`. Each facet's lit
fraction as an **area**, by polygon clipping, rather than as a 4-point sample.

```python
from kalast._rs import shadowing as sh
lit = sh.lit_fractions(vertices, indices, sun_direction)   # (n_facets,) in [0, 1]
vis = sh.lit_fractions(vertices, indices, observer_direction)
```

`vertices` is `(n, 3)` float32, `indices` is `(m, 3)` uint32, and the direction
points from the body toward the Sun or the observer. Same call either way —
shadowing and visibility are the same computation along different vectors.

| | `sim.facet_shadow` | `shadowing.lit_fractions` |
|---|---|---|
| answer | one of `{0, ¼, ½, ¾, 1}` | a real number |
| needs | a GPU, a shadow map, 3 bias constants | nothing |
| cost | one render + one compute pass | 7 / 34 / 156 ms at 320 / 1280 / 5120 facets |
| scales to | 3.1M facets | ~10⁴ |

**Use the GPU one for the thermophysical model** — the quantisation averages
out over a rotation and it is the only one that survives 3.1M facets. **Use
this one for photometry**, where the quantisation is worth 0.7–40 mmag and
this brings it to 0.07. Both measured in
`examples/analytical/shadow_quantisation.py`; see
`notes/2026-09-10_polygonal_shadowing_implemented/`. It gives what nothing
hides along the direction whichever way a facet faces: multiply by the
facet's `max(cos, 0)`.

**With the Sun a disc, on the CPU**, as the GPU's ray mode traces it
(`config.shadows.method = "rays"`):

```python
lit = sh.lit_fractions_disc(vertices, indices, sun, radius=6.957e8, samples=64, probe=16, facets=None)
```

Each facet's three corners and its centre, each seeing the share of the
limb-darkened disc its rays reach: `samples` rays a point, each carrying the
same share of the disc's light, turned for each point as the GPU turns
them, `probe` of them first and the rest where they disagree; a point Sun
(`radius` 0) takes one ray a point. `sun` is the Sun's centre, in the frame of
`vertices`, which are every body's: the body's own relief and the other body
both shadow. `facets=(first, count)` is one body's run of facets, for the
pattern to turn as the GPU's does for that body. 0 for a facet facing away.
Through a tree of the triangles' boxes (`kalast::rays`), on every core: 2,048
facets of a crater in 0.02 s with 64 rays a point. On the edge of a wall's
shadow it sees half the disc, and with a point Sun it is the exact clipping
wherever a facet facing the Sun is wholly lit or wholly dark.

## `kalast.lightcurve` — the disc integral

The driver the other two halves were missing. `kalast.scattering` gives a
facet's reflectance and `kalast._rs.shadowing` its lit and visible areas; this
sums them over the body, once per epoch, into the single number a photometer
measures:

```text
F = sum_f  r_f(mu0, mu, alpha) * mu0_f * mu_f * A_f * s_f
```

`s_f` is the share of the facet that is both lit and seen, clipped exactly.

`F` is in **mesh area units, per steradian, per unit incident irradiance**.
Scaling to a real flux is the caller's, because it needs the mesh's length
unit and two distances the module is not given:
`F * SOLAR_CONSTANT / r_au**2 / delta**2`. A light curve needs none of it
while the distances hold — `magnitude()` takes the ratio that removes every
constant factor. Over a night they change: Didymos's on 2022-11-18 took
8.8 mmag, which `examples/lightcurve_didymos` puts back by dividing each
epoch's flux by `(r * delta)**2`.

```python
import numpy, kalast.mesh
from kalast.lightcurve import Spin, lightcurve
from kalast.scattering import Hapke

mesh = kalast.mesh.Mesh(path="res/ico3.obj")
curve = lightcurve(
    mesh.positions * [1.6, 1.1, 1.0], mesh.indices,
    Spin(pole_lon=numpy.radians(85.0), pole_lat=numpy.radians(-40.0), period=7.63),
    sun=[1.0, 0.0, 0.0], observer=[0.94, 0.34, 0.0],
    epochs=numpy.linspace(0.0, 7.63, 90),
    law=Hapke(w=0.10),
)
curve.magnitude()                 # relative magnitudes, median-referenced
```

`vertices` is `(n, 3)` in any float dtype; `indices` is `(m, 3)` **or** flat
`(3m,)`, which is what `Mesh.indices` hands back. `law` is a `Hapke` or a
`LommelSeeligerLambert`.

| | |
|---|---|
| `flux(vertices, indices, sun, observer, law, ...)` | one epoch, geometry already placed — the general case, and the one a **binary** uses |
| `lightcurve(vertices, indices, spin, sun, observer, epochs, law, ...)` | one rotating body over a series |
| `Spin(pole_lon, pole_lat, period, phase0, epoch0)` | convex inversion's convention, **radians**; `phase_at()`, `pole()` |
| `Point` | one epoch: `flux`, `alpha`, `lit_fraction`, `overflowed` |
| `Curve` | arrays: `flux`, `alpha`, `phase`, `epoch`, `lit_fraction`, `overflowed`, `magnitude(reference=None)` |

**A binary is two lists** to `flux`, each body's vertices placed in one frame
and its own indices, as `kalast.mesh.Mesh` hands them back:

```python
flux([didymos_vertices, dimorphos_vertices], [didymos.indices, dimorphos.indices], sun, observer, law)
```

Their facets are summed together, so each body shadows and hides the other --
no concatenating, no offsetting the second body's indices by hand.
`examples/lightcurve_didymos/lightcurve.py` does so. The sum is in double
precision whatever kalast's float: a fine mesh's facets each add a millionth of
the total or less.

**`shadowing=False, visibility=False` is exact for a convex shape**, not an
approximation: no facet occludes another there, so both clipping passes return
1 and cost the run. Most shape-inversion models are convex, and it is the
difference between 11.6 ms and 0.021 ms an epoch at 1280 facets.

The mesh is **not** rotated by `lightcurve` — the Sun and observer directions
are carried into the body frame instead, two vectors per epoch rather than
every vertex. Directions may be one pair for the whole series, or one per
epoch.

**Hapke's `theta_bar` works here too**, so the pair is exact area × full
Hapke. It is checked once per call rather than per facet, and a value outside
`[0, pi/2)` raises. See `notes/2026-09-11_hapke_roughness/` for what it
costs — it is not negligible away from opposition.

**Python's lock is released** while `flux`, `lightcurve` and
`shadowing.lit_fractions` run, so a script's threads compute epochs at once:
a binary's night on every core with a `concurrent.futures.ThreadPoolExecutor`,
the geometry placed on one thread first: SPICE is not thread-safe. Take a
`Mesh`'s arrays there too: a `Mesh` is used on the thread that made it only,
and another thread reading `mesh.indices` raises.
`examples/lightcurve_didymos/lightcurve.py` computes such a night, Didymos and
Dimorphos from an observatory placed by SPICE, in a plain loop.

**A scene drawn anyway can take its light from its frames instead**
(`config.photometry`, "The flux of what the camera sees" under GPU results):
the same disc integral, from the frame's own shadows, summed on the GPU, no
thread pool. `examples/lightcurve_didymos/scene_lightcurve.py` does, DART's
shapes at their finest.

## `kalast.plot.style` — figure styles

`kalast.plot.style.load(name)` gives the figures made after it one of
kalast's matplotlib styles:

| | |
|---|---|
| `"paper"` | Arial, large labels, ticks inside on all four sides, 6 × 5 in, saved at 500 dpi to a tight box |
| `"style1"` | Helvetica, ticks inside on all four sides, 4 × 4 in, SVG when the file name gives no format |
| `"lightcurve"` | a light curve as Scheirich et al. (2024) draw one: Helvetica, ticks inside on the left and bottom with minor ones, observations as open circles in a blue and a red that alternate, the curve meeting the frame |

```python
import kalast.plot
kalast.plot.style.load("lightcurve")
plt.plot(t, observed, "o")        # open circles, blue, then red for the next
plt.plot(t, model, "k-")          # the model, a black line, as theirs
plt.gca().invert_yaxis()          # brighter up: no style can turn an axis over
```

## `kalast.telescope` — a telescope's frames of a night, and their photometry

What a ground-based observer records of a target kalast models, and what a
night's reduction makes of it: a FITS frame an exposure -- the target and
the field's stars spread by the seeing, the sky, the detector's noise --
then each frame measured, its zero point from its comparison stars, the
target's magnitude, a light curve. A model is checked the way the data it
is compared with were made.

```python
import kalast.telescope as telescope

camera = telescope.Telescope()               # TRAPPIST-North's, by default
band, sky = telescope.Band("Rc"), telescope.Sky()
effects = telescope.Effects()                # every effect on; Effects(stars=False, ...)
stars = telescope.gaia(ra, dec, 0.30, band="Rc", year=2022.88, cache="out/gaia.csv")
mag = band.magnitude(flux, r_au, delta_km)   # from lightcurve.flux or sim.fluxes()
frame = telescope.expose(camera, band, sky, effects,
                         telescope.Exposure(start_iso, 90.0, ra0, dec0, airmass, seed=i),
                         telescope.Source(ra, dec, mag, rate), stars, "(65803) Didymos")
frame.write("out/frames/0001.fits")
red = telescope.reduce(telescope.read("out/frames/0001.fits"), stars, telescope.Aperture(7.0, 13.0, 23.0))
red.mag, red.error, red.zero_point, red.comparisons
```

| | |
|---|---|
| `Telescope(...)` | optics and camera: TRAPPIST-North's published 0.60 m at F/8, 2048 x 2048 pixels of 0.60", 1.1 e-/ADU, 7 e- read noise, 0.15 e-/s dark, 100,000 e- full well; assumed 0.35 obstruction, 0.60 throughput, 1000 ADU bias. `zero_rate(band)`: electrons a second from magnitude 0 |
| `Band(name)` | B, V, Rc or Ic: the Sun's magnitude in it (Willmer 2018) and a magnitude-zero star's photons (Bessell et al. 1998); `magnitude(flux, r, delta)`, a target's from its disc integral |
| `Sky(...)` | seeing FWHM 2", Moffat beta 3, 20.5 mag a square arcsecond, 0.10 mag an airmass, the site at 2751 m: assumed |
| `Effects(...)` | each on unless switched off: `psf`, `trail`, `sky`, `stars`, `extinction`, `scintillation`, `photon_noise`, `dark`, `read_noise`, `bias`, `saturation` |
| `Source(ra, dec, mag, rate, comparison)` | degrees, magnitude above the air, motion in arcsec/s east and north; `comparison`, known well enough to calibrate a frame |
| `Exposure(start, duration, ra, dec, airmass, seed)` | when (UTC ISO), how long, where the frame is centred, through how much air; the same seed, the same frame |
| `gaia(ra, dec, radius, g_max, band, year, cache)` | the field's stars from Gaia DR3 as `Source`s, in the band by Riello et al. (2021), carried to `year`; asked of ESA's archive once, kept in `cache` |
| `expose(...)` | a frame in ADU, its header and WCS; Python's lock let go |
| `read(path)`, `Frame.write(path)` | FITS, one image: unsigned 16-bit counts or floats; any `BITPIX` read, so a real night's frames too. `Frame.data` is `(height, width)` as astropy indexes it, `Frame.header` a dict |
| `reduce(frame, stars, aperture, target=None)` | the target where its ephemeris puts it (`TARGRA`, `TARGDEC` by default), centred; comparison stars in the frame, away from it, with no catalogue neighbour in their ring, unsaturated, measured to 1 %; the zero point their weighted mean, outliers set aside by the median absolute deviation. `Reduction`: `time` (JD mid-exposure), `mag`, `error`, `zero_point` and its `error` and `scatter`, `comparisons`, the target's `x`, `y`, `flux`, `sky` |
| `airmass(altitude)`, `julian_date(iso)` | Kasten & Young (1989); UTC |

**A frame's header** says what a camera's would:
- when, how long, through what: `DATE-OBS`, `EXPTIME`, `FILTER`,
  `MJD-OBS`, `JD-MID`;
- the camera and the air: `AIRMASS`, `GAIN`, `RDNOISE`, `SATURATE`;
- the sky's projection: the WCS, `RA---TAN`, north up and east left;
- the night as it was made: `SEEING`, `SKYMAG`, `EXTINCT`;
- the target: its predicted `TARGRA` and `TARGDEC`, and `TARGMAG` above
  the air;
- the `EFFECTS` it was made with.

AstroImageJ and astropy read the frames as they do a telescope's.

**From a scene, on the GPU.** In a scene drawn for photometry, the frame's
own light can make the telescope frame:

```python
sim.config.photometry.enabled = True
sim.expose("out/frames/0001.fits", telescope.Exposure(start_iso, 90.0, ra0, dec0, airmass, seed=i),
           (ra, dec), rate, r_au, delta_km, stars, camera, band, sky, effects, "(65803) Didymos")
app.step()                                   # this frame's light, this telescope frame
...
sim.exposures_pending                        # asked, not yet written
for iteration, path, flux, mag in sim.exposed():   # written since the last call
    ...
```

The frame is asked of the frame the next step draws. That frame's summed
light, kept on the GPU, is the target's. `shaders/telescope.wgsl` makes the
frame from the same plan as `expose` (`telescope::Plan`): the target along
its trail, the stars, the seeing, the sky, then the noise drawn on the GPU.
The frame is read back a frame or two later, and its FITS written on a
thread of its own, with `TARGMAG` the rendered magnitude.
`sim.config.telescope.show` shows the last frame in the window in place of
the scene, as DS9 shows the file: through the stretch when it is on,
otherwise linear from 3 sigma under the sky to 20 above it.

Without noise the two makers give the same light pixel by pixel, within a
count rounding at peaks of 35,000; with it their noise is Poisson's
(`tests/test_telescope_gpu.py`). An exposure asked without photometry is
dropped, and the drop is said.

`examples/lightcurve_didymos/telescope.py` draws Didymos's night of
2022-11-18 as TRAPPIST-North recorded it, a frame each exposure, then
reduces the frames from the files:
- 181 frames of 90 s in Rc, made and written in 8.8 s with the scene drawn,
  against 134 s for the CPU's frames from `kalast.lightcurve.flux`;
- 119 comparison stars a frame;
- 12.7 mmag a frame;
- the measured curve 3.8 mmag fainter than the rendered one: the target
  trails against the stars, and loses that much more outside a 7-pixel
  aperture.

Not modelled: flat fields, fringing, cosmic rays, a sky changing through
the night, colour terms, a frame's rotation.

## `kalast.shape` — relief from images

A surface's relief finer than its shape model, from the images that see it,
on **maplets**: square grids of heights and albedo over a patch of the shape
model. Each pass registers every image to the maplet's shading, then fits
the heights and the albedo to every point each image shows, lit or in
shadow — the shading under many Suns, which tells a slope from an albedo;
the cast shadows, whose edges move with the heights that cast them; the
parallax, which moves where each point falls — held to the shape model above
a wavelength. With `direct=False`, stereophotoclinometry as Gaskell's: each
point's slopes and albedo from the images that see it lit, the heights
integrated from the slopes.

```python
from kalast.shape import Maplet, View

m = Maplet.from_surface(mesh.positions, mesh.indices, centre, size=201, spacing=0.0005)
views = [View(image, position, axes, focal, sun, centre=(cx, cy), valid=mask) for ...]
report = m.solve(views, law, iterations=12, levels=3, anchor=0.010, reach=0.012)
m.heights, m.albedo               # (size, size), [j, i]
vertices, facets = m.mesh()       # to load, draw, or save
```

A `View` is one image and its pinhole camera, everything in the body's frame
and the surface's unit: `image` `(height, width)` in I/F or anything
proportional — each view's scale is fitted; `position` the camera's centre;
`axes` the rows of a 3 x 3, `x` to the next column, `y` to the next row, `z`
the boresight (mirrored is allowed, as an archive may store an image);
`focal` in pixels; `centre` where the boresight falls, in pixels from the
image's corner; `sun` toward the Sun; `weight`, 1 by default, its share
against the others -- a fraction each for images seconds apart. `valid`, true for the pixels to use,
carries what the maplet cannot see from its own grid: the shape model's
shadows cast from beyond it, and terrain beyond it hiding it from the camera
— a render of the shape model in that geometry, its lit pixels whose facet
is among `m.facets`.

| | |
|---|---|
| `Maplet.from_surface(vertices, indices, centre, size, spacing, normal=None)` | over a shape model, along its mean normal there; its heights are also its `reference` |
| `Maplet(centre, normal, spacing, heights, albedo=None)` | of given heights: a synthetic terrain |
| `m.solve(views, law, iterations=6, levels=1, anchor=0.0, ...)` | `anchor` the wavelength the shape model keeps (25 spacings by default); `levels` starts coarser by halves; angles in radians. Returns a `Report` |
| `reach=0.0`, `search=4.0` | how far a view's first registration looks, in the surface's unit or in pixels, whichever is farther: what SPICE's pointing leaves, metres on the ground |
| `follow=True` | the maplet goes where the views' pointing puts it, each view weighed in ground units; off, its shape model holds it |
| `direct=True`, `curvature=0.002`, `shadows=1.0`, `stereo=1.0`, `softness=0.6` | the heights fitted to the images directly; the curvature penalty (0.02 for real images' noise); the shadows' and the parallax's weights; a shadow's edge in spacings |
| `albedo_sigma=0.3`, `offset=False`, `dark=0.1` | the albedo's freedom from its neighbours (log); an offset per view, for a coma; darker than this share of lit ground, a shadow the maplet does not cast |
| `incidence_weight=0.75` | each view weighs `1 - incidence_weight cos(i)`, its Sun's incidence on the maplet, as SPC weighs images: a high Sun's shading says more of albedo than of slopes |
| `triangles=0.4` | a view whose pixel is finer than this many spacings is compared, where the maplet lights it, triangle by triangle -- each cell's two, as `mesh` cuts them -- with the image's mean over each; its shadows stay with the points. 0 for none |
| `m.render(view, law, oversample=3)` | the maplet as `view` sees it, its own shadows cast: synthetic images, or the solution beside the image |
| `m.points()`, `m.normals()`, `m.mesh()`, `m.resampled(size, spacing)` | the grid in the body's frame, as a mesh, at another spacing |
| `Report` | `views` (a `ViewReport` each: `used`, `pixel`, `shift`, `scale`, `points`, `residual`, `correlation`), and per pass `residual`, `change`, `spacing` |

`law` is a `Hapke` or a `LommelSeeligerLambert`, the one the images are best
fitted with: the slopes are read through it. See
`notes/2026-10-14_shape_from_images/` and `notes/2026-10-15_shape_direct/`
for the method, its checks on synthetic terrain and on comet 67P.

### A whole body in maplets

```python
from kalast.shape import Surface, choose, compose, pointing

surface = Surface(vertices, indices)                 # rays against the shape model
points, normals, areas = surface.samples(0.02)       # a point a 20 m cube
flags, scale, incidence, emission = surface.sees(points, normals, position, axes, focal, (width, height), sun)
tiles = Surface.tiles(points, normals, areas, finest, size=241, overlap=0.2)   # (m, 7): centre, normal, spacing
taken = choose(scales, suns, views, seen=None, cap=70)                         # a tile's images
valid = surface.mask(maplet, view, margin=0.003)     # what the rest of the body hides or shadows
fit, behind, offsets, residuals = pointing(positions, axes, focal, centres, normals, image, tile, shift, weight, offset_sigma=0.01)
vertices, indices, albedo = compose(vertices, indices, maplets, spacing=0.0)
```

| | |
|---|---|
| `Surface(vertices, indices)` | a shape model and a bounding volume hierarchy over it: 2.7 s for 4M facets. A reduced model does for what follows |
| `surface.samples(size)` | the surface in cubes of `size`: a point on it, the facets' mean normal and their area a cube -- two where it crosses a cube twice |
| `surface.sees(points, normals, position, axes, focal, size, sun, centre=None)` | what a camera sees of the points, as `View` takes a camera: flags (1 in the frame, 2 facing it, 4 nothing between, 8 lit), a pixel's size there, the incidence and emission (radians). 17 ms an image for 179k points |
| `Surface.tiles(points, normals, areas, finest, size=241, overlap=0.2)` | maplets over the samples, each at the finest spacing its samples allow (`finest`, not a number where none): finest first, laid as a lattice grows over the surface until every sample is on one -- facing within 60 deg of its normal, not under an overhang |
| `choose(scales, suns, views, seen=None, cap=70, angle=10 deg, ratio=1.5)` | a maplet's images, as MPCD keeps them: finest first, each only if it differs from those taken by `angle` of Sun or view, `ratio` of scale, or the ground it sees |
| `surface.mask(maplet, view, margin=0.0)` | the view's pixels showing the maplet as its grid can tell it: false where the rest of the surface hides or shadows it, and `margin` around; for `View`'s `valid` |
| `pointing(positions, axes, focal, centres, normals, image, tile, shift, weight, offset_sigma, huber=3.0, iterations=25, height_sigma=0.0, fixed=None, roll=None, turn=None, group=None, time=None)` | each image's pointing from its registrations in many maplets: every shift (`ViewReport.shift`) fitted at once as the image's pointing and the maplet's offset on the ground, as SPC fixes pointing from the whole surface. Cameras as `View` takes them, `focal` a number or one each; maplets by centre and normal; one row a registration. `height_sigma`, if positive, frees each maplet's height too -- the images' parallax tells it where the surface under the maplets is a first guess. `fixed`, `(n,)` true for the cameras whose pointing is known, which keep it: they hold the maplets where they are on the whole. `roll`, `(n,)` true for the cameras whose roll about the boresight is fitted too -- an attitude known only roughly, a planned one: wrong locks are left out of those images' fit. `turn`, `(n,)` true for the cameras that see the body turned about its origin by a small rotation fitted too -- a body whose rotation model is uncertain: the maplet at `c` moves by `d x c`; within 0.05 deg about the line of sight and 0.2 across it on the tests' sphere, where a turn moves the face seen almost as a shift; not with `roll` for the same camera. `group`, `time` `(n,)`: the freed cameras of one group (0 or more; -1, none), a session, share one turn and its rate, `d = a + (t - mean t) b`, `time` in hours: images that register few maplets cannot tell three angles from a shift alone (three times closer on the tests' sessions of eight registrations an image). Returns `(pointing (n, 2) pixels to add to each camera's centre -- then a column with `roll`, the roll in radians, applied as `Rz(roll) @ axes` (rows x, y turned about z) before the shift, and three with `turn`, the body's turn as a rotation vector in radians (the surface's frame), applied to the camera as position `R.T @ p` and axes `A @ R` -- behind (n,) registrations each rests on, offsets (m, 2) -- (m, 3) with heights -- residuals (p,))`. 0.3 s for 312k registrations |
| `compose(vertices, indices, maplets, spacing=0.0)` | the shape model with the maplets in it, one mesh: each point the finest maplet's over it, then the one it is most in the middle of; `spacing` draws them coarser, for an image that sees no more. Returns `(vertices, indices, albedo)` -- pieces that overlap, not one closed surface |
| `merge(vertices, indices, maplets, size, smooth=0.0, relax=2, depth=0.4)` | the maplets merged into a closed mesh made again: the surface where their distances along their normals -- positive below each, fading at `depth` -- and the old mesh's where they weigh little cross zero, in cubes of `size`, smoothed by `smooth`. Returns `(vertices, facets, report)` as `Hull.mesh`: one closed piece whatever the maplets do, the next round's surface |
| `fuse(vertices, indices, maplets, relax=2, smooth=3, step=0.0)` | the maplets' relief laid into the mesh by moving its vertices along their normals, the facets kept: for small moves; a saddle sunk far folds, where `merge` does not |

`kalast.mesh.Mesh.from_arrays(vertices, indices)` makes the composed mesh
a body's, for `sim.add_mesh`.

### A shape from silhouettes: the visual hull

No shape model to start from: the images that show the body against the sky
say where it is not. Every view's sky carved away, what is left is the
visual hull -- the body, its concavities filled where no limb crosses them
-- as one closed mesh, for maplets to dig out.

```python
from kalast.shape import Hull, Surface, align

hull = Hull(radius=3.0)                              # the body is inside this sphere
hull.add_many(views, threshold=0.1)                  # a silhouette a View
vertices, facets, report = hull.mesh(0.020, smooth=0.030)   # 20 m cubes, closed, no tunnel
hull2 = Hull(radius=3.0)
hull2.add_many(views, within=(vertices, facets), margin=0.1)   # views that do not hold the whole body carve too
drawn = Surface(vertices, facets).draw(view)          # 0 nothing, 1 unlit, 2 lit
(dx, dy), score = align(signs, drawn > 0)             # signs: 1 the lit limb, -1 the sky by it
hull2.shift(k, dx, dy)
```

| | |
|---|---|
| `Hull(radius)` | an empty hull: nothing beyond `radius` of the frame's origin is the body, which keeps stars and a coma's glow out |
| `hull.add(view, threshold=0.1, within=None, margin=0.05)`, `hull.add_many(views, ...)` | a view's silhouette, and what it takes of each pixel, `(height, width)`: 1 the body, or what may be -- lit, brighter than `threshold` of the image's lit ground, or behind lit ground from the Sun: the night side, the shadows -- -1 the sky, 0 not valid. `within`, `(vertices, facets)` of an earlier hull widened by `margin`, bounds the body tighter than the sphere: a view that does not hold the whole body cannot tell what lies past its frame toward the Sun otherwise |
| `hull.mesh(size, rank=2, relax=3, smooth=0.0)` | the hull, `(vertices, facets, report)`: cubes of `size`, the surface where the views' distances to their silhouettes' edges -- the `rank`-th least, so that one view wrong carves nothing alone -- cross zero, smoothed first by `smooth` (closing the tunnels a few pixels' errors cut), by marching tetrahedra, closed and two-manifold; its largest piece. `report`: `genus`, `volume`, `dropped` |
| `hull.value(points, rank=2)` | that distance, in the surface's unit, positive inside |
| `hull.shift(index, dx, dy)`, `hull.centres`, `hull.names` | a view's pointing moved, in pixels |
| `surface.draw(view)` | what the view's camera sees of a surface, `(height, width)`: 0 nothing, 1 unlit, 2 lit -- a ray a pixel |
| `align(a, b, search=16)` | the shift, to half a pixel, that lays mask `b` on the signs `a` -- 1 where `b` should hold, -1 where not, 0 no matter -- and that score: a surface's outline drawn in an image's geometry (`draw(view) > 0`) on the image's lit limb and the sky beside it |
| `hull.distances(points)` | each view's own signed distance there, `(views, n)`: which carve where |

`examples/comet67p_mesh_and_shadows/mesh.py` makes comet 67P's shape this
way from 354 OSIRIS images: the hull, then maplets at 40, 20 and 10 m, each
round merged.
