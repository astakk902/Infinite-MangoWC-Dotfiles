use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sctk::compositor::{CompositorHandler, CompositorState, Region};
use sctk::output::{OutputHandler, OutputState};
use sctk::reexports::calloop::channel;
use sctk::reexports::calloop::timer::{TimeoutAction, Timer};
use sctk::reexports::calloop::EventLoop;
use sctk::reexports::calloop_wayland_source::WaylandSource;
use sctk::reexports::client::globals::{registry_queue_init, GlobalList};
use sctk::reexports::client::protocol::{wl_output, wl_shm, wl_surface};
use sctk::reexports::client::{Connection, QueueHandle};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::registry_handlers;
use sctk::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use sctk::shell::WaylandSurface;
use sctk::shm::{slot::SlotPool, Shm, ShmHandler};
use sctk::{delegate_dispatch2, delegate_registry};

use tiny_skia::Pixmap;

use crate::eye::{EyeRenderer, Palette};
use crate::pointer::{self, CursorUpdate};

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub font_size: f32,
    pub cols: usize,
    pub rows: usize,
}

pub fn run(opts: Options) -> Result<(), Box<dyn std::error::Error>> {
    // At login, exec_once can race with the compositor creating its socket;
    // retry briefly instead of giving up on the first refusal.
    let conn = {
        let mut last_err = None;
        let mut connected = None;
        for _ in 0..25 {
            match Connection::connect_to_env() {
                Ok(conn) => {
                    connected = Some(conn);
                    break;
                }
                Err(err) => {
                    last_err = Some(err);
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
        match connected {
            Some(conn) => conn,
            None => return Err(Box::new(last_err.expect("attempted at least once"))),
        }
    };
    let (globals, mut event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let mut app = App::new(&globals, &qh, opts)?;

    // Learn the outputs before creating the layer surfaces, then process their
    // initial configure events.
    event_queue.roundtrip(&mut app)?;
    app.sync_outputs();
    event_queue.roundtrip(&mut app)?;

    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    let handle = event_loop.handle();
    WaylandSource::new(conn, event_queue).insert(handle.clone())?;

    let (sender, channel) = channel::channel::<CursorUpdate>();
    handle.insert_source(channel, |event, _, app: &mut App| {
        if let channel::Event::Msg(update) = event {
            app.cursor = Some((update.x, update.y));
            app.last_cursor_change = Some(Instant::now());
        }
    })?;

    handle.insert_source(
        Timer::from_duration(Duration::from_millis(16)),
        |_, _, app: &mut App| {
            app.tick();
            TimeoutAction::ToDuration(app.next_wake)
        },
    )?;

    pointer::spawn_watcher(sender);
    app.tick();

    while !app.exit {
        event_loop.dispatch(None, &mut app)?;
    }
    Ok(())
}

struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x1234_5678_9abc_def0);
        let mut rng = Rng(seed ^ 0x9e37_79b9_7f4a_7c15);
        rng.next();
        rng
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

struct Eye {
    layer: LayerSurface,
    _input_region: Region,
    output: wl_output::WlOutput,
    origin: (i32, i32),
    margin_left: i32,
    margin_top: i32,
    width: u32,
    height: u32,
    gaze: (f32, f32),
    openness: f32,
    blink_start: Option<Instant>,
    next_blink: Instant,
    configured: bool,
}

struct App {
    qh: QueueHandle<App>,
    registry_state: RegistryState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    renderer: EyeRenderer,
    palette: Palette,
    eyes: Vec<Eye>,
    cursor: Option<(f64, f64)>,
    last_cursor_change: Option<Instant>,
    last_tick: Instant,
    last_palette_check: Instant,
    rng: Rng,
    needs_draw: bool,
    outputs_dirty: bool,
    next_wake: Duration,
    exit: bool,
}

impl App {
    fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        opts: Options,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let compositor = CompositorState::bind(globals, qh)?;
        let layer_shell = LayerShell::bind(globals, qh)?;
        let shm = Shm::bind(globals, qh)?;
        let renderer = EyeRenderer::new(opts.font_size, opts.cols, opts.rows);
        let (w, h) = renderer.natural_size();
        let pool = SlotPool::new((w as usize * h as usize * 4).max(4096), &shm)?;

        Ok(App {
            qh: qh.clone(),
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            compositor,
            layer_shell,
            shm,
            pool,
            renderer,
            palette: Palette::load(),
            eyes: Vec::new(),
            cursor: None,
            last_cursor_change: None,
            last_tick: Instant::now(),
            last_palette_check: Instant::now(),
            rng: Rng::new(),
            needs_draw: false,
            outputs_dirty: false,
            next_wake: Duration::from_millis(16),
            exit: false,
        })
    }

    fn sync_outputs(&mut self) {
        self.outputs_dirty = false;
        let qh = self.qh.clone();
        let outputs: Vec<wl_output::WlOutput> = self.output_state.outputs().collect();
        let natural = self.renderer.natural_size();

        for output in outputs {
            let Some(info) = self.output_state.info(&output) else {
                continue;
            };
            let Some((ow, oh)) = info.logical_size else {
                continue;
            };
            let (ox, oy) = info.logical_position.unwrap_or((0, 0));
            let left = ((ow - natural.0 as i32) / 2).max(0);
            let top = ((oh - natural.1 as i32) / 2).max(0);

            if let Some(eye) = self.eyes.iter_mut().find(|e| e.output == output) {
                eye.origin = (ox, oy);
                if eye.configured && (eye.margin_left != left || eye.margin_top != top) {
                    eye.margin_left = left;
                    eye.margin_top = top;
                    eye.layer.set_margin(top, 0, 0, left);
                    eye.layer.set_size(natural.0, natural.1);
                    eye.layer.commit();
                }
                continue;
            }

            let surface = self.compositor.create_surface(&qh);
            let layer = self.layer_shell.create_layer_surface(
                &qh,
                surface,
                Layer::Bottom,
                Some("ascii-eye"),
                Some(&output),
            );
            layer.set_anchor(Anchor::TOP | Anchor::LEFT);
            layer.set_exclusive_zone(0);
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            layer.set_size(natural.0, natural.1);
            layer.set_margin(top, 0, 0, left);

            let Ok(region) = Region::new(&self.compositor) else {
                continue;
            };
            // Empty input region: the eye never steals clicks from the desktop
            // or from windows above it.
            layer.set_input_region(Some(region.wl_region()));
            layer.commit();

            let delay = 2200 + self.rng.next() % 3800;
            self.eyes.push(Eye {
                layer,
                _input_region: region,
                output,
                origin: (ox, oy),
                margin_left: left,
                margin_top: top,
                width: natural.0,
                height: natural.1,
                gaze: (0.0, 0.0),
                openness: 1.0,
                blink_start: None,
                next_blink: Instant::now() + Duration::from_millis(delay),
                configured: false,
            });
        }
    }

    fn tick(&mut self) {
        if self.outputs_dirty {
            self.sync_outputs();
        }

        if self.last_palette_check.elapsed() >= Duration::from_millis(500) {
            self.last_palette_check = Instant::now();
            let palette = Palette::load();
            if palette != self.palette {
                self.palette = palette;
                self.needs_draw = true;
            }
        }

        let now = Instant::now();
        let cursor_active = self
            .last_cursor_change
            .map(|t| now.duration_since(t) < Duration::from_millis(250))
            .unwrap_or(false);
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.0, 0.1);
        self.last_tick = now;
        let alpha = 1.0 - (-dt / 0.055).exp();
        let cursor = self.cursor;
        let mut changed = false;
        let mut animating = false;
        let rng = &mut self.rng;

        for eye in self.eyes.iter_mut() {
            let target = match cursor {
                Some((cx, cy)) => {
                    let ecx =
                        eye.origin.0 as f64 + eye.margin_left as f64 + eye.width as f64 * 0.5;
                    let ecy =
                        eye.origin.1 as f64 + eye.margin_top as f64 + eye.height as f64 * 0.5;
                    let dx = cx - ecx;
                    let dy = cy - ecy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist < 1.0 {
                        (0.0, 0.0)
                    } else {
                        let mag = (dist as f32 / 240.0).min(1.0);
                        ((dx / dist) as f32 * mag, (dy / dist) as f32 * mag)
                    }
                }
                None => (0.0, 0.0),
            };

            let mut nx = eye.gaze.0 + (target.0 - eye.gaze.0) * alpha;
            let mut ny = eye.gaze.1 + (target.1 - eye.gaze.1) * alpha;
            if (nx - target.0).abs() < 0.0006 && (ny - target.1).abs() < 0.0006 {
                nx = target.0;
                ny = target.1;
            }
            if (nx - eye.gaze.0).abs() > 0.0002 || (ny - eye.gaze.1).abs() > 0.0002 {
                eye.gaze = (nx, ny);
                changed = true;
            } else {
                eye.gaze = (nx, ny);
            }

            if nx != target.0 || ny != target.1 {
                animating = true;
            }

            if let Some(start) = eye.blink_start {
                animating = true;
                let t = (now - start).as_secs_f32() / 0.16;
                if t >= 1.0 {
                    eye.blink_start = None;
                    eye.next_blink = now + Duration::from_millis(2200 + rng.next() % 3800);
                    eye.openness = 1.0;
                    changed = true;
                } else {
                    let tri = if t < 0.45 {
                        1.0 - t / 0.45
                    } else {
                        (t - 0.45) / 0.55
                    };
                    eye.openness = 0.10 + 0.90 * tri.clamp(0.0, 1.0);
                    changed = true;
                }
            } else if now >= eye.next_blink {
                eye.blink_start = Some(now);
                changed = true;
            }
        }

        if changed {
            self.needs_draw = true;
        }
        if self.needs_draw {
            self.flush_draw();
        }
        // 60 fps while the gaze is still easing or a blink is in progress;
        // otherwise wake up only a few times per second.
        self.next_wake = if animating || cursor_active {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(50)
        };
    }

    fn flush_draw(&mut self) {
        for idx in 0..self.eyes.len() {
            if !self.eyes[idx].configured {
                continue;
            }
            self.draw_eye(idx);
        }
        self.needs_draw = false;
    }

    fn draw_eye(&mut self, idx: usize) {
        let width = self.eyes[idx].width;
        let height = self.eyes[idx].height;
        if width == 0 || height == 0 {
            return;
        }
        let Some(mut pixmap) = Pixmap::new(width, height) else {
            return;
        };
        let gaze = self.eyes[idx].gaze;
        let openness = self.eyes[idx].openness;
        self.renderer
            .draw(&mut pixmap, gaze, openness, &self.palette);

        let stride = (width * 4) as i32;
        let Ok((buffer, canvas)) = self.pool.create_buffer(
            width as i32,
            height as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) else {
            return;
        };
        // tiny-skia stores RGBA; wl_shm ARGB8888 is BGRA in little-endian memory.
        for (src, dst) in pixmap
            .data()
            .chunks_exact(4)
            .zip(canvas.chunks_exact_mut(4))
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }

        let surface = self.eyes[idx].layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        if buffer.attach_to(surface).is_ok() {
            self.eyes[idx].layer.commit();
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.outputs_dirty = true;
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.outputs_dirty = true;
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.eyes.retain(|eye| eye.output != output);
        self.outputs_dirty = true;
    }
}

impl LayerShellHandler for App {
    fn closed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
    ) {
        self.eyes.retain(|eye| &eye.layer != layer);
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if let Some(eye) = self.eyes.iter_mut().find(|eye| &eye.layer == layer) {
            if configure.new_size.0 > 0 {
                eye.width = configure.new_size.0;
            }
            if configure.new_size.1 > 0 {
                eye.height = configure.new_size.1;
            }
            eye.configured = true;
            self.needs_draw = true;
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState];
}

delegate_registry!(App);
delegate_dispatch2!(App);
