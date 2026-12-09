# `app.simulation.config` reference

Every option on the **simulation's** config, what it accepts, what it does,
and where in the code it takes effect.

There are two configs, and they answer different questions.
`app.simulation.config` -- this document -- is about the thing being simulated
and the image made of it. `app.config` is about the application you are
looking at: the OS window and the editor around the scene. It holds `editor`,
`focus`, `open_in_background`, `width`, `height`, `toolbar`, `title`,
`fullscreen` and `vsync` -- the last three moved there on 15 September, having
sat on the simulation's config by accident.

**The simulation's config is a struct of groups**, and the Python surface
follows it: `app.simulation.config.<group>.<field>`. The groups are `shading`,
`light`, `shadows`, `wireframe`, `selection`, `data`, `colorbar`, `axes`,
`grid`, `hud`, `export`, `controls`, `image`, `reference`, `response`,
`stretch`, `photometry` and `debug`, and every entry below
is headed by its full path. Each `config.<group>` is a *live view* -- it reads
and writes the same config as every other view, so
`app.simulation.config.grid.color = ...` takes effect exactly as the flat name
did. The old flat names still work for one release, with a `DeprecationWarning`
naming the new path; `tools/config_renames.py` is the table.

**Every option in this document has a widget in the editor's side panel,
under its topic** -- `app.config` in its app tab, the rest in its simulation
tab --
and that is guaranteed rather than kept up by hand: `src/app/gui/config_panel.rs`
is generated from `src/app/config.rs`, and `tests/test_config_panel.py` fails
if a field has no widget. Add an option and it appears in the panel. The
exceptions are marked `:skip:` in the Rust and say why in their entry here --
`data.colormap`, which is an array a script passes; `app.config.editor`, a
checkbox that would switch the UI off from inside the UI; and
`app.config.script_folded`, which no longer does anything.

The reverse is not true of the rest of the API: see **What the panel reaches**
in `API.md` for what the editor does *not* get to.

### `app.config.focus: bool` — default `False` *(live)*
Give the whole window to the renderer: the panels get out of the way, each
coming back when the pointer reaches its edge — top for the toolbar, left for
the script, right for the config, bottom for the log — and staying while the
pointer is anywhere over it.

The edge strip is 24 points, and deliberately not enough on its own to hold a
panel open: the config panel is 300 wide, so reaching for anything in it would
leave the strip and the panel would vanish under the pointer.

Focus on the scene, in other words — not on the window, which is yours to size
by double clicking its title bar or dragging a corner, and which this does not
touch. Measured on a 1400×900 window: the viewport goes from 320×614 to
1400×900.

**The panels float over the scene here, they do not take space from it.** A
side panel shrinks the central area, so revealing one would reallocate the
render target's colour, MSAA and depth textures and shift the image under the
pointer. In focus mode the scene is drawn at the full window size behind
everything and the panels are laid on top, so the viewport is the same size
whether a panel is showing or not.

Independent of `simulation.app.config.fullscreen`, which is the OS window and
nothing else. Set both for an immersive fullscreen.


### `app.config.panels_folded: bool` — default `False` *(live)*
Fold the editor's three docked panels — toolbar, side panel, log — to their
window edges, or bring them all back. What the `N` key toggles; set it
before `start()` to open the editor folded. Each folded panel keeps egui's
thin handle at its edge and can be dragged or double-clicked back out on its
own, an arrow key folds or unfolds the one on that edge, and the field
follows the panels: it reads `True` only while all three are folded, so
bringing one out clears it and `N` then folds everything again.

The halfway house between the full layout and `app.config.focus`: the space
is the renderer's, but nothing appears or disappears on hover. Docked layout
only; in focus mode there are no docked panels to fold.
Accepted: `True` / `False`.

### `app.config.toolbar_folded: bool` — default `False` *(live)*
Fold the toolbar, the top panel, or bring it back: what `↑` toggles. Written
back every frame, so it reads `True` while the toolbar is folded however it
got there -- this field, the key, a drag on its edge, or `panels_folded`.
One field per panel; `panels_folded` is all three at once.
Accepted: `True` / `False`.

### `app.config.log_folded: bool` — default `False` *(live)*
The log, the bottom panel: what `↓` toggles. Live and written back, like
`toolbar_folded`.
Accepted: `True` / `False`.

### `app.config.script_folded: bool` — default `False`
Does nothing now: the script is the middle's editor tab, and the left edge has
no panel. Kept so a script that sets it still runs; no widget.
Accepted: `True` / `False`.

### `app.config.simulation_folded: bool` — default `False` *(live)*
The side panel, on the right -- app, simulation and files tabs: what `→`
toggles. Live and written back, like `toolbar_folded`.
Accepted: `True` / `False`.

### `app.config.theme: str` — default `"blender"` *(live, remembered)*
The colours of the UI app's panels: `"blender"`, the default, Blender's own
theme, as the panels are drawn after Blender's; `"catppuccin-mocha"`; or
`"dark"`, egui's own dark theme, whatever the system's appearance. The panels only: the scene,
its background included, is drawn by the renderer and shown as an image no
theme tints, so a frame looks the same under either, on screen and exported.
Accepted: `"blender"`, `"catppuccin-mocha"` (also `"mocha"`), `"dark"`; the
app tab's menu. Remembered by the UI app when changed there, as `fullscreen`
is: a theme chosen before stays chosen.

### `app.config.open_in_background: bool` — default `False` *(startup only)*
Open the window **without taking focus**, so a run can go on beside other work.

```python
app = kalast.app.App()
app.config.open_in_background = True   # before start() or the first step()
```

A render window normally comes up *key* and pulls the keyboard away from
whatever was in front of it. That is fine once and not fine for a script that
opens a window per case, or for a long run started while you are doing
something else. With this set the window is kept **below every normal window**
(`WindowLevel::AlwaysOnBottom`) and is not made key: drawn, animating and
interactive, but it covers nothing and has to be found and clicked before it
takes the keyboard. On macOS the process also runs as an *accessory*
application for the run -- no Dock tile, no Cmd-Tab entry -- because that is
the only thing that stops it activating at launch.

Until 22 September it was only "not key": winit still ordered the window in
*front* (`orderFront`), so it covered the terminal and took the next click,
and on macOS 14+ `activateIgnoringOtherApps:NO` goes through cooperative
activation, which lets a process launched from the *active* application --
the terminal you are reading -- activate anyway. Both fixed together; the
frontmost application sampled every 0.5 s through a 6 s background run stayed
the one that was in front, 11 samples of 11.

Measured on macOS, sampling the frontmost application every 400 ms through a
3.5 s run, three runs each:

| | first ~1.2 s | rest of the run |
|---|---|---|
| default | **the kalast process** | back to the terminal |
| `open_in_background` | the terminal | the terminal |

It never takes focus at all, and the run is unaffected: same iteration count,
and the exported frame is **pixel-identical** to a focused run. (Not to be
confused with an *occluded* window, which used to stop the simulation entirely
— that was a bug and is fixed; see `notes/2026-09-09_gpu_pass_timings/`.)

Two things are needed on macOS and this does both: the window is ordered in
rather than made key, **and** the application is stopped from activating over
whatever is in front — winit asks it to do that by default, and the window
attribute alone leaves the app coming forward regardless.

**Startup only**, and not in the config panel: it is read once while the window
is being created, so by the time there is a panel to tick it in, the window it
would have governed is already open.

Unsupported on X11 and Wayland, where winit cannot ask for it; the window comes
up focused there as before.

**Not `simulation.config.shading.background`**, which is the colour the frame is
cleared to, and not `app.config.focus`, which is about the panels *inside* the
window. Three unrelated things, which is why this one has the long name.

### `app.config.editor: bool` — default `False` *(startup only in practice)*
Draw in the editor layout. `start_editor()` is this plus `start()`, and
`python -m kalast` sets it.

Deliberately **not** in the config panel: a checkbox that switches the UI off
from inside the UI leaves nothing to switch it back on with.

### `app.config.check_updates: bool` — default `True` *(startup only)*
Ask GitHub for a newer release when the UI app opens, and offer it in the
toolbar.

The check runs on a thread of its own the moment the UI app opens -- the frame
only reads its answer off a channel -- and never when a script runs its own
window, so a run's loop never waits on the network. Set it `False` and kalast
touches the network at no point.

What it does when a newer release exists: the log panel gets this version and
its release date, the new version and its release date, and the release's
notes; the toolbar gets an **update** button. That button downloads the
release for this machine and installs it in place -- a bundle is replaced
folder by folder, a pip install runs `pip install --upgrade`, a source
checkout is told to pull -- then becomes **restart**, which starts kalast
again on the new version with the same command line. Nothing restarts on its
own. Up to date, the log says so in one line; unreachable, it says nothing.
The lines go to the log's kalast tab.

A bundle's `scripts` is never replaced. Before `examples` is, every example
you changed or added there moves, whole, to
`scripts/backup/before-v<version>/`, and the log says which.

A beta bundle -- one from the pre-release `v<version>-beta` -- is offered the
newer beta of its version, and then that version's release. It knows which
commit it was built from and when, and a beta on GitHub is newer when it was
built from another commit and published after that date; the release, when
it was made from another commit. The last beta's bundle is the release's, so
it is offered nothing. Other copies are offered pre-releases only with
`update_betas`.

**Any version** can be installed instead, from the app tab's Updates section
once the check has answered -- or its **check now** button: a list of every
version GitHub has, newest first, betas among them, each with its notes on
hover, and a button installing the one chosen in place of this one -- a newer
one, a beta, or an older one, going back. It is installed as an update is, the
examples you changed kept in `scripts/backup/`, and the toolbar offers a
restart. A version whose release has no archive for this machine cannot be
chosen; a pip install has the releases, not the betas.

`kalast --update` (or `python -m kalast --update`) does the same from a
terminal: `--beta` takes betas too, `kalast --update 0.5.12` installs that
version, older ones too, and `kalast --versions` lists them.
`KALAST_UPDATE_PRETEND=0.5.4` makes this copy claim that version, to try the
path without waiting for a release. `src/app/update.rs`.

### `app.config.update_betas: bool` — default `False` *(live, remembered)*
Offer betas too: the pre-release of the next version, `v<version>-beta`, built
from main and replaced as it moves on, beside the releases -- when its version
is newer than this one's and than the newest release's. Ticked in the app tab,
it asks GitHub again, and the UI app remembers it.

In the browser it is which kalast the page is: kalast.greghy.com is the latest
release, and ticked, the page becomes the beta, at kalast.greghy.com/beta/,
built from main as it moves on; unticked there, the release again. The browser
remembers it, and kalast.greghy.com opens as the beta while it is ticked. The
beta's kalast tab opens on `kalast v<version> beta (built <date>) started`.

### The script editor

Remembered between sessions, like the theme, when changed in the app tab.

### `app.config.neovim: bool` — default `False` *(live, remembered)*
The editor as your own Neovim, run the way VS Code's Neovim extension runs it:
`nvim --embed`, every key -- see CONTROLS.md -- with the config `neovim_config`
names. Needs Neovim 0.10 or newer, as `nvim` on the PATH or named by
`neovim_path`. The config is read with `vim.g.kalast` set, so a part of it with
no place in kalast can be skipped. If Neovim cannot be started the log says why
and the editor stays the plain one; if it quits -- `:qa`, a crash -- it is
started again, up to three times a minute.

### `app.config.neovim_path: str` — default `""` *(live, remembered)*
The `nvim` to run; empty for the one on the PATH, then the usual install
folders.

### `app.config.neovim_config: str` — default `"kalast"` *(live, remembered)*
The config Neovim reads.

- `"kalast"`: the one kalast ships, its author's.
  - kalast writes it beside its settings, into `neovim/kalast-nvim`, and
    rewrites it there when it changes.
  - Inside kalast it loads its settings, keymaps and editing plugins
    (surround, autopairs, git hunks). Its other plugins -- windows, colours,
    completion, language servers -- have no place in kalast, whose editor
    draws the text and brings its own language server.
  - lazy.nvim clones the three plugins with git the first time, into
    `~/.local/share/kalast-nvim`, apart from your own Neovim's.
- `"user"`: your own config, where Neovim looks for it.
- A path: a config folder holding `init.lua` or `init.vim`, or one file.

### `app.config.ruler: int` — default `80` *(live, remembered)*
The column the editor draws a vertical line at, 0 for none: `editor.rulers` in
VS Code, `colorcolumn` in Vim.

