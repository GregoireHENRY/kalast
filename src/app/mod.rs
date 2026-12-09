pub mod axes;
pub mod body;
pub mod cargo;
pub mod clock;
pub mod settings;
pub mod place;
pub mod config;
pub mod facet_id;
pub mod facet_lit;
pub mod frame;
pub mod gizmo;
pub mod gui;
pub mod hosted;
pub mod update;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod hemicube;
pub mod horizon;
pub mod lod;
pub mod gpu;
pub mod gpu_timing;
pub mod occlusion;
pub mod pass;
pub mod photometry;
pub mod telescope;
pub mod raytrace;
pub mod reference;
pub mod response;
pub mod stretch;
pub mod script;
pub mod simulation;
pub mod uniform;
pub mod window;

#[cfg(feature = "python")]
use pyo3::prelude::*;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use crate::Float;

/// State a script reaches while the loop is running.
///
/// Separate from `App` because the loop holds `&mut App` for its whole
/// duration -- winit's `run_app(self)` -- and Python reaches the app through
/// an `Rc<RefCell<App>>`, so that borrow is live from the moment `start()` is
/// called until the window closes. Anything left on `App` is unreachable from
/// Python for the entire run: assigning `app.before_render` or calling
/// `app.log` panicked with `RefCell already borrowed`.
///
/// `config` and `simulation` never had the problem, because they were always
/// separate handles. This is the same arrangement for everything else a
/// script touches.
/// Put a window in or out of fullscreen.
///
/// On macOS this is the *simple* fullscreen -- the pre-Lion kind, the one
/// Electron gives VSCode. The window grows to cover the screen and stays on
/// the Space it is on: no new desktop, no swipe to reach it, and other
/// windows can still sit on top.
///
/// Native fullscreen, `Fullscreen::Borderless`, is what this used to do, and
/// it moves the window to a Space of its own. That is where the transition
/// cost came from -- the Space animation starves the drawable pool, measured
/// at 104 ms and 588 ms of `nextDrawable` -- and where the scale-factor change
/// that used to crash it came from too. Simple fullscreen has neither: it is
/// a resize.
///
/// Elsewhere it is `Fullscreen::Borderless`, which is the closest thing those
/// platforms have.
fn set_window_fullscreen(window: &winit::window::Window, on: bool) {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowExtMacOS as _;
        // Refuses while the window is in *native* fullscreen, which is the
        // one case it cannot get out of; nothing here puts it there.
        window.set_simple_fullscreen(on);
    }

    #[cfg(not(target_os = "macos"))]
    {
        window.set_fullscreen(on.then(|| winit::window::Fullscreen::Borderless(None)));
    }
}

/// A text's hash, for knowing it changed without keeping it.
fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// winit's monitors, as `place` has them.
fn screens_of(monitors: &[winit::monitor::MonitorHandle]) -> Vec<place::Screen> {
    monitors
        .iter()
        .map(|m| place::Screen {
            name: screen_name(m),
            origin: (m.position().x, m.position().y),
            size: (m.size().width, m.size().height),
        })
        .collect()
}

/// A screen's name: on macOS as System Settings gives it, winit's being
/// `Monitor #` and a model number; winit's elsewhere -- `DP-1` on Linux,
/// `\\.\DISPLAY1` on Windows.
pub(crate) fn screen_name(m: &winit::monitor::MonitorHandle) -> String {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::MonitorHandleExtMacOS as _;
        if let Some(name) = crate::app::macos::screen_name(m.native_id()) {
            return name;
        }
    }
    m.name().unwrap_or_default()
}

/// A size in `m`'s pixels, in the units winit places a window in: points on
/// macOS, which would otherwise be taken at the *main* screen's scale -- half
/// or twice the size on a screen of another -- and pixels elsewhere.
fn screen_size(m: &winit::monitor::MonitorHandle, (w, h): (u32, u32)) -> winit::dpi::Size {
    if cfg!(target_os = "macos") {
        let s = m.scale_factor();
        winit::dpi::LogicalSize::new(w as f64 / s, h as f64 / s).into()
    } else {
        winit::dpi::PhysicalSize::new(w, h).into()
    }
}

/// A point on the desktop in `m`'s pixels, likewise: on macOS a screen's
/// origin is its corner in points times its own scale, so its pixels divide
/// back into points by that scale.
fn screen_position(m: &winit::monitor::MonitorHandle, (x, y): (i32, i32)) -> winit::dpi::Position {
    if cfg!(target_os = "macos") {
        let s = m.scale_factor();
        winit::dpi::LogicalPosition::new(x as f64 / s, y as f64 / s).into()
    } else {
        winit::dpi::PhysicalPosition::new(x, y).into()
    }
}

/// `1 "Built-in Retina Display", 2 "DELL U2720Q"`: what `monitor` can name.
fn screen_names(screens: &[place::Screen]) -> String {
    let names: Vec<String> = screens.iter().enumerate().map(|(i, s)| format!("{} \"{}\"", i + 1, s.name)).collect();
    names.join(", ")
}

/// Move the window to the screen `spec` names -- the one it is on, if it
/// names none -- at `at` on it, each axis in the middle where negative, at
/// the size it has. Fullscreen or maximised, it leaves that and comes back
/// to it there: both fill the screen the window is on.
fn move_to_screen(window: &winit::window::Window, spec: &str, at: (i32, i32), fullscreen: bool) {
    let monitors: Vec<winit::monitor::MonitorHandle> = window.available_monitors().collect();
    let screens = screens_of(&monitors);
    let i = if spec.trim().is_empty() {
        let on = window.current_monitor();
        monitors.iter().position(|m| Some(m) == on.as_ref())
    } else {
        place::named(&screens, spec)
    };
    let Some(i) = i else {
        eprintln!("no screen `{spec}` to move the window to, among {}", screen_names(&screens));
        return;
    };
    let maximized = window.is_maximized();
    if fullscreen {
        set_window_fullscreen(window, false);
    }
    if maximized {
        window.set_maximized(false);
    }
    let s = &screens[i];
    // The window's size in the target's pixels: the same points, at its scale.
    let size = window.outer_size().to_logical::<f64>(window.scale_factor()).to_physical::<i32>(monitors[i].scale_factor());
    let room = ((s.size.0 as i32 - size.width).max(0), (s.size.1 as i32 - size.height).max(0));
    let x = s.origin.0 + if at.0 >= 0 { at.0.min(room.0) } else { room.0 / 2 };
    let y = s.origin.1 + if at.1 >= 0 { at.1.min(room.1) } else { room.1 / 2 };
    window.set_outer_position(screen_position(&monitors[i], (x, y)));
    if maximized {
        window.set_maximized(true);
    }
    if fullscreen {
        set_window_fullscreen(window, true);
    }
}

pub struct Shared {
    /// Runs before the frame is drawn: set body transforms, camera and sun
    /// here. Exposed to Python as `before_render` (and `tick`).
    pub before_render: Option<Tick>,
    /// Runs after the frame is drawn, once GPU results for this frame exist
    /// -- notably `Simulation::facet_shadow_result`, which is only filled
    /// once the shadow map holds this frame's geometry.
    ///
    /// Scene changes made here take effect on the *next* frame: the GPU work
    /// for this one is already submitted.
    pub after_render: Option<Tick>,
    /// What the editor's `Run` button calls.
    #[cfg(feature = "python")]
    pub script_runner: Option<ScriptRunner>,
    /// False once the window has closed. `step()` returns it, so
    /// `while app.step():` ends on its own.
    pub running: bool,
    /// Where the UI app is with a newer release; see `update`.
    pub update: crate::app::update::State,
    /// `close()` cannot call `exit()` itself -- that needs the
    /// `ActiveEventLoop`, which only exists inside a handler -- so it raises
    /// this and the next pump acts on it.
    pub exit_requested: bool,
    /// Script buffer set before the window exists, handed to the editor when
    /// it is built. `python -m kalast some.py` fills this.
    pub pending_script: Option<(String, String)>,
    /// Where the UI last saw the pointer, in egui points, and the size of
    /// the area it is measured against.
    ///
    /// `None` when the UI has never seen one -- which is the usual state of a
    /// window that is not focused, since macOS only delivers mouse-moved
    /// events to the front application. Worth being able to tell apart from
    /// "the pointer is somewhere that reveals nothing".
    pub pointer: Option<(f32, f32)>,
    pub ui_size: (f32, f32),

    /// Which panels the last frame drew: top, bottom, left, right.
    ///
    /// All four in the ordinary layout. In focus mode, only the ones the
    /// pointer has summoned. Exposed so the edge behaviour can be checked
    /// without a camera -- it is the one part of the UI with no other visible
    /// effect.
    pub panels_shown: [bool; 4],

    /// The iteration the frame on screen was drawn for.
    ///
    /// Not `state.iteration`, which counts iterations *completed*: it is
    /// incremented at the end of a frame, so once the frame for iteration 0
    /// has been drawn it already reads 1. The toolbar wants the number you
    /// are looking at, which is the value the frame was drawn with.
    pub drawn_iteration: usize,

    /// This window is a compiled example the editor launched, not a script
    /// it is hosting. There is no script to run or restart -- the program
    /// *is* the script, and it is already running -- so the transport
    /// controls its simulation directly.
    pub native: bool,
    /// Lines for the editor's log panel, its script tab: what the script
    /// prints, and `app.log()`. Here rather than on the editor so `app.log()`
    /// works before the window exists as well as during the run.
    pub log: crate::app::gui::Log,
    /// The log's kalast tab: everything else on stdout and stderr -- the
    /// engine's own messages, the update check, cargo, C libraries.
    pub kalast_log: crate::app::gui::Log,
    /// The log's python tab: the lines typed at its console, and what running
    /// them printed.
    pub console_log: crate::app::gui::Log,
    /// The script or example last run, so running another starts from a new
    /// app's renderer rather than inheriting this one's.
    pub last_script: Option<String>,
    /// A run asked for from outside the UI -- `app.run_script()`. Here
    /// rather than on the editor because it can be raised before the window
    /// exists.
    pub run_requested: bool,
    /// The same, but from Restart: rebuild and stop at the start.
    pub restart_requested: bool,
    /// Read the file named in the script panel's path field, as its `open`
    /// button does.
    pub open_requested: bool,
    /// Launch the compiled example without waiting for Play. Set when a `.rs`
    /// is named on the command line and its binary is already current: there
    /// is nothing this process can render for it, so showing an empty
    /// viewport and waiting is showing nothing and asking for a click.
    pub launch_requested: bool,
    /// An example to load, and at which profile. Set inside a frame, acted on
    /// between two -- loading runs the example's `main`, which for a driven
    /// one calls `step()`, and stepping from inside a frame re-enters the
    /// event loop.
    pub load_requested: Option<(String, bool)>,
    /// A load failed on a library that is stale or built against a different
    /// kalast. Build it and try again -- once.
    pub rebuild_then_load: bool,
    /// A script the UI has asked to run, waiting for the caller to take it.
    ///
    /// The frame cannot run it: a driven script's own loop cannot nest inside
    /// the frame that is drawing it. So Play leaves it here and the loop
    /// owner picks it up *between* frames, where the script runs as the
    /// program it is -- whichever shape it has.
    /// `(path, source, paused)` -- `paused` when it came from Restart,
    /// which rebuilds the scene and stops at the start rather than running
    /// it. Play sets it false: pressing Play and having nothing move is the
    /// confusion this whole button started as.
    pub script_pending: Option<(String, String, bool)>,
    /// Whether the buffer on screen is what is actually running. Here rather
    /// than on the editor so a launcher can set it before the window exists.
    pub script_ran: bool,
    /// The toolbar's reset: the scene as a new app has it, nothing running.
    /// Ends a run in progress the way a pending script does (`superseded`),
    /// and is taken between frames (`editor_tick`).
    pub reset_requested: bool,
    /// A mesh sent to the renderer, shown between frames after the reset
    /// that came with it -- inside the frame, the reset would clear it.
    pub mesh_requested: Option<std::path::PathBuf>,
    /// The simulation on screen when it is not the app's own: a Rust
    /// example's (`App::adopt_scene`). What `app.simulation` gives Python,
    /// from whichever thread asks.
    pub shown: Option<crate::locked::Locked<simulation::Simulation>>,
}

impl Shared {
    /// Another run has been asked for -- a script pending from Play, Restart
    /// or an opened file, or an example to load -- or none at all, by reset:
    /// either ends the run in progress. `step()` and `is_running()` say
    /// `false` while it holds, so a driven loop of either language exits the
    /// way it does when the window closes and the flow comes back to the
    /// editor, which takes the request between frames.
    pub fn superseded(&self) -> bool {
        self.script_pending.is_some() || self.load_requested.is_some() || self.reset_requested || self.mesh_requested.is_some()
    }

    /// The script to run next, if one was asked for -- never a `.rs`, which
    /// is an example to load, not a script. Opening one asked for a run as
    /// well, to show a script's scene, and the runner executed the Rust as
    /// Python: `use std::cell::RefCell;`, a SyntaxError. Both front doors
    /// take their script here.
    pub fn take_script(&mut self) -> Option<(String, String, bool)> {
        let request = self.script_pending.take()?;
        (!request.0.trim_end().ends_with(".rs")).then_some(request)
    }

    fn new() -> Self {
        Self {
            before_render: None,
            after_render: None,
            #[cfg(feature = "python")]
            script_runner: None,
            running: true,
            update: Default::default(),
            exit_requested: false,
            pending_script: None,
            pointer: None,
            ui_size: (0.0, 0.0),
            panels_shown: [true; 4],
            drawn_iteration: 0,
            native: false,
            log: crate::app::gui::Log::new(2000),
            kalast_log: crate::app::gui::Log::new(2000),
            console_log: crate::app::gui::Log::new(2000),
            last_script: None,
            run_requested: false,
            restart_requested: false,
            open_requested: false,
            launch_requested: false,
            load_requested: None,
            rebuild_then_load: false,
            script_pending: None,
            script_ran: false,
            reset_requested: false,
            mesh_requested: None,
            shown: None,
        }
    }
}

pub struct App {
    /// Shared, not owned: `app.config` in Python holds the same handle, so it
    /// stays reachable while the app itself is mutably borrowed for the whole
    /// run loop. Without this, touching any option from `before_render`
    /// panicked with `Already mutably borrowed`.
    /// The **application's** settings: window size now, panel layout and
    /// colours as the editor grows.
    ///
    /// Not the simulation's -- that lives on `Simulation`, which is the thing
    /// it describes. Held as its own handle for the same reason everything
    /// else is: the loop borrows `App` for its whole duration.
    pub config: crate::locked::Locked<crate::app::config::AppConfig>,
    pub window: Option<crate::app::window::Window>,

    pub now: web_time::Instant,
    pub dt: Float,

    pub simulation: crate::locked::Locked<crate::app::simulation::Simulation>,
    /// The simulation this app was made with. A Rust example the editor
    /// loads brings one of its own, which the window then shows
    /// (`adopt_scene`); this one comes back when a script runs, the scene is
    /// reset or another example is loaded. Python's handles on the app were
    /// made holding this one, and a script's scene has to be the one on
    /// screen.
    home_simulation: crate::locked::Locked<crate::app::simulation::Simulation>,
    /// Everything a script can reach while the loop runs. See `Shared`.
    pub shared: crate::locked::Locked<Shared>,

    pub controller: frame::Controller,

    /// The plane view the gizmo last snapped to, and the projection that was
    /// in force before it did.
    ///
    /// Clicking a gizmo ball turns orthographic on, because a plane read in
    /// perspective is not measurable. Turning away from that view puts the
    /// projection back to whatever it was, so the orthographic is borrowed for
    /// as long as the plane view lasts rather than left behind as a mode the
    /// user has to notice and undo.
    snap: Option<(frame::Axis, bool, frame::ProjectionMode)>,

    /// Whether the last frame was held, so a pause or a resume is logged
    /// once, as it happens. `None` before the first frame: how a run starts
    /// -- held, as the UI app opens, or running -- is not a change.
    was_paused: Option<bool>,

    /// Frames per second for the HUDs, averaged over a fixed window rather
    /// than smoothed per frame. An exponential average still moves every
    /// frame, so the digits churn faster than they can be read; this holds a
    /// value steady for `HUD_RATE_WINDOW` and then replaces it.
    fps_shown: Float,
    fps_window_secs: Float,
    fps_window_frames: u32,

    /// When the user last worked the mouse or the keyboard: for
    /// `INPUT_HOLD` after it, a paused scene is drawn.
    last_input: web_time::Instant,
    /// Whether the frame being drawn began paused: a frame drawn in bands
    /// ends on a later turn of the loop, and its callbacks and its step go
    /// by how it began.
    frame_paused: bool,
    /// Where the frame being drawn is, across the turns it takes.
    phase: Phase,
    /// When the last turn of the loop began, for the rate's window, and how
    /// many have: `step()` gives up on a loop whose turns stop.
    turn_now: web_time::Instant,
    turns: u64,
    /// When the camera last moved with the controller: it moves by the time
    /// since, the turns waiting for the scripts' thread included.
    camera_now: web_time::Instant,
    /// The UI app's scripts' thread, when its front door started one: Python
    /// callbacks are called there, and the frames of a script running there
    /// are the ones it steps. See `script`.
    script: Option<script::Main>,

    /// Held only while the caller drives the loop with `step()`. `start()`
    /// takes it and hands it to `run_app`, which never gives it back --
    /// a platform event loop cannot be created twice in one process, so
    /// the two modes cannot both own one.
    event_loop: Option<winit::event_loop::EventLoop<crate::app::window::Gpu>>,
    /// In the browser, how the GPU comes back to the loop once the page has
    /// it (`user_event`), and the canvas waiting for it.
    #[cfg(target_arch = "wasm32")]
    proxy: Option<winit::event_loop::EventLoopProxy<crate::app::window::Gpu>>,
    #[cfg(target_arch = "wasm32")]
    canvas: Option<Arc<winit::window::Window>>,
    /// Set when a frame reaches the end of the redraw handler. `step()`
    /// pumps until it flips, which is what makes one call mean one frame
    /// rather than one batch of events.
    frame_drawn: bool,
    /// The frame being drawn is the page's own, on its loop's turn between
    /// two of the browser's: drawn and stepped, not shown (`page_frame`).
    #[cfg(target_arch = "wasm32")]
    page_turn: bool,
    /// What the update check and install threads send back; read each frame.
    update_rx: Option<std::sync::mpsc::Receiver<crate::app::update::Msg>>,

    /// When the swapchain last took a frame, and how often it may: once per
    /// refresh of the display the window is on. See the acquisition in the
    /// redraw handler for what presenting more often than that costs.
    last_present: web_time::Instant,
    present_interval: Option<std::time::Duration>,
    /// When the swapchain was last asked for a frame, given or refused: it
    /// is asked again an interval later. A covered window refuses every one,
    /// and asking every turn spun the loop of a paused scene, or of one
    /// waiting for its script, at twenty thousand turns a second.
    present_tried: web_time::Instant,
    /// Presents, frames, refused acquisitions and the longest gap between
    /// two presents (ms) since the last `debug.window` report.
    present_count: (u32, u32, u32, f64, web_time::Instant, f64),
    /// Whether this app has already handed its scene to a host. Once only:
    /// the second hand-over would replace the simulation the host is midway
    /// through rendering with an identical one.
    gave_scene: bool,
    /// Last cursor position in physical pixels, for turning a click into a
    /// ray. The editor knows the pointer in egui points; a plain window does
    /// not, and this is what both fall back on.
    /// The example currently loaded into this process, held for as long as
    /// the callbacks it installed can run. Dropping it unmaps the code those
    /// callbacks point at.
    loaded_example: Option<crate::app::cargo::Library>,
    cursor: Option<(f64, f64)>,
    /// Which gizmo ball the left button went down on, if any. Held until the
    /// release, so a press that slides off the ball still counts as a click on
    /// it -- these are small targets.
    gizmo_press: Option<crate::app::gizmo::Ball>,
    /// The colour bar's edge being dragged, from a left press on it to its
    /// release: its length or thickness following the pointer.
    bar_grab: Option<crate::app::window::BarEdge>,
    /// The resize cursor a plain window was last given, so it is set only
    /// when it changes. The UI app's goes through egui instead.
    bar_cursor: Option<bool>,

    /// Where the left button went down, so a click can be told from a drag:
    /// only a press and release in the same place is a selection.
    left_press: Option<(f64, f64)>,
    /// Whether the loop is being driven by `step()` rather than owned by
    /// `start()`. Only the stepped one has to stop at one frame per call.
    stepping: bool,

    /// The values the live window was built with, to diff the config
    /// against. `None` until there is a window.
    realised: Option<Realised>,

    /// stdout and stderr, mirrored into the log panel. Editor only: a
    /// terminal run's output belongs on the terminal, untouched.
    stdio: Option<crate::app::gui::StdioCapture>,

    /// The editor shell. `None` for a terminal run, which is every script
    /// that calls `start()` or `step()` -- those keep drawing the scene
    /// straight to the swapchain, unchanged.
    editor: Option<crate::app::gui::Editor>,
    /// Whether this app was launched as the editor. Read in `resumed`,
    /// where the window and the GPU device first exist.
    want_editor: bool,
    /// Whether the platform event loop has ever been created. See
    /// `ensure_event_loop`.
    event_loop_built: bool,
    /// Whether the window was zoomed last frame, to catch the edge.
    ///
    /// macOS only, and only because the green button is not winit's to
    /// intercept: native fullscreen is turned off for the window, which makes
    /// that button a plain zoom, and a zoom is then read as "fullscreen was
    /// asked for".
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    zoomed: bool,
    /// Where the UI app's window was last closed, from its settings: where
    /// it opens, unless the config says otherwise. See `place`.
    window_left: Option<settings::Place>,
    /// Started as the UI app, by `editor_start`: it remembers where its
    /// window is left. A script's window, editor or not, does not -- a
    /// script dressing a figure does not change the app for next time.
    ui_app: bool,
}

/// How long `{fps}` and `{its}` average over before updating, in seconds.
const HUD_RATE_WINDOW: Float = 1.0;

/// How long after the last mouse or keyboard input the user still counts as
/// working the window, a paused scene drawn: what the input changed shows.
const INPUT_HOLD: std::time::Duration = std::time::Duration::from_millis(300);

/// A paused scene not drawn again while nothing changes is drawn anyway this
/// often: a mesh's level of detail finished on its thread, a horizon map
/// worked out, anything else that changes it without input.
const IDLE_REDRAW: std::time::Duration = std::time::Duration::from_secs(1);

/// Where the scene's frame is, across the turns of the loop it may take: one
/// drawn in bands takes several (`Window::render`), and in the UI app one
/// whose callback runs on the scripts' thread waits for it (`script`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// None begun. The next turn begins one -- unless a script running on
    /// the scripts' thread has not asked for it.
    Idle,
    /// Begun: its `before_render` is called, or being.
    Before,
    /// Drawn this turn, or being drawn in bands, or left as it is.
    Draw,
    /// Drawn: its `after_render` is called, or being.
    After,
}

/// Where the camera is and what it shows, as numbers.
fn camera_key(camera: &crate::app::frame::Eye) -> [f64; 13] {
    let p = &camera.projection;
    [
        camera.pos.x as f64,
        camera.pos.y as f64,
        camera.pos.z as f64,
        camera.dir.x as f64,
        camera.dir.y as f64,
        camera.dir.z as f64,
        camera.up.x as f64,
        camera.up.y as f64,
        camera.up.z as f64,
        p.fovy as f64,
        p.side.map_or(f64::NAN, |x| x as f64),
        p.viewport_scale as f64,
        matches!(p.mode, crate::app::frame::ProjectionMode::Perspective) as u8 as f64,
    ]
}

/// Whether the camera moved: by more than a millionth, relative -- its basis
/// is made orthonormal every frame, and its last place does not hold still.
fn camera_moved(a: &[f64; 13], b: &[f64; 13]) -> bool {
    a.iter().zip(b).any(|(a, b)| {
        !(a.is_nan() && b.is_nan()) && !((a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0))
    })
}

/// What the window and its GPU resources were actually built with.
///
/// These options used to be read once, when the window was created, and any
/// later change was silently ignored -- `CONFIG.md` called them *startup
/// only*. Keeping what was realised lets each frame notice a difference and
/// act on it, and only on a difference: reconfiguring a surface or
/// recompiling a pipeline every frame would be ruinous.
#[derive(Clone, PartialEq)]
struct Realised {
    title: String,
    /// The window, from `AppConfig`.
    width: u32,
    height: u32,
    /// The image, from the simulation's config. `(0, 0)` follows the window.
    render: (u32, u32),
    fullscreen: bool,
    monitor: String,
    window_at: (i32, i32),
    remember_window: bool,
    vsync: bool,
    msaa: u32,
    render_back_face: bool,
    /// One of the image's two mirrors and not the other, which turns the
    /// triangles' winding round: the scene pass culls the other side.
    mirrored: bool,
    shadow_resolution: u32,
    hud_font: String,
    export_dir: String,
    export_sync: bool,
    export_max_queued: u32,
}