### `app.config.language_servers: bool` — default `True` *(live, remembered)*
Completion, hover, signatures, errors and go-to-definition in the editor, from
a language server. For Python, the first found of `ty`, `basedpyright-langserver`,
`pyright-langserver`, `pylsp` and `jedi-language-server`, beside the
interpreter the script runs with (a venv's `Scripts` or `bin`), on the PATH, in
`~/.local/bin` (`uv tool install ty`), or in Neovim's mason folder; for Rust,
`rust-analyzer`. One not installed is said so in the log, once.

A release bundle uses its own for Python, ahead of anything installed: ty,
Astral's, shipped in it. For `python -m kalast`, `pip install "kalast[editor]"`
puts ty beside the interpreter, where the search finds it. basedpyright, which
catches more type errors, is one setting away:
`app.config.python_language_server = "basedpyright-langserver --stdio"`.

ty checks the files of the project it finds above a script -- the nearest
`ty.toml` or `pyproject.toml` -- and reports no errors in a file that project
leaves out, such as one under `dist/` or in a folder git ignores. A bundle is a
project of its own, through the `ty.toml` at its root.

Each runs as a process of its own at below-normal priority, so a simulation
never waits on it, and is told the interpreter scripts run with, so `import
kalast` and numpy resolve to what the script imports -- in a release bundle,
whose interpreter is inside the executable, the bundle's packages instead. With
pyright or basedpyright, Python is checked in pyright's `"standard"` mode, with what may be `None` or unbound a warning
rather than an error; a `pyrightconfig.json` or a `[tool.pyright]` in the
project has the last word. The Python server works in the script's folder, or
the nearest one above it holding that configuration; rust-analyzer in the cargo
workspace, with a target folder of its own and no `cargo check` on save.

`KALAST_LSP_TRACE=<file>` writes every message to and from the servers to that
file, what VS Code's `trace.server` shows.

### `app.config.python_language_server: str` — default `""` *(live, remembered)*
The command starting the Python server, in place of the one found above or a
bundle's own -- `"pyright-langserver --stdio"` -- quoted where a path has
spaces.

### `app.config.rust_language_server: str` — default `""` *(live, remembered)*
The command starting rust-analyzer, likewise.

### `app.config.toolbar: str` *(live)*
What the editor's toolbar says beside Play, Restart and Step. Default
`"iteration {drawn}    {fps} fps"`; empty for a bare toolbar.

The same template as a HUD, so every placeholder below works here too --
including a precision, as `{fps:.1}`. It reads `{drawn}` rather than `{it}` by
default because once the frame for iteration 0 is drawn the counter is already
1, and "iteration 1" under a picture of iteration 0 is a lie of one frame.

**Both have `width`/`height`, and they are not the same number.**
`app.config.width` is the OS window. `app.simulation.config.image.width` is the
*image*: the camera's aspect ratio, where axis ticks project, where the colour
bar sits, and what an exported frame measures. It defaults to `0`, meaning
"follow the window" -- what a terminal run wants, and what every script got
when there was one pair of these. Set it to pin the render independently: a 4K
export from a small window, say.

While the two differ the window shows the **top-left of the image, not a
scaled version**, because the blit is a straight texel copy and cannot scale.
The export still gets the full pinned frame, which is the point of pinning it.
The editor has no such limit: it renders the pinned image at its own size and
fits it into the viewport, letterboxed. Either way the image's size is pixels,
the screen's scaling aside -- a Retina screen's double size is the window's
only.

Defined in `src/app/config.rs` (`Config`, one sub-struct per group, each with
its `Default`). Exposed to Python by `src/py/app/config_gen.rs`, **generated**
from that struct by `tools/gen_bindings.py` -- one view class per group, a
getter and a setter per field -- so a field added in Rust is reachable from a
script without anyone writing an accessor. The one exception is marked
`:py_custom:` in the Rust and written by hand in `src/py/app/config.rs`: the
colormap, which parses names and arrays.

```python
app = kalast.app.App()
app.simulation.config.image.width = 1020
app.config.vsync = False
print(app.simulation.config.grid)   # __repr__ dumps one group
```

**Timing matters -- most options are read once.** The config is consumed when
the window is created, inside `app.start()`. Set everything before calling it.

- *(live)* -- re-read by the renderer every frame. `Globals` is rebuilt and
  re-uploaded each frame (it has to be, since the automatic shadow constants
  change as the scene moves), so all the shading and shadow settings are read
  fresh; `shading.background` and the debug-draw flags are read straight from the
  config during the pass.

  **Change them per frame from a callback**, which receives the app:

  ```python
  def before_render(sim: Simulation, dt: float) -> None:
      sim.config.colorbar.enabled = sim.state.iteration > 100
  ```

  This works because `py::App` holds the config beside the app rather than
  inside it. Fetching it through the app would hit the borrow `start()` takes
  for the whole run loop and raise `RuntimeError: Already mutably borrowed`,
  which is what it used to do.
- *(live, ...)* -- also live, but realising the change costs something, so
  the note says what. Each frame compares the config against what the window
  was actually built with and acts only on a difference; a frame where nothing
  changed does nothing. The costs are:
  - *reconfigures the surface* (`app.config.vsync`) -- no GPU resource recreated, only
    the swapchain's pacing.
  - *rebuilds pipelines* (`shading.msaa`, `shading.render_back_face`) -- sample count and cull
    mode are fixed when a pipeline is created, so changing either recompiles
    the shaders. Fine on a settings change; not something to drive per frame.
  - *reallocates the shadow map* (`shadows.resolution`) -- a new depth texture
    plus the pipeline rebuild, since the texture is bound through the pass
    bind groups.
  - *rebuilds the glyph atlas* (`hud.font`) -- a brush owns its atlas, so the
    font cannot be swapped inside one.
  - *flushes the queue first* (`export.dir`, `export.sync`,
    `export.max_queued`) -- frames already queued belong to the directory they
    were queued for, so the old exporter is finished before the new one
    replaces it, and a change made mid-export blocks until the backlog is on
    disk.
- *(startup only)* -- read once during setup, so a later change updates the
  Python-visible field but **has no effect**. Only the two `debug_window*`
  flags are left here, and only for what they print while the window is being
  built; their per-frame prints follow the config as it stands.

`width` and `height` are a request, not a command: a tiling window manager or
a fullscreen window may refuse the resize. The surface follows the `Resized`
event that a granted request produces, so the change lands a frame or two
later rather than instantly.

Everything a script touches *outside* the config — `app.simulation`,
`sim.state`, `sim.huds`, `sim.bodies`, the camera and Sun, the GPU-result
queries — is in **`API.md`**.

**Frame callbacks.** The app runs two per frame, either optional:

| | when | for |
|---|---|---|
| `app.before_render` | before the frame is drawn | positioning bodies, sun, camera |
| `app.after_render` | after it is drawn | consuming GPU results for *that* frame, e.g. `sim.facet_shadow(body)` |

`app.tick` is an alias for `before_render`. Both see the same
`state.iteration` for a given frame -- the counter advances only once both
have run -- so a loop deriving an epoch from it cannot see two different
times within one frame. Scene changes made in `after_render` take effect on
the next frame, and heavy CPU work there blocks the render loop.

Rust types map to Python as: `bool` -> `bool`, `u32` -> `int`,
`f32`/`Float` -> `float`, `String` -> `str`, `wgpu::Color` -> a 4-tuple of
floats `(r, g, b, a)`.

---

## Debug / diagnostics

### `debug.app: bool` — default `false` *(live)*
Prints app-level lifecycle events. Read at `src/app/mod.rs:214` and
`src/app/mod.rs:223`.
Accepted: `True` / `False`.

### `debug.window: bool` — default `false` *(startup only)*
Prints window and GPU setup detail during surface configuration: chosen
surface format (`src/app/window.rs:114`), adapter features, device features,
and **the list of present modes the surface supports**
(`src/app/window.rs:134`). Also prints surface-reconfiguration events at
`src/app/mod.rs:147`.
Accepted: `True` / `False`.
Worth enabling once on any new machine -- it is how the vsync cap described in
`notes/2026-08-25_BENCH_mesh_resolution_results/` was identified.

### `debug.window_mesh: bool` — default `false` *(startup only)*
Prints per-mesh detail as meshes are uploaded. Read at
`src/app/window.rs:161`.
Accepted: `True` / `False`.

### `debug.simulation: bool` — default `false`
**Currently does nothing.** The field exists and is exposed to Python, but no
code reads it -- the only references are its declaration, its default, and its
Python accessors. Left in place as a placeholder.

### `debug.gpu_timing: bool` — default `False` *(live)*
Time each GPU pass with timestamp queries, readable from
[`sim.gpu_timings()`](API.md) and from the `{gpu}` HUD placeholders.

```python
app.simulation.config.debug.gpu_timing = True
...
t = app.simulation.gpu_timings()
# {'shadow': 1.51, 'render': 1.74, 'depth': 0.0, 'text': 0.0, 'gui': 0.0,
#  'penumbra': 0.0, 'facet_shadow': 0.0, 'span': 1.77, 'frame': 412.0}
```

Off by default: the queries themselves are nearly free, but reading them back
costs a buffer map per frame, and nothing needs it unless someone is asking
where a frame goes. Silently inert on an adapter without `TIMESTAMP_QUERY` --
`gpu_timings()` returns `{}` there rather than zeros, so a script can tell the
two apart.

**Read `span`, not a sum.** The per-pass figures overlap: each is how long
that pass was resident on the GPU, queue wait included, so four bodies report
4.6 ms of shadow passes inside a frame that took 3.9 ms. `span` is first
timestamp to last and is the figure to compare against a frame time. Full
write-up in `notes/2026-09-09_gpu_pass_timings/`.

### `debug.occlusion_queries: bool` — default `False` *(live)*
Count what each body actually **drew**, with occlusion queries, readable from
[`sim.visibility()`](API.md) and shown in the editor's Visibility panel.

```python
app.simulation.config.debug.occlusion_queries = True
...
app.simulation.visibility()
# {'bodies': 2, 'visible': 2, 'clipped_near': 0, 'clipped_far': 0,
#  'outside_sides': 0, 'drawn': 1, 'frame': 412}
```

Without it the panel reports each body's **bounding box against the frustum**,
so `visible` means "could be seen" — a body wholly behind another still counts.
With it on, each body's box is drawn again after the scene with the depth test
on and depth writes off, and the GPU reports how many samples survived. Zero
means the body put nothing on screen.

Drawn **last in the main pass**, once every body has written depth, so the
answer is occlusion against the finished scene. Querying the bodies' own draws
instead would count samples that passed at the moment each was drawn — which a
body drawn early and covered later still does.

A box is a conservative stand-in for its body: it can be visible where the body
is not, so `drawn` can overcount. That is the direction the frustum test
already errs in, and the safe one for a diagnostic. A camera *inside* a body's
box is special-cased on the CPU — its front faces are behind the near plane and
its back faces behind the body's own surface, so the query would report a body
filling the screen as invisible.

**It costs nothing measurable on the GPU.** The span with it on and off is
indistinguishable — 2.9 ms at 100k facets, 14.2 ms at 2.6M, either way. Note
that wall-clock frame time *does* change, by several milliseconds: the readback
forces a sync, and without one `app.step()` returns as soon as the work is
queued. That is the measurement changing, not the work. Off by default all the
same, because it is a buffer map per frame for a diagnostic.

**The counts lag** the current iteration by a frame or two, like `debug.gpu_timing`;
`frame` says which one they belong to.

### `debug.depth_show: bool` — default `false` *(live)*
Renders the shadow/depth map as an overlay instead of leaving it offscreen, by
running an extra depth-visualisation pass. Read at `src/app/pass/mod.rs:58`,
which calls `self.depth.render(view, encoder)`.
Accepted: `True` / `False`.

The camera's buffer is reversed-Z — 1 at the near plane, 0 at the far one —
and the shader undoes that before shading the ramp, so near still reads dark
and far light. The near/far it linearises with are a fixed guess rather than
the camera's own planes, so treat the ramp as indicative and not a distance.
Useful for debugging shadow acne / peter-panning alongside the `shadow_bias_*`
options.

### `light.cube_show: bool` — default `false` *(live)*
Draws a small cube at the light's position, so you can see where the sun
actually is. Read at `src/app/pass/render.rs:100`. Its size is controlled by
`light.cube_scale`.
Accepted: `True` / `False`.

`light.cube_fit` below is on by default, which is what makes the cube
*visible* rather than merely drawn: the camera's far plane is fitted to the
bodies, and the Sun is usually well outside them.

### `light.cube_fit: bool` — default `true` *(live)*
Fit the camera's frustum around the light cube as well as the bodies, which is
what makes `light.cube_show` show something. On by default for that
reason -- asking to see the light and being shown nothing is not a useful
default -- and inert unless the cube is being drawn.

The **camera** only. The light's own frustum stays fitted to the bodies,
because that is what the shadow map covers: stretching it to the Sun would
spend the whole map on empty space and leave the bodies a few texels across.

It stretches the near-to-far span a long way: `far` reaches the Sun rather
than the body's edge. Under reversed-Z that costs essentially nothing, since
depth precision no longer follows `near / far`; before reversed-Z it cost
real precision, and at one point far more than that.

The cube's box was **merged into the scene bounds with a union**, and a box
spanning the scene *and* the Sun has corners out in empty space — nearer the
eye than any geometry, and in the crater example behind the eye entirely. The
near plane was fitted to one of those and collapsed from 1.17 to 0.000028,
which under forward-Z was no depth precision at all: the crater's flat plane
and the bowl's back face, nearly tangent where they meet, z-fought into a
dashed grey line.

Each box is fitted from its own corners now, so a marker beyond the scene
extends `far` and leaves `near` where the scene put it, and the cube stays
visible when it is the nearest thing. The near plane's floor went to a
thousandth of `far` as a second guard against the same symptom; reversed-Z
made that unnecessary and it is back to a hundred-thousandth, which is only
there to keep the projection non-singular. Guarded by two tests in
`src/app/frame.rs`.

Accepted: `True` / `False`.

---

## Window

### `app.config.title: String` — default `"kalast"` *(live)*
The OS window title. Applied at `src/app/mod.rs:117` via winit's
`.with_title()`.
Accepted: any string.

### `app.config.remember_window: bool` — default `True` *(live, remembered)*
Open the UI app's window where it was left: on its screen, at its place and
size, maximised or fullscreen if it was. Off, it opens where `monitor`,
`window_x`, `window_y`, `width`, `height` and `start_fullscreen` say, every
time: the app tab shows them then -- filled, as the box is unticked, from the
window as it stands -- and remembers them as they are set there. `F` and the
green button then change the window and not `start_fullscreen`.
Accepted: `True` / `False`.

### `app.config.width: int` — default `0` *(live, remembered)*
### `app.config.height: int` — default `0` *(live, remembered)*
The OS window, in physical pixels. `0`: the size the UI app was last closed
at, or else most of the screen. Set, it wins over what the app remembers. A
request rather than a command: a tiling window manager or a small screen may
hand back something else, and the image follows whatever was actually granted
unless it is pinned below. In the app tab while `remember_window` is off.

### `app.config.window_x: int` — default `-1` *(live, remembered)*
### `app.config.window_y: int` — default `-1` *(live, remembered)*
Where on its screen the window opens: its top-left corner from the screen's,
in physical pixels. `-1`: in the screen's middle, or where the UI app left it.
Set with the window open, it moves there. In the app tab while
`remember_window` is off.

### `app.config.start_fullscreen: bool` — default `False` *(remembered)*
Open the UI app fullscreen, while `remember_window` is off. In the app tab
then. Accepted: `True` / `False`.

### `app.config.monitor: str` — default `""` *(live, remembered)*
The screen the window opens on: its number in the system's list, from `"1"`,
or part of its name -- `"DELL"`, `"Built-in"`, as System Settings names them
on macOS; `DP-1` or `\\.\DISPLAY1` elsewhere. Empty: the screen the UI app was
last closed on, where it was and at its size -- or else the main screen, the
window in its middle. Set, it wins over what the app remembers, as `width`
and `height` do; set while the window is open, it moves the window there. A
name no screen has is said in the log, with the screens there are. In the app
tab while `remember_window` is off, as a list of the screens connected: typed
into a panel, a name would move the window at every letter.

### `image.width: int` — default `0` *(live)*
### `image.height: int` — default `0` *(live)*
The image being rendered -- what the camera's aspect ratio, the axis ticks,
the colour bar and an exported frame all follow. `0` means "follow the window",
which is what a terminal run wants and what every script got when there was one
pair of these, at the window's physical pixels: twice its size on a Retina
screen. Set both to pin the render independently of the window: an instrument's
1018 x 768 frame out of any window, or a 4K export out of a small one. The
editor renders a pinned image at its size and fits it into the viewport. A
plain window shows the top-left of the image rather than a scaled copy, since
the blit is a straight texel copy; the export still gets the full pinned
frame. Export buffers are pooled by byte size, and stale-sized ones are
discarded when this changes (`src/app/gpu.rs`, the `pool_rx.try_recv()` loop
in `export_frame`).

### `image.flip_x: bool` — default `false` *(live)*
### `image.flip_y: bool` — default `false` *(live)*
Mirror the image, left to right and top to bottom. Pixel `(0, 0)` of an image
is its top-left corner, as PNG has it, and a camera fills it with the top left
of what it sees -- `up` at the top, its right on the right. An instrument whose
images are stored mirrored puts another corner of the view there, which no
camera `up` reproduces: turning `up` round turns the image by 180 degrees, a
rotation, not a mirror. `flip_y` puts the bottom left of the view at `(0, 0)`,
`flip_x` the top right, both the bottom right -- so any corner can be the first
pixel, and a frame compares with the instrument's pixel for pixel:

```python
app.simulation.config.image.width = 1018   # TIRI's browse images
app.simulation.config.image.height = 768
app.simulation.config.image.flip_y = True  # +X left and +Y down, as they are
```

The scene is mirrored, on screen and in an exported frame, and so is
everything placed through the camera: `sim.project`, a click's pick, the axes,
the navigation gizmo. The HUD and the colour bar are drawn as they are. A drag
or a key moves the image the way it goes on screen. One mirror and not the
other turns the triangles' winding round, so the scene pass culls the other
side; changing that rebuilds the pipelines, as `shading.render_back_face`
does.

### `app.config.fullscreen: bool` — default `false` *(live, remembered)*
Fill the screen. Accepted: `True` / `False`.

**The UI app remembers it**, with `theme`: a change made in the app -- `F`,
the green button, the app tab's checkbox -- is saved to `settings.toml` in the
user's configuration folder (`~/Library/Application Support/kalast/` on macOS,
`~/.config/kalast/` on Linux, `%APPDATA%\kalast\` on Windows; or wherever
`KALAST_SETTINGS` names), and the next UI app opens with it. Read before a
script runs, so a script that sets it still has the last word, and a script's
change is never saved. A window opened with `open_in_background` does not go
fullscreen, whatever is remembered.

**Where the window was left** is remembered the same way, when the UI app
closes, while `remember_window` is on: its screen, its place on it, its size,
and whether it was maximised -- fullscreen or maximised, the place it had
before. The next UI app opens there, unless `monitor`, `width` or `height`
say otherwise, or the screen is gone. A script's own window, editor or not,
remembers nothing.

On macOS this is the **simple** fullscreen — the pre-Lion kind, the one
Electron gives VS Code. The window grows to cover the screen, menu bar
included, and stays on the Space it is on: no new desktop, no swipe to reach
it, and other windows can still sit on top of it. `WindowExtMacOS::
set_simple_fullscreen`. Elsewhere it is `Fullscreen::Borderless(None)`, which
is the nearest those platforms have.

This is the **window** and nothing else. For the renderer to take the whole
window with the panels out of the way, see `app.config.focus` — the two are
independent, and setting both is rid of everything at once.

**The green button does this too, on macOS.** It is AppKit's
`toggleFullScreen:` and winit offers no hook, so the window opts out of native
fullscreen instead — `NSWindowCollectionBehavior::FullScreenPrimary` cleared —
which turns that button into a plain zoom. A zoom is instant and stays on the
Space, and `App` reads one as "fullscreen was asked for": it puts the zoom
back and applies the simple fullscreen. The window therefore remembers the
size it had before the button was pressed.

`F` toggles it from the keyboard, which is the way out: simple fullscreen
hides the title bar, and with it the button.

**The transition used to be the expensive part, and is not any more.** Native
fullscreen — `Fullscreen::Borderless`, what the green button does — moves the
window to a Space of its own, and that animation was measured stalling the
render loop badly:

| | stall acquiring a drawable |
|---|---|
| launched native fullscreen, `shadow_pcf = 0` | 104 ms, once, at startup |
| launched native fullscreen, `shadow_pcf = 4` | 588 ms, once, at startup |
| **toggled** to native fullscreen while running | **1001 ms and 3725 ms**, repeatedly |
| toggled to **simple** fullscreen while running | nothing measurable |

1001 ms was not a coincidence: it is Metal's `nextDrawable` timeout, so during
a native toggle the compositor handed out no drawable at all for a full
second. The Space animation moved the window to a new surface mid-flight,
winit delivered a burst of `Resized` events, and each one reconfigured the
swapchain and invalidated the drawable pool while the render loop kept asking
at full rate.

Simple fullscreen has none of that machinery — it is a resize. Measured over
140 frames across a toggle at `shadow_pcf = 4`, four runs: 24, 25, 26 and
53 ms, and only twice did the worst frame fall anywhere near the toggle. One
long frame is what reallocating the swapchain and every render target at a
larger size costs, and it is the whole of it.

It also took the scale-factor change with it, which is what used to crash a
green-button fullscreen before `ScaleFactorChanged` was handled at all.

### `shading.render_back_face: bool` — default `false` *(live, rebuilds pipelines)*
Whether triangles facing away from the camera are drawn.

- `false` (default): back faces are culled -- `Some(wgpu::Face::Back)` on the
  main render pipeline.
- `true`: no culling, both winding directions drawn.

Set at `src/app/pass/render.rs:47`, consumed by `RenderPipeline::new`
(`src/app/gpu.rs:50`), which puts it in the pipeline's `PrimitiveState`
alongside `front_face: Ccw` (`src/app/gpu.rs:114-115`).
Accepted: `True` / `False`.

Leave it `false` for closed shape models -- back faces are invisible there, so
culling them is free performance. Verified on the full-resolution
Didymos/Dimorphos meshes: culled vs unculled renders differ in **5 pixels out
of 1,040,400**, all on silhouette edges.

Set it `true` for geometry that is *not* closed -- open craters, clipped
sections, single-sided surfaces -- where the inside of the shell has to be
visible from outside. Otherwise those faces vanish.

The shadow pass reads the same flag. `false` culls back faces there too: on
closed geometry the nearest surface along any ray from the light is a front
face, so the depth map is identical and the pass is 20 % cheaper (10.9 to
8.7 ms a frame on the Didymos pair at 3M facets). `true` leaves both passes
unculled, so non-closed geometry is seen, and casts, from whichever side
faces the camera or the light. Since 22 September; before that the shadow
pass was unculled regardless (`notes/2026-09-22_indexed_shadow_pass_and_caster_culling/`).

**This option previously did nothing.** Every pipeline passed `cull_mode:
None` (no culling at all, equivalent to `render_back_face = true`), with the
intended value sitting in a comment. Wiring it up means the default `false`
now culls -- a behaviour change, though as measured above an invisible one for
closed meshes.

### `shading.lod: bool` — default `True` *(live)*
Draw a large mesh by the parts the camera can see, each only as fine as the
image can show it.

A flat mesh of 16,384 facets or more is split, on a thread of its own once
loaded, into a tree of patches simplified a level at a time (a few seconds
for 12.9M facets; until then the mesh is drawn whole). Each frame draws the
patches in view and facing the camera, at the level whose triangles are about
`shading.lod_pixels` across. A patch hangs a skirt below its edge, so patches
at different levels leave no gap, and every triangle shows the colour, mode
and value of an original facet. The shadow maps fit to what the camera sees.
The facet-id pass and the per-facet shadow query always see the full mesh.

On Mars from the Hera swing-by (12.9M facets, 1020 px, an M1 Pro), the GPU
frame went from 100 ms drawn whole to 1.6 ms far away and 4 ms at closest
approach.

### `shading.lod_pixels: float` — default `2.0` *(live)*
The size, in pixels, of the triangles a patch is drawn with: smaller is finer
and slower. 2 is about a triangle per pixel. On Mars at Hera's closest, after
a one-pixel blur, the image is 0.25 % from every facet drawn at 1.5, 0.35 % at
2 and 0.76 % at 3.

### `shadows.lod_pixels: float` — default `3.0` *(live)*
### `shadows.lod_texels: float` — default `2.0` *(live)*
How fine the shadow maps draw a large mesh **outside the camera's view**, in
the camera's pixels and in shadow-map texels; whichever is coarser is used.
Where the camera looks, the maps hold the very triangles it draws: a coarser
caster above a finer receiver would shadow it wherever the coarse surface
passes above the fine one, across every crater floor. With
`shadows.access_shadow_map`, or a per-facet shadow query pending, the maps
take the full mesh.

## Camera response

What the camera does to the image it records: its point spread -- a Gaussian
core and up to two exponential halos -- and a smear along a line, the image
moved across the sensor during the exposure. The image drawn, exported and
read (`sim.reference_image()`) is the scene through it; the HUD, the axes and
the colour bar are drawn over it as they are.

```python
r = app.simulation.config.response
r.enabled = True
r.core = 2.19                                 # pixels, the Gaussian's sigma
r.halo_share, r.halo_scale = 0.012, 53.0      # 1.2 % of the light, exp(-r/53)
r.halo2_share, r.halo2_scale = 0.282, 434.0   # 28.2 %, exp(-r/434)
r.smear, r.smear_angle = 2.34, 0.0            # pixels, along the rows
```

-- the HRSC SRC's, fitted to its images of Phobos
(`notes/2026-10-12_phobos_hrsc_shadows/`): `examples/phobos_shadows_fit/simple.py`
draws its image through it.

Applied to the image's floats by an FFT on the GPU, the image padded with
zeros to twice its size in powers of two. Each part of the point spread is
normalised over the offsets of that padded image, the light it spreads
further put back within it -- as `examples/phobos_shadows_fit/hrsc.py`'s
response has it, whose parameters these are; against it in float64, within
10^-6 of the brightest (`tests/test_response.py`). The core holds the light
the halos do not; their shares over 1 together are scaled down to 1.

With a reference image, its mean goes through it -- turning it on or off, or
changing it, carries the sum on -- and once done is transformed once. Without
one, the image is drawn as a reference's sample is, single-sampled into
floats, the response smoothing its edges instead of MSAA, and transformed
every frame: 27 ms at 1008 x 1018 -- a 2048 x 2048 transform -- on an M1 Pro.
An image whose transform needs more memory than the GPU binds is drawn
without it, and said so.

### `response.enabled: bool` — default `False` *(live)*
Apply it.

### `response.core: float` — default `0` *(live)*
The core's standard deviation, pixels: a Gaussian holding the light the halos
do not. `0`: a point.

### `response.halo_share: float` — default `0` *(live)*
### `response.halo_scale: float` — default `0` *(live)*
### `response.halo2_share: float` — default `0` *(live)*
### `response.halo2_scale: float` — default `0` *(live)*
The halos: each a share of the light spread as `exp(-r / scale)`, the scale in
pixels.

### `response.smear: float` — default `0` *(live)*
### `response.smear_angle: float` — default `0` *(live)*
The smear's length, pixels, and its direction, degrees from the image's x axis
toward its y axis, down the image: each point drawn out to a segment, each
pixel of it taking the length its square holds -- along the rows, a box with
partial ends.

## Stretch

How the image's values are shown, as SAO DS9 scales an image: each value taken
from between two limits -- black at the low one, white at the high one --
through a function, for faint and bright to show together. The window and
exported frames show it; `sim.reference_image()` still reads the values
themselves, and the HUD, the axes and the colour bar are drawn over it as they
are. In the shaded colour mode only: the data mode's colours are data.

```python
s = app.simulation.config.stretch
s.scale = "sqrt"          # linear, log, pow, sqrt, squared, asinh, sinh, histequ
s.limits = "percent"      # user, minmax, percent, zscale, zmax
s.percent = 99.5          # 0.25 % of the values cut below, 0.25 % above
```

-- the square root of the brightest 99.5 %, close to how
`examples/phobos_shadows_fit/compare.py`'s figures show HRSC's images. `sim.stretch_limits` reads the limits found.

A value is a pixel's largest channel as the image stores it -- `exposure *
I/F` with `shading.srgb_mode = "linear"` -- and the background counts. The limits
come from every pixel, each frame, on the GPU; the functions are DS9's, each
made 1 at the high limit exactly, so the result is within 0.2 % of DS9's.
What is shown goes where the value went: stored as it is with `srgb_mode =
"linear"`, through the sRGB curve with `"screen"`. With a reference image, its mean -- through
the camera's response when on -- is what is stretched, and changing the
stretch carries the sum on.

Off -- `"linear"` between `"user"` limits of 0 and 1, the default -- the image
is drawn as it was. On, it is drawn into floats first, single-sampled, as with
the camera's response: `shading.msaa` does not apply, and the reference
integrates each pixel. At 1008 x 1018 on an M1 Pro, a frame of the maps took
2.8 to 3.7 ms with a stretch, against 3.2 ms without one at 4x MSAA
(`tests/test_stretch.py` checks each against numpy and astropy).

### `stretch.scale: str` — default `"linear"` *(live)*
The function of `x`, from 0 at the low limit to 1 at the high one; `a` is
`stretch.exponent`.

| Value | `y` | |
|---|---|---|
| `"linear"` | `x` | the default |
| `"log"` | `log(a x + 1) / log(a + 1)` | the faint lifted |
| `"pow"` | `(a^x - 1) / (a - 1)` | the bright spread |
| `"sqrt"` | `sqrt(x)` | |
| `"squared"` | `x^2` | |
| `"asinh"` | `asinh(10 x) / asinh(10)` | linear in the faint, logarithmic above |
| `"sinh"` | `sinh(3 x) / sinh(3)` | |
| `"histequ"` | the share of the values between the limits below `x` | histogram equalisation, over 2048 bins |

### `stretch.limits: str` — default `"user"` *(live)*
| Value | Low and high |
|---|---|
| `"user"` | `stretch.low` and `stretch.high`, the default |
| `"minmax"` | the image's least and greatest values |
| `"percent"` | the values `stretch.percent` of them lie between, as many cut below as above: from a histogram of 32 bins an octave, read across the bin, to well under 1 % |
| `"zscale"` | IRAF's zscale, as DS9 and astropy have it: a line fitted to 1000 of the values, sorted, the outliers cut, its slope over `stretch.contrast` about the median -- for a sky and its faint objects; astropy's own to 10^-4 |
| `"zmax"` | zscale's low limit, and the greatest value |

### `stretch.percent: float` — default `99.5` *(live)*
With `"percent"` limits: the share of the values between them, from 50 to 100;
100 is `"minmax"`.

### `stretch.low: float` — default `0.0` *(live)*
### `stretch.high: float` — default `1.0` *(live)*
With `"user"` limits: the values shown black and white, in the image's values --
1 is white unstretched.

### `stretch.exponent: float` — default `1000.0` *(live)*
The `"log"` and `"pow"` scales' `a`, DS9's default.

### `stretch.contrast: float` — default `0.25` *(live)*
zscale's contrast, IRAF's default: the limits are the fitted line's ends with
its slope divided by it, so less widens them.

## Photometry

The flux of what the camera sees, from the frame itself, for `sim.fluxes()`
(`API.md`, "The flux of what the camera sees").

### `photometry.enabled: bool` — default `False` *(live, rebuilds pipelines)*
The image drawn for photometry, once: the frame's shadow maps or rays and
the bodies' scattering laws, the full meshes with their own normals,
single-sampled floats, nothing of the ambient light, the bodies' colours or
the wireframe. That image is shown, at the exposure, through the response
and the stretch when they are on, and each frame that advances it is summed
-- every pixel's I/F times its area, the disc integral
`kalast.lightcurve.flux` gives. An orthographic camera only, every body in
the frame; a frame is drawn whole, never in bands, and not while a
reference image is summed. Off, the image is drawn as always: levels of
detail, multisampling, smooth normals.

---

## Telescope

A telescope's frames, made on the GPU from the rendered light
(`sim.expose`, `API.md`, `kalast.telescope`).

### `telescope.show: bool` — default `False` *(live)*
In the settings once a script has made a telescope frame (`sim.expose`):
before that there is none to show. The window shows the telescope's last
frame in place of the scene, fitted to
the image, its rows as DS9 shows a FITS file's. It goes through the stretch
when `stretch` is on, and is linear from 3 sigma under its sky to 20 above
otherwise. The bodies are still drawn, for their light, and the scene's
overlays are left out.

---

## Presentation

### `wireframe.antialias`, `axes.antialias`, `hud.antialias`: `bool` — default `true` *(live)*
Smooth the wireframe, the axes' lines and the text, each apart from the
others and from `shading.msaa`, which smooths the bodies' own edges. Off, a
pixel is line or not, text or not:

```python
app.simulation.config.wireframe.antialias = False
app.simulation.config.axes.antialias = False
app.simulation.config.hud.antialias = False   # the HUDs and every label
```

Each overlay smooths itself, so the mesh's MSAA was never what smoothed most
of them: the mesh's shader blends the wireframe's edges in over a pixel, and
the font's coverage smooths text. The axes were one-pixel lines smoothed by
MSAA alone; each segment is now a strip widened on screen, whose shader blends
the line's edges or cuts them, its own edges transparent so the mesh's MSAA
changes nothing. Hard text is drawn on a layer of its own and copied over
wherever a glyph covers half the pixel, opaque. A hard edge cuts where the
smooth one is half, so a line keeps its width. The ground grid and the gizmo
smooth themselves always. `hud.antialias` covers every piece of text drawn
over the image: the HUDs, and the axes', facets', colour bar's and gizmo's
labels.

### `wireframe.fade: bool` — default `false` *(live)*
Fade the wireframe out as a body recedes far enough that its facets stop being
resolvable — between 4 px and 1 px facets, off entirely below one.

Past about a pixel per facet the three edges cover the whole triangle, so the
mesh reads as a sheet of wireframe colour: a shadowed body at distance comes
out grey rather than black, which is the wireframe overwriting the shading
rather than drawing the mesh. Measured on a 1280-facet sphere, switching it on
takes a 150-unit view from a 0.30 mean difference against `wireframe_mode = 0`
to **0.0000** — byte-identical to having no wireframe at all.

**Distance only.** The measure is `1 / fwidth(bary)`, a triangle's height in
pixels, taken over its *largest* height. Foreshortening squashes one screen
direction and leaves the perpendicular one alone, so measuring by the smallest
height faded the wireframe around a sphere's limb at any distance — angle doing
the work distance should. With the largest, coverage across a sphere's disc is
flat from centre to limb (0.770 to 0.782).

Only applies to `wireframe_mode = 2`, where there is a shaded surface
underneath to fade into; mode 1 is wireframe alone and would simply vanish.
Thresholds are `WIRE_FADE_MIN_PX` / `WIRE_FADE_FULL_PX` in
`shaders/mesh_shadow.wgsl`. It lives in the `Globals` slot `value_mode` left
behind when it was removed, so the uniform layout is unchanged.

### `app.config.vsync: bool` — default `false` *(live, reconfigures the surface)*
`true` requests `wgpu::PresentMode::Fifo` (vsync, frame rate pinned to the
display refresh rate). `false` requests `PresentMode::Immediate` (uncapped).
Resolved by `pick_present_mode` at the bottom of `src/app/window.rs`, used at
`src/app/window.rs:127`. If the requested mode is not supported it falls back
to `caps.present_modes[0]`, which is always available — and `false` that
silently lands on `Fifo` prints a warning, since a capped run that looks
uncapped is the whole problem.
Accepted: `True` / `False`.

**Default `false` since 15 September**, so a measurement is never silently
capped. With vsync on, a GPU faster than the display simply reports the refresh
rate: on a 239 Hz panel the render loop measured exactly 239.46 it/s regardless
of scene complexity, which made a 3.1M-facet scene look identical to a
100k-facet one. Details in `notes/2026-08-25_BENCH_mesh_resolution_results/`.
**Fifteen** lines across the examples already set `False` by hand — the sign of
a wrong default rather than of fifteen careful authors — and all fifteen were
removed once it became the default. The four in `tests/` were kept
deliberately: a test that needs a setting should pin it rather than inherit it,
or it starts passing for a reason it does not state.

**Set it to `True` when you are looking at a scene rather than timing one** —
an uncapped viewer redraws as fast as the GPU allows, which spins the fan for
a still image and can tear.

Before this option existed, `present_modes[0]` (typically `Fifo`) was the
unconditional choice, so every run was vsync-capped.

### `shading.msaa: u32` — default `4` *(live, rebuilds pipelines)*
Multisample anti-aliasing on the main render pass: `1` turns it off, `2`, `4`
and `8` take that many samples a pixel -- a list of those in the settings.
MSAA takes powers of two, and which a GPU has is its own: an Apple M1 Pro has
1x, 2x and 4x, no 8x. Accepted: any `int`, and a count the GPU lacks falls back
to the largest it has below, the console naming the GPU and its counts:

```text
msaa: 8x is not supported by Apple M1 Pro (Metal), which has 1x, 2x and 4x: using 4x
```

(`MsaaSupport`, `src/app/pass/render.rs`, asked once when the window is made.
Asking wgpu for a count the GPU lacks would otherwise panic at pipeline
creation.)

On by default because **every silhouette this renderer draws is a
measurement** — a limb, a terminator, an apparent diameter. At one sample per
pixel each is quantised to whole pixels, which biases anything fitted from an
exported frame.

**Only the main pass is multisampled.** The shadow, facet-id and hemicube
passes stay single-sampled on purpose: they carry ids and depths, not colour,
and averaging an id across samples yields an id belonging to no facet — and
the facet-id buffer is what attaches a temperature to a pixel in the FITS
products. The light cube is drawn inside the main pass, so its pipeline takes
the same count; wgpu rejects a pipeline whose count disagrees with the
attachments in flight.

**Exports are unaffected in shape or size.** The pass draws into a
multisampled buffer and resolves into `render_texture`, the same
single-sample target that has always been blitted and exported, so nothing
downstream changed.

**Caveat:** `debug.depth_show` mirrors the main pass's depth only at
`msaa = 1`. Above that the pass writes its own multisampled depth buffer, and
the debug view is not it.

Unmeasured: there is no before/after on a fitted limb radius or centroid. MSAA
changes edge pixel values, so a measurement taken from a 1-sample export and
one from a 4-sample export are not the same measurement.

---

## Frame export

Frames are written as `{export_dir}/{N}.png`, `N` counting up from 0.
Exporting is triggered per-frame from the simulation, not from the config:
`sim.export_once()` for a single frame, `sim.toggle_export()` for continuous
export. See `src/app/simulation.rs:70` and `src/app/window.rs:359`.

### `shadows.access_shadow_map: bool` — default `false` *(live)*
Read the shadow map back per facet: computes solar occlusion for **every**
body each frame, read from
`after_render` with `sim.facet_shadow(body)` -- an array of occluded
fractions in `Mesh.facets` order, `0.0` fully lit to `1.0` fully shadowed,
`1.0` where the facet faces away: its corners and centre looked up as the
image's pixels are -- the same lookups, `shadows.pcf`'s kernel included, and
with the Sun a disc (`light.sun_as_point` off) the fraction of the
limb-darkened disc they do not see, penumbrae graded. Bodies not computed
this frame return `None` rather than a stale array.

Off by default because it is not free: ~1.6 ms per body at 100k facets and
~7.3 ms at 3.1M, dominated by the blocking readback. Turn it on for
thermophysical or radiance work, leave it off when you only want images.

For sparse use -- only particular epochs -- leave it off and call
`sim.request_facet_shadow(body)` from `before_render` for the frames you
want.

Full write-up, validation against ray tracing and accuracy budget in
`notes/2026-08-26_facet_shadow_query/`.
Accepted: `True` / `False`.

### `export.dir: String` — default `"out/frames"` *(live, flushes the queue first)*
Destination directory, created if absent (`src/app/gpu.rs`,
`FrameExporter::new`). Numbering **resumes after any files already present**,
so an existing run's frames are never overwritten -- the directory is scanned
once at startup for the highest numeric filename.
Accepted: any path string. Forward slashes work on Windows.

Give dev/test runs their own directory. Two `FrameExporter`s pointed at the
same directory race on both the startup index scan and any cleanup, so an
`rm -rf` of one process's directory can delete files another just wrote.

### `export.sync: bool` — default `false` *(live, flushes the queue first)*
Chooses how exported frames reach disk.

- `False` (async, default): the GPU->CPU copy is spread across frames and
  drained non-blockingly, then PNG encoding and the disk write happen on a
  pool of background threads (2-8, `available_parallelism` clamped). The
  render loop only pays a buffer copy and a cheap handoff.
- `True` (sync): `export_frame` blocks until that frame is on disk, via
  `save_last_blocking` in `src/app/gpu.rs`. A full GPU stall plus encode plus
  write, inline on the render thread, every frame.

Both paths call the same `save_job` function, so output files are identical.

Accepted: `True` / `False`.

**Why you might want `True`.** The async queue is *unbounded*. If the render
loop outruns the encoders -- easy on a fast GPU -- the backlog grows without
limit, each queued frame pinning a mapped GPU buffer, and anything still
queued when the process dies is silently lost. Measured at 1020x1020, vsync
off, debug build:

| | async | sync |
|---|---|---|
| Render rate | 626 it/s | 4.84 it/s |
| RSS after ~16 s | 30 GB, growing ~2 GB/s | 340 MB, flat |
| Frames on disk (500-iteration run) | 32 / 500 | 500 / 500 |

The async rate is largely queueing debt: sustained on-disk throughput was
~5.6 frames/s, so 4.84 it/s is close to the honest end-to-end cost.

Async is the right default for interactive use and for runs that export
sparsely. Use sync when every frame must land and memory is a concern.

Regardless of mode, call the app's normal shutdown path -- `finish()` blocks
until the queue drains (`src/app/gpu.rs`). Killing the process mid-run
abandons whatever is outstanding and leaves as many truncated trailing files
as there are save workers.

### `huds: list[Hud]` — default `[]` *(live)*
### `hud.font: String` — default `""` *(live, rebuilds the glyph atlas)*
On-screen overlay text, drawn over the swapchain after the blit, and by
default into exported frames too (`export.hud`).
Empty draws nothing.

`app.simulation.config.huds` and `app.simulation.huds` are **the same list**, not two.
Declare the HUDs once at setup and edit them per frame in `before_render`;
the objects handed back are the live ones, so setting `.text` takes effect
without reassigning anything.

```python
app.simulation.config.huds = [
    kalast.app.Hud("{it}/{nit} ({its} it/s)"),                 # top-left
    kalast.app.Hud("{fps} fps  {ms} ms", anchor="bottom-right"),
    kalast.app.Hud("", x=200, y=120, size=24.0),               # filled in below
]
app.simulation.config.hud.font = "Arial"                 # or a path; built-in otherwise


def before_render(sim: Simulation, dt: float) -> None:
    app.simulation.huds[2].text = f"epoch {spice.et2utc(et, 'C', 0)}"
```

A HUD that `before_render` does not touch keeps the text it had — these are
persistent objects, and only the placeholders re-expand each frame. A HUD
whose text is empty draws nothing, which is how to declare one now and fill
it in later.

Text set from a script is **still a template**, so `sim.huds[0].text =
f"{i}/{n} {{fps}} fps"` works — the placeholders below expand in whatever
is there.

#### Placeholders

| | |
|---|---|
| `{it}` | iteration count, `sim.state.iteration` |
| `{drawn}` | the iteration the frame **on screen** was drawn for |
| `{nit}` | the run's length, `sim.state.pause_after_iteration + 1`, if set, else `?` |
| `{its}` | iterations per second; `0` while paused |
| `{fps}` | frames per second |
| `{ms}` | **frame time in milliseconds**, i.e. `1000 / fps` |
| `{paused}` | `PAUSED` when paused, empty otherwise |
| `{gpu}` | GPU time for the frame, first timestamp to last |
| `{gpu_shadow}` `{gpu_render}` `{gpu_depth}` `{gpu_text}` `{gpu_gui}` `{gpu_penumbra}` `{gpu_facet_shadow}` | one pass each; `penumbra` the Sun's disc's, `facet_shadow` the lit fractions given to the thermal model |

The `{gpu*}` set needs `gpu_timing = True` and reads `0.00` without it. They
carry two decimals by default rather than one, since a pass often runs in
tenths of a millisecond. **`{gpu}` is the frame's span, not the sum of the
passes** -- the per-pass figures overlap, and adding them gives a number
larger than the frame they happened in.

`{ms}` is the same information as `{fps}` inverted, but it is the one you
compare against a frame budget: 8.3 ms is the whole of a 120 Hz frame, and
"11.8" says immediately that you are missing it where "85 fps" does not.

#### `pin`

A HUD's `pin` is used in place of its `text` while it is set, whatever `text`
says. It is how the editor's HUDs section takes a HUD off a script: a callback
that assigns `text` every iteration owns it completely, and a *driven* script
(`while app.step():`) goes on assigning even while paused -- pausing stops the
iteration counter, not a `while` loop the script owns -- so there is nowhere
else an edit could stand.

Typing in that section sets it; its release button, or `hud.pin = None`, gives
the HUD back. The script goes on writing `text` throughout, harmlessly.

`{drawn}` trails `{it}` by one for the whole of every frame: the counter moves
on only after the frame it belongs to has been drawn, so `{it}` is how many
iterations have been *begun* and `{drawn}` is the one you are looking at. While
paused they differ too -- the counter has already stepped past what is on
screen, and `{drawn}` stays on the last frame that advanced.

`{nit}` reads `?` rather than a number when nothing has set `pause_after_iteration`, because
the engine genuinely does not know how long your run is. `{its}` and `{fps}`
differ **only** while paused: `P` stops the iteration counter but not the
render loop, so reporting the frame rate as an iteration rate would be false.

An unrecognised `{name}` renders verbatim — `"{nope} x {it}"` gives
`"{nope} x 1"` — so a typo, or braces in your own text, cannot break the frame.

#### Number format

**Rates are whole numbers** unless you ask otherwise: `{fps}` → `60`,
`{fps:.1}` → `59.6`, `{fps:.2f}` → `59.62`. A frame rate quoted to a tenth is
noise and the digit churns without informing anyone. `{ms}` is the exception
and keeps one decimal by default, since whole milliseconds cannot separate 8
from 8.4; `{ms:.0}` overrides that.

**Rates average over a one-second window** and then update, rather than being
smoothed per frame. An exponential moving average still moves every frame, so
the digits change faster than they can be read. The window is
`HUD_RATE_WINDOW` in `src/app/mod.rs`.

#### `Hud`

`kalast.app.Hud(text, anchor="top-left", x=None, y=None, size=18.0,
color=None)`.

`size` is the font size in pixels and is **per HUD**, so a large counter and a
small frame-rate readout cost nothing extra. `color` is `(r, g, b, a)`.

`anchor` is one of nine: `top-left`, `top-center`, `top-right`,
`middle-left`, `middle-center`, `middle-right`, `bottom-left`,
`bottom-center`, `bottom-right`. Hyphens, underscores and spaces are
interchangeable, and case is ignored, since all of those get typed. Anything
else raises `ValueError` listing the valid values rather than silently
defaulting.

`align_h` (`left`/`center`/`right`) and `align_v` (`top`/`center`/`bottom`)
set how the text block aligns *within itself*, separately from where it sits.
`None`, the default, follows the anchor — which is what you want almost
always. They matter when a multi-line block should read left-aligned while
sitting against the right edge, where following the anchor would ragged-right
it.

`x`/`y` are an **inset from the anchor**, defaulting to 8 and 6 — so a
bottom-right HUD sits as far from its own edges as a top-left one does, and
neither moves when the window is resized.

**Absolute positioning needs no special anchor.** The top-left anchor is the
origin, so `Hud(text, x=200, y=120)` places the HUD at exactly (200, 120).
There was briefly a `custom` anchor for this; it computed the identical
position to `top-left` and was removed as a second name for the default.

#### Font

`hud.font` takes either a **font name** or a **path**, and applies to *every*
HUD; empty uses the built-in DejaVu Sans:

```python
app.simulation.config.hud.font = "Arial"                      # name
app.simulation.config.hud.font = "Times New Roman"            # spaces and case ignored
app.simulation.config.hud.font = "/Library/Fonts/Arial.ttf"   # path
```

Anything that exists on disk is treated as a path; anything else is looked up
by name in the platform's font directories, most specific first so a
user-installed font beats a system one:

| | |
|---|---|
| macOS | `~/Library/Fonts`, `/Library/Fonts`, `/System/Library/Fonts`, `/System/Library/Fonts/Supplemental` |
| Windows | `%LOCALAPPDATA%/Microsoft/Windows/Fonts`, `C:/Windows/Fonts` |
| other | `~/.local/share/fonts`, `~/.fonts`, `/usr/local/share/fonts`, `/usr/share/fonts` |

`.ttf`, `.otf`, `.ttc` and `.otc` are all read; for a collection the first
face is used.

**Matching is on the filename, not the family name recorded inside the font.**
Reading real family names needs a font-database dependency (`fontdb`,
`font-kit`), which an overlay does not justify — filenames cover the names
anyone actually types. Punctuation and case are ignored, so `Times New Roman`
finds `Times New Roman.ttf` and `HelveticaNeue.ttc` answers to
`"Helvetica Neue"`. A family whose file is named nothing like it will not
resolve; give a path in that case.

It is one font for all HUDs because each additional font needs its own glyph
cache and draw, which is not worth it for an overlay — per-HUD `size` is free
by comparison.

A font that will not resolve **warns once and falls back** to the built-in:

```
hud_font: no font named "NotAFont" in ["/Users/x/Library/Fonts", ...], using built-in
```

rather than leaving the run with no HUD. Losing the counters a long run is
being watched by, because a font path was mistyped, is a worse outcome than
the wrong typeface.

Right- and bottom-anchored HUDs are placed with glyph_brush's own alignment
rather than by measuring the text. The text changes every frame, and measuring
it to subtract a width would make the block jitter sideways as digits change
width.

---

### `export.hud: bool` — default `true` *(live)*
Whether the HUD text (`sim.huds`) is burned into exported frames as well as
drawn on screen.

- `true` (default): an extra text pass draws the HUD into `render_texture`
  before the exporter copies it, so exported PNGs show it too. The window is
  unchanged either way -- the text is simply drawn twice.
- `false`: exports carry the render alone. The on-screen HUD is drawn onto
  the swapchain *after* the exporter has copied `render_texture`
  (`src/app/window.rs`), so it cannot reach a frame.

Accepted: `True` / `False`.

Set it `false` for a data product with a HUD on screen: a GIS3D/TIRI frame
set should be the render and nothing else. On, the default, suits a movie of
a run, where the run state should be legible in the frames themselves. Costs
one text pass, and only on frames that are actually exported.

The axes' own text -- tick labels, the gizmo's letters -- is not the HUD's:
it follows `export.axes`.

### `export.axes: bool` — default `true` *(live)*
Whether the axes -- the `blender` grid, the `box` or `panes` lines, the
gizmo, and their labels -- go into exported frames as well as the window.

- `true` (default): an exported frame is what the window shows, bar the HUD.
- `false`: exported frames have the scene alone and the window keeps its
  axes. A frame that is exported draws them in a second pass once the
  exporter has copied it (`Pass::render_annotations`,
  `src/app/pass/render.rs`); with MSAA the first pass then keeps its samples
  for the second to draw on, and both resolve. Frames that are not exported
  draw everything in one pass, as before, so this costs nothing until a frame
  is exported.

Accepted: `True` / `False`.

For a data product whose window should still show the gizmo, which
`axes.style = "off"` would take away as well. Measured in
`tests/test_export_axes.py`, MSAA 4 and 1: the gizmo's corner empty in the
file and nothing else differing by a single level.

### `export.max_queued: u32` — default `64` *(live, flushes the queue first)*
Upper bound on frames that have been exported but not yet written, before
`export_frame` blocks the render loop to let the encoders catch up. Enforced
by `apply_backpressure` in `src/app/gpu.rs`; ignored when `export.sync` is on.
Accepted: any `int >= 0`. **`0` disables the bound**, restoring the original
unbounded behaviour.

Memory is capped at roughly `export_max_queued * width * height * 4` bytes --
at the default 64 and 1020x1020, about 266 MB.

Measured at 100k facets, vsync off, debug build:

| | unbounded (`0`) | bounded (`64`, default) | `export_sync = True` |
|---|---|---|---|
| Reported rate | 626 it/s | 45 it/s | 4.84 it/s |
| Frames actually reaching disk | ~5.6/s | 45/s | 4.84/s |
| RSS after ~16 s | 30 GB, growing ~2 GB/s | 627 MB, flat | 340 MB, flat |

Note the bound makes the pipeline **faster**, not slower: unbounded, the
render thread starves the encoder pool and thrashes memory, so only ~5.6
frames/s reach disk despite the loop reporting 626 it/s. Bounded, it reaches
45/s. The unbounded rate was never real throughput -- it was queue growth.

Lower it if memory is tight, raise it to absorb burstier export patterns. A
hard kill still abandons whatever is outstanding, so the bound also caps how
many frames a crash can lose; a normal exit loses nothing.

---

## Camera controls

Bindings in the default Arcball mode:

| Input | Action |
|---|---|
| Middle-drag | orbit |
| Alt + left-drag | orbit (when `controls.emulate_middle_button`) |
| Shift + middle-drag | pan |
| Shift + alt + left-drag | pan (when `controls.emulate_middle_button`) |
| Wheel | zoom |
| Two-finger swipe | orbit (trackpad; `controls.trackpad_orbit`) |
| Shift + two-finger swipe | pan (trackpad) |
| Ctrl + two-finger swipe | zoom (trackpad) |
| Pinch gesture | zoom (trackpad) |
| `T` | toggle Arcball / WASD |

WASD mode grabs the cursor and uses `W A S D` + `Space` / `LeftShift` to fly.

All four sensitivities scale a corresponding built-in constant, so `1.0` means
"the default feel" and `2.0` means "twice as fast". Copied onto the controller
at the top of every frame by `apply_live_config`, so a change from a script or
the panel takes effect on the next frame; the controller is then applied via
`sim.camera.update_with_controller` using the arithmetic in `src/app/frame.rs`.

Pointer-driven terms are deliberately **not** scaled by frame time -- a mouse
delta is a displacement, not a rate. `controls.sensitivity_move` doubles as the pan
scale; `controls.sensitivity_look` applies to WASD only.

### `controls.emulate_middle_button: bool` — default `true` on macOS, `false` elsewhere *(live)*
Treat **alt + left-drag** as a middle-drag, so the arcball can be orbited on
hardware with no middle button -- a trackpad. Blender calls the same setting
"Emulate 3 Button Mouse", and the binding matches, so the muscle memory
carries over. The real middle button keeps working either way; turning this
off only makes alt + left inert.
Accepted: `True` / `False`.
Copied onto the controller every frame, like the `sensitivity_*` values.

### `controls.trackpad_orbit: bool` — default `true` *(live)*
Two-finger swipe on a trackpad orbits, `shift` + swipe pans and `ctrl` + swipe
zooms -- Blender's default trackpad map -- while a wheel zooms as before. Off,
the trackpad zooms on every swipe, the behaviour before 17 September.
Trackpad and wheel are told apart by what the event reports, pixels against
notches, the way Blender does it; so a Magic Mouse counts as a trackpad here
too, and this is the switch for it. A pinch zooms either way.
Accepted: `True` / `False`.

### `controls.sensitivity_move: Float` — default `1.0` *(live)*
Translation speed. `src/app/frame.rs:197`.

### `controls.sensitivity_look: Float` — default `1.0` *(live)*
Look/pan speed, scaling `SENSITIVITY_LOOK`. `src/app/frame.rs:205,209`.

### `controls.sensitivity_rotate: Float` — default `1.0` *(live)*
Orbit speed, scaling `SENSITIVITY_ROTATE`. `src/app/frame.rs:178,182`.

### `controls.sensitivity_zoom: Float` — default `1.0` *(live)*
Zoom speed. `src/app/frame.rs:170`.

Accepted: any float. `0.0` disables that input; negatives invert it.

Note these only affect interactive control. Scripts that set
`sim.camera.pos` / `.dir` / `.up` from `before_render` -- as the Hera
examples do --
overwrite the controller's result every frame and are unaffected.

**A script that assigns `camera.pos`/`.dir`/`.up` every frame cannot be
orbited** -- the assignment overwrites whatever the drag just did, so the
camera appears frozen. This is not a controller bug; the Hera examples do
exactly this to follow the spacecraft. Assign the camera only on the frames
where you want it driven (e.g. `if sim.state.iteration == 0:`) if you also
want to orbit it by hand.

The camera basis is re-orthonormalised before each arcball update, so an
assigned `up` that is not perpendicular to `dir` -- or is parallel to it, which
used to produce NaN and permanently freeze the camera -- is handled.

The arcball now only touches the camera when there is actual pointer input.
It previously ran `look_anchor()` every frame, silently discarding any `dir` a
script had just assigned and re-aiming the camera at the anchor. If you want
that auto-centring back, call `sim.camera.look_anchor()` at the end of
`before_render` or `sim.camera.set_control_none()`.

---

## Color and shading

Most of these are packed into the `Globals` uniform
(`src/app/uniform.rs`) by `build_globals` in `src/app/window.rs` and consumed
by `shaders/mesh_shadow.wgsl` (and `shaders/mesh.wgsl`, `light_render.wgsl`).

That buffer is rebuilt and re-uploaded **every frame** -- it has to be, since
the automatic shadow constants change as the scene moves -- so everything in
this section is read fresh each frame. It used to be written once at startup.
Note this still does not let a script change them mid-run: see the *(live)*
caveat at the top. `shading.background` never went through `Globals` at all; it is
read from the config directly in the render pass.

### `shading.background: wgpu::Color` — default `BLACK` *(live)*
Clear color for the render pass. Used as `LoadOp::Clear(config.shading.background)` at
`src/app/pass/render.rs:85`.
Accepted: `(r, g, b, a)` floats, normally 0.0-1.0.

### `shading.color_mode: str` — default `"shaded"` *(live)*
What the surface shows.

| Name | The surface |
|---|---|
| `"shaded"` | lit by the Sun through the body's scattering law, with the shadows `shadows.method` draws |
| `"data"` | unlit: the mesh's `values` through the colormap, else its own colours as they are |

The editor shows the shadow settings in `"shaded"` only, since `"data"` shows
no shadow -- and in `"data"` too while the per-facet shadows are read every
frame (`shadows.access_shadow_map`), which follow them whatever the image
shows.

The numbers of before still work for a release, with a `DeprecationWarning`:
`0` is `"shaded"`, `1` `"data"`, and `3`, shaded without shadows, is
`shadows.method = "none"`; a `0` after it brings the maps back. `2`, every
body one flat colour, is refused: that mode is gone, and `shading.color` with
it.

### `debug.extra: u32` — default `0` *(live)*
A spare uniform slot. Plumbed all the way through -- config ->
`src/app/window.rs:208` -> `Globals` -> declared in `shaders/mesh.wgsl:7` and
`shaders/mesh_shadow.wgsl:13` -- but **no shader currently reads it**. It
exists so a scratch value can be pushed to the GPU without changing the
uniform layout.
Accepted: any `int`.

### `shading.srgb_mode: str` — default `"screen"` *(live)*
How the lit image is stored. It goes through the sRGB curve, which brightens
dark values, and the shader can undo the curve first -- with the curve's exact
formula, so the stored value is then the shader's to within one level of 255:

| Value | The lit image | On a screen |
|---|---|---|
| `"screen"` | through the curve: a lit 0.078 stored as 0.31 | light in proportion to the I/F, the natural look |
| `"linear"` | the lit value itself: an exported pixel reads `exposure * I/F * 255`, without a `stretch` | darker, as a linear camera's raw image is |

So `"screen"` to look at a scene, and `"linear"` for a lit image compared with
a camera's. Colours -- a colormap's, a picked facet's, the data mode's -- are
stored as given in both: the data mode has no use for it, and a temperature
map keeps its colormap's colours either way. Accepted: either name, a list in
the settings. The numbers scripts set before 14 October still work for a
release, with a deprecation warning: `0` is `"screen"`, `1` `"linear"`; until
then `1` also stored colours lighter than given.

With `shading.msaa` above 1, in `"linear"` -- and in the data mode -- a pixel
stores the mean of its samples' values -- the mean I/F of what it covers, as a
detector integrates it, or the mean of its colours -- by a resolve pass of its
own; the hardware's averages the light the values decode to, which stored a
half-covered pixel of a plate at 160 as 117 rather than 80.

### `shading.gamma: Optional[float]` — default `None` *(live)*
The power law the conversion uses instead of sRGB's own curve. Unset, the
curve. `2.2` is how it was done before 7 October, and it parted from the curve
in the dark: with `srgb_mode = "linear"` a lit 0.078 was stored as 0.047, 0.05
as 0.018, against 101 % at 0.5; and a colormap's darkest colours came out darker
than they are. Set it only to reproduce such an image. The settings show it with
`srgb_mode` `"linear"` only, where ticking it gives 2.2; it still applies to the
colours when a script sets it.

---

## Lighting

### `light.ambient: f32` — default `0.0` *(live)*
Scales the light color into an ambient term added to every fragment
regardless of shadowing: `ambient_color = light.color * ambient_strength`.
`src/app/window.rs:199`.
Accepted: any float `>= 0.0`. **Zero since 15 September**, where it was
`0.002` — airless bodies have essentially no ambient fill, so any value here
is light the scene does not have, and it puts a floor under every dark pixel
that the shadow's real depth then cannot be read through.

Raise it to see into shadows while navigating. It is the wrong thing to have
on for anything quantitative, including the `0..1` diffuse map, which carries
this term.

### `light.color: wgpu::Color` — default `WHITE` *(live)*
The light's colour, feeding both the ambient and diffuse terms, and the colour
the debug light cube is drawn in. Part of the `Light` uniform, refreshed each
frame beside the Sun's position.

Live only since 9 September: it was written when the window was made and never
again, so it was documented as live and was not. A value set before `start()`
reached the shader, and one set from a callback or from the config panel did
nothing at all.
Accepted: `(r, g, b, a)`; alpha dropped. For brightness, `light.exposure`.

### `light.exposure: f32` — default `1.0` *(live)*
Scales the light by one number, `light.color`'s red, green and blue alike: a
camera's exposure. A lit pixel is `exposure * color * albedo * cos(i)`, the
ambient term scaled with it, and the debug light cube is drawn as bright. With
`shading.srgb_mode = "linear"` an exported pixel reads `exposure * I/F * 255`: `4.5`
shows I/F 0 to 0.22 from black to white, and a brighter pixel clips at white --
without a `stretch`, which shows the values its own way (see "Stretch").
The data mode's colours -- a colormap's -- are data and are not scaled. Multiplied into the light's colour where the light uniform
is filled, `src/app/window.rs`.
Accepted: any float `>= 0.0`. The settings' slider runs from 0.1 to 1000,
logarithmic -- a decade a quarter of its length; a script sets any value, and
the slider keeps one set outside its range until it is moved.

### `light.sun_as_point: bool` — default `True` *(live)*
The Sun as a point: every shadow hard. `False` makes it a disc of
`light.sun_radius` as each point sees it, and every shadow then has the
penumbra that disc gives it, as soft as its occluder is far from what it falls
on: a body's own shadows -- a boulder's blurring toward its tip -- and another
body's alike, and where they overlap, the disc is hidden where either hides
it. From Mars, Phobos's shadow becomes a spot at most 22 % deep and 50 km
across instead of a black pixel, and Phobos leaving Mars's shadow brightens
gradually instead of at once.

The disc is limb-darkened (linear, 0.56). Each pixel finds, in a few reads of
a depth pyramid of the shadow map, whether anything near it is far enough in
front to cast a penumbra six texels wide; only there does it walk the map,
along 32 directions, to what is hidden of the disc along each -- against the
exact answer, 0.4 % rms for a sphere's antumbra, 0.5 % for a wall's own
shadow, 1.1 % where a ball's antumbra crosses the wall's penumbra. A narrower
penumbra is drawn as with a point: the map cannot place it, and walked, it lit
gaps between shadows that meet and slivers in the dark near a terminator. So a
close view wants texels a sixth of the penumbrae it should show -- a boulder's
edge 10 m from its shadow casts one 4 cm wide at Didymos -- which
`shadows.near_layer` gives where the camera looks closest, or
`shadows.resolution` everywhere. A map holds what the Sun sees first, so a
body's own shadows and the other bodies' are kept in maps of their own
wherever both fall on it: Didymos's relief behind Dimorphos, as the Sun sees
them, still hides its part of the disc. A rock in the shadow of a bigger one,
behind it as the Sun sees them, is not in the map. Where it is near what it
shades -- within the distance at which its penumbra would be two texels wide,
3.7 m on Dimorphos at 16384 -- and the camera sees it, the penumbra pass finds
it in the image instead: each pixel's ray to the Sun is followed through the
camera's depth, and where it goes into the surface seen there, the pixel is in
umbra. That took the thin gaps of light in Dimorphos's shadows up close from
208 pixels of a frame to 101. Farther off, or out of the camera's sight,
`shadows.second_depth`, on by default, keeps a second depth layer for it.

It costs: the pyramid, read from every shadow layer each frame, and a pass of
its own before the image (`"penumbra"` in `sim.gpu_timings()`): the bodies
drawn once more, then what each pixel needs and its walk, 32 directions side by
side -- on an M1 Pro, Didymos seen from 1 km with Dimorphos's shadow across it
in 13 ms a frame against 5 with a point, 1 ms of it the other bodies' map,
which takes `resolution^2 x 4` bytes more (67 MB at 4096) while one is wanted;
Mars at AFC's closest frame of the swing-by in 9 against 5. A body with a
horizon map (`body.horizon_map`, see [the API](API.md)) has its own shadows'
penumbrae from that, at no cost per frame: Mars there in 4 ms.

The per-facet shadow query the thermophysical model reads
(`shadows.access_shadow_map`) takes the disc too, as the image has it at
`shadows.pcf = 0`: each facet's corners and centre, the same layer, slices and
walk, the walks queued and taken 32 directions side by side. Against rays to
the disc over a wall's penumbra, 0.9 % rms per facet. A step of the Didymos
pair with every facet queried, Dimorphos's shadow across Didymos, at
1600 x 1000: 39 a second against 88 with a point Sun (46 without
`second_depth`).

### `light.sun_radius: float` — default `695700.0` *(live)*
The Sun's radius in the scene's units, used with `light.sun_as_point` off:
the Sun's in km. A scene in metres wants `6.957e8`.

### `light.cube_scale: Float` — default `0.25` *(live)*
Size of the debug light cube, in world units. Only visible when
`light.cube_show` is on. Applied in the vertex shader at
`shaders/light_render.wgsl:47`:
`vertex.pos * light_cube_scale + light.pos`.
Accepted: any float.

---

## Shadows

### `shadows.method: str` — default `"maps"` *(live)*
How the Sun's shadows are drawn, the image's and those the thermophysical
model reads (`sim.facet_shadow`) alike. In the editor, a list under the
presets, and under it only the settings the method reads.

| Method | The shadows |
|---|---|
| `"maps"` | shadow maps: a layer per body fitted to what the camera sees (`per_body`, `near_layer`, `second_depth`, `cache`, `pcf`, `resolution`) |
| `"rays"` | traced against the full meshes (`ray_samples`, `ray_probe`), on a GPU with ray queries; without, the maps answer |
| `"reference"` | a reference image: a still summed with rays to a stated error (`reference.error`, `max_samples`, `bounces`), its per-facet shadows the rays' -- see *Reference image* |
| `"none"` | no shadows: every point facing the Sun sees all of it, nothing is drawn for them, and the per-facet shadows hide only what faces away |

With `"none"` the shadow array gives back its memory, as with the rays. It
replaces `shading.color_mode = 3`.

### `quality: str | None` — default `"point"` *(live)*
The shadow settings for one use, set together by name. Read back, the name
the settings are now, or `None` once one of them is changed by hand. In the
settings, a button each above the shadows' own rows.

| `quality` | Sets | Didymos pair from 1 km, 1600 x 1000 | Dimorphos from 68 m, 3234 x 1774 |
|---|---|---|---|
| `"quick"` | a layer per body at 2048, hard-edged (PCF 0), a point Sun | 879 frames/s | 339 |
| `"fast"` | a layer per body kept from frame to frame (`cache`), a point Sun, PCF 2 | 1078 (nothing moving) | 239 (nothing moving) |
| `"point"` | a layer per body drawn every frame, a point Sun, PCF 2: the defaults | 692 | 204 |
| `"accurate"` | the Sun's disc, `second_depth`, a layer per body and a near layer | 161 | 66 |
| `"rays"` | `shadows.method = "rays"`, the Sun's disc, `ray_samples` 64, `ray_probe` 16 | | |

The frame rates: M1 Pro, GPU-bound frames. The maps' four each also set
`shadows.method` to `"maps"`, and `"fast"` `cache_degrees` to 0; `"rays"`
leaves the maps' settings, which nothing reads while the rays answer. In the settings, each button's hover lists the fields it sets and
their values, a line each, from the same table the preset applies.

`"quick"` is less exact for being much quicker: up close, most of what the
shadows cost is the PCF kernel's lookups over every pixel -- on Dimorphos 3.1
ms of the maps' 3.5 -- and hard edges skip it. Until 12 October it was one
layer over the whole scene, quicker from afar (901) and slower up close (179).
Cascaded shadow maps, a method until then, were slower than the maps in both
views (595 and 168 at their best): each cascade draws every body, and a layer
per body already puts its texels where the camera looks.


The shadow map is a depth texture **array** rendered from the light's point of
view, then compared against during the main pass. Sizing happens at
`src/app/window.rs:330-331`; the array is always allocated at
`MAX_SHADOW_LAYERS` layers, and `shadows.per_body` decides how many are used.
Each body carries the layer it samples as an instance attribute
(`shadow_layer`), read in `shaders/mesh_shadow.wgsl:229-230`.

**The Sun no longer needs aiming.** It is a light source, not a camera: each
layer derives its own direction from `sun.pos` and the body it targets, so
`sun.dir` and `sun.anchor` are not consulted for shadowing and `sun.pos` alone
determines the lighting. Setting them still works and is simply not read.
`sun.look_anchor()` was previously required, and forgetting it left the Sun
pointing at whatever `anchor` held — usually the origin, which is the
spacecraft in most of these scripts.

### `shadows.per_body: bool` — default `true` *(live)*
One shadow map per body — aimed at it and sized to it — instead of a single
map fitted to the whole scene. Layer count is chosen in
`src/app/window.rs:741`, the per-layer matrices at `:752-769`, and the layer a
body samples at `:839`.
Accepted: `True` / `False`.

On by default because a shared map is fitted to the scene's extent, so a small
body beside a large one gets almost no texels. **6 km Deimos beside 3,396 km
Mars is the case that forced it:** the shared map broke the terminator into
ragged stripes and found **49 shadowed pixels where the per-body map finds
249** — it was missing most of the shadow, not adding to it.

**Mutual shadowing is unaffected.** Each layer is aimed at one body but its
depth range still spans the whole scene, so anything between the Sun and that
body still casts into its map, and does so at the layer's own resolution
rather than the scene's. Verified on the Didymos/Dimorphos transit: 714 px of
1,040,400 differ, all at shadow edges.

The bias is per layer too, since one texel is a different world distance in
each — a single shared bias would be right for at most one body, giving acne
on the coarse layers and detached shadows on the fine ones. User-pinned values
still win.

`facet_shadow` reads the queried body's own layer. It feeds the TPM, so the
wrong layer would have been silently wrong physics rather than a visible
fault.

Costs one shadow pass per body. Layers cap at `MAX_SHADOW_LAYERS = 8`
(`src/app/uniform.rs:65`); beyond that bodies share the last one — degraded,
not wrong. Setting it to `False` restores the old single scene-fitted map,
which is worth doing only to reproduce older output, or when every body is a
similar size.

### `shadows.near_layer: bool` — default `true` *(live)*
A second, finer shadow layer for a body seen up close, over where the camera
looks closest. A body's layer is fitted to every patch the camera draws of it
(`shading.lod`), out to its horizon and behind its nearest hills, so a close
view coarsens its texels: Dimorphos from 37 m had them at 3 cm, the camera's
pixels there 1 cm, its boulders' penumbrae 4 cm -- hard-edged stairs, and too
narrow for the Sun's disc to soften (`light.sun_as_point`). The near layer is
fitted to the patches nearest the camera, as far out as keeps its texels half
the image's pixels there; a point inside what it was fitted to, and no farther
from the Sun, is looked up there, the rest in the body's own layer.

On that view of Dimorphos its texels came out at 1 cm and every pixel used it.
Against rays from the surface to the limb-darkened disc, the Sun's disc went
from 0.24 rms to 0.14, and from 0.11 to 0.02 where shadows meet. It costs a
layer's memory (67 MB at 4096) and a shadow pass: 0.4-0.9 ms a frame there
with a point Sun, 2.6-2.8 with the disc.

Only while it pays: the body's own layer at least twice as coarse as wanted,
and the near layer at least twice as fine as it -- not from 95 m off the same
boulders, where a texel is already a pixel. And only with a perspective
camera, layers per body, the body drawn by its cut, without a horizon map, no
per-facet reading of the maps (`access_shadow_map`), and up to eight layers in
all.

### `shadows.second_depth: bool` — default `true` *(live)*
With the Sun a disc, a second depth layer under each shadow layer: the nearest
surface behind what the Sun sees first. With the Sun a point it does nothing,
whatever it is set to, and costs nothing. A rock in the shadow of a bigger one
is not in a map, and where a penumbra is walked through such relief the disc
came through it. Near Dimorphos's terminator, with texels fine enough to walk
its penumbrae (16384), it lit slivers in the dark, 0.05-0.17 of the disc where
rays to it reach none; with the second layer, none. It costs a second shadow
pass and a slice per layer, the pass slower than the first since it drops
what is not behind the first surface fragment by fragment: 2 to 7 ms a frame
on Dimorphos up close. Little comes of it where penumbrae are narrower than
six texels, which are drawn hard, as at the default resolution. A rock near
what it shades that the camera sees is found in the image without it (see
`light.sun_as_point`); the second layer adds the rest: on Dimorphos from 68 m
at 16384, 163 pixels of thin gaps without it, 101 with it. Deeper still,
three surfaces one behind the other, is missed where the camera does not see
the third.

### `shadows.cache: bool` — default `false` *(live)*
Keep each body's shadow layer from frame to frame, and draw it again only when
the Sun has moved past `shadows.cache_degrees` in the body's own frame, another
body has moved about it past that, or the scene or the shadows' settings
changed. A layer kept turns with its body, so its own shadows stay on it. A
camera that moves, or a simulation paused, then costs no shadow pass: the
Didymos pair from 1 km at 1600 x 1000, 1.9 to 1.3 ms a frame with a point Sun,
6.7 to 2.6 with the disc (its depth pyramid kept too).

Each layer is fitted to its whole body rather than to what the camera sees of
it, and there is no near layer (`shadows.near_layer`): up close the texels are
coarser than without. The per-facet shadows the thermophysical model reads
(`shadows.access_shadow_map`) are the kept layers too.

### `shadows.cache_degrees: float` — default `0.0` *(live)*
How far the Sun may move in a body's own frame, or another body about it, in
degrees, before a kept layer is drawn again (`shadows.cache`). `0`: only when
nothing has moved at all, and the shadows are those drawn that frame, to the
bit. Larger keeps layers through a running simulation -- Didymos turns 0.044 deg
a second of simulated time -- each shadow up to that far behind the Sun: half a
degree on a wall 3 high moved its shadow's edge on 0.4 % of a 300 x 200 image.

### `shadows.ray_probe: u32` — default `16` *(live)*
With `shadows.method = "rays"`, the rays each point tries first across the Sun's disc,
half on its rim and half inside: where they all agree the point is wholly lit
or wholly hidden and the rest of `shadows.ray_samples` are not traced. Nearly
every point is, so a step costs about this many rays a point whatever
`ray_samples` is: the Didymos pair at full resolution, 256 rays, 58 ms a step
against 322 without it, facets moving by 0.002 % rms (worst 0.9 %, one facet).
An occluder's edge comes onto the disc across its rim, so what is missed is a
sliver of the disc's edge between two rim rays, or an occluder smaller than
the disc that every inner ray misses. `0` traces all of `ray_samples`
everywhere, exact to them.

### `shadows.ray_guide: bool` — default `False` *(live)*
With `shadows.method = "rays"` and the Sun a disc, trace the disc's rays only
where the shadow maps see a penumbra can be, and one ray to the Sun's centre
elsewhere. The maps are drawn as well, and each point -- a pixel, a facet --
first asks their depth pyramid whether anything lies within the disc's reach
of it: where nothing does, the point sees all of the disc or, in the umbra,
none of it, and one ray says which. Exact wherever the maps hold what casts
the penumbra; relief finer than their texels is not in them, and its penumbra
is drawn hard -- on a plate with a wall standing on it, the image is the
rays' own to the pixel, and 4 of 80,000 facets, where the wall meets the
plate, are off by up to 6 %. A body with a horizon map is traced throughout.

On the Didymos pair from 1 km with Dimorphos's shadow across it, an M1 Pro:
an image at 1200 x 800 in 143 ms instead of 384, a step with every facet's
shadow in 0.98 s instead of 2.97. Under that low Sun, Didymos's rough
ground has something within the disc's reach at about a third of its pixels,
where the disc is traced as before.

### `shadows.ray_points: u32` — default `1` *(live)*
With `shadows.method = "rays"`, the points of a pixel its rays start from: `1`,
the surface under its centre; `4`, `8` or `16`, the surface under that many
points spread over it -- MSAA's own patterns -- their shares of the Sun
averaged. A shadow narrower than a pixel, a groove's under a low Sun, is then
the share of the pixel it covers, as the reference draws it: from the centre
alone each pixel's centre is in it or out of it, and it comes out as dots
along the groove. Not a filter: the shadows are traced there, and a shadow
wider than a pixel is as sharp.

`8` and `16` trace four points first, and all of theirs only where those four
disagree -- a shadow's edge in the pixel. On Phobos's grooves near the limb
(h8963 at 1008 x 1018, the Sun a point, an M1 Pro): from the centre, 1,980
pixels darker than their neighbours by over 40 of 255 and 130 ms a frame;
`4`, 824 and 577 ms; `16`, 427 and 935 ms; 16 everywhere, 270 and 2,380 ms; the
reference, which integrates each pixel's area, 30. A count between the
patterns takes the next up. On a plate whose fins cast shadows half a pixel
wide (`tests/test_ray_points.py`), `16` is within 0.017 rms of the reference
on the shadows' pixels, the centre alone 0.128.

### `shadows.ray_samples: u32` — default `64` *(live)*
With `shadows.method = "rays"` and `light.sun_as_point` off, the rays each point -- a
pixel, a facet's corner or centre -- traces across the Sun's disc. Each carries the same share of the limb-darkened disc's
light -- radii at equal steps of its light, angles a golden spiral, turned per
point -- so a penumbra is resolved to about `1/ray_samples` of the disc, and
the same scene gives the same answer. Against the disc's light integrated on a
401 x 401 grid across a wall's penumbra: rms 0.15 % at 256, 0.06 % at 1024,
with no bias. A point Sun takes one ray.

### Rays
With `shadows.method = "rays"`, the Sun's shadows are traced with rays, on a
GPU that has ray queries, in place of the shadow maps: the image's, and those the thermophysical model reads
(`sim.facet_shadow`) -- each facet's corners and centre, as the shadow maps'
query takes them. Against every body's full-resolution mesh: no texel, filter
or bias, a shadow is where the mesh is, and a penumbra what the rays see of
the limb-darkened disc (`shadows.ray_samples`). With a level of detail
(`shading.lod`) a pixel's rays start from the full mesh, found by a ray from
the camera, not from the coarser surface drawn.

On Didymos at full resolution with Dimorphos's shadow on it, the shadow maps
lit about 12,000 of its 3.1 million facets that rays find in shadow -- the
long shadows of centimetre relief at grazing light, and ridges farther off --
which a float64 ray test agreed with the rays on, facet for facet. On an RTX
5080, a step of the pair with every facet's shadow costs, with a point Sun,
what the shadow maps do (7.4 ms against 7.2); with the disc about 31 ms at 64
rays, 58 at 256 (`shadows.ray_probe`), against 8 for the maps. An image of the
pair at 1200 x 800: 0.8 ms with a point Sun (maps 0.4), 5.2 with the disc
(maps 1.0).

While the rays answer, the shadow maps are neither drawn -- but for the guide
(`shadows.ray_guide`) -- nor kept at `shadows.resolution`: no shadow pass, no
penumbra pass, and the shadow array the least it can be, back when the method
is the maps again. The Didymos pair up
close with the disc at `16384`, PCF 16: 4.4 GB of the GPU's memory instead of
more than 11.

Vulkan on Windows and Linux, Metal on macOS 15 and later -- on an Apple M1 or
M2 the traversal is the driver's, in software. Without ray queries the shadow
maps answer, and the kalast tab says so once; `sim.rays` tells a script which.

### `shadows.resolution: u32` — default `4096` *(live, reallocates the shadow map)*
Side length of the square shadow map, in texels. Used **twice** at
`src/app/window.rs:239,240` (width and height) and also passed into `Globals`
at `src/app/window.rs:202`, where the shader uses it to compute
`texel_size = 1.0 / shadow_resolution` for PCF offsets.
Accepted: any positive integer the GPU can allocate as a depth texture; powers
of two are the sane choice. Each layer is `resolution^2 x 4 bytes` -- 268 MB
at `8192`, 67 MB at `4096`, 17 MB at `2048` -- and the array holds **one layer
per body** (one in all with `shadows.per_body` off), grown as bodies are
loaded -- and with the Sun a disc, one more for each body with another in its
layer (`light.sun_as_point`). It used to hold the cap of eight for every
scene, 2.1 GB at `8192` before a mesh was loaded; a two-body scene at `8192`
takes 0.54 GB, at the default 0.13 GB. Measured in
`notes/2026-09-18_memory_meshes_and_shadow_maps/`.

A resolution the GPU's memory cannot hold is not taken: the largest power of
two under it that fits is, and the kalast tab says which. At `16384` a layer
is 1 GB, and the Didymos pair with the Sun a disc wants nine -- two bodies,
their second depth layers, the other bodies' slices, the near layer -- which
on a 16 GB card ran out, and the app crashed; it now takes `8192`. With
`shadows.method` `"rays"` (unguided), `"reference"` or `"none"`, the array is
the least it can be, since nothing reads it.

The default was `8192` until 22 September. Every layer is stored every frame
and the main pass cannot start its fragment stage until it is, so the store
is on the critical path: on the Didymos pair at 3M facets, `4096` took the
frame from 93 to 106 it/s (`2048` 110, so the rest of the pass is geometry).
The per-facet shadow query the thermophysical model runs on gave the same
counts at `4096` as at `8192` in `test_facet_shadow`; with a layer per body
the texel is 21 cm on Didymos and 4 cm on Dimorphos, against ~1.5 m facets.
The bias follows the fit, so nothing else moves. Set `8192` back on a script
that wants the finer texel. `notes/2026-09-22_indexed_main_pass_primitive_index/`.

### `shadows.pcf: u32` — default `2` *(live)*
Smoothing of the shadows' edges: the percentage-closer-filtering kernel's
radius, in shadow-map texels.

| Value | Behaviour |
|---|---|
| `0` | the hardware's single 2x2 comparison: hard edges, stairs where the map's texels are larger than the image's pixels |
| `N > 0` | a `(2N+1) x (2N+1)` grid of those comparisons, averaged |

The grid lies on the ground around each point, a texel apart along it, so it
blurs a shadow's edge as wide whatever the Sun's height, without moving it,
and leaves lit ground lit. It used to be a square in the map's own view, each
tap compared against the receiver's plane extended to it: at a low Sun that
reached far along the ground, the relief there rose above the plane, and lit
ground came out darkened as if by ambient occlusion -- on Dimorphos from 68 m,
45 % of the lit pixels by more than 5 % at `16`, 8 % at `4`. Now none at `2`
and `4`, and 0.04 % at `16` (16384) or 1.5 % (4096). A tap takes ground rising
up to 14° over the receiver's plane for the receiver's own. Measured in
`notes/2026-10-09_pcf_on_the_ground/`; guarded by `tests/test_pcf_relief.py`
and `tests/test_pcf_filters.py`.

Cost: five taps where they agree -- most of an image, wholly lit or wholly in
shadow -- and the whole grid only where a shadow's edge is in reach. A kernel
no wider than the image's pixel there is not taken in the image -- its blur
would be within the pixel -- so where the map's texels are finer than the
pixels (a near layer, `resolution = 16384` up close, a body seen from afar)
PCF costs nothing: the Didymos pair from 1 km at 1600 x 1000, 518 to 677
frames/s at `2`. Dimorphos from 68 m at 3234 x 1774 on an M1 Pro, texels
3 cm against 1.7 cm pixels: the image's pass 2.8 ms at `0`, 3.8 at `1`, 4.5
at `2` (200 frames/s; 242 with `shadows.cache` and nothing moving). The
per-facet shadow query, which has no pixels, always takes the kernel.

### `shadows.normal_offset_scale: Optional[float]` — default `None` (automatic) *(live)*
Pushes the sample position along the surface normal before projecting into
light space, scaled by `k = 1 - N·L` so the offset grows at grazing angles:
`offset_pos = world_pos + world_normal * shadow_normal_offset_scale * k`.
`src/app/window.rs:205`, shader `mesh_shadow.wgsl:144-145`.
Accepted: any float. Too small leaves shadow acne; too large detaches shadows
from their casters (peter-panning). It no longer grows with `shadows.pcf`:
that was peter-panning by another name, and is what the receiver-plane term
is for.

### `shadows.bias_scale: Optional[float]` — default `None` (automatic) *(live)*
### `shadows.bias_minimum: Optional[float]` — default `None` (automatic) *(live)*
Depth-comparison bias, combined in the shader as
`bias = max(shadow_bias_scale * k2, shadow_bias_minimum)` where `k2 = (1 - N·L)^2`.
So `shadows.bias_scale` sets the angle-dependent term and
`shadows.bias_minimum` the floor applied to head-on surfaces.
`src/app/window.rs:203,204`.
Accepted: any float `>= 0.0`.

`None` fits both from the light frustum and the shadow map size, in units of
one texel's depth: **one** texel-depth for the slope term and one for the
floor. The slope factor was ten until it was measured against ray-traced
truth, at which point it turned out to be lighting the night side -- a crater
with the Sun below its plane reported up to 0.6 % of facets sunlit. See
`notes/2026-09-08_shadow_bias/`.

**A receiver-plane term is applied per PCF tap**, on top of these. The
gradient `d(depth)/d(uv)` is derived from the facet normal and the layer
matrix, so a tap at `offset` compares against `depth + dot(offset, grad)` --
the depth the receiver actually has there. Without it, a receiver tilted in
light space self-shadows under the filter: the crater's lit wall darkened
39,219 px at `shadow_pcf = 4` that `shadow_pcf = 0` renders clean.

It is derived analytically, **not** from `dpdx`/`dpdy`. Screen-space
derivatives are meaningless across a facet boundary and on a flat-shaded mesh
every pixel is near one -- a `dpdx` version made the facet-edge leak 6x worse
(1,279 px against 215). It is also clamped, at `GRAD_MAX = 1e-4` in normalised
depth, because the gradient is only valid where the occluder *is* the
receiver; where a separate surface casts (the rim onto the floor) the
receiver's slope says nothing, and unclamped it pushed those taps out of
shadow, 215 -> 3,892 px.

**All three default to `None`, meaning automatic.** They are derived every
frame from the fitted light frustum and `shadows.resolution`, expressed
relative to one shadow texel so they stay correct at any scene scale. Setting
one pins it and leaves the others automatic; assigning `None` again restores
automatic. Derivation and measurements in `notes/2026-08-25_renderer_auto_fit_wireframe/`.

**With `shadows.per_body` on, there is one set of these per layer**, derived
from that layer's own half-extent and the scene depth range
(`light.layer_bias[8]` in the uniform, read at `mesh_shadow.wgsl:231`). The
spread is large — on the Mars swing-by quick-look:

| layer | body | `side` | normal offset | bias scale | bias min |
|---|---|---|---|---|---|
| 0 | Mars | 5,758 km | 1.988 km | 5.7e-4 | 5.7e-5 |
| 1 | Phobos (10x) | 226.8 km | 0.0783 km | 2.3e-5 | 2.3e-6 |
| 2 | Deimos | 14.28 km | 0.0049 km | 1.4e-6 | 1.4e-7 |

403x between the largest and smallest. Note the depth range is the *same* for
every layer, since each slab spans the whole scene so occluders still cast:
self and mutual shadowing share a layer rather than getting separate
parameters.

**So pinning any of the three is now worse than leaving it automatic.** The
per-layer loop reads `config.shadows.normal_offset_scale.unwrap_or(fit.…)`, so
a pinned value replaces the fitted one on *every* layer — one number across
that 403x spread. Hand-tuning these to match the single Sun frustum was
correct before per-body layers existed; it is not any more.

You should not normally need to touch these -- they exist for debugging a
suspected shadow problem, not as part of ordinary setup.

**They were broken until 4 September**, and silently: the caller recovered the
layer's half-extent as `1.0 / view_proj.x_axis.x`, but `view_proj` is
`projection * view`, so that yields `side / |R[0][0]|` rather than `side`. With
the Sun where the swing-by puts it, Mars's `R[0][0]` fell below `f32::EPSILON`
and a `1.0` fallback took over: a 3,788 km body was biased as though it were
1 km across, giving a 0.35 m normal offset. The whole Mars disc rendered with
self-shadow acne that no automatic setting could clear, and `shadow_per_body =
False` did not visibly help because the single scene layer was mis-sized too.
`fit_light_view_proj` now returns its extents instead of having them
reverse-engineered from the matrix.

---

## Reference image

`shadows.method = "reference"`: a still drawn as exactly as kalast can, for a
figure or to check a faster method against. Every frame adds a sample of every
pixel and the image sharpens, until its error, as a share of its brightest
value, is under `reference.error`; then it holds. In the editor, "Reference" in the shadows' method list, its rows
under it with a line saying how far it has got; and in the toolbar, how far,
a button that stops the sum where it is -- the mean so far the image -- and
takes it on again, and once it has stopped, why: converged (green), at its
limit, or by hand. Each end is printed in the log too.

A still scene integrated, progressively, to a stated error: each pixel over
its area and the Sun's disc. Each frame draws one sample of every pixel --
the camera jittered within it (Halton's bases 2 and 3), one ray to a point of
the limb-darkened disc (bases 5 and 7) -- with the same shading as any frame,
into 32-bit floats, and adds it to one of four replicas' sums in turn; the
window shows their mean. Each replica's sequences are shifted by a fixed
random amount per pixel, so the four are independent estimates and their
spread is an honest standard error. No denoiser, no history, no clamp: a
plain mean of fixed sequences, the same image, to the bit, every run.

Anything that changes what is drawn starts the sum again: the camera, the Sun,
a body -- where it is, its law, its colours --, a setting, the meshes, the
image's size. A script stepping a still scene does not, and nor does
`light.exposure`: the sums are of the samples over it, which the mean is
multiplied by again as it is shown and read -- the image is linear in it --
so a new exposure is a new view of the same sum, done or not, and it stops
where it would have: its error is a share of its own brightest value. Nor
`shading.srgb_mode`, which changes how the mean is shown and not what is
summed: `"linear"`'s target is drawn the sRGB-decoded values the sum encodes
again, the stored values either way, and the data mode's colours are stored
as given in both. Both do restart it with `shading.gamma` set in the shaded
mode, whose power law is not linear. Nor `response`, applied to the mean, nor
`stretch`, which shows it.

Measured on the wall of `tests/test_reference.py` (600 x 400, the Sun 25 deg
up, the lit plate at 0.42): stopped by itself at 7,248 samples, its error
0.18 % of the plate's brightness, about 5 ms a sample on an M1 Pro (0.5 ms on
an RTX 5080); across the wall's penumbra each pixel within 0.0012 of the
disc's light its ground sees, worked out in float64 (rms 0.0005), inside the
image's own stated error. Until 14 October the goal was half an 8-bit step of
the image as shown, and the same sum stopped at 1,680 samples -- sooner the
darker it was shown.

The shadows are traced with rays where the GPU can, against the full meshes;
the level of detail and MSAA are off -- the image is integrated over its
pixels instead -- and the probe (`shadows.ray_probe`) too, which would miss
slivers. The per-facet shadows the thermophysical model reads are the rays'
(`shadows.ray_samples`, `ray_probe`): a sum over frames is no answer for a
step. `sim.reference_samples`, `sim.reference_error` and `sim.reference_done`
follow it; `sim.reference_image()` gives the mean as floats once done,
`sim.reference_error_image()` each pixel's standard error.

### `reference.error: float` — default `1/510` *(live)*
The standard error the sum stops at, as a share of the image's brightest
value: the 99.9th percentile of the pixels', measured every sixteen samples,
after 64. 1/510 by default, half an 8-bit step of an image whose brightest is
white. The image's own measure, so the same sum stops at the same sample
whatever its `light.exposure`, `srgb_mode` or `stretch`; a stretch that lifts
the shadows shows their noise, which may want it smaller. The error falls
about as `n^-0.75`: a quarter of it takes about six times the samples.

### `reference.max_samples: u32` — default `4096` *(live)*
The most samples a pixel takes, the error reached or not.

### `reference.bounces: u32` — default `0` *(live)*
Sunlight bounced off the surfaces this many times on its way to the camera,
up to 4: what lights a crater's floor in its own shadow, and a moon's night
side under its planet, the planet a body in the scene. Each sample follows a
path from the point seen, in directions drawn as a Lambert surface scatters,
to the surfaces it meets, adding each one's own sunlight (one ray to the
disc) as it reflects it; light leaving for space is gone. Every surface on
the way reflects by its body's law (`body.scattering`, Lambert without one)
at the angles the path makes there: the point seen with its own colour, a
surface met with the mean of its body's colours -- exact for a body of one
albedo, an approximation for a coloured map. Changing it begins the sum
again, as does a body's law or colours.

Against Ingersoll's spherical bowl (`tests/test_reference_bounce.py`): a
white hemisphere, the Sun 30 deg up, the light in its own shadow 0.12497 of
the Sun's with one bounce (Ingersoll: 1/8) and 0.18763 with two (3/16), the
same across the shadow. The bowl under a Hapke law, one bounce, against a
float64 sum over its lit part: within 0.3 % at 24 shadowed pixels.

---

## Reference axes

### `axes.style: str` — default `"gizmo"` *(live)*
Draw a measured frame around the scene, in one of four styles.

The gizmo by default since 26 September (it was `"off"`): it says which way
the view looks, takes the clicks that turn it, and puts nothing in the scene.
It goes into exported frames like the rest of the axes, so a script that
exports a data product sets `"off"` -- as the Hera examples and
`landmark_tracking` do -- or keeps the window's axes and leaves them out of
the files with `export.axes = False`.

| | |
|---|---|
| `off` | nothing |
| `box` | closed box, ticked on the near edges — MATLAB's `box on`; every edge is a ruler |
| `panes` | the three far panes, gridded, ticks on their outer edges — matplotlib's `Axes3D`; reads as a room the body sits in, so the grid gives depth cues a bare box does not |
| `gizmo` | the navigation gizmo in a corner and nothing in the scene — for fly-throughs, where a box would occlude the subject every time the camera swings |
| `blender` | ground grid on XY with the Z axis picked out and the navigation gizmo in a corner, as Blender's viewport. The grid is infinite and shaded per pixel unless `grid.enabled` is `False` |

Accepted: those names; anything else raises `ValueError` listing them.

### `axes.ticks: int` *(live)*
Roughly how many ticks per axis. The step is rounded to 1, 2 or 5 times a
power of ten first, so the count lands *near* this rather than on it — ticks
at 0.0347 are unreadable.

### `axes.unit: str` *(live)*
Appended to every tick label, e.g. `" km"`.

The renderer knows a mesh is 0.437 across but not whether that is metres or
kilometres, so the unit has to come from the script. **Nothing checks it**, so
a wrong unit here mislabels a figure silently.

### `axes.color: list[float]` *(live)*
### `axes.label_size: float` *(live)*
### `axes.label_color: list[float]` *(live)*
Line and grid colour `(r, g, b)`, tick label size in pixels, and label colour
`(r, g, b, a)`.

### `grid.enabled: bool` — default `True` *(live)*
Shade the `"blender"` style's ground plane per pixel instead of drawing it as
line segments. Only that style has a ground plane, so this does nothing under
the other four.

`False` restores the segments, which are still what `axes.ticks` labels. The
segments stop at the scene bounds, sit at one spacing whatever the zoom, and
are one pixel wide because WebGPU has no line width. The shaded grid has no
edge, crossfades between levels as you zoom — one grid serves a unit cube and
a body 1e4 km away — and antialiases itself.

Two things it does that a plane of geometry would not, both needed to make it
behave:

- **Its depth is clamped, not clipped.** The near and far planes are fitted
  to the bodies, so at 40 units out the frustum is a slab a couple of units
  deep; clipping the plane to it left a narrow band across the screen with
  black above and below. Past the far plane the grid pins to the farthest
  depth, so every body still occludes it; nearer than the near plane it pins
  to the nearest, so it occludes them.
- **It fades on obliquity, not distance.** What bounds an infinite plane on
  screen is the horizon, not the far plane, so a distance fade never reaches
  its ramp — measured in world units and again as a fraction of the far
  plane, both did nothing at all.

### `grid.width: float` — default `1.0` *(live)*
Line width in pixels. Held constant on screen however far away, and however
oblique, the ground is; a line that would come out under a pixel dims rather
than flickering, and one that would come out wider than half a cell is capped
so a grazing view greys out instead of filling in solid.

### `grid.major: int` — default `10` *(live)*
Cells per brighter line, and the factor between the levels the crossfade
steps through — the same number seen from two sides. Three levels are drawn
at once, weighted so the stack is continuous as it shifts: the finest fades
out, the middle is always solid, the coarsest fades in.

### `grid.color: list[float]` *(live)*
### `grid.major_color: list[float]` *(live)*
### `grid.axis_x_color: list[float]` *(live)*
### `grid.axis_y_color: list[float]` *(live)*
### `grid.axis_z_color: list[float]` *(live)*
Ordinary line, every `grid.major`-th line, and the three axes through the
origin, each `(r, g, b, a)`. **Two of the three are drawn**, whichever lie in
the grid's plane — so a Z colour is needed for the side views, where the grid
is YZ or XZ rather than the XY ground. Defaults sit at 0.45 on screen; at full
strength they were ten times the grid they sit in and read as the subject of
the picture rather than as a reference. The alpha is the line's own opacity, so it also
sets how strongly a line reads against the background.

**These are linear values and the surface is sRGB.** What reaches the eye is
the sRGB encoding of `rgb * alpha`, which is much brighter than the product
looks — `(0.16, 0.16, 0.18, 0.30)` is 0.048 linear and **0.24 on screen**. A
2x cut in these numbers is about a 15 % perceived change, so dimming by eye
converges very slowly; three rounds of halving barely moved the picture before
this was noticed.

Choose the other way round: decide what the line should look like, convert to
linear (`((s + 0.055) / 1.055) ** 2.4`), and divide by the alpha. Defaults
`(0.0199, 0.0199, 0.0224, 0.30)` and `(0.0241, 0.0241, 0.0268, 0.52)` put a
subdivision at **0.07** and a major line at **0.115** on screen. Blender sits
its grid about 0.10 sRGB above its own background, which on black is the whole
budget.

Measured rather than asserted, by differencing a rendered frame with
`axes = "blender"` against the same frame with `axes = "off"`, masking the
gizmo and separating the coloured axis lines by saturation.

The axis lines are drawn at **twice** `grid.width`, which Blender does not do;
it separates them by colour alone, and that reads as indefinite when the grid
is this dim.

**The grid's plane follows the view.** It is the XY ground normally, the YZ
plane when the camera looks along X, and XZ when it looks along Y — chosen
from `Eye::plane_view()` in `src/app/window.rs`. Fixed to XY, an axis view
showed the ground edge-on with nothing behind the body.

### `grid.fade_near: float` — default `0.9` *(live)*
### `grid.fade_far: float` — default `1.0` *(live)*
Fade the grid out between these grazing factors: `0.0` is looking straight
down at the ground plane and `1.0` is looking along it. Without the fade the
horizon is a hard line of aliasing.

`0.9` holds the grid to within about 25 degrees of edge-on. It was `0.5`,
which begins fading 60 degrees off the normal — barely past a three-quarter
view, and it took the ground away while there was still plenty of it to see.

---

## The navigation gizmo

Drawn by the `"gizmo"` and `"blender"` axes styles, and by no other. Six balls
in a corner of the image — `+X +Y +Z` filled and lettered, `-X -Y -Z` as
rings — laid out from the camera basis, drawn back to front, and darkened with
depth so which end of an axis is nearer reads at a glance.

It is a control as well as a readout; the gestures are in `CONTROLS.md`.

**It used to be three arrows at the world origin.** Those were only readable
when the origin was in shot and not behind the body, they grew and shrank with
the zoom, and they could not be clicked. Nothing replaces them in the scene:
under `"blender"` the ground grid already draws coloured X and Y lines through
the origin and the Z axis is picked out as a vertical line.

**The letters go with the balls:** into exported frames when `export.axes`
keeps the axes there, whether or not `export.hud` puts the HUD there too —
lettered balls with no letters on them would read as a bug. Axis tick labels
follow the same rule; they went with `export.hud` until `export.axes` existed.

### `axes.gizmo_anchor: str` — default `"top-right"` *(live)*
Which corner it sits in. The nine HUD anchor names, so it can be moved clear
of a colour bar or a HUD: `"top-left"`, `"top-center"`, `"top-right"`,
`"middle-left"`, `"middle-center"`, `"middle-right"`, `"bottom-left"`,
`"bottom-center"`, `"bottom-right"`. Hyphen, underscore and space all parse.

### `axes.gizmo_size: float` — default `30.0` *(live)*
Half the widget's width in pixels: a ball centre never sits further than this
from the middle, so the whole thing is `2 * gizmo_size` across and a corner
anchor never puts half a ball off the image. Balls are `0.22` of it.

In pixels, not a fraction of the image, so it stays the same size on screen as
the window is resized — like the HUD text and unlike anything in the scene.

**It is the only size setting the gizmo has.** The letter height follows it at
`0.225` (`gizmo::label_size`) and the gap to the image edge is fixed at 20 px
(`gizmo::MARGIN`). Both used to be settable — `gizmo_label_size` and
`gizmo_margin`, removed on 15 September, along with `gizmo_label_color`. A
letter is sized and coloured by the ball it sits on, so two settings for one
proportion can only ever agree or disagree, and disagreeing is not useful.

The letters are black (`gizmo::LABEL_COLOR`) and not settable: they are read
against their own ball rather than against the scene, every ball colour is
light enough to carry black, and the only thing another value could do is make
them harder to read. Their alpha is still scaled per ball by how far the axis
faces the viewer, so a letter never outshines the ball it is on.

---

## Facet colouring from data

### `data.colormap` *(live)*
The colour table. Accepts a built-in name -- any of matplotlib's, `_r` after
it for its reverse, as matplotlib names them -- a path to a text file of
colours, any N×3 or N×4 array (alpha ignored) in float32 or float64, or a
sequence of `[r, g, b]` triples:

```python
app.simulation.config.data.colormap = "inferno"
app.simulation.config.data.colormap = "inferno_r"                                # reversed
app.simulation.config.data.colormap = "cmaps/ice.csv"                             # a file
app.simulation.config.data.colormap = matplotlib.colormaps["magma"](numpy.linspace(0, 1, 256))[:, :3]
```

A file holds a colour a line, red, green and blue -- a fourth value, alpha,
dropped -- apart by commas, spaces, tabs or semicolons, in 0..1, or 0..255
where any value is above 1. Blank lines, `#` comments and a header before the
first colour are skipped, so a table saved from matplotlib, ParaView or a
spreadsheet reads as it is. A `pathlib.Path` works as a string does.

In the simulation tab, under **Data colouring**: the list of built-ins, each
with its colours beside its name, showing the table's name as it was made --
`_r` when reversed, "custom" for an array or a file -- a strip of its colours,
**reverse**, and **load file...**, for the same text files.

The built-ins are matplotlib's, every one, sampled at 256 entries and
compiled into kalast -- no matplotlib needed -- in matplotlib's order, its
perceptually uniform first; a name matplotlib gives the same table twice,
`grey` of `gray`, is taken but listed once. Their licenses are in
`res/LICENSE-colormaps`. When a matplotlib release adds one,
`tools/gen_colormaps.py` brings it in.

Any length works — it is resampled to 256 entries on upload, interpolated
rather than nearest, since nearest turns a table of a few anchors into as
many visible bands. Obvious on a colour scale, which is a flat ramp with
nothing to hide behind.

Reading it back gives the stored table as an array. Defaults to greyscale, so
a mesh with values but no colormap set still reads as data rather than one
flat colour.

**`kalast.app.colormap(name)`** returns a built-in as a 256×3 array, and
**`kalast.app.colormap_names()`** lists them, each also taken with `_r`. That
makes the built-ins data rather than a string only the setter understands, so
one can be reversed, sliced or concatenated before use. An unknown name raises
`ValueError` pointing at `colormap_names()`.

Until 7 September the setter took **only float32**, so the matplotlib call
in its own documentation failed — numpy's default is float64 — with
`'ndarray' object is not an instance of 'ndarray'`, which does not suggest a
dtype problem.

**There is no switch to turn data colouring on.** `color_mode = "data"` —
the unlit mode — *is* the data map, for any mesh that carries `mesh.values`;
a mesh without values falls back to its vertex colours.

That is deliberate. Unlit is what a quantitative figure wants anyway, since
shading a data map makes one value read as two colours, so a separate
`value_mode` only created combinations that were either redundant or wrong.
One setting decides what you are looking at:

| `shading.color_mode` | the surface shows | the colour bar shows |
|---|---|---|
| `"shaded"` | diffuse lighting | lighting, 0..1 |
| `"data"` | the data | the data, `data.value_min`..`data.value_max` |

### `data.value_min: float | None` — default `None` *(live)*
### `data.value_max: float | None` — default `None` *(live)*
Ends of the colour scale, or `None` to fit the data each frame.

**Pin both for anything comparative.** An automatic range silently rescales
between frames, so two images of the same scene are not on the same colour
scale and the difference between them reads as physics rather than as
bookkeeping.

---

## Colour bar

### `colorbar.enabled: bool` — default `False` *(live)*
Draw the colour scale over the render.

**What the bar describes follows `shading.color_mode`**, and is not a setting of its
own: the legend cannot be made to describe something the surface is not. In
`"shaded"` it is the diffuse shading, `ambient + cos(i) * visibility` —
normalised direct insolation including shadowing, **not** radiance and **not**
temperature, and it carries the `light.ambient` floor, so label it for what
it is. In `"data"` it is the data map, over `data.value_min`..`data.value_max`,
read from the same lookup table the surface uses so the two cannot disagree.

### `colorbar.label: str` *(live)*
Caption, e.g. `"Surface temperature (K)"`. Same warning as `axes.unit`:
nothing checks it against what is actually mapped. Above a horizontal bar;
beside a vertical one, past its tick numbers, turned to read upwards.

### `colorbar.anchor: str` *(live)*
### `colorbar.x: float` *(live)*
### `colorbar.y: float` *(live)*
Placement, using the same nine anchors and inset convention as `Hud`, in
pixels.

### `colorbar.vertical: bool | None` — default `None` *(live)*
Orientation. `None` infers it from the anchor, which is right for the corners.
In the panel, one choice of three: auto, yes, no.

### `colorbar.length: float` — default `800` *(live)*
### `colorbar.thickness: float` — default `36` *(live)*
Long and short axis of the bar, in pixels. Its edges also drag in the render
window: an end for the length, a side for the thickness, the pointer showing
resize arrows over them — see `CONTROLS.md`. A drag sets these two and the
inset, `x` or `y`, so a script can read back the size it was given.

### `colorbar.ticks: int` *(live)*
### `colorbar.text_size: float` *(live)*
### `colorbar.text_color: list[float]` *(live)*
Roughly how many numbered ticks — rounded to a readable step as the axes are —
plus label size and colour. Each number has a tick mark on the bar's edge
beside it, where its value falls.

### `colorbar.tick_size: float` — default `5` *(live)*
Length of a tick mark, in pixels, the numbers' and `min_max`'s alike,
centred on the bar's edge: half inside the strip, half out, the numbers
standing past the outer half. `0` draws no marks.

### `colorbar.border: bool` — default `True` *(live)*
Outline around the strip, in the text's colour, so it reads as a scale rather
than as part of the scene when it sits over a dark body.

### `colorbar.min_max: bool` — default `False` *(live)*
Mark the lowest and highest value the bodies carry where they fall on the
scale, and write them, the numbers alone, as `min_max_format` says. On the
side away from the tick numbers — above a horizontal bar, left of a vertical
one — each centred on its own mark, as the tick numbers are, and pushed apart
only where the two would touch. A value off a pinned range is marked at the
end it lies past. The ticks fall on round
numbers; these are what the surface actually reached. Data map only
(`shading.color_mode = "data"`).

### `colorbar.min_max_format: str` — default `".0f"` *(live)*
How `min_max` writes its two values, as a Python format spec: `".0f"` whole
numbers, `".3f"` three decimals, `".2e"` in powers of ten (`1.84e+02`), `"d"`
an integer. Anything else reads as `".0f"`.

---

## Wireframe

Barycentric edge detection in the main fragment shader -- a single pass, so
the overlay cannot z-fight. Full write-up in `notes/2026-08-25_renderer_auto_fit_wireframe/`.

**Requires flat meshes** (the default; not `load_mesh(..., smooth=True)`). The barycentrics
come from `vertex_index % 3`, which is only a triangle corner for
non-indexed geometry. Smooth meshes render shaded with a one-time warning
rather than noise; the check is per mesh, via `INSTANCE_FLAG_FLAT` in
`InstanceInput.flags`.

### `selection.color: list[float]` — default yellow `(1.0, 1.0, 0.0, 1.0)` *(live)*
The colour a facet takes when selected — by clicking it in the viewport, or
through `sim.toggle_facet`. Written onto the facet's own vertices together
with colour-mode 1, which the shader honours for that facet alone, so the rest
of the body keeps its shading. Deselecting restores what was there.

Live in the sense that it applies to the *next* selection: facets already
selected keep the colour they were given.

### `selection.labels: bool` — default `False` *(live)*
### `selection.labels_max: int` — default `2000` *(live)*
### `selection.label_size: float` — default `12.0` *(live)*
### `selection.label_color: list[float]` — default `(1, 1, 1, 1)` *(live)*
Draw each facet's index at its centre, for reading off which facet a number
in a data product refers to:

```python
app.simulation.config.selection.labels = True
```

Two limits, both deliberate. Only facets **turned towards the camera** are
labelled — the text is a screen-space overlay with no depth test, so labelling
the far side would print numbers over the surface hiding them. And no more
than `selection.labels_max` per body, because a label is a text draw and a shape
model has millions of facets; the count is per body and the rest are dropped
silently rather than the frame rate being.

Indices are the mesh's own facet indices, the same ones `sim.toggle_facet`
takes and `mesh.values`/`mesh.colors` are indexed by. Useful on `res/cube.obj`
(12 facets) to see which triangle is which before writing per-facet data.

### `wireframe.mode: u32` — default `2` *(live)*

| Value | Meaning |
|---|---|
| `0` | shaded mesh only |
| `1` | wireframe only -- edges kept, interior discarded |
| `2` | wireframe composited over the shaded mesh |

Accepted: `0`, `1` or `2`; anything else behaves as `0`.

### `wireframe.width: f32` — default `1.0` *(live)*
Line half-width in **pixels**. Screen-space, so thickness is constant
regardless of distance or zoom.
Accepted: any float `> 0`.

Note the visible blur depends on triangle size on screen: on a mesh finer than
the framebuffer (100k+ facets seen from far away) every fragment is within
`wireframe.width` of an edge and the body renders solid. Zoom in or use a
decimated mesh.

### `wireframe.color: wgpu::Color` — default `(0.01, 0.01, 0.01, 1.0)` *(live)*
Accepted: any 4-element sequence of floats — tuple, list or `numpy.array` —
as `(r, g, b, a)`; alpha is dropped. Same as `shading.background` and
`light.color`.

It took a Python tuple *only* until 4 September, because it was typed as a
Rust tuple while the other three used `[Float; 4]`; an array extracts from any
sequence, a tuple does not. The getter now returns a list rather than a tuple,
for the same consistency.

Mode `2` blends the colour by edge coverage, so it is antialiased. Mode `1`
thresholds instead, because the pipeline blend state is `REPLACE` and a
fractional alpha would be ignored -- so mode `1` edges are aliased.

---

## Automatic frustum fitting

Not config fields -- these live on `app.simulation.camera.projection` and
`app.simulation.sun.projection` -- but they follow the same `None` = automatic
rule, so they are documented here.

`near`, `far` and `side` default to `None` and are fitted every frame to the
bounding box of all loaded bodies (`Eye::fit_projection`, `src/app/frame.rs`).
Set one to pin it; assign `None` to restore automatic.

```python
app.simulation.sun.projection.near          # -> None (automatic)
app.simulation.sun.projection.resolved_near # -> 7.70341 (what the fit chose)
app.simulation.sun.projection.near = 0.1    # pin it; far and side stay automatic
```

`fovy` and the projection mode are **not** automatic -- they are real
instrument properties, not scene-derived.

The orthographic (light) fit sizes itself from the bounding *sphere*, which is
rotation-invariant, and quantises to whole shadow texels so the shadow edge
does not crawl as the sun moves. `shadows.resolution` therefore feeds both the
fit and the derived bias.

**With `shadows.per_body` on (the default), the light fit runs per body**, not
once for the scene: each layer is sized to its own body while its depth range
still spans the scene. A pinned `sun.projection.side` therefore applies to
every layer, which is rarely what you want — pinning it is a way to defeat
exactly the sizing per-body layers exist to provide.

### `anchor_body`

Also not a config field. `camera.anchor_body = 0` keeps the anchor on body 0
as it moves; `None` (the default) leaves the anchor fixed. Assigning `anchor`
from a body matrix instead only captures where that body was at that instant,
which every animating script previously had to remember to redo by hand.

---

## Not currently wired up

- **`debug_simulation: bool`** — no reader anywhere in `src/`. A placeholder
  for future debug-print depth; settable, but nothing consumes it.

There are also commented-out light fields in `src/app/config.rs`
(`light_target`, `light_up`, `light_side`, `light_znear`, `light_zfar`) --
the light's framing is instead controlled through
`app.simulation.sun.projection.{side,near,far}` and `sim.sun.pos`, not
through the config.

**`sim.sun.look_anchor()` no longer belongs in that list.** Since
`shadows.per_body`, each layer aims itself from `sun.pos` at the body it
covers, so `sun.dir` and `sun.anchor` are ignored for shadowing. Older scripts
that call it still run; the call simply has no effect on the lighting.