impl Realised {
    fn of(c: &crate::app::config::Config, a: &crate::app::config::AppConfig) -> Self {
        Self {
            title: a.title.clone(),
            // The window from the app config, the image from the
            // simulation's -- two different questions since the editor made
            // them two different sizes.
            width: a.width,
            height: a.height,
            render: (c.image.width, c.image.height),
            fullscreen: a.fullscreen,
            monitor: a.monitor.clone(),
            window_at: (a.window_x, a.window_y),
            remember_window: a.remember_window,
            vsync: a.vsync,
            msaa: c.shading.msaa,
            render_back_face: c.shading.render_back_face,
            mirrored: c.image.flip_x != c.image.flip_y,
            shadow_resolution: c.shadows.resolution,
            hud_font: c.hud.font.clone(),
            export_dir: c.export.dir.clone(),
            export_sync: c.export.sync,
            export_max_queued: c.export.max_queued,
        }
    }

    /// Whether any of these differs from the config, without building a
    /// snapshot to compare against.
    ///
    /// Worth the extra method: `of` clones three `String`s, and doing that
    /// every frame to discover that nothing changed -- which is every frame
    /// of an ordinary run -- is an allocation in the frame path for nothing.
    fn matches(&self, c: &crate::app::config::Config, a: &crate::app::config::AppConfig) -> bool {
        self.width == a.width
            && self.height == a.height
            && self.render == (c.image.width, c.image.height)
            && self.fullscreen == a.fullscreen
            && self.monitor == a.monitor
            && self.window_at == (a.window_x, a.window_y)
            && self.remember_window == a.remember_window
            && self.vsync == a.vsync
            && self.msaa == c.shading.msaa
            && self.render_back_face == c.shading.render_back_face
            && self.mirrored == (c.image.flip_x != c.image.flip_y)
            && self.shadow_resolution == c.shadows.resolution
            && self.export_sync == c.export.sync
            && self.export_max_queued == c.export.max_queued
            && self.title == a.title
            && self.hud_font == c.hud.font
            && self.export_dir == c.export.dir
    }
}

/// The interpreter a release bundle ships, beside the executable.
///
/// The *directory*, `<exe_dir>/python`, because three callers want three
/// different parts of it: `PYTHONHOME` for the interpreter linked into the
/// editor, `lib/` for the linker when a hosted `.rs` is rebuilt, and
/// `bin/python3` for a build that has no interpreter of its own.
///
/// From `current_exe` and not the working directory: a bundle is unpacked
/// wherever the user likes and usually run through a path, not from inside
/// it. `None` from a clone, where there is no such directory and the
/// developer's own Python is the right one.
pub fn bundled_python_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    bundled_python_beside(exe.parent()?)
}

/// `command` -- a program of the user's own, a language server or Neovim --
/// without the `PYTHONHOME` a bundle sets for the interpreter linked into
/// kalast (`point_at_the_bundled_interpreter`, in the binary). Inherited, it
/// sends any other Python to the bundle's standard library, where it dies on
/// its first import: basedpyright's on `_posixsubprocess`, 70 ms after it
/// started, and so did every program Neovim runs in Python. Left alone when
/// it is not the bundle's.
pub fn without_bundled_python_home(command: &mut std::process::Command) {
    let set = std::env::var_os("PYTHONHOME");
    let ours = bundled_python_dir();
    if ours.is_some() && set.as_deref().map(std::path::Path::new) == ours.as_deref() {
        command.env_remove("PYTHONHOME");
    }
}

/// Split from `bundled_python_dir` so it can be tested against a directory
/// that is not the one this test binary happens to live in.
pub fn bundled_python_beside(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let python = dir.join("python");
    // The standard library is the marker, not `bin/python3`. A release
    // bundle keeps the first and drops the second: the executable carries
    // its own interpreter, so the 18 MB `bin/python3` was a second CPython
    // nobody ran. An interrupted unpack has neither, and reporting that as
    // a bundle would turn a clear "not found" into failures much later.
    site_packages(&python).map(|_| python)
}

/// A release bundle's `site-packages` -- kalast, numpy, matplotlib -- for
/// what has to find them without running the interpreter: the editor's
/// language server. The bundle's interpreter is inside `kalast.exe`, which
/// is no `python` to ask; see `gui::script::set_python`.
pub fn bundled_site_packages() -> Option<std::path::PathBuf> {
    site_packages(&bundled_python_dir()?)
}

/// A release bundle's language server for Python: ty, Astral's, a single
/// executable pip installs beside the bundle's interpreter
/// (`tools/bundle-requirements.txt`), and the one file the release keeps
/// when it prunes that folder -- so the script editor has completion,
/// hover, signatures and type checking with nothing to install. `None`
/// outside a bundle, or in one without it.
pub fn bundled_language_server() -> Option<std::path::PathBuf> {
    let python = bundled_python_dir()?;
    let ty = if cfg!(windows) {
        python.join("Scripts").join("ty.exe")
    } else {
        python.join("bin").join("ty")
    };
    ty.is_file().then_some(ty)
}

fn site_packages(python: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = if cfg!(windows) {
        python.join("Lib").join("site-packages")
    } else {
        std::fs::read_dir(python.join("lib"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("python3")))?
            .join("site-packages")
    };
    dir.is_dir().then_some(dir)
}

/// The folder a release bundle has to work from, when it was started with
/// nothing to open from anywhere else; `None` when it should stay put.
///
/// Everything a bundle ships is found from the working directory -- the
/// examples' `res/`, the precompiled Rust examples under `target/`, the file
/// picker's `examples/` -- and a double-click does not start it there: the
/// macOS Finder runs a program from the home folder, so every example failed
/// on its first mesh. A file named on the command line keeps the directory
/// it was named from, since its paths are relative to that one. Flags name
/// nothing, so they do not count.
pub fn bundle_working_dir(
    args: &[String],
    exe_dir: &std::path::Path,
    cwd: &std::path::Path,
) -> Option<std::path::PathBuf> {
    if args.iter().any(|a| !a.starts_with("--")) {
        return None;
    }
    bundled_python_beside(exe_dir)?;
    let resolved = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    (resolved(cwd) != resolved(exe_dir)).then(|| exe_dir.to_path_buf())
}

#[cfg(test)]
mod bundled_python_tests {
    use super::{bundle_working_dir, bundled_python_beside};

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kalast-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_bare_directory_is_not_a_bundle() {
        let dir = tmp("bare");
        assert_eq!(bundled_python_beside(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bundle_layout_is_found() {
        let dir = tmp("bundle");
        let site = if cfg!(windows) {
            dir.join("python").join("Lib").join("site-packages")
        } else {
            dir.join("python").join("lib").join("python3.14").join("site-packages")
        };
        std::fs::create_dir_all(&site).unwrap();
        assert_eq!(bundled_python_beside(&dir), Some(dir.join("python")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An interrupted unpack: the directory without a standard library in it.
    #[test]
    fn an_empty_python_directory_is_not_a_bundle() {
        let dir = tmp("empty");
        std::fs::create_dir_all(dir.join("python").join("lib")).unwrap();
        assert_eq!(bundled_python_beside(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A double-click: nothing to open, started from the home folder. The
    /// bundle moves into its own folder; named a file, or started inside it
    /// already, or not a bundle at all, it stays where it is.
    #[test]
    fn a_bundle_started_with_nothing_to_open_works_from_its_own_folder() {
        let bundle = tmp("double-click");
        let site = if cfg!(windows) {
            bundle.join("python").join("Lib").join("site-packages")
        } else {
            bundle.join("python").join("lib").join("python3.14").join("site-packages")
        };
        std::fs::create_dir_all(&site).unwrap();
        let home = tmp("double-click-home");
        let none: Vec<String> = Vec::new();
        let flag = vec!["--python-check".to_string()];
        let file = vec!["my/script.py".to_string()];

        assert_eq!(bundle_working_dir(&none, &bundle, &home), Some(bundle.clone()));
        assert_eq!(bundle_working_dir(&flag, &bundle, &home), Some(bundle.clone()));
        assert_eq!(bundle_working_dir(&file, &bundle, &home), None, "named a file");
        assert_eq!(bundle_working_dir(&none, &bundle, &bundle), None, "already there");
        assert_eq!(bundle_working_dir(&none, &home, &bundle), None, "not a bundle");

        let _ = std::fs::remove_dir_all(&bundle);
        let _ = std::fs::remove_dir_all(&home);
    }
}

/// A number the host and a loaded example must agree on.
///
/// Passing an `&mut App` across a dynamic library boundary is sound only
/// while both sides were built from the same crate with the same features:
/// Rust has no stable ABI, and this crate's `python` feature genuinely
/// changes layout -- it adds a field to `Shared` and a variant to `Tick`. A
/// guest built without it, handed a host's `App` that has it, would read the
/// wrong bytes and keep going.
///
/// So the guest exports this and the host checks it before calling anything.
/// It is a coarse check, not a proof: it catches the mismatch that can
/// actually happen here -- a dylib built with the wrong feature set, or
/// against a different version of this crate -- and turns it into a message
/// instead of corruption.
pub fn abi_fingerprint() -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut h);
    std::mem::size_of::<App>().hash(&mut h);
    std::mem::size_of::<Shared>().hash(&mut h);
    std::mem::size_of::<simulation::Simulation>().hash(&mut h);
    std::mem::size_of::<Tick>().hash(&mut h);
    std::mem::size_of::<hosted::HostApi>().hash(&mut h);
    cfg!(feature = "python").hash(&mut h);
    // The precision every `Float`, `Vec3` and `Mat4` across the boundary has.
    cfg!(feature = "use_f64").hash(&mut h);

    // Sizes alone are too coarse: a `bool` added to `Shared` fit in existing
    // padding, left the size unchanged, and moved nothing this hash could
    // see -- so a library from before that change loaded anyway. Offsets of
    // the fields actually reached across the boundary catch a field added or
    // reordered ahead of them, which is the realistic way these two drift.
    std::mem::offset_of!(Shared, before_render).hash(&mut h);
    std::mem::offset_of!(Shared, after_render).hash(&mut h);
    std::mem::offset_of!(Shared, running).hash(&mut h);
    std::mem::offset_of!(simulation::Simulation, state).hash(&mut h);
    std::mem::offset_of!(simulation::Simulation, bodies).hash(&mut h);
    std::mem::offset_of!(simulation::Simulation, huds).hash(&mut h);

    h.finish()
}

/// The logo, as a window's icon: the title bar's and the taskbar's on
/// Windows. macOS takes an application's icon from its bundle instead, and
/// winit ignores this there.
fn window_icon() -> Option<winit::window::Icon> {
    let rgba = image::load_from_memory(crate::app::gui::LOGO).ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    winit::window::Icon::from_rgba(rgba.into_raw(), w, h).ok()
}

/// What a page does with Python (`web/`), which kalast in a browser asks of
/// it: the page runs CPython in WebAssembly beside kalast and answers in its
/// own time.
#[cfg(target_arch = "wasm32")]
pub trait PagePython {
    /// A script is running, or Python is starting.
    fn busy(&self) -> bool;
    /// Run `source`, the script at `path`, its scene made ready.
    fn run(&self, path: &str, source: &str);
    /// Serve the python tab: the lines typed, a Tab.
    fn console(&self);
    /// A frame has been drawn: a script waiting in `step()` goes on.
    fn frame(&self);
    /// A script is running that has not asked for its next frame: starting,
    /// importing, between two `step()`s. Its frames are the ones it asks
    /// for, so none begins meanwhile (`App::page_holds`).
    fn held(&self) -> bool;
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PAGE_PYTHON: std::cell::RefCell<Option<Rc<dyn PagePython>>> = const { std::cell::RefCell::new(None) };
}

/// Give kalast the page's Python.
#[cfg(target_arch = "wasm32")]
pub fn set_page_python(python: Rc<dyn PagePython>) {
    PAGE_PYTHON.with(|p| *p.borrow_mut() = Some(python));
}

#[cfg(target_arch = "wasm32")]
fn page_python() -> Option<Rc<dyn PagePython>> {
    PAGE_PYTHON.with(|p| p.borrow().clone())
}

/// In a page, a window size kept inside the browser's window. The canvas
/// is a page's window, sized as a script asks -- the scene, its exported
/// frames and `project_facet` then as on the desktop -- but a page does not
/// scroll: a script's 1020 by 1020 left the panels below the bottom of a
/// smaller screen. A desktop's window is held to its screen the same way.
#[cfg(target_arch = "wasm32")]
fn page_fit(width: u32, height: u32) -> (u32, u32) {
    let Some(page) = web_sys::window() else {
        return (width, height);
    };
    let ratio = page.device_pixel_ratio();
    let room = |css: Option<f64>| css.map_or(u32::MAX, |css| (css * ratio) as u32);
    let w = room(page.inner_width().ok().and_then(|v| v.as_f64()));
    let h = room(page.inner_height().ok().and_then(|v| v.as_f64()));
    (width.min(w), height.min(h))
}

/// A folder of the visitor's own, which a page works in once connected
/// (`web/folder.js`), as the desktop app works in its own: the page's
/// examples and an empty `scripts/` put there, its files over the page's,
/// read again as the page is come back to, and what the page saves or a
/// script writes, written there. Offered by the files tab; only where the
/// browser has a way to it (Chrome, Edge).
#[cfg(target_arch = "wasm32")]
pub trait PageFolder {
    /// The folder the page works in: its name.
    fn connected(&self) -> Option<String>;
    /// One from an earlier visit, which the browser wants allowed again
    /// before the page reads it: its name.
    fn remembered(&self) -> Option<String>;
    /// Ask the visitor for a folder, with the browser's picker.
    fn pick(&self);
    /// Allow the remembered folder again.
    fn reconnect(&self);
    /// Work in the page's own files again; the folder is left as it is.
    fn disconnect(&self);
    /// `path`, from the page's root, is in the folder, or holds what is.
    fn on_disk(&self, path: &str) -> bool;
    /// A file for the folder alone, not kept in the page's memory: an
    /// exported frame, which the page has no use for again.
    fn write(&self, path: &str, bytes: &[u8]);
    /// The names in the folder's `dir`, as last read: what an export numbers
    /// its frames after.
    fn names(&self, dir: &str) -> Vec<String>;
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PAGE_FOLDER: std::cell::RefCell<Option<Rc<dyn PageFolder>>> = const { std::cell::RefCell::new(None) };
}

/// Give kalast the page's way to a folder of the visitor's.
#[cfg(target_arch = "wasm32")]
pub fn set_page_folder(folder: Rc<dyn PageFolder>) {
    PAGE_FOLDER.with(|f| *f.borrow_mut() = Some(folder));
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn page_folder() -> Option<Rc<dyn PageFolder>> {
    PAGE_FOLDER.with(|f| f.borrow().clone())
}

/// One turn of the editor's loop.
///
/// `Run` is handed out between frames, never inside one, which is what lets a
/// script own a `while app.step():` loop of its own.
pub enum EditorTick {
    /// The window closed. Stop.
    Closed,
    /// A frame was drawn and nothing else is wanted.
    Frame,
    /// Play or Restart asked for this script. Run it, then carry on ticking.
    Run { path: String, source: String },
    /// The log's python tab has something for Python: lines typed, or a Tab
    /// to complete. Serve it -- `kalast.editor.serve_console` -- then carry
    /// on ticking.
    Console,
    /// A Rust example was asked for. Run it -- `App::run_example`, or
    /// `load_example` where the app is not shared -- then carry on ticking.
    /// Handed out between frames like `Run`, and for the same reason: its
    /// `main` may own a loop of its own. And out of the front door's borrow
    /// of the app, so what runs between that loop's frames -- the python
    /// tab -- can reach the app too.
    Example { path: String, release: bool },
}

/// Fills one HUD's template in for this frame.
///
/// Deliberately a scan-and-replace rather than a format library: an
/// unrecognised `{name}` is passed through untouched, so a HUD string that
/// happens to contain braces renders instead of erroring or panicking on a
/// user's typo.
///
/// A placeholder may carry a precision, `{fps:.2}`. Rates default to **zero**
/// decimals: a frame rate quoted to a tenth is noise, and the digit changes
/// every update without telling the reader anything.
pub(crate) fn expand_hud(
    template: &str,
    state: &crate::app::simulation::State,
    rate: Float,
    diag: &crate::app::simulation::Diagnostics,
    drawn: usize,
) -> String {
    // One step is one frame, so the iteration rate is the frame rate --
    // under the cap too, which paces the frame itself -- and zero paused.
    let its = if state.is_paused { 0.0 } else { rate };
    // The run's length: up to and including the iteration it pauses after.
    let nit = match state.pause_after_iteration {
        Some(n) => (n + 1).to_string(),
        None => "?".to_string(),
    };

    // `{name}` or `{name:.N}`; anything else is not a placeholder.
    let split = |key: &str| -> (String, usize) {
        match key.split_once(":.") {
            Some((name, prec)) => match prec.trim_end_matches('f').parse::<usize>() {
                Ok(p) => (name.to_string(), p),
                Err(_) => (key.to_string(), 0),
            },
            None => (key.to_string(), 0),
        }
    };

    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            // Unbalanced: emit the rest verbatim.
            out.push_str(&rest[open..]);
            return out;
        };
        let raw = &after[..close];
        let (name, prec) = split(raw);
        match name.as_str() {
            "it" => out.push_str(&state.iteration.to_string()),
            // The frame you are looking at, not how many have been begun.
            // Once the frame for iteration 0 is drawn `{it}` is already 1,
            // and a caption of "1" under a picture of 0 is a lie of exactly
            // one frame.
            "drawn" => out.push_str(&drawn.to_string()),
            "nit" => out.push_str(&nit),
            "its" => out.push_str(&format!("{its:.prec$}")),
            "fps" => out.push_str(&format!("{rate:.prec$}")),
            "ms" => {
                let ms = if rate > 0.0 { 1000.0 / rate } else { 0.0 };
                // Milliseconds are the one rate where a decimal earns its
                // place: whole numbers cannot separate 8 ms from 8.4 ms.
                let prec = if raw.contains(":.") { prec } else { 1 };
                out.push_str(&format!("{ms:.prec$}"));
            }
            "paused" => out.push_str(if state.is_paused { "PAUSED" } else { "" }),

            // Scene diagnostics. `{bodies}` is the one to reach for: it reads
            // "2/3" and only mentions a reason when something is missing.
            "bodies" => {
                out.push_str(&format!("{}/{}", diag.n_visible, diag.n_bodies));
                let mut why = Vec::new();
                if diag.out_near > 0 {
                    why.push(format!("{} behind", diag.out_near));
                }
                if diag.out_far > 0 {
                    why.push(format!("{} past far", diag.out_far));
                }
                if diag.out_side > 0 {
                    why.push(format!("{} off-frame", diag.out_side));
                }
                if !why.is_empty() {
                    out.push_str(&format!(" ({})", why.join(", ")));
                }
            }
            "n_bodies" => out.push_str(&diag.n_bodies.to_string()),
            "n_visible" => out.push_str(&diag.n_visible.to_string()),
            "n_behind" => out.push_str(&diag.out_near.to_string()),
            "n_past_far" => out.push_str(&diag.out_far.to_string()),
            "n_offframe" => out.push_str(&diag.out_side.to_string()),

            // GPU time, from timestamp queries. Zero unless
            // `config.debug.gpu_timing` is on, and one frame behind by
            // construction -- see `app::gpu_timing`.
            //
            // Two decimals by default, not the one `{ms}` uses: a pass often
            // runs in tenths of a millisecond, and rounding those to 0.1
            // would make half the passes read the same.
            "gpu" | "gpu_shadow" | "gpu_render" | "gpu_depth" | "gpu_text" | "gpu_gui" | "gpu_penumbra" | "gpu_facet_shadow" => {
                let g = &diag.gpu;
                let ms = match name.as_str() {
                    // The frame's span, not the sum of the passes: they
                    // overlap, and the sum reads higher than the frame.
                    "gpu" => g.span,
                    other => crate::app::gpu_timing::SCOPES
                        .iter()
                        .find(|s| other == format!("gpu_{}", s.name()))
                        .map(|s| g.get(*s))
                        .unwrap_or(0.0),
                };
                let prec = if raw.contains(":.") { prec } else { 2 };
                out.push_str(&format!("{ms:.prec$}"));
            }

            // Empty unless something is actually wrong, so a template can
            // carry it permanently without adding a line to every frame.
            "warn" => {
                if diag.light_cube_clipped {
                    out.push_str(
                        "light cube is past the camera far plane (set camera.projection.far)",
                    );
                }
            }
            // Unknown: leave it exactly as written.
            _ => {
                out.push('{');
                out.push_str(raw);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

impl App {
    pub fn new() -> Self {
        Self::new_with_config(crate::app::config::Config::default())
    }

    pub fn new_with_config(config: crate::app::config::Config) -> Self {
        // Set by the editor when it launches a compiled example: draw the
        // editor around whatever this program builds. Nothing else sets it,
        // so a terminal run is exactly as it was.
        let launched_by_editor = std::env::var_os("KALAST_EDITOR").is_some();
        let simulation = crate::locked::Locked::new(crate::app::simulation::Simulation::new());
        let config_rc = simulation.borrow().config.clone();
        *config_rc.borrow_mut() = config;
        let controller = {
            let c = config_rc.borrow();
            frame::Controller::new(
                c.controls.sensitivity_move,
                c.controls.sensitivity_look,
                c.controls.sensitivity_rotate,
                c.controls.sensitivity_zoom,
            )
        };

        let app_config = {
            let mut c = crate::app::config::AppConfig::default();
            if launched_by_editor {
                c.editor = true;
                // The editor needs more room than a bare render window --
                // four panels around an 800x600 scene leave it in a corner --
                // but the amount is decided from the monitor in `resumed`,
                // not fixed here. It used to be 2000x1300, which is larger
                // than a 1920x1080 screen: chosen on a display that could
                // take it, and off the edge of one that cannot.
            }
            c
        };

        Self {
            config: crate::locked::Locked::new(app_config),
            window: None,

            now: web_time::Instant::now(),
            dt: 0.0,

            home_simulation: simulation.clone(),
            simulation,
            shared: crate::locked::Locked::new({
                let mut s = Shared::new();
                s.native = launched_by_editor;
                // The file this was built from, put in the Script panel so
                // the window says what it is running. Read here rather than
                // by the example, which should not have to know it is being
                // shown.
                if let Some(path) = std::env::var_os("KALAST_SCRIPT") {
                    let path = path.to_string_lossy().into_owned();
                    if let Ok(source) = std::fs::read_to_string(&path) {
                        s.pending_script = Some((path, source));
                    }
                }
                s
            }),

            controller,
            snap: None,
            was_paused: None,
            fps_shown: 0.0,
            fps_window_secs: 0.0,
            fps_window_frames: 0,

            // A minute ago -- or now, in a page whose clock began when it
            // loaded and has no minute before it.
            last_input: web_time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(60))
                .unwrap_or_else(web_time::Instant::now),
            frame_paused: false,
            phase: Phase::Idle,
            turn_now: web_time::Instant::now(),
            turns: 0,
            camera_now: web_time::Instant::now(),
            script: None,

            event_loop: None,
            frame_drawn: false,
            #[cfg(target_arch = "wasm32")]
            page_turn: false,
            update_rx: None,
            last_present: web_time::Instant::now(),
            present_tried: web_time::Instant::now(),
            present_interval: None,
            present_count: (0, 0, 0, 0.0, web_time::Instant::now(), 0.0),
            gave_scene: false,
            stepping: false,
            loaded_example: None,
            #[cfg(target_arch = "wasm32")]
            proxy: None,
            #[cfg(target_arch = "wasm32")]
            canvas: None,
            cursor: None,
            gizmo_press: None,
            bar_grab: None,
            bar_cursor: None,
            left_press: None,
            realised: None,
            editor: None,
            stdio: None,
            want_editor: false,
            event_loop_built: false,
            zoomed: false,
            window_left: None,
            ui_app: false,
        }
    }

    /// Build the platform event loop, once.
    ///
    /// Both `start()` and `step()` need one and neither may create a second:
    /// on every platform here `EventLoop::build` fails if one already exists
    /// in the process.
    fn ensure_event_loop(&mut self) {
        if self.event_loop.is_some() {
            return;
        }
        // Built once per process, and this says whether that has happened --
        // `event_loop` being `None` does not, since `step()` takes it for the
        // duration of a pump. If something unwound through that, the loop is
        // gone for good and rebuilding raises `RecreationAttempt`; report the
        // app as stopped instead of panicking on the way out.
        if self.event_loop_built {
            eprintln!("[APP] the event loop was lost, most likely to a panic; stopping");
            self.shared.borrow_mut().running = false;
            return;
        }
        self.event_loop_built = true;
        self.apply_config_at_start();
        // `init` panics on a second call, and `step()` reaches here from a
        // process that may already have run one app.
        let _ = env_logger::try_init();
        let mut builder = winit::event_loop::EventLoop::with_user_event();
        // No default menu: its Quit caught `Cmd`-`Q` before the window, and
        // `terminate:` from it was lost more often than not in the loop the
        // UI app pumps -- measured with the keys sent to a running script:
        // nothing until `F` had been pressed. The window takes `Cmd`-`Q`
        // itself instead (`window_event`), by the close button's path.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        }
        // `with_active(false)` on the window is only half of not stealing
        // focus on macOS: the *application* activates at launch on its own,
        // and winit asks it to do so ignoring whatever else is in front
        // (`activate_ignoring_other_apps` defaults to true). Turning that off
        // leaves the window ordered in without the app coming forward.
        #[cfg(target_os = "macos")]
        if self.config.borrow().open_in_background {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder.with_activate_ignoring_other_apps(false);
            // Not enough on its own since macOS 14: `activateIgnoringOtherApps:
            // NO` goes through cooperative activation, and a process launched
            // from the *active* application -- the terminal the user is
            // reading -- is let through, so the run took the keyboard anyway.
            // An accessory application is never activated at launch; the cost
            // is no Dock tile and no Cmd-Tab entry while a background run is
            // up, which is what "background" asked for.
            builder.with_activation_policy(ActivationPolicy::Accessory);
        }
        self.event_loop = Some(builder.build().unwrap());
    }

    /// Run the editor shell to completion. **Blocks until the window
    /// closes.**
    ///
    /// The same loop `start()` runs. The difference is where the scene lands:
    /// into `render_texture` at the viewport panel's size, which egui samples
    /// into the centre of a layout, rather than blitted to the swapchain.
    pub fn start_editor(&mut self) {
        self.want_editor = true;
        self.config.borrow_mut().editor = true;
        // Stopped until told otherwise, the way Blender and Unity open. The
        // loop still runs -- the window draws, the camera moves, the panels
        // respond -- but `state.iteration` stays put and the callbacks do
        // not fire, so an empty scene does not sit there counting.
        self.simulation.borrow_mut().state.is_paused = true;
        self.start();
    }

    /// Put a script in the editor's buffer.
    ///
    /// Works before the window exists -- which is when a launcher sets it,
    /// the editor being built only once there is a GPU device -- and after.
    pub fn set_script(&mut self, path: String, source: String) {
        match self.editor.as_mut() {
            Some(editor) => editor.show_script(path, source),
            None => self.shared.borrow_mut().pending_script = Some((path, source)),
        }
    }

    /// Close the window, as its close button does: over an edited script it
    /// asks first. The dialog is the editor's; its answer comes back as a
    /// request, and `serve_editor_requests` turns it into the exit.
    fn request_close(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        match self.editor.as_mut() {
            Some(editor) if editor.any_dirty() => editor.confirm_exit = true,
            _ => self.exit(ev),
        }
    }

    /// Remember the theme and the window mode for the next time the UI app
    /// opens -- after a change made in the app, never one a script made. See
    /// `settings`.
    pub fn remember_settings(&self) {
        let config = self.config.borrow();
        if config.editor && !cfg!(test) {
            settings::save(&settings::Remembered::of(&config));
        }
    }

    /// Put stdout and stderr back and flush what is left in the pipe.
    ///
    /// Called at exit rather than left to `Drop`, which does not run: a
    /// callback's `__globals__` refers to the app, so the app refers to
    /// itself through Python, and a `#[pyclass]` is opaque to Python's cycle
    /// collector. The app is never freed and the last thing a script printed
    /// went with the pipe.
    pub fn flush_output(&mut self) {
        self.stdio = None; // `Drop` restores and flushes
    }

    /// Append a line to the log's script tab: what `app.log` writes.
    ///
    /// A no-op without one, deliberately. The panel is fed by teeing
    /// `sys.stdout`, so a fallback to `println!` here would print every line
    /// twice in a terminal run -- once from the real stream and once from
    /// this. `print` is how a script writes to a terminal; this is how it
    /// writes to the panel.
    pub fn log(&mut self, line: &str) {
        self.shared.borrow_mut().log.push(line);
    }

    /// A line kalast says about itself -- a file opened or saved -- for the
    /// kalast tab. The script tab is the script's: its `print`, its
    /// tracebacks, its `app.log`.
    fn log_kalast(&mut self, line: &str) {
        self.shared.borrow_mut().kalast_log.push(line);
    }

    /// A run is starting: the script tab says so, as it did when the UI app
    /// opened, so one run's output reads apart from the last -- the log is
    /// not cleared between runs. What the last run printed goes in first, or
    /// its tail would land after the line.
    fn mark_script_log(&mut self) {
        let mut shared = self.shared.borrow_mut();
        crate::app::gui::drain_script_output(&mut shared.log);
        shared.log.push("script log started");
    }

    /// Run the loop to completion. **Blocks until the window closes.**
    pub fn start(&mut self) {
        // Hosted: the loop is the editor's and is already running. An example
        // ends its `main` here, so this is the last chance to hand over what
        // it built -- and then it simply returns, the way `start()` does for
        // a script the Python editor runs.
        if hosted::hosted() {
            self.give_scene_to_host();
            return;
        }

        // `start()` owns the loop and draws continuously; the one-frame
        // guard belongs only to the stepped path.
        self.stepping = false;
        self.ensure_event_loop();
        // `run_app` consumes the loop, so this app cannot be started or
        // stepped again afterwards -- which is the truth on the platform
        // as well, not a restriction added here.
        let ev = self.event_loop.take().unwrap();
        ev.run_app(self).unwrap();
        self.shared.borrow_mut().running = false;
    }

    /// `start()` in the browser, which owns the page's loop: hands the app to
    /// it and returns at once, the page running on.
    #[cfg(target_arch = "wasm32")]
    pub fn spawn(mut self) {
        use winit::platform::web::EventLoopExtWebSys;
        self.stepping = false;
        self.ensure_event_loop();
        let ev = self.event_loop.take().unwrap();
        self.proxy = Some(ev.create_proxy());
        ev.spawn_app(self);
    }

    /// The page's canvas, filling what the page gives it, and its GPU asked
    /// for: the browser does not let a page wait, and the answer comes back
    /// through the loop, to `user_event`.
    #[cfg(target_arch = "wasm32")]
    fn open_canvas(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        use winit::platform::web::WindowAttributesExtWebSys;
        let attrs = winit::window::Window::default_attributes()
            .with_title(&self.config.borrow().title)
            .with_append(true);
        let win = Arc::new(ev.create_window(attrs).unwrap());
        self.canvas = Some(win.clone());
        let proxy = self.proxy.clone().expect("spawn() makes the proxy");
        let display = ev.owned_display_handle();
        wasm_bindgen_futures::spawn_local(async move {
            let gpu = crate::app::window::Window::gpu(display, win).await;
            let _ = proxy.send_event(gpu);
        });
    }

    /// The window drawing, once its GPU is there: at once on the desktop, as
    /// an event of the loop in the browser.
    fn window_ready(&mut self, win: Arc<winit::window::Window>, gpu: crate::app::window::Gpu) {
        let sim_cfg = self.sim_config();
        self.window = Some(crate::app::window::Window::with_gpu(
            gpu,
            win.clone(),
            &sim_cfg.borrow(),
            &self.config.borrow(),
            &self.simulation.borrow(),
        ));
        // The thermal model's GPU parts can run where the renderer's results
        // are (`sim.gpu_context()`).
        {
            let w = self.window.as_ref().unwrap();
            self.simulation.borrow_mut().gpu = Some(crate::gpu::Context::from_device(w.device.clone(), w.queue.clone()));
        }
        // The canvas gave its size before its GPU was there, which
        // `window_event` could do nothing with: the surface takes it now.
        #[cfg(target_arch = "wasm32")]
        {
            let size = win.inner_size();
            self.window.as_mut().unwrap().resize(size.width, size.height, &sim_cfg.borrow());
        }
        self.refresh_present_interval();

        if self.want_editor || self.config.borrow().editor {
            let w = self.window.as_ref().unwrap();
            let mut editor = crate::app::gui::Editor::new(&win, &w.device, w.ui_format);
            if let Some((path, source)) = self.shared.borrow_mut().pending_script.take() {
                editor.show_script(path, source);
            }
            self.editor = Some(editor);
            // Only with an editor, so a run that never opens one keeps its
            // descriptors as they were. `editor_start` has usually made it
            // already; a second capture would take the first one's pipe for
            // the terminal.
            if self.stdio.is_none() {
                self.stdio = crate::app::gui::StdioCapture::new();
            }
        }
    }

    /// Draw exactly one frame and return whether the app is still running.
    ///
    /// The caller owns the loop:
    ///
    /// ```no_run
    /// # let mut app = kalast::app::App::new();
    /// while app.step() {
    ///     // between frames: place bodies, read last frame's GPU results
    /// }
    /// ```
    ///
    /// Rendering still happens inside winit's handler, which is what
    /// `pump_app_events` requires -- macOS drives drawing from `drawRect`
    /// and expects it finished before the callback returns. Only the
    /// caller's own work happens outside.
    ///
    /// One call is one *frame*, not one pump: events are pumped until the
    /// redraw handler has run, because the redraw a pump requests is only
    /// delivered by the next one. At startup that also covers creating the
    /// window and configuring the surface, so the first `step()` costs more
    /// than the rest.
    pub fn step(&mut self) -> bool {
        // Hosted: this app is an example the editor loaded, and the window
        // belongs to the host. Hand over the scene the example has built so
        // far, then let the host draw -- from its own copy of the crate, so
        // there is one winit talking to the platform and not two.
        if hosted::hosted() {
            self.give_scene_to_host();
            // `false` once another example has been asked for, so a driven
            // example's own loop ends and hands the flow back.
            return hosted::step().unwrap_or(false);
        }

        // Another run asked for -- Restart, or a file opened -- ends this
        // one, the same way the hosted path's `superseded` does: a driven
        // script's own `while app.step():` exits here as it does when the
        // window closes, and the editor takes the request between frames.
        // Without this the request sat pending for as long as the script's
        // loop ran, which was forever, and Restart did nothing.
        if self.shared.borrow().superseded() {
            return false;
        }
        self.turn()
    }

    /// Pump the platform's events until a frame is drawn -- or, in the UI
    /// app with its scripts' thread, until a turn of the loop has drawn the
    /// panels while a script runs there -- and return whether the window is
    /// still open. `step()` without its check for another run: the UI app
    /// turns its loop while a script there is being asked to end.
    #[cfg(not(target_arch = "wasm32"))]
    fn turn(&mut self) -> bool {
        use winit::platform::pump_events::EventLoopExtPumpEvents;

        if !self.shared.borrow().running {
            return false;
        }
        self.ensure_event_loop();
        let mut ev = match self.event_loop.take() {
            Some(ev) => ev,
            // `start()` consumed it. Stepping afterwards is a caller error,
            // but reporting "not running" beats panicking inside a loop.
            None => {
                self.shared.borrow_mut().running = false;
                return false;
            }
        };

        self.stepping = true;
        self.frame_drawn = false;
        // A frame that never arrives would hang the caller's loop with no
        // way out, so give up rather than spin forever -- a window that
        // cannot configure its surface is a real failure, not a slow frame.
        // Five seconds without a turn of the loop, then: a frame drawn in
        // bands, or waiting for a callback on the scripts' thread, turns it
        // all along, and may take longer than that. Nor a pump that was
        // busy: the first frame of a mesh of 44M facets -- its upload, its
        // rays' structures, the pipelines compiled after a build -- took
        // longer than five seconds inside one pump, and the loop was given
        // up with nothing wrong.
        let mut deadline = web_time::Instant::now() + std::time::Duration::from_secs(5);
        let mut turns = self.turns;
        while self.shared.borrow().running && !self.frame_drawn {
            let pumped = web_time::Instant::now();
            if let winit::platform::pump_events::PumpStatus::Exit(_) =
                ev.pump_app_events(Some(std::time::Duration::ZERO), self)
            {
                self.shared.borrow_mut().running = false;
            }
            if self.turns != turns || pumped.elapsed() > std::time::Duration::from_millis(250) {
                turns = self.turns;
                deadline = web_time::Instant::now() + std::time::Duration::from_secs(5);
            }
            if !self.frame_drawn && web_time::Instant::now() > deadline {
                eprintln!("[APP] step() saw no frame in 5 s; giving up on the loop");
                self.shared.borrow_mut().running = false;
            }
        }

        self.event_loop = Some(ev);
        self.shared.borrow().running
    }

    /// The browser owns the page's loop: an app there is started, with its
    /// callbacks, and never stepped.
    #[cfg(target_arch = "wasm32")]
    fn turn(&mut self) -> bool {
        eprintln!("step() cannot run in the browser: start() runs the loop");
        self.shared.borrow_mut().running = false;
        false
    }

    /// One present per refresh of the display the window is on. Read again
    /// whenever the window moves or resizes, since dragging it to another
    /// screen changes the answer; `None` where the platform does not say,
    /// which presents every frame as before.
    fn refresh_present_interval(&mut self) {
        let mhz = self
            .window
            .as_ref()
            .and_then(|w| w.window.current_monitor()?.refresh_rate_millihertz());
        self.present_interval = mhz
            .filter(|&mhz| mhz > 0)
            .map(|mhz| std::time::Duration::from_secs_f64(1000.0 / mhz as f64));
        if self.sim_config().borrow().debug.window {
            println!(
                "[WINDOW] display refresh {:?} mHz, present interval {:?}",
                mhz, self.present_interval
            );
        }
    }

    /// Ask GitHub on a thread, betas too if `update_betas` says so: the
    /// answer comes off `update_rx` (`serve_update`).
    fn spawn_update_check(&mut self) {
        // The page is the newest there is: the site serves it.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        self.shared.borrow_mut().update = crate::app::update::State::Checking;
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        let current = crate::app::update::current();
        let betas = self.config.borrow().update_betas;
        std::thread::Builder::new()
            .name("kalast-update-check".into())
            .spawn(move || {
                let _ = tx.send(crate::app::update::Msg::Checked(crate::app::update::check(&current, betas)));
            })
            .expect("spawn the update check");
    }

    /// The update threads' answers, and the toolbar's update and restart
    /// buttons and the app tab's version list. Every frame the editor
    /// exists; `try_recv` costs nothing.
    fn serve_update(&mut self) {
        use crate::app::update::{self, Msg, State};
        let mut lines: Vec<String> = Vec::new();
        if let Some(rx) = self.update_rx.as_ref() {
            while let Ok(msg) = rx.try_recv() {
                let mut shared = self.shared.borrow_mut();
                match msg {
                    Msg::Checked(Ok(u)) => {
                        lines.extend(update::message(&u));
                        shared.update = if u.newer() { State::Available(u) } else { State::UpToDate(u) };
                    }
                    // Offline, or GitHub is: not worth a line every start.
                    Msg::Checked(Err(_)) => shared.update = State::Unchecked,
                    Msg::Line(l) => lines.push(l),
                    Msg::Installed(Ok(())) => {
                        lines.push("installed; the toolbar's \"restart\" button runs it".to_string());
                        shared.update = State::Ready;
                    }
                    Msg::Installed(Err(e)) => {
                        lines.push(format!("update failed: {e}"));
                        shared.update = State::Failed(e);
                    }
                }
            }
        }
        let (update_request, relaunch_request, install_request, check_request) = {
            let editor = self.editor.as_mut().unwrap();
            (
                std::mem::take(&mut editor.update_request),
                std::mem::take(&mut editor.relaunch_request),
                std::mem::take(&mut editor.install_request),
                std::mem::take(&mut editor.check_request),
            )
        };
        let idle = !matches!(self.shared.borrow().update, State::Checking | State::Installing);
        if check_request && idle {
            self.spawn_update_check();
        }
        // The toolbar's button: the newest. The app tab's: the version chosen,
        // older ones too.
        let wanted = if update_request {
            match &self.shared.borrow().update {
                State::Available(u) => Some((u.latest.clone(), u.current.clone())),
                _ => None,
            }
        } else if let Some(tag) = install_request {
            match &self.shared.borrow().update {
                State::Available(u) | State::UpToDate(u) => {
                    update::find(&u.releases, &tag).map(|r| (r.clone(), u.current.clone()))
                }
                _ => None,
            }
        } else {
            None
        };
        if let Some((release, current)) = wanted {
            self.shared.borrow_mut().update = State::Installing;
            lines.push(format!("installing {} in place of v{current}", release.tag));
            let (tx, rx) = std::sync::mpsc::channel();
            self.update_rx = Some(rx);
            let kind = update::kind();
            std::thread::Builder::new()
                .name("kalast-update".into())
                .spawn(move || {
                    let progress = tx.clone();
                    let result = update::install_release(&release, &kind, &|line| {
                        let _ = progress.send(Msg::Line(line));
                    });
                    let _ = tx.send(Msg::Installed(result));
                })
                .expect("spawn the update");
        }
        if relaunch_request {
            match update::relaunch() {
                Ok(()) => self.shared.borrow_mut().exit_requested = true,
                Err(e) => lines.push(e),
            }
        }
        // The kalast tab: the check answers whenever the network does, which
        // in the script tab was the middle of whatever the script printed.
        if !lines.is_empty() {
            let mut shared = self.shared.borrow_mut();
            for line in lines {
                shared.kalast_log.push(line);
            }
        }
    }

    /// Show a mesh on its own: the scene emptied and this one loaded,
    /// framed and dressed the way Blender opens a file -- camera and Sun
    /// placed from it, wireframe on. What `kalast some.obj` does, and what
    /// the files tab does for a `.obj`.
    ///
    /// The axes are a new app's, the gizmo: this set Blender's ground grid
    /// when the default was no axes at all, and kept it once the default
    /// had become the gizmo, so a mesh alone was the one scene without it.
    ///
    /// A mesh alone used to be a black window: camera and Sun both at the
    /// origin, inside it.
    pub fn open_mesh(&mut self, path: &std::path::Path) {
        // A mesh opened on its own starts from a new app's renderer, as
        // another script does: the last one's config, camera and callbacks
        // were still in force around it.
        {
            let mut shared = self.shared.borrow_mut();
            shared.before_render = None;
            shared.after_render = None;
            shared.last_script = Some(path.display().to_string());
            shared.drawn_iteration = 0;
        }
        {
            let mut sim = self.simulation.borrow_mut();
            sim.renew();
            // Held: a mesh has nothing to run, and the clock `renew` puts
            // back is a script's, which runs from its first frame -- the
            // counter climbed over a still mesh as if Play had been pressed.
            sim.state.is_paused = true;
            sim.load_mesh(path, crate::Mat4::IDENTITY, false);
            sim.frame_all();
            sim.light_for_viewing();
            // In a page shown inside another, a mesh to look at: the user
            // asked for no wireframe, some ambient light, a better Sun there.
            #[cfg(target_arch = "wasm32")]
            if crate::app::gui::embedded() {
                sim.dress_for_viewing();
            }
        }
    }

    /// Realise any option that changed since the window was built.
    ///
    /// Runs at the top of each frame, so a change made between two `step()`s,
    /// or by the previous frame's callbacks, takes effect on this one. Each
    /// branch is guarded by a comparison: nothing here runs on a frame where
    /// nothing changed, which is every frame in an ordinary run.
    fn apply_live_config(&mut self) {
        // The green button. Native fullscreen is off for this window, so the
        // button zooms instead -- instantly, with no Space -- and a zoom is
        // taken to mean fullscreen was asked for. The zoom is undone before
        // the simple fullscreen replaces it, so the window remembers the size
        // it had and `is_zoomed` stops reporting the same press for ever.
        //
        // Not read while the window is fullscreen, or on its way in or out.
        // `isZoomed` compares the frame with the screen's visible frame, and
        // in simple fullscreen the frame *is* the screen. On the laptop's
        // screen the two still differ -- the notch keeps 32 points, the Dock
        // its strip -- so this never fired there. An external monitor has
        // neither, the two are equal, and it read as a press one frame after
        // `F`: the fullscreen `F` had just given was undone at once. The
        // realised side covers the frame after the way out is asked for,
        // when the config already says "out" but the window is still the
        // size of the screen.
        #[cfg(target_os = "macos")]
        if let Some(win) = self.window.as_ref() {
            let fullscreen = self.config.borrow().fullscreen
                || self.realised.as_ref().is_some_and(|r| r.fullscreen);
            if !fullscreen {
                let zoomed = crate::app::macos::is_zoomed(&win.window);
                if zoomed && !self.zoomed {
                    crate::app::macos::unzoom(&win.window);
                    self.config.borrow_mut().fullscreen = true;
                    self.remember_settings();
                }
                self.zoomed = zoomed;
            }
        }

        // `remember_window` unticked: the options it hands over to start
        // from the window as it stands -- its screen, place, size and whether
        // it is fullscreen -- and taken as realised, since the window is
        // already there.
        let unticked = self.realised.as_ref().is_some_and(|r| r.remember_window) && !self.config.borrow().remember_window;
        if unticked {
            if let Some(place) = self.window_place() {
                let mut a = self.config.borrow_mut();
                a.monitor = place.monitor;
                (a.window_x, a.window_y) = place.position.unwrap_or((-1, -1));
                if let Some((w, h)) = place.size {
                    (a.width, a.height) = (w, h);
                }
                a.start_fullscreen = a.fullscreen;
                if let Some(r) = self.realised.as_mut() {
                    r.monitor = a.monitor.clone();
                    r.window_at = (a.window_x, a.window_y);
                    (r.width, r.height) = (a.width, a.height);
                    r.remember_window = false;
                }
                drop(a);
                self.remember_settings();
            }
        }

        // Cheap enough to copy unconditionally -- plain scalars into a struct
        // this owns, no GPU resource behind them.
        {
            let c = self.sim_config();
            let c = c.borrow();
            self.controller.sensitivity_move = c.controls.sensitivity_move;
            self.controller.sensitivity_look = c.controls.sensitivity_look;
            self.controller.sensitivity_rotate = c.controls.sensitivity_rotate;
            self.controller.sensitivity_zoom = c.controls.sensitivity_zoom;
            self.controller.emulate_middle_button = c.controls.emulate_middle_button;
            self.controller.trackpad_orbit = c.controls.trackpad_orbit;
            // The image's mirrors into the camera's projection, where every
            // matrix it makes picks them up: the render's, a click's ray,
            // the gizmo's.
            self.simulation.borrow_mut().camera.projection.flip = [c.image.flip_x, c.image.flip_y];
        }

        // Cloned so the config is not borrowed while `self.window` is held
        // mutably -- both are fields of `self`.
        let config = self.sim_config();
        let c = config.borrow();
        let app_config = self.config.clone();
        let a = app_config.borrow();

        // The early out for the common case, before anything is cloned.
        if self.window.is_none() {
            return;
        }
        if let Some(was) = self.realised.as_ref() {
            if was.matches(&c, &a) {
                return;
            }
        } else {
            self.realised = Some(Realised::of(&c, &a));
            return;
        }

        let want = Realised::of(&c, &a);
        let was = self.realised.clone().unwrap();
        let win = self.window.as_mut().unwrap();

        if was.title != want.title {
            win.window.set_title(&want.title);
        }

        if was.fullscreen != want.fullscreen {
            set_window_fullscreen(&win.window, want.fullscreen);
        }

        // A screen named while the window is open, or a place on it: it goes
        // there. A screen emptied, it stays where it is.
        let named = was.monitor != want.monitor && !want.monitor.trim().is_empty();
        if named || was.window_at != want.window_at {
            move_to_screen(&win.window, &want.monitor, want.window_at, want.fullscreen);
        }

        // The image. `(0, 0)` follows the window, which is what a terminal
        // run does and what every script did when there was one pair of
        // these. The editor sets the render size itself every frame, the
        // pinned one or its viewport's.
        if was.render != want.render && self.editor.is_none() {
            let (w, h) = if want.render == (0, 0) {
                (win.surface_config.width, win.surface_config.height)
            } else {
                want.render
            };
            win.set_render_size(w, h);
        }

        if (was.width, was.height) != (want.width, want.height) {
            // A request, not a command: a tiling window manager or a
            // fullscreen window may refuse it. The `Resized` event that
            // follows a granted request is what actually reconfigures the
            // surface, so nothing is done here beyond asking.
            #[cfg(not(target_arch = "wasm32"))]
            let (w, h) = (want.width, want.height);
            #[cfg(target_arch = "wasm32")]
            let (w, h) = page_fit(want.width, want.height);
            let _ = win.window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
        }

        if was.vsync != want.vsync {
            win.set_vsync(want.vsync);
        }

        // All three are baked into the pipelines, so one rebuild covers them.
        if (was.msaa, was.render_back_face, was.mirrored) != (want.msaa, want.render_back_face, want.mirrored) {
            win.rebuild_passes(&c);
        }

        // Rebuilds the passes too, so only when the pipelines were not
        // already rebuilt just above.
        if was.shadow_resolution != want.shadow_resolution {
            win.set_shadow_resolution(&c);
        }

        if was.hud_font != want.hud_font {
            win.set_hud_font(&c);
        }

        if (was.export_dir, was.export_sync, was.export_max_queued)
            != (
                want.export_dir.clone(),
                want.export_sync,
                want.export_max_queued,
            )
        {
            win.set_export_config(&c);
        }

        self.realised = Some(want);
    }

    /// Act on whatever the editor's buttons asked for last frame.
    ///
    /// Deliberately after the frame rather than inside the UI closure:
    /// running a script re-enters Python, which can load meshes and rewrite
    /// the scene, and doing that while egui holds its layout -- and while
    /// `Simulation` is borrowed for the panels -- is how a `RefCell` panic
    /// happens.
    fn serve_editor_requests(&mut self) {
        // A script set while the window is up. `resumed` only takes this at
        // creation, so before this `app.set_script()` mid-run went nowhere.
        let pending = self.shared.borrow_mut().pending_script.take();
        if let (Some((path, source)), Some(editor)) = (pending, self.editor.as_mut()) {
            editor.show_script(path, source);
            self.shared.borrow_mut().script_ran = false;
        }

        // Nothing is taken until there is an editor to act on it. These are
        // set before the first frame -- `editor_start` raises them from the
        // command line -- and the editor is built when the window opens, one
        // or more frames later. Taking them first threw them away on whatever
        // frames came in between, silently: a `.rs` named on the command line
        // loaded on one run and not the next, depending on that timing.
        if self.editor.is_none() {
            return;
        }

        self.serve_update();

        let (asked, asked_restart, asked_open, asked_launch, retry_build) = {
            let mut s = self.shared.borrow_mut();
            (
                std::mem::take(&mut s.run_requested),
                std::mem::take(&mut s.restart_requested),
                std::mem::take(&mut s.open_requested),
                std::mem::take(&mut s.launch_requested),
                std::mem::take(&mut s.rebuild_then_load),
            )
        };
        let asked = asked | asked_restart;
        // Render: a clean scene first, taken between frames before the run
        // or the load asked with it -- and a mesh after it.
        let (mesh, reset_first) = self
            .editor
            .as_mut()
            .map(|e| (e.mesh_request.take(), std::mem::take(&mut e.reset_before_render)))
            .unwrap_or_default();
        {
            let mut shared = self.shared.borrow_mut();
            shared.reset_requested |= reset_first;
            if mesh.is_some() {
                shared.mesh_requested = mesh;
            }
        }
        let Some(editor) = self.editor.as_mut() else { return };
        // Rust first, and on its own: building or launching an example has
        // nothing to do with the Python path below, and a `.rs` in the panel
        // never reaches the script runner.
        let mut rust_messages: Vec<String> = Vec::new();
        let mut load: Option<(String, bool)> = None;
        // The renderer's script when it is a Rust example: what Play loads.
        let target = editor.render_source().filter(|(p, _)| p.trim_end().ends_with(".rs"));
        {
            // Reading `Cargo.toml` and stat-ing a file, so not every frame:
            // only when the path, the profile or the text changes -- an
            // unsaved edit makes the library stale, and the panel should say
            // so before Play finds out -- or a compile just finished and may
            // have produced the binary.
            let key = match &target {
                Some((path, source)) => (path.trim_end().to_string(), editor.rust_release, text_hash(source)),
                None => (String::new(), editor.rust_release, 0),
            };
            let busy = editor.building.load(std::sync::atomic::Ordering::SeqCst);
            let finished = editor.was_building && !busy;
            if editor.rust_key != key || finished {
                editor.rust_key = key.clone();
                editor.rust_built = target.as_ref().is_some_and(|(path, source)| crate::app::cargo::is_current(key.1, path, source));
            }
            editor.was_building = busy;
            // A build started because a load failed: take it up again now
            // that there is something new to load.
            if finished && std::mem::take(&mut editor.load_after_build) {
                editor.launch_request = true;
            }
        }
        {
            let (build, launch, release) = (
                std::mem::take(&mut editor.build_request),
                std::mem::take(&mut editor.launch_request) | asked_launch,
                editor.rust_release,
            );
            #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
            let busy = editor.building.clone();
            #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
            let mut started = false;
            // A load -- Play, the render button -- is of the renderer's
            // script. One out of date would run code the panel is not
            // showing, and, worse, an old `hosted` against a new host: built
            // first, and loaded when that lands.
            if launch || retry_build {
                if let Some((path, source)) = &target {
                    let stale = !crate::app::cargo::is_current(release, path, source);
                    if stale || retry_build {
                        // A browser builds nothing: it runs the examples it
                        // was built with, as they were.
                        #[cfg(target_arch = "wasm32")]
                        rust_messages.push(crate::app::cargo::cannot_build(path.trim_end()));
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            busy.store(true, std::sync::atomic::Ordering::SeqCst);
                            crate::app::cargo::build_hosted(std::path::Path::new(path.trim_end()), source, release, busy.clone());
                            editor.load_after_build = true;
                            started = true;
                        }
                    } else {
                        load = Some((path.trim_end().to_string(), release));
                    }
                }
            }
            // Compile is of the file shown, as its button beside it says.
            if build && !started {
                let path = editor.script_path.trim_end().to_string();
                #[cfg(target_arch = "wasm32")]
                rust_messages.push(crate::app::cargo::cannot_build(&path));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    busy.store(true, std::sync::atomic::Ordering::SeqCst);
                    crate::app::cargo::build_hosted(std::path::Path::new(&path), &editor.script, release, busy.clone());
                    editor.load_after_build = false;
                }
            }
        }

        for m in rust_messages.drain(..) {
            self.log_kalast(&m);
        }
        // Recorded, not done: this is inside a frame, and an example's `main`
        // may call `step()`. `editor_tick` picks it up between two.
        if let Some(request) = load {
            self.shared.borrow_mut().load_requested = Some(request);
        }
        let Some(editor) = self.editor.as_mut() else { return };

        let (run, open, save) = (
            asked | std::mem::take(&mut editor.run_request),
            asked_open | std::mem::take(&mut editor.open_request),
            std::mem::take(&mut editor.save_request),
        );
        // From the unsaved-changes dialog: quit now, or once the save below
        // has landed. A save that fails keeps the window, since the edit it
        // was to keep would go with it.
        let quit = std::mem::take(&mut editor.quit_request);
        let exit_after_save = std::mem::take(&mut editor.exit_after_save);
        if !(run || open || save || quit) {
            return;
        }
        let mut path = editor.script_path.clone();
        let source = editor.script.clone();

        // Nothing is borrowed across the work below. Messages are collected
        // and flushed at the end, because `log_kalast` borrows `shared` and so does
        // reading the script runner -- holding one across the other panicked
        // with `RefCell already mutably borrowed`.
        let mut messages: Vec<String> = Vec::new();
        let mut saved = false;

        if open {
            // `app.open_script()`: `set_script`'s file read again, and sent to
            // the renderer as the open button once did. Opening from the
            // scripts tab only opens: rendering is the render button's.
            if let Some(editor) = self.editor.as_mut() {
                let file = std::path::PathBuf::from(path.trim());
                match editor.reload_shown() {
                    Ok(()) => {
                        messages.push(format!("opened {}", path.trim()));
                        editor.send_to_renderer(&file);
                    }
                    Err(e) => messages.push(e),
                }
            }
        }

        // A script with no file yet -- typed into the empty editor -- is
        // asked where to go, as VS Code asks of an untitled one. Neovim's
        // `:w` on it comes here too (`kalast://untitled`, in `nvim::LOAD`),
        // where it said E32, no file name.
        let mut save = save;
        if save && path.trim().is_empty() {
            #[cfg(not(target_arch = "wasm32"))]
            let chosen = rfd::FileDialog::new()
                .set_title("Save the script as")
                .add_filter("Python", &["py"])
                .add_filter("Rust", &["rs"])
                .set_file_name("script.py")
                .save_file();
            #[cfg(target_arch = "wasm32")]
            let chosen: Option<std::path::PathBuf> = None;
            match chosen {
                Some(p) => {
                    path = p.to_string_lossy().into_owned();
                    if let Some(editor) = self.editor.as_mut() {
                        editor.saved_as(&path);
                    }
                }
                None => {
                    messages.push("not saved: no file chosen".to_string());
                    save = false;
                }
            }
        }
        if save {
            match crate::fs::write(&path, &source) {
                Ok(()) => {
                    messages.push(format!("saved {path}"));
                    saved = true;
                    if let Some(editor) = self.editor.as_mut() {
                        editor.script_saved();
                    }
                }
                Err(e) => messages.push(format!("cannot save {path}: {e}")),
            }
        }

        if quit || (exit_after_save && saved) {
            // Not `exit` itself: this is inside a frame with no event loop to
            // hand, and `about_to_wait` takes the flag at the first chance,
            // flushing the export queue on the way out as the button does.
            self.shared.borrow_mut().exit_requested = true;
        }

        if saved {
            if let Some(editor) = self.editor.as_mut() {
                editor.script_dirty = false;
            }
        }

        // The renderer's script, as it stands in the editor, saved or not.
        let rendered = self.editor.as_ref().and_then(|e| e.render_source());
        if let (true, Some((path, source))) = (run, rendered) {
            // Not executed here. This is inside a frame, and a script that
            // drives its own `while app.step():` cannot run inside one -- it
            // would be a loop inside the loop it is trying to drive, which is
            // exactly what froze the window.
            //
            // So the request is left standing for the caller to take between
            // frames, where a script of either shape runs as the program it
            // is. `App::take_script_request` is that handoff.
            let paused = asked_restart
                | self
                    .editor
                    .as_mut()
                    .map(|e| std::mem::take(&mut e.restart_request))
                    .unwrap_or(false);
            self.shared.borrow_mut().script_pending = Some((path, source, paused));
        }

        for m in messages {
            self.log_kalast(&m);
        }
    }

    /// Ask for the scene to be rebuilt from the script and stopped at the
    /// start, as the Restart button does.
    pub fn restart_script(&mut self) {
        self.shared.borrow_mut().restart_requested = true;
    }

    /// The editor's run loop: open it, act on the arguments, and keep it
    /// going until the window closes.
    ///
    /// This is the whole of what `python -m kalast` used to do in Python. It
    /// lives here because the engine is Rust and Python is a binding -- an
    /// editor that could only be opened from Python was a feature the core
    /// did not have. See "Rust core, Python wrapper" in `CLAUDE.md`.
    ///
    /// `run_script` is the one part that cannot be: executing a `.py` file
    /// needs CPython. So Rust owns the loop and calls out for the
    /// interpreter, rather than an interpreter owning a loop Rust cannot
    /// enter. Callers with no Python -- the `kalast` binary -- pass a closure
    /// that says so; `.rs` and `.obj` arguments work either way, since a Rust
    /// example is built and launched through cargo rather than run in-process.
    ///
    /// Arguments are taken as they are typed: `.py` and `.rs` open in the
    /// script panel, `.obj` loads as a mesh, anything else is reported rather
    /// than guessed at -- passing a `.rs` to the OBJ parser used to produce no
    /// vertices and then take the process down inside wgpu.
    pub fn run_editor<F>(&mut self, args: &[String], mut run_script: F)
    where
        F: FnMut(&mut Self, &str, &str),
    {
        if crate::app::update::asked(args) {
            std::process::exit(crate::app::update::run_now(args));
        }
        self.editor_start(args);
        loop {
            match self.editor_tick() {
                EditorTick::Closed => break,
                EditorTick::Frame => {}
                // Between frames, so a script that drives its own loop nests
                // here rather than inside the frame, and runs to completion
                // before this loop resumes.
                EditorTick::Run { path, source } => run_script(self, &path, &source),
                // Borrowing nothing, this loop can run the example in place;
                // with no Python to serve the console with, it has nothing to
                // run between its frames.
                EditorTick::Example { path, release } => self.load_example(&path, release),
                // Nothing here runs Python; the front doors that can,
                // `python -m kalast` and the bundle, serve it themselves.
                EditorTick::Console => {
                    while crate::app::gui::console_take().is_some() {
                        crate::app::gui::console_write(
                            "this loop has no Python to run the line with: open kalast with `python -m kalast` or the bundle\n",
                        );
                    }
                    let _ = crate::app::gui::console_take_completion();
                }
            }
        }
    }

    /// Open what the command line named, and decide what runs at startup.
    ///
    /// The first half of `run_editor`, separate for the same reason
    /// `editor_tick` is: a caller driving the loop itself still needs it.
    pub fn editor_start(&mut self, args: &[String]) {
        self.config.borrow_mut().editor = true;
        self.config.borrow_mut().title = "kalast".to_string();
        self.ui_app = true;
        // What the app was left with last time -- before a script runs, so
        // one that sets either still has the last word. Not in the unit
        // tests, which would otherwise read whoever runs them.
        if !cfg!(test) {
            if let Some(remembered) = settings::load() {
                remembered.apply(&mut self.config.borrow_mut());
                self.window_left = remembered.window;
            }
        }
        // Here, not when the window opens: a script named on the command
        // line runs before the window exists, and what it prints at its top
        // level belongs in the log as much as anything a frame prints later.
        // Measured, its stdout was still the terminal when it ran.
        //
        // Not in the unit tests, which call this too: their process's stdout
        // is also the test harness's, written from its own thread, and a
        // capture made and released beside it broke the harness's pipe --
        // 2 runs in 60 died on EPIPE, none in 100 without it. The capture is
        // tested in a child process of its own, `stdio_tests`.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut uncaptured = false;
        if self.stdio.is_none() && !cfg!(test) {
            self.stdio = crate::app::gui::StdioCapture::new();
            // Said rather than silent: without a capture the kalast tab holds
            // only what kalast pushes into it itself, and a missing line looks
            // like nothing was printed. Not when another app in the process
            // holds the capture, which is working, just not for this one.
            #[cfg(any(unix, windows))]
            {
                uncaptured = self.stdio.is_none() && !crate::app::gui::StdioCapture::active();
            }
        }
        // This version's examples, when an older updater left another's in
        // `examples/` -- the ones the user changed or added kept in
        // `scripts/backup/` (`update::settle_examples`). Before anything reads
        // that folder: a script named on the command line, the scripts tab.
        let examples = match crate::app::update::kind() {
            crate::app::update::Kind::Bundle(dir) => {
                crate::app::update::settle_examples(&dir, crate::app::update::CURRENT)
                    .transpose()
                    .map(|outcome| crate::app::update::settled_message(&outcome, &dir, crate::app::update::CURRENT))
            }
            _ => None,
        };
        // The kalast tab opens on when the UI app started, with the version --
        // read already: a tab's dot is for news, which examples kept aside or
        // not installed are. The script tab stays empty until a run starts it
        // (`mark_script_log`).
        {
            let mut shared = self.shared.borrow_mut();
            shared.kalast_log.push(format!("{} started", crate::app::update::this_build()));
            if uncaptured {
                shared.kalast_log.push("what kalast prints cannot reach this tab: stdout could not be redirected");
            }
            if let Some((line, false)) = &examples {
                shared.kalast_log.push(line.clone());
            }
            shared.kalast_log.mark_read();
            if let Some((line, true)) = examples {
                shared.kalast_log.push(line);
            }
        }
        // A newer release? Asked here, when the UI app opens -- never when a
        // script runs its own window -- and on a thread: the frame reads the
        // answer off `update_rx` when it comes (`serve_editor_requests`).
        if self.config.borrow().check_updates {
            if let crate::app::update::Kind::Bundle(dir) = crate::app::update::kind() {
                crate::app::update::clean_previous(&dir);
            }
            self.spawn_update_check();
        }

        let mut opened_python = false;
        let mut opened_rust: Option<String> = None;
        for arg in args {
            if arg.starts_with('-') {
                continue;
            }
            let path = std::path::Path::new(arg);
            match path.extension().and_then(|e| e.to_str()) {
                Some(ext @ ("py" | "rs")) => match crate::fs::read_to_string(path) {
                    Ok(source) => {
                        self.set_script(arg.clone(), source);
                        opened_python |= ext == "py";
                        if ext == "rs" {
                            opened_rust = Some(arg.clone());
                        }
                    }
                    Err(e) => eprintln!("cannot read {arg}: {e}"),
                },
                Some("obj") => self.open_mesh(path),
                _ => eprintln!("don't know what to do with {arg}: expected .py, .rs or .obj"),
            }
        }

        // Held, always: nothing here owns a simulation worth advancing until a
        // script has built one, and a counter climbing over an empty scene
        // gives you nothing to press and no way back to the start.
        self.simulation.borrow_mut().state.is_paused = true;

        // A script named on the command line is *shown*: built and rendered at
        // iteration 0, then held. Opening a file and getting a black viewport
        // until you find Play is no way to open a file.
        //
        // And run *before* the first frame, not after it. The window is
        // created by the first frame from `app.config` as it stands, so a
        // script that sets its own width, title or `open_in_background` used
        // to get a window at the defaults for one black frame and a resize
        // the moment it ran. Queued as the pending script directly, held at
        // the start as Restart holds it; `editor_tick` takes it before it
        // draws anything, because `step()` reports the run over while one
        // is pending.
        if opened_python {
            let queued = self.shared.borrow().pending_script.clone();
            if let Some((path, source)) = queued {
                self.shared.borrow_mut().script_pending = Some((path, source, true));
            }
        }

        // A Rust example is shown by loading it -- there is nothing else to
        // render for one -- and if its library is out of date, by compiling
        // it first. Both are the load path's business; opening the file only
        // says that running it is what was meant.
        if opened_rust.is_some() {
            self.shared.borrow_mut().launch_requested = true;
        }
    }

    /// What one turn of the editor loop produced.
    ///
    /// Split out from `run_editor` so the loop can be driven from outside it,
    /// which the Python front door has to do: it reaches the app through a
    /// `RefCell`, and a `run_editor` holding that borrow for the whole session
    /// means a script cannot call back into the app at all. That is what broke
    /// `while app.step():` scripts inside the editor -- not the frame, the
    /// borrow. Driving `editor_tick` takes it for one turn and drops it before
    /// the script runs, so the script gets the app to itself. The policy stays
    /// here, in one copy, whoever is turning the handle.
    pub fn editor_tick(&mut self) -> EditorTick {
        // With a scripts' thread: a script named on the command line runs
        // before the window exists, so the window it opens is the one it
        // asked for. Until it steps, or ends, there is no window to keep
        // going -- so no turn of the loop, which would make one.
        if let Some(script) = self.script.as_mut() {
            script.poll();
            if self.window.is_none() && script.running() && !script.step_asked() {
                script.wait(std::time::Duration::from_millis(20));
                return EditorTick::Frame;
            }
        }
        // `step()` also says "over" while another run is pending -- that is
        // how a driven script's loop is asked to end -- and here that is not
        // an end but the request itself, taken below. Closed means closed.
        // While the scripts' thread is busy the request waits for it, and
        // the loop turns meanwhile.
        let busy = self.script.as_ref().is_some_and(|s| !s.idle());
        let alive = if busy { self.turn() } else { self.step() };
        if !alive && !self.shared.borrow().running {
            return EditorTick::Closed;
        }
        // The scripts' thread busy -- a script, a callback, the console --
        // what changes the scene waits for it, a turn at a time: a run, a
        // reset, a mesh, an example. Lines typed at the console go to it, to
        // be served when it is free, or by a running script's next `step()`.
        if let Some(script) = self.script.as_mut().filter(|_| busy) {
            if crate::app::gui::console_pending() {
                script.console();
            }
            return EditorTick::Frame;
        }
        // Reset, once the run it ended has returned: here, between frames,
        // like the requests below.
        if std::mem::take(&mut self.shared.borrow_mut().reset_requested) {
            self.reset_scene();
            self.show_sent_mesh();
            return EditorTick::Frame;
        }
        self.show_sent_mesh();
        // Between frames, which is the only place an example may run: its
        // `main` owns a loop of its own if it wants one, and that nests in
        // the front door rather than re-entering the frame that asked for it.
        let load = self.shared.borrow_mut().load_requested.take();
        if let Some((path, release)) = load {
            self.mark_script_log();
            return EditorTick::Example { path, release };
        }
        let Some((path, source, paused)) = self.take_script_request() else {
            // The console, between frames like a script: one that drives its
            // own loop serves it from its `step()` instead.
            if !crate::app::gui::console_pending() {
                return EditorTick::Frame;
            }
            return match self.script.as_mut() {
                Some(script) => {
                    script.console();
                    EditorTick::Frame
                }
                None => EditorTick::Console,
            };
        };
        self.renew_for(&path);
        self.begin_script(paused);
        self.mark_script_log();
        match self.script.as_mut() {
            // On the thread, while this one goes on drawing.
            Some(script) => {
                script.run(path, source);
                EditorTick::Frame
            }
            None => EditorTick::Run { path, source },
        }
    }

    /// Pinches the page told kalast of itself (`gui::send_pinch`): winit's
    /// web backend makes none, and gets no wheel events for a pinch over a
    /// frame, which Chrome gives the page around it. Each goes through
    /// `window_event` as the desktop's trackpad pinch does, so it takes the
    /// same way: the UI's while the pointer is over a panel, the camera's
    /// while it is over the scene, as far as the fingers opened. Whether the
    /// canvas has the focus does not matter, as it does not on the desktop.
    #[cfg(target_arch = "wasm32")]
    fn page_pinch(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        let Some(id) = self.window.as_ref().map(|w| w.window.id()) else {
            return;
        };
        for delta in crate::app::gui::take_pinches() {
            let event = winit::event::WindowEvent::PinchGesture {
                device_id: winit::event::DeviceId::dummy(),
                delta,
                phase: winit::event::TouchPhase::Moved,
            };
            winit::application::ApplicationHandler::window_event(self, ev, id, event);
        }
    }

    /// `editor_tick`'s turn between frames, in a browser, where nothing
    /// outside the page's loop turns it: called by the loop itself, after a
    /// frame. A Rust example runs here -- one the page was built with -- and
    /// a Python script or a line at the python tab goes to the page's Python
    /// (`PagePython`).
    #[cfg(target_arch = "wasm32")]
    fn page_tick(&mut self) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        // Files the visitor's folder changed under the editor, edited with
        // their own tools: read again where the editor holds them unedited.
        for path in crate::app::gui::take_changed_outside() {
            editor.changed_outside(&path);
        }
        // Meshes the page showing this one sent, as the files tab sends one.
        for path in crate::app::gui::take_sent_meshes() {
            editor.send_to_renderer(std::path::Path::new(&path));
        }
        if std::mem::take(&mut self.shared.borrow_mut().reset_requested) {
            self.reset_scene();
            self.show_sent_mesh();
            return;
        }
        self.show_sent_mesh();
        let load = self.shared.borrow_mut().load_requested.take();
        if let Some((path, release)) = load {
            self.mark_script_log();
            self.load_example(&path, release);
            return;
        }
        // The page's Python: a script, as the desktop's scripts' thread takes
        // one -- not while another runs, which sees the request through
        // `superseded` and ends -- or the python tab. The page's own script
        // installs it a moment after the first frames (`web/python.js`), and
        // a script asked for before then waits for it: the one the page's
        // address names, shown at iteration 0 as one named on the desktop's
        // command line is. Taken earlier, it was said to need the desktop
        // app and dropped.
        let Some(python) = page_python() else {
            return;
        };
        if python.busy() {
            return;
        }
        if let Some((path, source, paused)) = self.take_script_request() {
            self.renew_for(&path);
            self.begin_script(paused);
            self.mark_script_log();
            python.run(&path, &source);
        } else if crate::app::gui::console_pending() {
            python.console();
        }
    }

    /// A frame of the page's own, on its loop's turn, between two of the
    /// browser's: how a page runs as fast as it can, as the desktop does
    /// with `rate_limited` off.
    ///
    /// The browser draws a page once a refresh of its display
    /// (`requestAnimationFrame`, where winit delivers `RedrawRequested`), and
    /// a WebGPU canvas has no immediate mode: drawn only then, the page ran
    /// at the display's rate, 60 iterations a second. The desktop draws a
    /// frame each turn of its loop and presents one a refresh
    /// (`present_interval`), the frames between drawn and stepped and not
    /// shown. So does the page now: its turns draw frames that are not
    /// shown, and the browser's frame shows the last of them with the
    /// panels, beginning none of its own while the run goes (`page_holds`).
    ///
    /// Not while paused, when the browser's frames are all there is; nor
    /// while the page's Python runs a script that has not asked for its next
    /// frame (`PagePython::held`); under the cap only once a frame is due
    /// (`State::frame_due`), a page being unable to sleep the wait out; and
    /// not while the GPU is too far behind (`Window::gpu_backlogged`): three
    /// frames' work queued, the bound the desktop's frames wait on, or up to
    /// eight while that is little of the GPU's time.
    #[cfg(target_arch = "wasm32")]
    fn page_frame(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        let Some(win) = self.window.as_ref() else {
            return;
        };
        if !win.is_surface_configured || win.gpu_backlogged() || page_python().is_some_and(|p| p.held()) {
            return;
        }
        {
            let state = &self.simulation.borrow().state;
            if state.is_paused || !state.frame_due(web_time::Instant::now()) {
                return;
            }
        }
        let id = win.window.id();
        self.page_turn = true;
        winit::application::ApplicationHandler::<crate::app::window::Gpu>::window_event(
            self,
            ev,
            id,
            winit::event::WindowEvent::RedrawRequested,
        );
        self.page_turn = false;
    }

    /// No frame begins on this turn of the page's, the panels drawn alone:
    /// the browser's frame while the run goes, the page's own turns drawing
    /// the frames (`page_frame`); and any while the page's Python runs a
    /// script that has not asked for its next frame -- starting, importing
    /// -- whose frames are the ones it asks for, as the desktop's scripts'
    /// thread's are (`held` in the redraw handler).
    #[cfg(target_arch = "wasm32")]
    fn page_holds(&self) -> bool {
        page_python().is_some_and(|p| p.held()) || (!self.page_turn && !self.simulation.borrow().state.is_paused)
    }

    /// Run the UI app's scripts, their callbacks and its python tab on a
    /// thread of their own, through `main` (`script::link`): the bindings
    /// start the thread with the other end, before the loop's first turn.
    /// A slow script then holds that thread, and the panels go on.
    pub fn set_script_thread(&mut self, main: script::Main) {
        self.script = Some(main);
    }

    /// Let go of the scripts' thread, which then ends: once the window has
    /// closed. A script still running there is told so by its next `step()`.
    pub fn end_script_thread(&mut self) {
        self.script = None;
    }

    /// The python tab served on the scripts' thread, waited for: between the
    /// frames of a Rust example, which holds the flow until its loop ends.
    /// The thread is free then -- the example waited for it -- and the
    /// example is not running while it serves, so the two never touch the
    /// scene at once. False without a thread, the caller's to serve then.
    pub fn console_on_thread(&mut self) -> bool {
        let Some(script) = self.script.as_mut() else {
            return false;
        };
        if crate::app::gui::console_pending() {
            script.console();
            while script.serving() {
                script.wait(std::time::Duration::from_millis(100));
            }
        }
        true
    }

    /// A mesh sent to the renderer, shown: between frames, after the reset
    /// that came with it.
    fn show_sent_mesh(&mut self) {
        let mesh = self.shared.borrow_mut().mesh_requested.take();
        if let Some(path) = mesh {
            self.open_mesh(&path);
            self.log_kalast(&format!("showing {}", path.display()));
        }
    }

    /// The scene as a new app has it and nothing running -- the toolbar's
    /// reset. The script stays in the editor, to be run again from a clean
    /// start: forgetting it as the last one run makes Play renew the config
    /// too, rather than keep what the reset has just put back.
    fn reset_scene(&mut self) {
        {
            let mut shared = self.shared.borrow_mut();
            shared.before_render = None;
            shared.after_render = None;
            shared.last_script = None;
            shared.script_ran = false;
            // The toolbar's `{drawn}`: taken from a frame that advanced, so a
            // held one -- which a reset is -- went on showing the last run's.
            shared.drawn_iteration = 0;
        }
        self.restore_home_simulation();
        self.simulation.borrow_mut().renew();
        // Held, as a new app is -- see `editor_start`. The clock `renew` puts
        // back is a script's, which runs from its first frame, and Reset on
        // an empty scene started counting as if Play had been pressed.
        self.simulation.borrow_mut().state.is_paused = true;
        // A new start, like a new app's first frame, not a pause to log:
        // "paused after iteration 537" would name the run just cleared.
        self.was_paused = None;
        self.log_kalast("scene reset");
    }

    /// A renderer as a new app has it, when `script` is not the one last run
    /// -- see `Simulation::renew`. Running the same one again keeps the
    /// config, which is also what the panel edits by hand.
    fn renew_for(&mut self, script: &str) {
        let mut shared = self.shared.borrow_mut();
        if shared.last_script.as_deref() != Some(script) {
            shared.last_script = Some(script.to_string());
            drop(shared);
            self.simulation.borrow_mut().renew();
        }
    }

    /// Clear the scene and set the clock for a script about to run.
    pub fn begin_script(&mut self, paused: bool) {
        // The last run's callbacks go with its scene: armed by a script that
        // is no longer running, they went on moving the next one's bodies.
        {
            let mut shared = self.shared.borrow_mut();
            shared.before_render = None;
            shared.after_render = None;
        }
        // A script's `app.simulation` is this app's own, so that is the one
        // to show -- not the scene a Rust example left on screen.
        self.restore_home_simulation();
        // `load_mesh` appends, so a run without this stacks the scene: two
        // craters, and Restart looking like it did nothing.
        self.simulation.borrow_mut().reset();
        // Play rebuilds and runs. Restart rebuilds and runs *one* iteration,
        // then stops -- not "does not run at all", which leaves a black
        // viewport. One iteration means the callbacks fire once, so a script
        // that places its bodies per iteration shows them where iteration 0
        // puts them rather than at the origin.
        if paused {
            self.simulation.borrow_mut().state.hold_after_iteration = Some(0);
        }
        self.simulation.borrow_mut().state.is_paused = false;
        self.shared.borrow_mut().script_ran = true;
    }

    /// Take a script the UI has asked to run, if there is one.
    ///
    /// Call it between frames -- `while app.step(): ...` -- and execute what
    /// comes back. Doing it there rather than inside the frame is what lets a
    /// script drive its own loop.
    pub fn take_script_request(&mut self) -> Option<(String, String, bool)> {
        self.shared.borrow_mut().take_script()
    }

    /// Ask the window to close. The next `step()` returns `false`.
    /// Take a guest example's scene as this window's own.
    ///
    /// Called from the guest, through `HostApi::adopt`. The simulation
    /// replaces this one wholesale -- it carries the bodies, the camera and
    /// the config the example just built -- and the callbacks move across
    /// with it. Everything else about this app stays: the window, the editor,
    /// the log.
    pub(crate) fn adopt_scene(
        &mut self,
        simulation: crate::locked::Locked<simulation::Simulation>,
        guest_shared: crate::locked::Locked<Shared>,
    ) {
        self.simulation = simulation;
        // The GPU buffers were built from the bodies that are being replaced.
        self.simulation.borrow_mut().meshes_dirty = true;
        self.shared.borrow_mut().shown = Some(self.simulation.clone());

        // Only the callbacks. The rest of `Shared` is this window's -- its
        // log, its panel state, the request flags the editor sets -- and
        // taking the guest's would replace a live editor with a blank one.
        let mut guest = guest_shared.borrow_mut();
        let (before, after) = (guest.before_render.take(), guest.after_render.take());
        drop(guest);
        let mut shared = self.shared.borrow_mut();
        shared.before_render = before;
        shared.after_render = after;
        shared.script_ran = true;
        drop(shared);

        // Shown, then held, the same as a `.py` named on the command line:
        // one iteration so the callbacks fire and the scene is where
        // iteration 0 puts it, then stop.
        //
        // Here rather than after the call that loaded it, because a driven
        // example -- one with its own `while` -- does not return until its
        // loop ends. Anything set afterwards would be set when the run was
        // already over, which is why it played straight through.
        let mut sim = self.simulation.borrow_mut();
        sim.state.hold_after_iteration = Some(sim.state.iteration);
        sim.state.is_paused = false;
    }

    /// Compile-free half of running a Rust example: load it and let it build
    /// the scene in this window.
    ///
    /// The Python front door runs a `.py` in the process you are looking at;
    /// this is the same for a `.rs`, and the reason the editor no longer
    /// closes and reopens to show one.
    ///
    /// For the editor's own loop, which owns the app. A front door that
    /// shares it runs `run_example` instead.
    fn load_example(&mut self, example: &str, release: bool) {
        self.prepare_example(example);
        // SAFETY: `self` is not touched again until the example's `main`
        // returns; the guest reaches it through `host` alone.
        let mut host = unsafe { hosted::host::Host::owned(self) };
        let api = hosted::host::api(&mut host);
        let loaded = crate::app::cargo::load_example(std::path::Path::new(example), release, &api);
        self.finish_example(loaded);
    }

    /// Run the Rust example `example` in `app`'s window: its `main`, whose
    /// frames `app` draws, with `between` run after each of them.
    ///
    /// `app` is borrowed for each call the example makes and never across
    /// one, so `between` may take it. The front doors with an interpreter
    /// serve the log's python tab there: a driven example holds the flow
    /// until its loop ends, and the editor's own turn, where the console is
    /// served otherwise, does not come round while it runs.
    pub fn run_example(app: &Rc<RefCell<App>>, example: &str, release: bool, between: &mut dyn FnMut()) {
        app.borrow_mut().prepare_example(example);
        let mut host = hosted::host::Host::shared(app, between);
        let api = hosted::host::api(&mut host);
        let loaded = crate::app::cargo::load_example(std::path::Path::new(example), release, &api);
        app.borrow_mut().finish_example(loaded);
    }

    /// What the last example left, cleared before `example` is loaded.
    fn prepare_example(&mut self, example: &str) {
        // Order matters, and the wrong order is a crash rather than a bug.
        // The callbacks currently armed are function pointers into the
        // library about to be unloaded, so they go first; the scene goes with
        // them, because a second load would otherwise stack meshes.
        {
            let mut shared = self.shared.borrow_mut();
            shared.before_render = None;
            shared.after_render = None;
        }
        // Before the library goes: the last example's simulation is dropped
        // with the host's handle on it, while its code is still loaded.
        self.restore_home_simulation();
        self.simulation.borrow_mut().reset();
        self.renew_for(example);
        self.loaded_example = None;
    }

    /// Show this app's own simulation again, if an example's is on screen
    /// (`home_simulation`).
    fn restore_home_simulation(&mut self) {
        if !crate::locked::Locked::ptr_eq(&self.simulation, &self.home_simulation) {
            self.simulation = self.home_simulation.clone();
            // The GPU buffers were built from the example's bodies.
            self.simulation.borrow_mut().meshes_dirty = true;
        }
        self.shared.borrow_mut().shown = None;
    }

    /// Keep the library the example ran from: the callbacks it installed
    /// point into it.
    fn finish_example(&mut self, loaded: Result<crate::app::cargo::Library, String>) {
        match loaded {
            Ok(library) => self.loaded_example = Some(library),
            Err(e) => {
                // `eprintln!` only: the editor tees stdout and stderr into
                // its own log panel, so logging it again printed it twice.
                eprintln!("{e}");
                // A stale or mismatched library is not something to ask
                // someone to fix by hand -- the editor knows how to build
                // it. Once, so a library that is wrong for another reason
                // does not compile in a loop. A browser builds nothing.
                if cfg!(not(target_arch = "wasm32")) {
                    self.shared.borrow_mut().rebuild_then_load = true;
                }
            }
        }
    }

    /// Pick the facet under the pointer and toggle its selection.
    ///
    /// The ray is built from the same view-projection the frame was drawn
    /// with, so what is picked is what is under the cursor rather than what
    /// would be under it next frame.
    /// Where the pointer is inside the *image*, in its own pixels.
    ///
    /// `None` when there is no cursor, no window, or the pointer is off the
    /// image. In the editor the scene is fitted into the viewport panel and
    /// letterboxed, so the panel rectangle is not the image rectangle -- which
    /// is the whole reason this is not just the window position.
    ///
    /// Shared by facet picking and the navigation gizmo, so the two cannot
    /// disagree about where a click landed.
    fn cursor_in_image(&self) -> Option<(f32, f32)> {
        let (cx, cy) = self.cursor?;
        let win = self.window.as_ref()?;
        let (rw, rh) = win.render_size;
        if rw == 0 || rh == 0 {
            return None;
        }

        let (u, v) = match self.editor.as_ref() {
            Some(editor) if editor.viewport_rect.width() > 0.0 => {
                let ppp = editor.scale();
                let (px, py) = (cx as f32 / ppp, cy as f32 / ppp);
                let into = editor.viewport_rect;
                let aspect = rw as f32 / rh as f32;
                let mut size = into.size();
                if size.x / size.y > aspect {
                    size.x = size.y * aspect;
                } else {
                    size.y = size.x / aspect;
                }
                let min = into.center() - size * 0.5;
                ((px - min.x) / size.x, (py - min.y) / size.y)
            }
            _ => {
                let size = win.window.inner_size();
                (
                    cx as f32 / size.width.max(1) as f32,
                    cy as f32 / size.height.max(1) as f32,
                )
            }
        };
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        Some((u * rw as f32, v * rh as f32))
    }

    /// Which gizmo ball is under the pointer, if the widget is being drawn.
    fn gizmo_ball_at_cursor(&self) -> Option<crate::app::gizmo::Ball> {
        let p = self.cursor_in_image()?;
        self.window.as_ref()?.gizmo.as_ref()?.ball_at(p)
    }

    /// The colour bar's edge under the pointer, while the bar is drawn.
    fn bar_edge_at_cursor(&self) -> Option<crate::app::window::BarEdge> {
        let rect = self.window.as_ref()?.colorbar_px?;
        crate::app::window::colorbar_edge_at(rect, self.cursor_in_image()?)
    }

    /// The colour bar resized by the edge being dragged, to the pointer; and
    /// the pointer's shape over an edge -- the resize arrows, as over a
    /// panel's edge.
    fn follow_bar_drag(&mut self) {
        if let (Some(edge), Some(p)) = (self.bar_grab, self.cursor_in_image()) {
            let image = self.window.as_ref().map(|w| (w.render_size.0 as f32, w.render_size.1 as f32));
            if let Some(image) = image {
                let config = self.sim_config();
                let mut c = config.borrow_mut();
                let (length, thickness, x, y) = crate::app::window::colorbar_resized(&c.colorbar, image, edge, p);
                (c.colorbar.length, c.colorbar.thickness, c.colorbar.x, c.colorbar.y) = (length, thickness, x, y);
            }
        }
        let sideways = self.bar_grab.or_else(|| self.bar_edge_at_cursor()).map(|e| e.sideways());
        match self.editor.as_mut() {
            Some(editor) => {
                editor.scene_cursor = sideways.map(|s| {
                    if s { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical }
                });
            }
            None if sideways != self.bar_cursor => {
                if let Some(win) = self.window.as_ref() {
                    win.window.set_cursor(match sideways {
                        Some(true) => winit::window::CursorIcon::EwResize,
                        Some(false) => winit::window::CursorIcon::NsResize,
                        None => winit::window::CursorIcon::Default,
                    });
                }
                self.bar_cursor = sideways;
            }
            None => {}
        }
    }

    /// Whether the pointer is anywhere on the widget.
    fn cursor_on_gizmo(&self) -> bool {
        let Some(p) = self.cursor_in_image() else {
            return false;
        };
        self.window
            .as_ref()
            .and_then(|w| w.gizmo.as_ref())
            .is_some_and(|g| g.contains(p))
    }

    /// Snap to the axis-aligned view a gizmo ball stands for, orthographically.
    ///
    /// Blender's rule and Blender's reason: a plane read in perspective is not
    /// measurable. Where this parts company with Blender is on the way out --
    /// the orthographic is **borrowed for the duration of the plane view**, and
    /// turning away from that view puts the projection back to whatever it was
    /// (see the `snap` field and its restore beside the camera update).
    ///
    /// So a glance down an axis costs nothing: it does not leave the camera in
    /// a mode the user then has to notice and undo, and it does not need a
    /// second click on the same ball to get out of.
    fn view_along_ball(&mut self, ball: crate::app::gizmo::Ball) {
        let sphere = {
            let sim = self.simulation.borrow();
            sim.scene_sphere()
        };

        let mut sim = self.simulation.borrow_mut();
        // Remembered once per excursion: clicking from one plane view straight
        // to another must not overwrite the memory with the orthographic it
        // just set, or there is nothing left to go back to.
        if self.snap.is_none() {
            self.snap = Some((ball.axis, ball.positive, sim.camera.projection.mode));
        } else if let Some(sn) = self.snap.as_mut() {
            sn.0 = ball.axis;
            sn.1 = ball.positive;
        }

        match sphere {
            Some((centre, radius)) => sim.camera.view_along_sphere(ball.axis, ball.positive, centre, radius, true),
            // An empty scene has nothing to frame, and the click did nothing
            // at all: the view turns where it stands instead.
            None => sim.camera.view_along_anchor(ball.axis, ball.positive, true),
        }
    }

    fn select_at_cursor(&mut self) {
        let Some(win) = self.window.as_ref() else { return };
        let (rw, rh) = win.render_size;
        if rw == 0 || rh == 0 {
            return;
        }
        let Some((ix, iy)) = self.cursor_in_image() else {
            return;
        };
        let (u, v) = (ix / rw as f32, iy / rh as f32);

        let (origin, dir) = {
            let sim = self.simulation.borrow();
            let aspect = rw as Float / rh as Float;
            // wgpu clip space: x and y in -1..1 with y up. The depth
            // convention is `Eye::ray_through_ndc`'s business, not this
            // function's -- it is reversed-Z, and it was not always.
            let (x, y) = ((2.0 * u as Float) - 1.0, 1.0 - (2.0 * v as Float));
            let Some(ray) = sim.camera.ray_through_ndc(x, y, aspect) else {
                return;
            };
            ray
        };

        // One texel from the id pass, rather than a ray against every facet.
        // `None` when the pass cannot answer for this scene and the ray has
        // to; `Some(None)` when it answers *nothing*, which is an answer and
        // not a reason to sweep the mesh on the CPU to be told the same thing.
        //
        // Not in a browser, where the texel's readback would have to wait on
        // the GPU, which a page cannot: the ray answers there, exactly.
        let gpu: Option<Option<(u32, Vec<u32>)>> =
            if cfg!(not(target_arch = "wasm32")) && self.simulation.borrow().pickable_on_gpu() {
                let px = ((u * rw as f32) as u32).min(rw - 1);
                let py = ((v * rh as f32) as u32).min(rh - 1);
                self.window.as_mut().map(|win| {
                    let (id, offsets) = win.facet_id_at(px, py);
                    id.map(|id| (id, offsets))
                })
            } else {
                None
            };

        let by_ray = || self.simulation.borrow().pick_facet(origin, dir);

        let picked = match gpu {
            Some(None) => {
                println!("nothing under the pointer");
                return;
            }
            Some(Some((id, offsets))) => self
                .simulation
                .borrow()
                .resolve_facet_id(id, &offsets, origin, dir)
                // A miss is the fill-rule edge case, not a wrong facet; the
                // ray settles those. See `resolve_facet_id`.
                .or_else(|| self.simulation.borrow().pick_facet(origin, dir)),
            None => by_ray(),
        };
        let Some((body, facet, world, local)) = picked else {
            println!("nothing under the pointer");
            return;
        };

        let color = {
            let c = self.sim_config();
            let c = c.borrow().selection.color;
            crate::Vec3::new(c.r as Float, c.g as Float, c.b as Float)
        };
        let now_selected = self
            .simulation
            .borrow_mut()
            .toggle_facet(body, facet, color);

        let (lat, lon) = crate::app::simulation::lat_lon(local);
        let (list, geometry, value, own) = {
            let sim = self.simulation.borrow();

            // Sorted as numbers, not as text: string order put facet 1322
            // ahead of 553.
            let mut pairs: Vec<(usize, usize)> = sim
                .selected_facets
                .iter()
                .map(|s| (s.body, s.facet))
                .collect();
            pairs.sort_unstable();
            let many = sim.bodies.len() > 1;
            let list: Vec<String> = pairs
                .iter()
                .map(|(b, f)| {
                    if many {
                        format!("{b}:{f}")
                    } else {
                        f.to_string()
                    }
                })
                .collect();

            // Everything below is in the body's own frame, which is where the
            // mesh data lives and what a script indexes.
            let geometry = sim.bodies.get(body).and_then(|b| b.mesh.as_ref()).map(|m| {
                let m = m.borrow();
                let f = m.facets[facet];
                let v = m.get_facet_positions(facet);
                (f.normal, f.pos, f.area, v)
            });
            // Its value and the colour the colormap gives it, as the Selection
            // panel shows them, and its own colour under the selection's.
            let value = sim
                .bodies
                .get(body)
                .and_then(|b| b.mesh.as_ref())
                .and_then(|m| m.borrow().values.get(facet).copied())
                .map(|v| {
                    let v = v as f32;
                    let c = v.is_finite().then(|| {
                        let config = sim.config.borrow();
                        crate::app::config::colormap_color(&config.data.colormap, sim.color_range(), v)
                    });
                    (v, c)
                });
            let own = sim.facet_color(body, facet);
            (list, geometry, value, own)
        };

        println!(
            "{} body {body} facet {facet}",
            if now_selected { "selected" } else { "deselected" }
        );
        println!(
            "  hit    {:.6} {:.6} {:.6}   lat {lat:.4} lon {lon:.4}",
            local.x, local.y, local.z
        );
        // Only when the two differ. With the body at the origin unrotated
        // they are the same numbers, and printing them twice says nothing.
        if (world - local).length() > 1e-9 {
            println!(
                "  world  {:.6} {:.6} {:.6}",
                world.x, world.y, world.z
            );
        }
        if let Some((normal, center, area, v)) = geometry {
            println!(
                "  normal {:.6} {:.6} {:.6}",
                normal.x, normal.y, normal.z
            );
            println!(
                "  center {:.6} {:.6} {:.6}   area {area:.6}",
                center.x, center.y, center.z
            );
            for (i, p) in v.iter().enumerate() {
                println!("  v{i}     {:.6} {:.6} {:.6}", p.x, p.y, p.z);
            }
        }
        match value {
            Some((v, Some(c))) => println!("  value  {v:.6}   colormap {}", crate::app::config::rgb(c)),
            Some((v, None)) => println!("  value  {v}"),
            None => {}
        }
        if let Some(c) = own {
            println!("  colour {}", crate::app::config::rgb(c));
        }
        println!(
            "  selected ({}): {}",
            list.len(),
            if list.is_empty() {
                "none".to_string()
            } else {
                list.join(" ")
            }
        );
    }

    pub fn close(&mut self) {
        self.shared.borrow_mut().exit_requested = true;
    }

    /// Whether the window is still open.
    /// Give the host this app's simulation and callbacks, once.
    ///
    /// Everything an example builds lives in those two: bodies, camera,
    /// config, and the `before_render`/`after_render` it installed. The App
    /// around them is scaffolding -- a window it never opened, an event loop
    /// it will never pump.
    fn give_scene_to_host(&mut self) {
        if self.gave_scene {
            return;
        }
        self.gave_scene = hosted::adopt(&self.simulation, &self.shared);
    }

    pub fn is_running(&self) -> bool {
        // Hosted: the window is the host's, and so is the answer. Without
        // this a driven example's `while app.is_running()` would spin on its
        // own flag long after the editor's window had closed.
        if let Some(running) = hosted::is_running() {
            return running;
        }
        let shared = self.shared.borrow();
        shared.running && !shared.superseded()
    }

    /// The simulation's config, as a handle.
    ///
    /// Cloned out under a short borrow, so the caller can hold it across a
    /// `borrow_mut` of the simulation itself -- they are different cells.
    /// Must not be called while the simulation is already mutably borrowed.
    pub fn sim_config(&self) -> crate::locked::Locked<crate::app::config::Config> {
        self.simulation.borrow().config.clone()
    }

    /// Kept for callers that set up a controller before any frame runs.
    /// `apply_live_config` does the same copy at the top of every frame, so
    /// these no longer need to be set before `start()`.
    pub fn apply_config_at_start(&mut self) {
        let c = self.sim_config();
        let c = c.borrow();
        self.controller.sensitivity_move = c.controls.sensitivity_move;
        self.controller.sensitivity_look = c.controls.sensitivity_look;
        self.controller.sensitivity_rotate = c.controls.sensitivity_rotate;
        self.controller.sensitivity_zoom = c.controls.sensitivity_zoom;
        self.controller.emulate_middle_button = c.controls.emulate_middle_button;
        self.controller.trackpad_orbit = c.controls.trackpad_orbit;
    }

    /// Runs before each frame is drawn. Named for when it runs, to pair with
    /// `set_after_render` -- `set_tick` said neither which of the two it was
    /// nor when it happened.
    pub fn set_before_render<F>(&mut self, f: F)
    where
        F: Fn(&mut simulation::Simulation, Float) + Send + 'static,
    {
        self.shared.borrow_mut().before_render = Some(Tick::Rust(Box::new(f)));
    }

    pub fn with_before_render<F>(mut self, f: F) -> Self
    where
        F: Fn(&mut simulation::Simulation, Float) + Send + 'static,
    {
        self.set_before_render(f);
        self
    }

    pub fn set_after_render<F>(&mut self, f: F)
    where
        F: Fn(&mut simulation::Simulation, Float) + Send + 'static,
    {
        self.shared.borrow_mut().after_render = Some(Tick::Rust(Box::new(f)));
    }

    /// Runs `before_render` (or `after_render`) for the frame being drawn:
    /// true once it has returned. A Python one goes to the scripts' thread
    /// when the UI app has one, and the frame waits for it a turn at a time;
    /// otherwise, and a Rust one always, it is called here and now.
    fn call_back(&mut self, before: bool) -> bool {
        #[cfg(feature = "python")]
        if let Some(script) = self.script.as_mut() {
            let python = {
                let shared = self.shared.borrow();
                let tick = if before { &shared.before_render } else { &shared.after_render };
                matches!(tick, Some(Tick::Python { .. }))
            };
            if python || script.calling() {
                return script.call(before, self.dt);
            }
        }
        Self::run_callback(&self.shared, before, &self.simulation, self.dt);
        true
    }

    /// Invokes one of the two frame callbacks. Both take the same arguments
    /// and differ only in when the app calls them.
    ///
    /// The tick is taken out of `shared` for the duration of the call and put
    /// back after. A callback is allowed to assign `app.before_render` from
    /// inside itself, and holding the borrow across the call would panic the
    /// moment one did; putting it back only when the slot is still empty
    /// means a callback that replaces itself keeps the replacement.
    pub(crate) fn run_callback(
        shared: &crate::locked::Locked<Shared>,
        before: bool,
        sim: &crate::locked::Locked<simulation::Simulation>,
        dt: Float,
    ) {
        let taken = {
            let mut s = shared.borrow_mut();
            if before {
                s.before_render.take()
            } else {
                s.after_render.take()
            }
        };

        match &taken {
            Some(Tick::Rust(f)) => {
                f(&mut sim.borrow_mut(), dt);
            }
            #[cfg(target_arch = "wasm32")]
            Some(Tick::Page(f)) => {
                // As a Python callback that raised: disconnected, not left to
                // raise every frame. The page has shown its traceback.
                if !f(dt) {
                    let mut s = shared.borrow_mut();
                    if before {
                        s.before_render = None;
                    } else {
                        s.after_render = None;
                    }
                    s.log.push(if before {
                        "before_render raised; it has been disconnected -- fix it and press Restart"
                    } else {
                        "after_render raised; it has been disconnected -- fix it and press Restart"
                    });
                    return;
                }
            }
            #[cfg(feature = "python")]
            Some(Tick::Python {
                callback,
                simulation,
            }) => {
                let failed = Python::attach(|py: Python<'_>| {
                    match callback.call1(py, (simulation.clone(), dt)) {
                        Ok(_) => false,
                        Err(e) => {
                            // Printed, not unwrapped. A mistake in a callback
                            // used to abort the process: `.unwrap()` on the
                            // `PyErr` panicked, and the panic unwound through
                            // `step()`, which had taken the event loop and so
                            // never gave it back.
                            e.print(py);
                            true
                        }
                    }
                });
                if failed {
                    // Dropped rather than left to raise every frame. A
                    // callback that fails once fails every time, and a
                    // traceback per frame buries the first one.
                    let mut s = shared.borrow_mut();
                    if before {
                        s.before_render = None;
                    } else {
                        s.after_render = None;
                    }
                    s.log.push(if before {
                        "before_render raised; it has been disconnected -- fix it and press Restart"
                    } else {
                        "after_render raised; it has been disconnected -- fix it and press Restart"
                    });
                    return;
                }
            }
            None => {}
        }

        let mut s = shared.borrow_mut();
        let slot = if before {
            &mut s.before_render
        } else {
            &mut s.after_render
        };
        if slot.is_none() {
            *slot = taken;
        }
    }

    pub fn exit(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        // Where the window was left, for the next time the UI app opens. See
        // `settings`.
        if self.ui_app && self.config.borrow().remember_window && !cfg!(test) {
            if let Some(place) = self.window_place() {
                settings::save_place(place);
            }
        }

        let win = self.window.as_mut().unwrap();

        if self.simulation.borrow().camera.control == frame::Control::WASD {
            win.reset_cursor();
        }

        // win.get_window().screenshot()

        // Block until every queued/in-flight frame export has actually been
        // written to disk, otherwise anything still in the pipeline when
        // this process exits is silently lost -- there is no resuming a
        // killed background thread.
        let device = win.device.clone();
        win.frame_exporter.finish(&device);

        self.shared.borrow_mut().running = false;
        ev.exit()
    }

    /// Where the window is: its screen, its place on it, its size. Filling
    /// the screen -- fullscreen or maximised -- its frame is the screen's,
    /// and its own place is the one it had there before, if known.
    /// Minimised, nowhere worth remembering.
    fn window_place(&self) -> Option<settings::Place> {
        let win = &self.window.as_ref()?.window;
        if win.is_minimized() == Some(true) {
            return None;
        }
        let m = win.current_monitor()?;
        let name = screen_name(&m);
        let origin = (m.position().x, m.position().y);
        let fullscreen = self.config.borrow().fullscreen;
        let maximized = !fullscreen && win.is_maximized();
        let (position, size) = if fullscreen || maximized {
            match self.window_left.as_ref().filter(|p| p.monitor == name) {
                Some(p) => (p.position, p.size),
                None => (None, None),
            }
        } else {
            let at = win.outer_position().ok().map(|p| (p.x - origin.0, p.y - origin.1));
            let s = win.inner_size();
            (at, Some((s.width, s.height)))
        };
        Some(settings::Place { monitor: name, origin, position, size, maximized })
    }

    pub fn toggle_export_frame(&mut self) {
        self.window.as_mut().unwrap().toggle_export_frame();
    }
}

impl winit::application::ApplicationHandler<crate::app::window::Gpu> for crate::app::App {
    #[cfg_attr(target_arch = "wasm32", allow(unreachable_code))]
    fn resumed(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        // Poll, not Wait. With Wait the loop sleeps until an event arrives,
        // and the only thing that woke it was the redraw it had queued
        // itself -- see `about_to_wait`.
        ev.set_control_flow(winit::event_loop::ControlFlow::Poll);
        // Inside another page (`?embed=`), the wheel, a swipe and a drag
        // reach the camera whether the canvas has the focus or not. winit
        // sends them, as device events, only while it has it by default, and
        // a click anywhere on the page around takes it: the scene stopped
        // answering until clicked again. The desktop's window, or a page of
        // its own, is not left so easily.
        #[cfg(target_arch = "wasm32")]
        if crate::app::gui::embedded() {
            ev.listen_device_events(winit::event_loop::DeviceEvents::Always);
        }
        // The browser's page has no screens to place a window on: its canvas.
        #[cfg(target_arch = "wasm32")]
        return self.open_canvas(ev);

        // A zero width or height means "pick one": the size the UI app was
        // left at, else a share of the screen rather than a constant. Passing
        // 0 through to winit got its own fallback, which is a fixed 800x600
        // that knows nothing about the screen it lands on -- fine on the
        // display it was chosen for, wrong on anything else. Each axis is
        // resolved on its own, so setting only `width` still gets a sensible
        // height. See `place`.
        let (want_w, want_h) = {
            let c = self.config.borrow();
            (c.width, c.height)
        };
        // The editor wraps the scene in panels, so it wants more of the
        // screen than a bare render window does. Neither takes all of it:
        // the remainder is what the title bar and taskbar live in, and what
        // lets the window be moved without being dragged off-screen.
        let fraction = if self.want_editor || self.config.borrow().editor {
            0.85
        } else {
            0.7
        };
        // The screen the config names, else the one the UI app was left on,
        // else the main one.
        let monitors: Vec<winit::monitor::MonitorHandle> = ev.available_monitors().collect();
        let screens = screens_of(&monitors);
        let primary = ev.primary_monitor().and_then(|p| monitors.iter().position(|m| *m == p));
        let spec = self.config.borrow().monitor.clone();
        if !spec.trim().is_empty() && place::named(&screens, &spec).is_none() {
            eprintln!("no screen `{spec}` for the window among {}", screen_names(&screens));
        }
        let (at, remember) = {
            let c = self.config.borrow();
            ((c.window_x, c.window_y), c.remember_window)
        };
        let left = self.window_left.as_ref().filter(|_| remember);
        let opening = place::opening(&screens, primary, &spec, at, (want_w, want_h), left, fraction);
        let (size, position): (winit::dpi::Size, Option<winit::dpi::Position>) = match opening {
            Some(o) => {
                let m = &monitors[o.screen];
                (screen_size(m, o.size), Some(screen_position(m, o.position)))
            }
            // No monitor to ask -- headless, or a compositor that will not
            // say. The old fixed default is as good a guess as any.
            None => (
                winit::dpi::PhysicalSize::new(if want_w == 0 { 800 } else { want_w }, if want_h == 0 { 600 } else { want_h })
                    .into(),
                None,
            ),
        };
        // `with_active(false)` orders the window in *behind* the active
        // application rather than making it key, so a run does not take the
        // keyboard from whatever the user is doing. On macOS that is only
        // half of it -- see `ensure_event_loop`, which stops the application
        // itself activating.
        let background = self.config.borrow().open_in_background;
        // `with_active(false)` still orders the window *in front* -- winit
        // calls `orderFront` rather than `makeKeyAndOrderFront` -- so it
        // covered whatever the user was reading and took the next click.
        // Below every normal window it covers nothing; it is still there to
        // look at, behind.
        let level = if background {
            winit::window::WindowLevel::AlwaysOnBottom
        } else {
            winit::window::WindowLevel::Normal
        };
        let mut attrs = winit::window::Window::default_attributes()
            .with_inner_size(size)
            .with_active(!background)
            .with_window_level(level)
            .with_title(&self.config.borrow().title)
            .with_window_icon(window_icon());
        // The taskbar's, which Windows takes from the window rather than the
        // executable -- a script run by `python` would show Python's.
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_taskbar_icon(window_icon());
        }

        // On *one* monitor, not the desktop's middle. Left to the window
        // manager, a window on a multi-monitor desktop is centred on the
        // whole virtual area -- on two 1920-wide screens that puts a
        // 1648-wide window at x = 1096, straddling the join, so it reads as
        // being bigger than a screen when it is only in the wrong place.
        //
        // `monitor.position()` is the monitor's own origin in desktop
        // coordinates, so this works whichever monitor is primary and
        // whatever their arrangement.
        if let Some(p) = position {
            attrs = attrs.with_position(p);
        }
        if opening.is_some_and(|o| o.maximized) {
            attrs = attrs.with_maximized(true);
        }

        let win = Arc::new(ev.create_window(attrs).unwrap());
        // The frame's corner, as `outer_position` reads it and the app
        // remembers it: a new window on macOS takes the position for its
        // content's corner, a title bar lower -- and it crept up by one each
        // time the app opened. Not for a maximised one, which this would
        // un-maximise.
        if let Some(p) = position.filter(|_| !opening.is_some_and(|o| o.maximized)) {
            win.set_outer_position(p);
        }
        // After creation, not through `with_fullscreen`: that attribute can
        // only ask for the native kind, and simple fullscreen is a call on a
        // window that exists.
        // Before anything else can press it.
        #[cfg(target_os = "macos")]
        crate::app::macos::disable_native_fullscreen(&win);
        #[cfg(target_os = "macos")]
        crate::app::macos::watch_quit_keys();
        #[cfg(target_os = "macos")]
        crate::app::macos::hold_off_app_nap();

        // A window asked not to disturb does not take the screen either,
        // whatever the app remembers.
        if self.config.borrow().open_in_background {
            self.config.borrow_mut().fullscreen = false;
        }
        if self.config.borrow().fullscreen {
            set_window_fullscreen(&win, true);
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let gpu = pollster::block_on(crate::app::window::Window::gpu(ev.owned_display_handle(), win.clone()));
            self.window_ready(win, gpu);
        }
    }

    /// The browser's GPU, which `open_canvas` asked for.
    fn user_event(&mut self, _ev: &winit::event_loop::ActiveEventLoop, _gpu: crate::app::window::Gpu) {
        #[cfg(target_arch = "wasm32")]
        if let Some(win) = self.canvas.take() {
            self.window_ready(win, _gpu);
        }
    }

    /// Keep a redraw pending, every time the event queue empties.
    ///
    /// The redraw chain used to be self-perpetuating: the only
    /// `request_redraw` was *inside* the `RedrawRequested` handler, so each
    /// frame asked for the next. macOS stops delivering redraws to an
    /// occluded window, and a single dropped event therefore broke the chain
    /// for good -- the simulation sat idle indefinitely, and clicking the
    /// window to give it focus was what restarted it, since that made AppKit
    /// issue a redraw of its own.
    ///
    /// Requesting from here instead makes the loop independent of whether the
    /// window is visible. Together with the `Occluded` fix in `window.rs`,
    /// which lets a frame run without a drawable, a covered window now runs at
    /// full speed rather than stopping.
    fn about_to_wait(&mut self, ev: &winit::event_loop::ActiveEventLoop) {
        // `close()` runs outside any handler and so has no `ActiveEventLoop`
        // to exit with. Here is the first place that does.
        if self.shared.borrow().exit_requested && self.window.is_some() {
            self.shared.borrow_mut().exit_requested = false;
            // A page is closed with its tab: ending its loop would only
            // leave it standing still.
            if cfg!(target_arch = "wasm32") {
                self.log_kalast("the page stays open: closing its tab closes kalast");
            } else {
                self.exit(ev);
                return;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.page_pinch(ev);
            self.page_tick();
            self.page_frame(ev);
        }
        if let Some(win) = self.window.as_ref() {
            win.get_window().request_redraw();
        }
    }

    fn window_event(
        &mut self,
        ev: &winit::event_loop::ActiveEventLoop,
        _id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        // The browser's canvas has events before its GPU is there
        // (`open_canvas`): nothing to do with them yet, and the window takes
        // the canvas's size when it is made.
        if self.window.is_none() {
            return;
        }
        // Cloned once, up front: the simulation's config is a different cell
        // from the simulation, so this can be held across a `borrow_mut` of
        // the scene -- but obtaining it cannot, since it reads the field.
        let sim_cfg = self.sim_config();

        // The user working the window, for paused redraws. Its input only: a
        // resize makes a new target for the image, which is drawn anyway
        // (`Window::drawn_generation`).
        if matches!(
            event,
            winit::event::WindowEvent::CursorMoved { .. }
                | winit::event::WindowEvent::MouseInput { .. }
                | winit::event::WindowEvent::MouseWheel { .. }
                | winit::event::WindowEvent::KeyboardInput { .. }
                | winit::event::WindowEvent::Touch(_)
                | winit::event::WindowEvent::PinchGesture { .. }
                | winit::event::WindowEvent::PanGesture { .. }
                | winit::event::WindowEvent::RotationGesture { .. }
        ) {
            self.last_input = web_time::Instant::now();
        }

        // `Cmd`-`Q` on macOS, seen by the AppKit monitor -- see `macos`.
        #[cfg(target_os = "macos")]
        if crate::app::macos::take_quit_keys() {
            self.request_close(ev);
            return;
        }
        // `Ctrl`-`Q` elsewhere (and `Cmd`-`Q` should the monitor miss it)
        // quits, by the close button's path, so an edited script asks
        // first; before the UI, which keeps every key while a text field has
        // the focus.
        // The character, as the monitor matches it: the key under `Q`
        // depends on the keyboard's layout.
        if let winit::event::WindowEvent::KeyboardInput {
            event:
                winit::event::KeyEvent {
                    logical_key: winit::keyboard::Key::Character(c),
                    state: winit::event::ElementState::Pressed,
                    repeat: false,
                    ..
                },
            ..
        } = &event
            && c.eq_ignore_ascii_case("q")
        {
            let command = if cfg!(target_os = "macos") {
                self.controller.super_pressed
            } else {
                self.controller.ctrl_pressed
            };
            // Not a page's to quit: its tab is the browser's.
            if command && cfg!(not(target_arch = "wasm32")) {
                self.request_close(ev);
                return;
            }
        }

        // The UI gets first refusal. Without this a drag on a slider would
        // also orbit the camera behind the panel.
        if let (Some(editor), Some(win)) = (self.editor.as_mut(), self.window.as_ref()) {
            let window = win.window.clone();
            let consumed = editor.on_window_event(&window, &event);

            // Pointer events belong to whatever the pointer is over, and
            // `consumed` alone does not decide it in either direction.
            //
            // egui claims every pointer event over one of its widgets, and
            // the viewport *is* one -- an `Image` -- so the camera saw no
            // drag on the scene at all. But egui does *not* claim a scroll
            // over a panel's background, so that fell through to the camera
            // and scrolling the script panel zoomed the render.
            //
            // So: the scene gets pointer events only while the pointer is on
            // it, and the UI gets them the rest of the time.
            //
            // A pinch is a pointer event too. egui claims it wherever the
            // pointer is over any of its areas, the viewport included, so
            // left off this list it was consumed here every time and never
            // reached the camera -- a pinch in the editor did nothing at all.
            let pointer = matches!(
                event,
                winit::event::WindowEvent::MouseInput { .. }
                    | winit::event::WindowEvent::MouseWheel { .. }
                    | winit::event::WindowEvent::PinchGesture { .. }
                    | winit::event::WindowEvent::CursorMoved { .. }
                    | winit::event::WindowEvent::CursorLeft { .. }
            );
            if pointer {
                // A drag that began on the scene keeps it, even once the
                // pointer wanders over a panel -- releasing the button
                // outside the viewport must still end the drag, or the camera
                // would be left spinning.
                // Any button held, not `is_dragging()`, which only knows
                // about the middle button and its alt-left stand-in: a plain
                // left drag has to survive straying over a panel too.
                let held = self.controller.left_pressed || self.controller.middle_pressed;
                if !editor.pointer_on_scene() && !held {
                    return;
                }
            } else if consumed
                && !matches!(event, winit::event::WindowEvent::RedrawRequested)
            {
                return;
            }
        }

        match event {
            winit::event::WindowEvent::CloseRequested => self.request_close(ev),
            winit::event::WindowEvent::Moved(_) => self.refresh_present_interval(),
            winit::event::WindowEvent::Resized(size) => {
                self.refresh_present_interval();
                let win = self.window.as_mut().unwrap();
                win.resize(size.width, size.height, &sim_cfg.borrow());
            }

            // Was not handled at all, and the surface was left describing the
            // old backing scale. Entering fullscreen with the green button is
            // one of the ways macOS sends this -- a `Resized` may or may not
            // follow, so waiting for one leaves the swapchain at a size the
            // drawable no longer has.
            //
            // Reconfiguring from the window's own size, rather than scaling
            // the old one, since that is what the drawable will be.
            winit::event::WindowEvent::ScaleFactorChanged { .. } => {
                let win = self.window.as_mut().unwrap();
                let size = win.window.inner_size();
                win.resize(size.width, size.height, &sim_cfg.borrow());
            }
            winit::event::WindowEvent::RedrawRequested => {
                // One `step()` is one frame, and this is what makes that
                // true. The handler re-requests a redraw on entry, so a
                // single `pump_app_events` dispatches every redraw it can
                // feed itself: a tight Rust loop got about five frames per
                // call, five `update()`s, and the work done before the call
                // applied to only the first of them -- exactly the mismatch
                // between a moved Sun and the shadow map that the
                // before/after-`step()` idiom exists to avoid. Python's
                // slower loop happened to get one, so it never showed there.
                //
                // The redraw stays requested, so the next `step()` has one
                // waiting and loses nothing.
                if self.stepping && self.frame_drawn {
                    return;
                }
                {
                    let win = self.window.as_mut().unwrap();
                    win.window.request_redraw();

                    if !win.is_surface_configured {
                        if self.sim_config().borrow().debug.window {
                            println!("[WINDOW] surface is not configured yet")
                        }
                        return;
                    }
                }

                // Before anything reads the config this frame, so a value
                // changed between two `step()`s takes effect on this frame
                // rather than the next.
                if let Some(stdio) = self.stdio.as_mut() {
                    stdio.drain(&mut self.shared.borrow_mut().kalast_log);
                }
                #[cfg(target_arch = "wasm32")]
                crate::app::gui::drain_page_output(&mut self.shared.borrow_mut().kalast_log);
                // Without a capture too: the script's own writer does not
                // need one, which is how Windows gets its script tab.
                crate::app::gui::drain_script_output(&mut self.shared.borrow_mut().log);
                crate::app::gui::drain_console_output(&mut self.shared.borrow_mut().console_log);

                self.apply_live_config();

                // The turn's clock, for the rate's window. A frame's own,
                // `dt`, is read where the frame begins: a frame may take
                // several turns.
                let now = web_time::Instant::now();
                let turn_dt = (now - self.turn_now).as_secs_f64() as Float;
                self.turn_now = now;
                self.turns = self.turns.wrapping_add(1);

                // Frames counted as they draw the scene (below): a paused
                // scene left undrawn is no frame.
                self.fps_window_secs += turn_dt;
                if self.fps_window_secs >= HUD_RATE_WINDOW {
                    self.fps_shown = self.fps_window_frames as Float / self.fps_window_secs;
                    self.fps_window_secs = 0.0;
                    self.fps_window_frames = 0;
                }

                // What the scripts' thread has said: a callback returned, a
                // step asked for, a script ended.
                if let Some(script) = self.script.as_mut() {
                    script.poll();
                }

                // Pause has to gate the callbacks, not just the iteration
                // counter. Every Python-driven run puts its physics in
                // `before_render`/`after_render`, so gating only
                // `Simulation::update` -- which does nothing but increment
                // `state.iteration` -- left P with no effect on any of them.
                // The frame itself still runs and still presents, so the
                // window keeps drawing the paused scene and stays responsive
                // to input; only the simulation stops advancing.
                //
                // Under `rate_limited` the frame itself waits for its turn
                // first, so the loop -- and the counter with it, one step
                // being one frame -- runs at `rate_limit` frames a second.
                // Holding the counter while the frame ran free gave an
                // `it/s` beside an `fps`; now there is one rate.
                // A frame drawn in bands carries on (`Window::render_continue`),
                // and one whose callback runs on the scripts' thread waits for
                // it (`Phase`): nothing of a new frame -- no clock, no
                // callback -- until it is done, the panels drawn every turn
                // meanwhile. Nor, while a script runs on that thread, before
                // it steps: its frames are the ones it asks for, one a
                // `step()`, and between two the scene is what it is building.
                let banded = self.window.as_ref().is_some_and(|w| w.frame_in_progress());
                let held = self.script.as_ref().is_some_and(|s| s.running() && !s.step_asked());
                #[cfg(target_arch = "wasm32")]
                let held = held || self.page_holds();
                if self.phase == Phase::Idle && !banded && !held {
                    self.dt = (now - self.now).as_secs_f64() as _;
                    self.now = now;
                    let wait = self
                        .simulation
                        .borrow_mut()
                        .state
                        .frame_wait(web_time::Instant::now());
                    if let Some(wait) = wait {
                        crate::app::simulation::State::wait_out(wait);
                    }
                    let paused = !self
                        .simulation
                        .borrow_mut()
                        .state
                        .begin_frame(web_time::Instant::now());
                    let line = pause_line(
                        self.was_paused,
                        paused,
                        self.shared.borrow().drawn_iteration,
                        &self.simulation.borrow().state,
                    );
                    if let Some(line) = line {
                        self.shared.borrow_mut().kalast_log.push(line);
                    }
                    self.was_paused = Some(paused);
                    self.frame_paused = paused;
                    self.phase = Phase::Before;
                }
                // A frame begun now or on an earlier turn: one goes on this
                // turn, where a page's turn may begin none (`page_holds`).
                #[cfg(target_arch = "wasm32")]
                let frame_ran = self.phase != Phase::Idle;
                let paused = self.frame_paused;

                // Held across the borrow below: the editor draws after it,
                // because the UI needs `&mut Simulation::state` for its
                // play/pause buttons and cannot take it while the frame does.
                let mut editor_surface: Option<wgpu::SurfaceTexture> = None;

                if self.phase == Phase::Before && (paused || self.call_back(true)) {
                    self.phase = Phase::Draw;
                }
                // The scene's turn: its frame drawn now, carried on in bands,
                // or left as it is, paused and untouched. Otherwise the turn
                // waits for the scripts' thread, and draws only the panels.
                let drawing = self.phase == Phase::Draw;
                let continuing = drawing && banded;
                let fresh = drawing && !banded;
                // The scene's frame drawn this turn, one still being drawn,
                // and one left as it is.
                let mut frame_done = false;
                let in_progress;
                let idle;

                {
                    // Before the mutable borrow of the window: this reads
                    // the window and the editor's viewport rectangle to map a
                    // cursor onto the image.
                    let pointer = self.cursor_in_image();

                    let mut sim = self.simulation.borrow_mut();
                    let win = self.window.as_mut().unwrap();

                    // A key held, or the camera animated: it moves with no
                    // event between frames. Moved on the scene's turns, by the
                    // time since it last was.
                    let mut moved = false;
                    if drawing {
                        // Before the camera spends it: the empty scene's
                        // welcome goes when the user reaches for the camera,
                        // whether or not it can move. See
                        // `Controller::asks_to_move`.
                        if self.controller.asks_to_move(sim.camera.control) {
                            if let Some(editor) = self.editor.as_mut() {
                                editor.camera_asked = true;
                            }
                        }
                        let camera_dt = (now - self.camera_now).as_secs_f64() as Float;
                        self.camera_now = now;
                        let camera_before = camera_key(&sim.camera);
                        sim.camera.update_with_controller(&mut self.controller, camera_dt);
                        moved = camera_moved(&camera_before, &camera_key(&sim.camera));

                        // Out of the plane view the gizmo put us in? Then the
                        // orthographic it turned on has served its purpose.
                        // Keyed on the same `plane_view` the Z reference line
                        // uses, so the two flip together and leaving reads as
                        // one action.
                        if let Some((axis, positive, restore)) = self.snap {
                            if sim.camera.plane_view() != Some((axis, positive)) {
                                sim.camera.projection.mode = restore;
                                // And release the extent the wheel may have
                                // pinned while we were in there, so the next
                                // fit is free to size itself to the scene again.
                                sim.camera.projection.side = None;
                                self.snap = None;
                            }
                        }
                    }

                    win.pointer = pointer;
                    let interacting = moved || self.last_input.elapsed() < INPUT_HOLD;
                    // Paused, untouched, and drawn exactly already: the scene
                    // is left as it is, and only the panels are drawn -- at
                    // the display's pace whatever the scene costs. Not while
                    // something is asked of the frame, nor while a reference
                    // image sums, and drawn again now and then for what
                    // changes without input.
                    let asked = sim.export_once
                        || sim.facet_shadow_request.is_some()
                        || sim.facet_id_request
                        || sim.hemicube_request.is_some()
                        || sim.facet_pick_request.is_some();
                    let summing = sim_cfg.borrow().shadows.method == crate::app::config::ShadowMethod::Reference
                        && !sim.reference.done;
                    idle = fresh
                        && paused
                        && self.editor.is_some()
                        && !interacting
                        && !asked
                        && !summing
                        && win.drawn_generation == win.render_generation
                        && win.last_drawn.elapsed() < IDLE_REDRAW;
                    if fresh && !idle {
                        win.update(&mut sim, &sim_cfg.borrow());
                        // The per-facet shadows this frame is asked for, which
                        // the window works out once it is drawn.
                        let one_off = sim.facet_shadow_request.take();
                        let every = sim_cfg.borrow().shadows.access_shadow_map;
                        win.facet_wanted = (0..sim.bodies.len()).filter(|&b| every || one_off == Some(b)).collect();
                        // And the GPU buffers that take a body's lit fractions every frame.
                        win.facet_targets = sim.facet_lit_targets.clone();
                    }

                    // Which iteration this frame is *for*. Running, that is
                    // the counter as it stands -- it moves on only after the
                    // frame. Paused, it has already moved past what is on
                    // screen, so the last advancing frame's number is the
                    // honest one.
                    let drawn = if paused {
                        self.shared.borrow().drawn_iteration
                    } else {
                        sim.state.iteration
                    };

                    // The HUDs are shared handles, so this reads whatever
                    // `before_render` just wrote into them. Only the text is
                    // expanded; position, size and colour are used as they
                    // stand.
                    let huds: Vec<crate::app::config::Hud> = sim
                        .huds
                        .iter()
                        .filter(|_| fresh && !idle)
                        .map(|h| {
                            let h = h.borrow();
                            crate::app::config::Hud {
                                // A pinned HUD is the editor's, not the
                                // script's; `text` goes on being written and
                                // goes on being ignored.
                                text: expand_hud(
                                    h.pin.as_deref().unwrap_or(&h.text),
                                    &sim.state,
                                    self.fps_shown,
                                    &sim.diagnostics,
                                    drawn,
                                ),
                                ..h.clone()
                            }
                        })
                        .collect();

                    // Acquired here, not at the top of the frame.
                    //
                    // A drawable is a scarce resource -- the surface is
                    // configured for two frames of latency -- and holding one
                    // across `before_render` meant holding it across
                    // arbitrary user Python: SPICE lookups, a TPM step,
                    // whatever the script does. In a native-fullscreen window
                    // that starved the pool until `nextDrawable` hit its
                    // one-second timeout, measured at 1001 ms and 3725 ms of
                    // `acquire drawable` while the same window merely
                    // maximised was fine.
                    //
                    // Occlusion is still deliberately not an early return: an
                    // occluded window yields no drawable, and skipping the
                    // frame on that basis halted the simulation outright
                    // rather than just not drawing it. The frame runs either
                    // way; only the present is skipped.
                    //
                    // And once per refresh interval of the display the window
                    // is on (`present_interval`), not every frame: the
                    // acquisition blocks until the window server hands a
                    // drawable back, which it does at the display's pace --
                    // presenting every frame paced the loop at two
                    // iterations per refresh, 120 it/s exactly on a 60 Hz
                    // monitor. The frames in between run as an occluded
                    // window's do, rendered and stepped and not shown. This
                    // was tried on 22 September and looked like the panel
                    // dozing between sparse presents; it was the GPU backlog
                    // `Window::render` now bounds
                    // (`notes/2026-09-23_presenter_thread/`).
                    let present_due = match self.present_interval {
                        Some(interval) => self.present_tried.elapsed() >= interval,
                        None => true,
                    };
                    // In a page, the browser's frames present, once a
                    // refresh, and the page's own between them do not
                    // (`page_frame`).
                    #[cfg(target_arch = "wasm32")]
                    let present_due = present_due && !self.page_turn;
                    let acquire_started = web_time::Instant::now();
                    let surface_texture = if present_due {
                        self.present_tried = acquire_started;
                        win.get_surface_texture(&sim_cfg.borrow())
                    } else {
                        None
                    };
                    let acquire_ms = acquire_started.elapsed().as_secs_f64() * 1000.0;
                    self.present_count.5 = self.present_count.5.max(acquire_ms);
                    if surface_texture.is_some() {
                        let gap = self.last_present.elapsed().as_secs_f64() * 1000.0;
                        self.present_count.3 = self.present_count.3.max(gap);
                        self.last_present = web_time::Instant::now();
                        self.present_count.0 += 1;
                    } else if present_due {
                        self.present_count.2 += 1;
                    }
                    self.present_count.1 += 1;
                    if sim_cfg.borrow().debug.window && self.present_count.4.elapsed().as_secs_f64() >= 1.0 {
                        println!(
                            "[WINDOW] {} presents/s, {} frames/s, {} refused, longest gap {:.1} ms, longest acquire {:.1} ms",
                            self.present_count.0, self.present_count.1, self.present_count.2, self.present_count.3, self.present_count.5
                        );
                        self.present_count = (0, 0, 0, 0.0, web_time::Instant::now(), 0.0);
                    }
                    if continuing {
                        // Only the UI app draws in bands, and its scene is
                        // offscreen.
                        frame_done = win.render_continue(&sim_cfg.borrow());
                        editor_surface = surface_texture;
                    } else if idle || !fresh {
                        // Nothing drawn: the panels have the frame -- the
                        // scene left as it is, or its frame waiting for the
                        // scripts' thread. Until the next present is due, no
                        // loop round it either (and the wait for the thread,
                        // below).
                        editor_surface = surface_texture;
                        if idle && !present_due {
                            if let Some(interval) = self.present_interval {
                                let wait = interval.saturating_sub(self.present_tried.elapsed());
                                std::thread::sleep(wait.min(std::time::Duration::from_millis(8)));
                            }
                        }
                    } else if self.editor.is_some() {
                        // The scene goes offscreen and the swapchain is left
                        // to the UI. `render(None, ..)` is exactly that, and
                        // it is the same path an occluded window already
                        // takes -- a full frame minus the blit and present.
                        frame_done = win.render(None, &sim_cfg.borrow(), &huds, true);
                        editor_surface = surface_texture;
                    } else {
                        frame_done = win.render(surface_texture, &sim_cfg.borrow(), &huds, false);
                    }
                    in_progress = win.frame_in_progress();
                    if frame_done {
                        self.fps_window_frames += 1;

                        // A reference image's progress, its error now and
                        // then, its mean once done
                        // (`Window::reference_after_frame`).
                        win.reference_after_frame(&sim_cfg.borrow(), &mut sim);
                        // A stretch's limits, read back a frame or so late.
                        win.stretch_after_frame(&mut sim);
                        win.photometry_after_frame(&mut sim);
                        win.telescope_after_frame(&mut sim);
                    }

                    // Asked of a frame once it is drawn; left undrawn, the
                    // scene's answers are the last frame's still.
                    if frame_done {
                        // The per-facet shadows the frame was asked for, worked
                        // out by the window once it was drawn, from its maps
                        // or the rays (`Window::facet_wanted`). The others'
                        // cleared: stale results would silently describe an
                        // older frame's geometry.
                        let answers = win.take_facet_results();
                        if answers.is_empty() {
                            sim.facet_shadow_result.clear();
                        } else {
                            let n = sim.bodies.len();
                            sim.facet_shadow_result.resize(n, vec![]);
                            sim.facet_shadow_result.iter_mut().for_each(Vec::clear);
                            for (body, answer) in answers {
                                if body < n {
                                    sim.facet_shadow_result[body] = answer;
                                }
                            }
                        }

                        // Same reasoning as the shadow query: the ID pass draws
                        // the scene the callbacks just positioned, so it belongs
                        // after the render, and its result is dropped when not
                        // requested rather than left to describe an older frame.
                        if let Some((body, facets, res, batch)) = sim.hemicube_request.take() {
                            let mesh = sim
                                .bodies
                                .get(body)
                                .and_then(|b| b.mesh.as_ref())
                                .map(|m| m.borrow().clone());
                            // Same scene fit the shadow pass uses: the frustum has
                            // to cover the companion, not just the body it sits on.
                            let scene = sim.scene_bounds();
                            sim.hemicube_result = mesh.map(|m| {
                                let (rows, offsets, n_total) =
                                    win.hemicube_rows(body, &m, scene, &facets, res, batch);
                                (rows, facets.len(), n_total as usize, offsets)
                            });
                        } else {
                            sim.hemicube_result = None;
                        }

                        if sim.facet_id_request {
                            sim.facet_id_request = false;
                            sim.facet_id_result = Some(win.facet_id_map());
                        } else {
                            sim.facet_id_result = None;
                        }

                        // The thermal image asked for, from the same render as the facet ids.
                        sim.thermal_image_result = sim.thermal_image_request.take().and_then(|request| {
                            let (pixels, w, h) = win.thermal_image(&request.source)?;
                            let flux = crate::app::simulation::image_flux(&pixels, w, h, &sim.camera.projection, request.distance);
                            Some((pixels, w, h, flux))
                        });

                        if let Some((x, y)) = sim.facet_pick_request.take() {
                            let (id, offsets) = win.facet_id_at(x, y);
                            sim.facet_pick_result =
                                Some(crate::app::simulation::FacetPick {
                                    pixel: (x, y),
                                    id,
                                    offsets,
                                    size: win.render_size,
                                });
                        } else {
                            sim.facet_pick_result = None;
                        }

                    }

                    // Taken by the frame that began drawing (`Window::update`);
                    // one asked while a frame waits is the next frame's.
                    if fresh && !idle {
                        sim.export_once = false;
                    }
                }

                // Drawn, or left as it was: on to the frame's `after_render`.
                if drawing && !in_progress && (frame_done || idle) {
                    self.phase = Phase::After;
                }
                // Outside the borrow above: the callback takes the
                // Simulation itself, so it cannot run while it is held.
                let mut finished = false;
                if self.phase == Phase::After && (paused || self.call_back(false)) {
                    finished = true;
                }

                if let (Some(editor), Some(texture)) = (self.editor.as_mut(), editor_surface) {
                    let win = self.window.as_mut().unwrap();
                    let view = texture
                        .texture
                        .create_view(&wgpu::TextureViewDescriptor { format: Some(win.ui_format), ..Default::default() });
                    let scene_size = win.render_size;
                    let window = win.window.clone();
                    // Read before the borrows below: the call already holds
                    // the config borrowed mutably for the length of the
                    // statement, and a shared borrow taken inside it would
                    // still be alive when that one is taken.
                    let gpu_timing = sim_cfg.borrow().debug.gpu_timing;
                    let wanted = {
                        let mut sim = self.simulation.borrow_mut();
                        // The image, or while a frame is drawn in bands the
                        // one before it.
                        let (scene, scene_generation) = win.display();
                        editor.draw(
                            &window,
                            &win.device,
                            &win.queue,
                            &view,
                            (win.surface_config.width, win.surface_config.height),
                            scene,
                            scene_size,
                            scene_generation,
                            &mut sim_cfg.borrow_mut(),
                            &mut self.config.borrow_mut(),
                            &mut sim,
                            &mut self.shared.borrow_mut(),
                            self.fps_shown as f32,
                            win.timer
                                .as_ref()
                                .filter(|_| gpu_timing)
                                .and_then(|t| t.scope(gpu_timing::Scope::Gui)),
                        )
                    };
                    // A pinned image (`image.width`, `image.height`) at its own
                    // size, fitted into the viewport; otherwise the viewport's
                    // size is the image's.
                    let pinned = {
                        let c = sim_cfg.borrow();
                        ((c.image.width, c.image.height) != (0, 0)).then_some((c.image.width, c.image.height))
                    };
                    let size = pinned.unwrap_or(wanted);
                    // Applied for the *next* frame: this one is already drawn
                    // at the old size, and reallocating the targets underneath
                    // it would throw the image away mid-frame.
                    win.set_render_size(size.0, size.1);
                    // `fovy` spans the window and the viewport shows its share
                    // of it, so a panel covers the scene rather than zooming
                    // it (`Projection::viewport_scale`). A pinned image is the
                    // whole of `fovy`.
                    self.simulation.borrow_mut().camera.projection.viewport_scale = match pinned {
                        Some(_) => 1.0,
                        None => wanted.1 as crate::Float / win.surface_config.height.max(1) as crate::Float,
                    };
                    win.queue.present(texture);
                }

                self.serve_editor_requests();

                // What the frame just drawn was drawn for, before the
                // counter moves past it.
                //
                // Only when the frame advanced. A paused frame redraws the
                // same scene, and by then `state.iteration` has already moved
                // one past what is on screen -- taking it there would report
                // the number the pause stopped *at* rather than the one being
                // shown, which is exactly the off-by-one this is here to fix.
                if finished && !paused {
                    self.shared.borrow_mut().drawn_iteration =
                        self.simulation.borrow().state.iteration;
                }

                // Advance only now that both callbacks have run, so they
                // agree on which frame they are in -- a loop deriving an
                // epoch from `state.iteration` would otherwise see two
                // different times within one frame.
                //
                // Gated on the pause state this frame *started* with, not the
                // one now. The UI is drawn near the end of the frame, so
                // pressing Step unpauses after the callbacks have already
                // been skipped and nothing new has been rendered -- and
                // `update()` re-reading the flag would then count an
                // iteration that never ran. The pause mark fired immediately
                // afterwards, so Step advanced the counter, drew nothing, and
                // looked stuck.
                //
                // Skipping it here leaves the change to the next frame, which
                // does run the callbacks and render, which is what Step
                // means.
                if finished && !paused {
                    self.simulation.borrow_mut().update();
                }
                if finished {
                    self.phase = Phase::Idle;
                    // The script whose `step()` asked for this frame has it.
                    if let Some(script) = self.script.as_mut() {
                        let running = {
                            let shared = self.shared.borrow();
                            shared.running && !shared.superseded()
                        };
                        script.answer_step(running);
                    }
                }
                // Step or `K`, granted now that this frame has decided: the
                // next one runs the iteration, and a driven script's loop
                // gets its turn between the two (`State::grant_step`).
                if self.phase == Phase::Idle {
                    self.simulation.borrow_mut().state.grant_step();
                }

                // Waiting for the scripts' thread -- a callback to return, a
                // script to step -- the turn has drawn the panels if their
                // present was due, and there is nothing else to do until it
                // says something: it is waited for, rather than the loop
                // turned round to nothing, until the next present.
                let waiting = matches!(self.phase, Phase::Before | Phase::After)
                    || self.script.as_ref().is_some_and(|s| s.running() && !s.step_asked());
                if let Some(script) = self.script.as_mut().filter(|_| waiting) {
                    let until_present = match self.present_interval {
                        Some(interval) => interval.saturating_sub(self.present_tried.elapsed()),
                        None => std::time::Duration::from_millis(8),
                    };
                    let wait = until_present.min(std::time::Duration::from_millis(8));
                    if !wait.is_zero() {
                        script.wait(wait);
                    }
                }

                // Reached only by a frame that actually rendered: the
                // early return above, for a surface that is not configured
                // yet, deliberately leaves this unset so `step()` keeps
                // pumping rather than reporting a frame that did nothing.
                // Nor while a frame is drawn in bands, or waits for the
                // scripts' thread: it ends on a later turn.
                self.frame_drawn = self.phase == Phase::Idle;
                #[cfg(target_arch = "wasm32")]
                {
                    // The turn's work, counted until the GPU has done it
                    // (`page_frame` waits on it).
                    if let Some(win) = self.window.as_ref() {
                        win.count_in_flight();
                    }
                    // A frame ended, not a turn that began none: a script's
                    // `step()` is one frame drawn.
                    if self.frame_drawn && frame_ran {
                        if let Some(python) = page_python() {
                            python.frame();
                        }
                    }
                }
            }

            winit::event::WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key: winit::keyboard::PhysicalKey::Code(code),
                        state: key_state,
                        ..
                    },
                ..
            } => {
                let is_pressed = key_state.is_pressed();
                self.controller.handle_key(code, is_pressed);

                match (code, is_pressed) {
                    // `Escape` is deliberately not bound. It quit, which is a
                    // long run thrown away by the key most often pressed to
                    // mean "stop what you are doing" -- and quitting is
                    // already the window's close button, and Cmd-Q. (Cmd-
                    // Escape was tried as well: macOS keeps it, and no app
                    // sees it, not even through an AppKit event monitor.)
                    (winit::keyboard::KeyCode::Space, true) => {
                        // let win = self.window.as_mut().unwrap();
                        // win.toggle_color_xy = !win.toggle_color_xy;
                    }
                    (winit::keyboard::KeyCode::KeyP, true) => {
                        let pause = self.simulation.borrow_mut().state.toggle_pause();
                        if self.sim_config().borrow().debug.app {
                            println!("[APP] Simulation paused={}", pause);
                        }
                    }

                    // Shift-F gives the window to the renderer: the panels
                    // go, each returning when the pointer reaches its edge.
                    // Beside plain F because the two are the same wish at
                    // different scopes -- one hides the panels, the other
                    // hides the desktop -- and they compose.
                    (winit::keyboard::KeyCode::KeyF, true)
                        if self.controller.shift_pressed =>
                    {
                        let want = !self.config.borrow().focus;
                        self.config.borrow_mut().focus = want;
                        if self.sim_config().borrow().debug.app {
                            println!("[APP] Focus mode={want}");
                        }
                    }

                    // A way out of fullscreen. Needed on macOS in particular:
                    // simple fullscreen hides the title bar, and with it the
                    // green button that got you there.
                    (winit::keyboard::KeyCode::KeyF, true) => {
                        let cfg = self.config.clone();
                        let want = !cfg.borrow().fullscreen;
                        cfg.borrow_mut().fullscreen = want;
                        self.remember_settings();
                    }

                    // One iteration, then hold: exactly what the editor's
                    // Step button does, so the two cannot drift apart.
                    //
                    // Restart deliberately has no key. It clears the scene and
                    // runs the script again, which is a long run thrown away
                    // by a keystroke -- worth having to aim for.
                    (winit::keyboard::KeyCode::KeyK, true) => {
                        self.simulation.borrow_mut().state.request_step();
                    }

                    (winit::keyboard::KeyCode::KeyT, true) => {
                        // switch camera type
                        self.simulation.borrow_mut().camera.control.toggle();
                        // Either way, hand over a level camera: whatever roll
                        // the mode being left had built up, the new one
                        // starts with the world's pole at the top of the
                        // screen -- or the bottom, if you arrived upside down.
                        {
                            let mut sim = self.simulation.borrow_mut();
                            sim.camera.sanitize_basis();
                            sim.camera.level();
                        }
                        let control = self.simulation.borrow().camera.control;
                        if self.sim_config().borrow().debug.app {
                            println!("[APP] Camera control changed, now is {:?}", control);
                        }
                        match control {
                            frame::Control::Arcball => {
                                // reset cursor middle
                                let win = self.window.as_ref().unwrap();
                                win.reset_cursor();
                            }
                            frame::Control::WASD => {
                                // no cursor in WASD
                                let win = self.window.as_ref().unwrap();
                                win.center_cursor();
                                win.window.set_cursor_visible(false);
                                // Held where the platform lets it be: a
                                // browser locks it only on a click.
                                let _ = win
                                    .window
                                    .set_cursor_grab(winit::window::CursorGrabMode::Confined)
                                    .or_else(|_e| {
                                        win.window
                                            .set_cursor_grab(winit::window::CursorGrabMode::Locked)
                                    });
                            }
                            frame::Control::None => {}
                        }
                    }

                    // Fold the editor's panels to the edges, or unfold them.
                    // Blender's sidebar key; here it is all three. Not `Tab`,
                    // which egui takes to focus the first text field, so the
                    // next keystroke would have gone into the script.
                    (winit::keyboard::KeyCode::KeyN, true) => {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.toggle_panels();
                        }
                    }

                    // One panel at a time, by the edge it sits on: up is the
                    // toolbar, down the log, right the side panel. Left has
                    // nothing since the script became the middle's editor
                    // tab. Free keys -- nothing else reads the arrows, and
                    // egui keeps them for itself while a text field has the
                    // focus, so typing in the script does not fold anything.
                    (winit::keyboard::KeyCode::ArrowUp, true) => {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.toggle_panel(0);
                        }
                    }
                    (winit::keyboard::KeyCode::ArrowDown, true) => {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.toggle_panel(1);
                        }
                    }
                    (winit::keyboard::KeyCode::ArrowRight, true) => {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.toggle_panel(3);
                        }
                    }

                    (winit::keyboard::KeyCode::KeyH, true) => {
                        println!(
                            "camera: pos={} up={} dir={} anchor={} projection={:?}",
                            self.simulation.borrow().camera.pos,
                            self.simulation.borrow().camera.up,
                            self.simulation.borrow().camera.dir,
                            self.simulation.borrow().camera.anchor,
                            self.simulation.borrow().camera.projection
                        );
                    }

                    _ => {}
                };
            }

            winit::event::WindowEvent::PinchGesture { delta, .. } => {
                if self.simulation.borrow().camera.control == frame::Control::Arcball {
                    self.controller.pinch(delta as Float);
                }
            }

            // The camera orbits from `DeviceEvent::MouseMotion`, which is
            // raw and carries no position, so this is the only place the
            // pointer's actual location arrives.
            winit::event::WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some((position.x, position.y));
                self.follow_bar_drag();
            }

            winit::event::WindowEvent::MouseInput { state, button, .. } => match button {
                winit::event::MouseButton::Middle => {
                    self.controller.middle_pressed = state.is_pressed();
                }
                winit::event::MouseButton::Left => {
                    self.controller.left_pressed = state.is_pressed();

                    // A plain left click picks a facet. Not alt-left, which
                    // is the orbit drag, and not a left drag either -- only a
                    // press and release within a few pixels, so pointing at
                    // something and moving the camera stay distinguishable.
                    if state.is_pressed() {
                        self.left_press = self.cursor;
                        // The navigation gizmo takes the press before the
                        // scene does. It is drawn over the scene, so a click
                        // on it is a click on it and not on whatever facet
                        // happens to lie underneath, and a drag started on it
                        // orbits without needing the middle button -- the same
                        // gesture Blender's gizmo answers to.
                        self.gizmo_press = self.gizmo_ball_at_cursor();
                        self.controller.gizmo_pressed = self.cursor_on_gizmo()
                            && self.simulation.borrow().camera.control
                                == frame::Control::Arcball;
                        // Then the colour bar's edges: a press there drags
                        // the edge rather than picking what is behind it.
                        if !self.cursor_on_gizmo() && !self.controller.alt_pressed {
                            self.bar_grab = self.bar_edge_at_cursor();
                        }
                    } else {
                        let ball = self.gizmo_press.take();
                        self.controller.gizmo_pressed = false;
                        let dragged_bar = self.bar_grab.take().is_some();
                        self.follow_bar_drag();
                        if let (Some(down), Some(up)) = (self.left_press.take(), self.cursor) {
                            let moved = (down.0 - up.0).hypot(down.1 - up.1);
                            if moved >= 4.0 {
                                // A drag, whatever it started on.
                            } else if let Some(ball) = ball {
                                self.view_along_ball(ball);
                            } else if !self.controller.alt_pressed && !self.cursor_on_gizmo() && !dragged_bar {
                                self.select_at_cursor();
                            }
                        }
                    }
                }
                _ => {}
            },

            winit::event::WindowEvent::ModifiersChanged(modifiers) => {
                self.controller.shift_pressed = modifiers.state().shift_key();
                self.controller.alt_pressed = modifiers.state().alt_key();
                self.controller.ctrl_pressed = modifiers.state().control_key();
                self.controller.super_pressed = modifiers.state().super_key();
            }

            _ => {}
        };
    }

    fn device_event(
        &mut self,
        _ev_loop: &winit::event_loop::ActiveEventLoop,
        _id: winit::event::DeviceId,
        ev: winit::event::DeviceEvent,
    ) {
        if self.window.is_none() {
            return;
        }
        // Device events are raw input, not addressed to a window, so they
        // never reach `window_event` and none of its routing applied to them
        // -- which is the whole of the camera's look and zoom. Scrolling
        // anywhere at all, a panel included, zoomed the scene.
        //
        // They carry no position either, so where the pointer is has to come
        // from the last position the UI saw.
        if let Some(editor) = self.editor.as_ref() {
            // WASD grabs the cursor, so its position says nothing and every
            // motion is a look. A drag already under way keeps the scene even
            // if the pointer has wandered onto a panel.
            let wasd = self.simulation.borrow().camera.control == frame::Control::WASD;
            let held = self.controller.left_pressed || self.controller.middle_pressed;
            if !wasd && !held && !editor.pointer_on_scene() {
                return;
            }
        }

        match ev {
            winit::event::DeviceEvent::MouseMotion { delta: (dx, dy) } => {
                match self.simulation.borrow().camera.control {
                    // WASD grabs the cursor, so every motion is a look.
                    frame::Control::WASD => {
                        self.controller.mouse_motion(dx as Float, dy as Float);
                    }
                    // Arcball only reacts during a drag -- middle button, or
                    // alt + left where there is no middle button to press --
                    // leaving the cursor free for everything else.
                    frame::Control::Arcball if self.controller.is_dragging() => {
                        self.controller.drag(dx as Float, dy as Float);
                    }
                    _ => {}
                }
            }

            winit::event::DeviceEvent::MouseWheel { delta } => {
                // Wheel or trackpad is decided in `Controller::scroll`, from
                // the kind of delta. The scale factor is the window's: a
                // trackpad reports physical pixels and a drag reports points,
                // and a swipe should orbit as far as a drag of its length.
                if self.simulation.borrow().camera.control == frame::Control::Arcball {
                    let scale = self.window.as_ref().map_or(1.0, |w| w.window.scale_factor());
                    self.controller.scroll(delta, scale as Float);
                }
            }
            _ => {}
        };
    }
}

/// What the editor's `Run` button calls.
#[cfg(feature = "python")]
pub struct ScriptRunner {
    pub callback: Py<PyAny>,
    /// A handle of its own on the same app, exactly as `Tick::Python` carries
    /// one. Handing the script the object it was installed from would work
    /// only until that object's own method is on the stack -- which, during
    /// `start_editor`, it always is.
    pub app: Py<crate::py::app::App>,
}

pub enum Tick {
    /// `Send`: the UI app's scene is shared with its scripts' thread
    /// (`locked`), and a callback is part of it.
    Rust(Box<dyn for<'a> Fn(&'a mut simulation::Simulation, Float) + Send>),
    // Only exists with the bindings: it holds a `Py<PyAny>`, and the engine
    // built without them has no Python to call.
    #[cfg(feature = "python")]
    Python {
        callback: Py<PyAny>,
        /// The simulation, which carries its own config. A handle of its own,
        /// not one reached through the app: the pyclass whose `start()` is on
        /// the stack is borrowed for the whole run loop.
        simulation: crate::py::app::simulation::Simulation,
    },
    /// A browser's: a callback of the page's Python, called as `Python` is,
    /// with the simulation not borrowed -- the script reaches it through the
    /// page's bridge (`web/`). False when it raised.
    #[cfg(target_arch = "wasm32")]
    Page(Box<dyn Fn(Float) -> bool>),
}

#[cfg(test)]
mod hud_tests {
    use super::*;
    use crate::app::simulation::State;

    fn state(iteration: usize, paused: bool, pause_after: Option<usize>) -> State {
        let mut s = State::new();
        s.iteration = iteration;
        s.is_paused = paused;
        s.pause_after_iteration = pause_after;
        s
    }

    /// `{drawn}` is the frame on screen and `{it}` the counter, and the
    /// two differ by one for the whole of every frame -- which is the
    /// reason `{drawn}` exists.
    #[test]
    fn drawn_is_not_the_iteration_counter() {
        let s = state(7, false, None);
        assert_eq!(
            expand_hud("{drawn} of {it}", &s, 60.0, &Default::default(), 6),
            "6 of 7"
        );
    }

    #[test]
    fn expands_the_documented_placeholders() {
        let s = state(42, false, Some(499));
        assert_eq!(
            expand_hud("{it}/{nit} ({its} it/s)", &s, 60.4, &Default::default(), s.iteration),
            "42/500 (60 it/s)"
        );
    }

    /// `{gpu}` is the frame's span, not the sum of the passes -- they
    /// overlap, and a sum reads higher than the frame it happened in.
    #[test]
    fn gpu_placeholders_report_the_span_and_the_passes() {
        let s = state(9, false, None);
        let mut d = crate::app::simulation::Diagnostics::default();
        d.gpu.valid = true;
        d.gpu.span = 3.25;
        d.gpu.ms[crate::app::gpu_timing::Scope::Shadow.index()] = 1.5;
        d.gpu.ms[crate::app::gpu_timing::Scope::Render.index()] = 2.0;
        assert_eq!(
            expand_hud("{gpu} [{gpu_shadow} {gpu_render} {gpu_gui}]", &s, 60.0, &d, 9),
            "3.25 [1.50 2.00 0.00]"
        );
    }

    /// Two decimals by default, where the other rates take zero or one: a
    /// pass that runs in tenths of a millisecond is not served by "0.1".
    #[test]
    fn gpu_times_keep_two_decimals_unless_told_otherwise() {
        let s = state(9, false, None);
        let mut d = crate::app::simulation::Diagnostics::default();
        d.gpu.span = 3.256;
        assert_eq!(expand_hud("{gpu}", &s, 60.0, &d, 9), "3.26");
        assert_eq!(expand_hud("{gpu:.1}", &s, 60.0, &d, 9), "3.3");
    }

    /// Rates are whole numbers unless asked otherwise: a tenth of a frame per
    /// second is noise, and the digit churns without informing anyone.
    #[test]
    fn rates_are_integers_by_default_and_precision_is_opt_in() {
        let s = state(1, false, None);
        assert_eq!(expand_hud("{fps}", &s, 59.62, &Default::default(), s.iteration), "60");
        assert_eq!(expand_hud("{fps:.1}", &s, 59.62, &Default::default(), s.iteration), "59.6");
        assert_eq!(expand_hud("{fps:.2f}", &s, 59.62, &Default::default(), s.iteration), "59.62");
    }

    /// Milliseconds are the exception -- whole numbers cannot separate 8 from
    /// 8.4 ms, which is the difference between hitting and missing 120 Hz.
    #[test]
    fn milliseconds_keep_one_decimal_by_default() {
        let s = state(1, false, None);
        assert_eq!(expand_hud("{ms}", &s, 120.0, &Default::default(), s.iteration), "8.3");
        assert_eq!(expand_hud("{ms:.0}", &s, 120.0, &Default::default(), s.iteration), "8");
    }

    /// `?` rather than a made-up number: the run length is genuinely unknown
    /// unless something has been told to stop at it.
    #[test]
    fn unknown_run_length_reads_as_a_question_mark() {
        assert_eq!(expand_hud("{nit}", &state(1, false, None), 60.0, &Default::default(), 1), "?");
    }

    /// The counter is not advancing while paused, so reporting the frame rate
    /// as an iteration rate would be a lie. `{fps}` still reports frames.
    #[test]
    fn iteration_rate_is_zero_while_paused_but_frame_rate_is_not() {
        let s = state(7, true, None);
        assert_eq!(expand_hud("{its}|{fps}|{paused}", &s, 120.0, &Default::default(), s.iteration), "0|120|PAUSED");
    }

    /// A typo must render, not panic or swallow the text around it.
    #[test]
    fn unknown_and_unbalanced_braces_pass_through() {
        let s = state(1, false, None);
        assert_eq!(expand_hud("{nope} x {it}", &s, 60.0, &Default::default(), s.iteration), "{nope} x 1");
        assert_eq!(expand_hud("a {unclosed", &s, 60.0, &Default::default(), s.iteration), "a {unclosed");
        assert_eq!(expand_hud("no braces", &s, 60.0, &Default::default(), s.iteration), "no braces");
    }

}

/// What the kalast tab says when a frame is held and the last was not, or
/// the other way round -- whoever did it: `P`, the buttons,
/// `pause_after_iteration`, a script. `was` is the last frame's decision, `None` before the first
/// frame, since how a run starts is not a change.
///
/// Paused *after* the iteration on screen, the toolbar's, and resumed *at*
/// the one run next -- 41 then 42 is not a skip -- which after a Restart is
/// 0, not the old run's number still on screen. A step -- Step, `K`, the one
/// iteration a Restart or an opened script shows -- is a resume set to pause
/// after the iteration it runs, and says only where it stopped.
fn pause_line(
    was: Option<bool>,
    paused: bool,
    drawn: usize,
    state: &crate::app::simulation::State,
) -> Option<String> {
    if was? == paused {
        return None;
    }
    if paused {
        return Some(format!("paused after iteration {drawn}"));
    }
    let next = state.iteration;
    let step = state.hold_after_iteration == Some(next) || state.pause_after_iteration == Some(next);
    (!step).then(|| format!("resumed at iteration {next}"))
}

#[cfg(test)]
mod pause_line_tests {
    use super::pause_line;
    use crate::app::simulation::State;

    #[test]
    fn pauses_and_resumes_are_told_once_and_a_step_only_where_it_stops() {
        let mut state = State::new();
        state.iteration = 42;

        assert_eq!(pause_line(None, true, 41, &state), None, "the first frame is no change");
        assert_eq!(pause_line(Some(true), true, 41, &state), None, "still held");
        assert_eq!(
            pause_line(Some(false), true, 41, &state).as_deref(),
            Some("paused after iteration 41"),
            "held with 41 on screen, the counter on 42"
        );
        assert_eq!(
            pause_line(Some(true), false, 41, &state).as_deref(),
            Some("resumed at iteration 42")
        );

        state.hold_after_iteration = Some(42);
        assert_eq!(pause_line(Some(true), false, 41, &state), None, "a step");
        state.hold_after_iteration = None;
        state.pause_after_iteration = Some(42);
        assert_eq!(pause_line(Some(true), false, 41, &state), None, "a run's last iteration, a step too");

        // Play after the mark fired: it stays on the iteration it fired after.
        state.pause_after_iteration = Some(41);
        assert_eq!(
            pause_line(Some(true), false, 41, &state).as_deref(),
            Some("resumed at iteration 42")
        );
    }
}

#[cfg(test)]
mod editor_tests {
    use super::*;

    /// A script named on the command line runs before the first frame, so
    /// the window it opens is the one it asked for -- width, title,
    /// `open_in_background` -- rather than the defaults for a black frame and
    /// then a resize.
    #[test]
    fn a_command_line_script_runs_before_the_window_exists() {
        let dir = std::env::temp_dir().join(format!("kalast_editor_start_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sized.py");
        std::fs::write(&path, "app.config.width = 640\n").unwrap();

        let mut app = App::new();
        app.editor_start(&[path.to_string_lossy().into_owned()]);
        let handed_over = matches!(app.editor_tick(), EditorTick::Run { .. });
        std::fs::remove_dir_all(&dir).ok();

        assert!(handed_over, "the first tick must hand the script over, not draw");
        assert!(app.window.is_none(), "no window may exist before the script has run");
    }

    /// Every run starts the script tab with `script log started`, so one
    /// run's output reads apart from the last: the log is not cleared between
    /// runs, and a Restart used to add nothing. Only runs: the UI app opened
    /// with nothing to run has said nothing yet, and a line then read as a
    /// run that never happened.
    #[test]
    fn each_run_starts_the_script_log() {
        let dir = std::env::temp_dir().join(format!("kalast_script_log_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quiet.py");
        std::fs::write(&path, "pass\n").unwrap();
        let path = path.to_string_lossy().into_owned();
        let starts =
            |app: &App| app.shared.borrow().log.lines().filter(|l| l.as_str() == "script log started").count();

        let mut app = App::new();
        app.editor_start(std::slice::from_ref(&path));
        assert_eq!(starts(&app), 0, "nothing before the run: it brings its own");
        assert!(matches!(app.editor_tick(), EditorTick::Run { .. }));
        assert_eq!(starts(&app), 1, "the first run, once");

        // Restart, as the button asks for it: the same script, held.
        app.shared.borrow_mut().script_pending = Some((path.clone(), "pass\n".into(), true));
        assert!(matches!(app.editor_tick(), EditorTick::Run { .. }));
        assert_eq!(starts(&app), 2, "the restart says so");
        std::fs::remove_dir_all(&dir).ok();

        let mut idle = App::new();
        idle.editor_start(&[]);
        assert_eq!(starts(&idle), 0, "an empty UI app has no run to announce");
    }

    /// The toolbar's reset: a driven script's loop is told to end, and
    /// between frames the scene goes back to what a new app has -- no bodies,
    /// no callbacks, the config's defaults -- with nothing marked as run.
    #[test]
    fn reset_leaves_the_scene_as_a_new_app_has_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut app = App::new();
        app.editor_start(&[]);
        {
            let mut sim = app.simulation.borrow_mut();
            sim.load_mesh(&root.join("res/cube.obj"), crate::Mat4::IDENTITY, false);
            sim.config.borrow_mut().wireframe.mode = 0;
        }
        {
            let mut shared = app.shared.borrow_mut();
            shared.before_render = Some(Tick::Rust(Box::new(|_, _| {})));
            shared.last_script = Some("a.py".into());
            shared.script_ran = true;
            shared.reset_requested = true;
        }
        assert!(!app.is_running(), "a driven script's loop ends on it");

        assert!(matches!(app.editor_tick(), EditorTick::Frame));
        let shared = app.shared.borrow();
        let sim = app.simulation.borrow();
        assert!(sim.bodies.is_empty(), "no bodies");
        assert_eq!(
            sim.config.borrow().wireframe.mode,
            crate::app::config::Wireframe::default().mode,
            "the config's defaults"
        );
        assert!(shared.before_render.is_none(), "no callback left to run");
        assert!(shared.last_script.is_none() && !shared.script_ran, "nothing counted as run");
        assert!(!shared.reset_requested, "taken");
        assert!(shared.kalast_log.lines().any(|l| l == "scene reset"), "said in the kalast tab");
    }

    /// Reset holds the clock, as a new app does, whether it ran or not: the
    /// clock put back with the rest was a script's, which runs from its first
    /// frame, so Reset on the empty start counted iterations as if Play had
    /// been pressed. And the hold is a new start, not a pause to log --
    /// "paused after iteration 537" would name the run just cleared.
    #[test]
    fn reset_holds_the_clock_as_a_new_app_does() {
        let mut app = App::new();
        app.editor_start(&[]);
        assert!(app.simulation.borrow().state.is_paused, "a new app is held");
        for running in [false, true] {
            app.simulation.borrow_mut().state.is_paused = !running;
            app.was_paused = Some(!running);
            app.shared.borrow_mut().reset_requested = true;
            assert!(matches!(app.editor_tick(), EditorTick::Frame));
            let mut sim = app.simulation.borrow_mut();
            assert!(!sim.state.begin_frame(web_time::Instant::now()), "held after the reset (running before: {running})");
            sim.state.advance();
            assert_eq!(sim.state.iteration, 0, "the counter stays at the start (running before: {running})");
            assert_eq!(app.was_paused, None, "no pause to log (running before: {running})");
        }
        // The toolbar's number too, which a held frame never updates.
        app.shared.borrow_mut().drawn_iteration = 537;
        app.shared.borrow_mut().reset_requested = true;
        app.editor_tick();
        assert_eq!(app.shared.borrow().drawn_iteration, 0, "the toolbar back to 0");
    }

    /// A mesh sent to the renderer is shown held, at iteration 0: nothing
    /// runs it, and the clock a renewed scene has started counting on its own.
    #[test]
    fn a_mesh_is_shown_held() {
        let mut app = App::new();
        app.editor_start(&[]);
        app.shared.borrow_mut().drawn_iteration = 12;
        app.open_mesh(std::path::Path::new("res/cube.obj"));
        let mut sim = app.simulation.borrow_mut();
        assert!(!sim.bodies.is_empty(), "the mesh is in the scene");
        assert!(!sim.state.begin_frame(web_time::Instant::now()), "held");
        sim.state.advance();
        assert_eq!((sim.state.iteration, app.shared.borrow().drawn_iteration), (0, 0));
    }

    /// A Rust example's scene is shown in place of the app's own. A script
    /// run afterwards, a Reset or another example puts the app's own back:
    /// Python's handles on the app hold it, and a script built its scene
    /// into it while the window went on showing the example's.
    #[test]
    fn the_apps_own_simulation_comes_back_after_an_example() {
        let mut app = App::new();
        app.editor_start(&[]);
        let own = app.simulation.clone();
        for back in ["a script", "a reset", "another example"] {
            let example = crate::locked::Locked::new(crate::app::simulation::Simulation::new());
            app.adopt_scene(example.clone(), crate::locked::Locked::new(Shared::new()));
            assert!(crate::locked::Locked::ptr_eq(&app.simulation, &example), "the example's is shown");
            own.borrow_mut().meshes_dirty = false;
            match back {
                "a script" => app.begin_script(false),
                "a reset" => app.reset_scene(),
                _ => app.prepare_example("examples/crater_self_shadow/main.rs"),
            }
            assert!(crate::locked::Locked::ptr_eq(&app.simulation, &own), "the app's own is back after {back}");
            assert!(own.borrow().meshes_dirty, "and built again on the GPU after {back}");
        }
    }

    /// The gizmo's balls work in an empty scene, a new app's included: with
    /// no bounds to frame a click did nothing at all. The view turns about
    /// its anchor, at the distance it stood, and turning away from the plane
    /// leaves it as with bodies.
    #[test]
    fn a_gizmo_ball_turns_an_empty_scene_too() {
        use crate::app::frame::{Axis, ProjectionMode};
        let mut app = App::new();
        app.editor_start(&[]);
        let far = app.simulation.borrow().camera.distance_anchor();
        let ball = crate::app::gizmo::Ball {
            axis: Axis::Y,
            positive: true,
            center: [0.0, 0.0],
            facing: 0.0,
            color: [0.0; 3],
        };
        app.view_along_ball(ball);
        let sim = app.simulation.borrow();
        assert_eq!(sim.camera.plane_view(), Some((Axis::Y, true)), "looking along Y");
        assert_eq!(sim.camera.projection.mode, ProjectionMode::Orthographic);
        assert!((sim.camera.distance_anchor() - far).abs() < 1e-4 * far, "as far as it stood");
        assert_eq!(app.snap.map(|s| (s.0, s.1, s.2)), Some((Axis::Y, true, ProjectionMode::Perspective)), "perspective to go back to");
    }

    /// A `.rs` never reaches the script runner, whoever asked for the run:
    /// opening a Rust example asked for one, and its source came back from
    /// the Python runner as a SyntaxError at `use std::cell::RefCell;`. A
    /// `.py` still does.
    #[test]
    fn a_rust_example_never_reaches_the_script_runner() {
        let mut app = App::new();
        app.editor_start(&[]);
        let rust = ("examples/crater_self_shadow/main.rs".to_string(), "use std::cell::RefCell;".to_string(), true);
        app.shared.borrow_mut().script_pending = Some(rust);
        assert!(!matches!(app.editor_tick(), EditorTick::Run { .. }), "not for the runner");
        assert!(app.shared.borrow().script_pending.is_none(), "and not left pending");
        app.shared.borrow_mut().script_pending = Some(("a.py".to_string(), "x = 1".to_string(), true));
        assert!(matches!(app.editor_tick(), EditorTick::Run { .. }), "a script still runs");
    }

    /// A mesh opened after a script starts from a new app's renderer: the
    /// script's settings were still in force around it.
    #[test]
    fn opening_a_mesh_forgets_the_last_scripts_settings() {
        let mut app = App::new();
        app.sim_config().borrow_mut().shading.color_mode = crate::app::config::ColorMode::Data;
        app.open_mesh(std::path::Path::new("res/ico1.obj"));
        let fresh = crate::app::config::Config::default();
        assert_eq!(app.sim_config().borrow().shading.color_mode, fresh.shading.color_mode);
    }

    /// `./kalast some.obj` was a black window: the mesh loaded, and camera
    /// and Sun both stayed at the origin, inside it. A mesh opened on its
    /// own is framed and dressed the way Blender opens a file.
    #[test]
    fn a_command_line_mesh_is_framed_and_dressed() {
        let mut app = App::new();
        app.editor_start(&["res/ico1.obj".to_string()]);

        let sim = app.simulation.borrow();
        assert_eq!(sim.bodies.len(), 1, "the mesh loaded");
        assert!(sim.camera.pos.length() > 1.0, "the camera backed off, got {}", sim.camera.pos);
        // Framed to the mesh, not left where a new app's camera stands --
        // which is outside it too, now.
        let new_app = crate::app::simulation::Simulation::new().camera.pos;
        assert!((sim.camera.pos - new_app).length() > 1e-3, "framed to the mesh");
        assert!(sim.sun.pos.length() > 1.0, "the Sun is outside the body, got {}", sim.sun.pos);
        assert!(
            sim.camera.dir.dot((sim.camera.anchor - sim.camera.pos).normalize()) > 0.9999,
            "the camera looks at it"
        );
        drop(sim);

        let config = app.sim_config();
        let c = config.borrow();
        assert!(matches!(c.axes.style, crate::app::axes::AxesStyle::Gizmo), "the gizmo, as everywhere");
        assert_eq!(c.wireframe.mode, 2, "wireframe on");
    }
}
