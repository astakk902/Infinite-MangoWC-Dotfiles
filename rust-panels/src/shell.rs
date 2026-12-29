use std::error::Error;
use std::time::Duration;

use sctk::compositor::{CompositorHandler, CompositorState, Region};
use sctk::output::{OutputHandler, OutputState};
use sctk::reexports::calloop::timer::{TimeoutAction, Timer};
use sctk::reexports::calloop::EventLoop;
use sctk::reexports::calloop_wayland_source::WaylandSource;
use sctk::reexports::client::globals::{registry_queue_init, GlobalList};
use sctk::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use sctk::reexports::client::{Connection, QueueHandle};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::registry_handlers;
use sctk::seat::keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers};
use sctk::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use sctk::seat::{Capability, SeatHandler, SeatState};
use sctk::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use sctk::shell::WaylandSurface;
use sctk::shm::{slot::SlotPool, Shm, ShmHandler};
use sctk::{delegate_dispatch2, delegate_registry};
use tiny_skia::Pixmap;

use crate::draw::{Painter, default_font_path};

pub trait App {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap);
    fn pointer_motion(&mut self, _x: f64, _y: f64) {}
    fn pointer_button(&mut self, _x: f64, _y: f64, _button: u32, _pressed: bool) {}
    fn pointer_axis(&mut self, _dx: f64, _dy: f64) {}
    /// Scroll event, returning whether the app actually needs a redraw.
    fn pointer_axis_dirty(&mut self, dx: f64, dy: f64) -> bool {
        self.pointer_axis(dx, dy);
        true
    }
    fn key(&mut self, _sym: Keysym, _utf8: Option<&str>, _pressed: bool) {}
    /// Called periodically by the event loop. Returns true when a redraw is
    /// needed (command output arrived, thumbnail decoded, ...).
    fn poll(&mut self) -> bool {
        false
    }
    /// Whether the app is doing animated work that benefits from a fast
    /// (16 ms) poll; when false the timer runs slowly to save CPU.
    fn busy(&self) -> bool {
        false
    }
    /// Idle poll interval in milliseconds when `busy()` is false.
    fn idle_ms(&self) -> u64 {
        250
    }
    /// The app paints every pixel of the surface itself, so the per-frame
    /// clear can be skipped.
    fn opaque(&self) -> bool {
        false
    }
    /// Pointer motion, returning whether the app actually needs a redraw
    /// (e.g. hover moved to another target).
    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        self.pointer_motion(x, y);
        true
    }
    fn wants_exit(&self) -> bool {
        false
    }
    /// The panel decides when it is shown (the layer surface stays mapped).
    fn visible(&self) -> bool {
        true
    }
}

pub struct LayerOptions {
    pub namespace: &'static str,
    pub width: u32,
    pub height: u32,
    pub anchor: Anchor,
    pub layer: Layer,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub keyboard: KeyboardInteractivity,
    /// Layer-shell exclusive zone. 0 floats above windows; >0 reserves space.
    pub exclusive_zone: i32,
}

pub struct Base {
    qh: QueueHandle<Base>,
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: Option<SlotPool>,
    layer: Option<LayerSurface>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    width: u32,
    height: u32,
    pixmap: Option<Pixmap>,
    painter: Painter,
    app: Box<dyn App>,
    input_region: Option<Region>,
    visible: bool,
    dirty: bool,
    exit: bool,
    opts: LayerOptions,
}

pub fn run(app: Box<dyn App>, opts: LayerOptions) -> Result<(), Box<dyn Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let mut base = Base::new(&globals, &qh, app, opts)?;
    // Learn outputs and seat capabilities first.
    event_queue.roundtrip(&mut base)?;
    base.create_layer()?;
    event_queue.roundtrip(&mut base)?;

    let mut event_loop: EventLoop<Base> = EventLoop::try_new()?;
    let handle = event_loop.handle();
    WaylandSource::new(conn, event_queue).insert(handle.clone())?;
    let frame_timer = Timer::from_duration(Duration::from_millis(16));
    handle.insert_source(frame_timer, |_, _, base: &mut Base| {
        if base.app.poll() {
            base.dirty = true;
        }
        if base.dirty {
            base.dirty = false;
            base.redraw();
        }
        base.sync_visibility();
        if base.app.wants_exit() {
            base.exit = true;
        }
        // Fast ticks only while there is animated work; otherwise poll
        // slowly so an idle panel costs nothing.
        TimeoutAction::ToDuration(Duration::from_millis(if base.app.busy() {
            16
        } else {
            base.app.idle_ms().max(16)
        }))
    })?;

    base.redraw();
    while !base.exit {
        event_loop.dispatch(None, &mut base)?;
    }
    Ok(())
}

impl Base {
    fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        app: Box<dyn App>,
        opts: LayerOptions,
    ) -> Result<Self, Box<dyn Error>> {
        let compositor = CompositorState::bind(globals, qh)?;
        let layer_shell = LayerShell::bind(globals, qh)?;
        let shm = Shm::bind(globals, qh)?;
        let painter = Painter::new(&default_font_path());
        let output_state = OutputState::new(globals, qh);
        let seat_state = SeatState::new(globals, qh);

        Ok(Self {
            qh: qh.clone(),
            registry_state: RegistryState::new(globals),
            output_state,
            seat_state,
            compositor,
            layer_shell,
            shm,
            pool: None,
            layer: None,
            pointer: None,
            keyboard: None,
            width: opts.width,
            height: opts.height,
            pixmap: None,
            painter,
            app,
            input_region: None,
            visible: true,
            dirty: false,
            exit: false,
            opts,
        })
    }

    fn create_layer(&mut self) -> Result<(), Box<dyn Error>> {
        let output = self.output_state.outputs().next();
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            self.opts.layer,
            Some(self.opts.namespace),
            output.as_ref(),
        );
        layer.set_anchor(self.opts.anchor);
        layer.set_exclusive_zone(self.opts.exclusive_zone);
        layer.set_keyboard_interactivity(self.opts.keyboard);
        // A zero size with all edges anchored tells layer-shell to fill the
        // output; the real size arrives in the configure event.
        layer.set_size(self.width, self.height);
        layer.set_margin(
            self.opts.margin_top,
            self.opts.margin_right,
            self.opts.margin_bottom,
            self.opts.margin_left,
        );
        layer.commit();
        self.layer = Some(layer);
        self.visible = self.app.visible();
        // A zero-sized surface (fullscreen panel waiting for its configure
        // event) has no valid input region yet. Setting an empty region here
        // would make the compositor ignore every pointer event on the panel
        // forever, because the region is never refreshed after configure.
        if self.width > 0 && self.height > 0 {
            self.apply_visibility();
        }
        Ok(())
    }

    fn apply_visibility(&mut self) {
        let Some(layer) = &self.layer else {
            return;
        };
        let shown = self.app.visible();
        self.visible = shown;
        if shown && (self.width == 0 || self.height == 0) {
            return;
        }
        let Ok(region) = Region::new(&self.compositor) else {
            return;
        };
        if shown {
            region.add(0, 0, self.width as i32, self.height as i32);
            layer.set_keyboard_interactivity(self.opts.keyboard);
        } else {
            layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        }
        layer.set_input_region(Some(region.wl_region()));
        layer.commit();
        self.input_region = Some(region);
    }

    fn sync_visibility(&mut self) {
        if self.app.visible() != self.visible {
            self.apply_visibility();
            self.redraw();
        }
    }

    fn redraw(&mut self) {
        let Some(layer) = &self.layer else {
            return;
        };
        // Even when hidden a transparent frame is committed: otherwise the
        // last visible buffer would stay on screen after the panel closes.
        let width = self.width;
        let height = self.height;
        if width == 0 || height == 0 {
            return;
        }
        if self
            .pixmap
            .as_ref()
            .map(|p| p.width() != width || p.height() != height)
            .unwrap_or(true)
        {
            self.pixmap = Pixmap::new(width, height);
            self.pool = None;
        }
        let Some(pm) = self.pixmap.as_mut() else {
            return;
        };
        if !self.app.opaque() {
            pm.fill(tiny_skia::Color::TRANSPARENT);
        }
        self.app.draw(&mut self.painter, pm);

        let stride = (width * 4) as i32;
        if self.pool.is_none() {
            self.pool = SlotPool::new(width as usize * height as usize * 4, &self.shm).ok();
        }
        let Some(pool) = self.pool.as_mut() else {
            return;
        };
        let Ok((buffer, canvas)) = pool.create_buffer(
            width as i32,
            height as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) else {
            return;
        };
        // tiny-skia stores premultiplied RGBA; wl_shm wants BGRA on
        // little-endian machines. Swapping whole u32 words lets the compiler
        // vectorize the copy instead of touching four bytes at a time.
        for (src, dst) in pm
            .data()
            .chunks_exact(4)
            .zip(canvas.chunks_exact_mut(4))
        {
            let v = u32::from_ne_bytes([src[0], src[1], src[2], src[3]]);
            let swapped = (v & 0xff00ff00) | ((v & 0x00ff0000) >> 16) | ((v & 0x000000ff) << 16);
            dst.copy_from_slice(&swapped.to_ne_bytes());
        }
        let surface = layer.wl_surface();
        surface.damage_buffer(0, 0, width as i32, height as i32);
        let attached = buffer.attach_to(surface);
        if attached.is_ok() {
            layer.commit();
        }
    }
}

impl CompositorHandler for Base {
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

impl OutputHandler for Base {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl SeatHandler for Base {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
    ) {
    }

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Pointer => {
                if self.pointer.is_none() {
                    self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
                }
            }
            Capability::Keyboard => {
                if self.keyboard.is_none() {
                    self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
                }
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Pointer => {
                if let Some(pointer) = self.pointer.take() {
                    pointer.release();
                }
            }
            Capability::Keyboard => {
                if let Some(keyboard) = self.keyboard.take() {
                    keyboard.release();
                }
            }
            _ => {}
        }
    }

    fn remove_seat(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
    ) {
    }
}

impl KeyboardHandler for Base {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.app.key(event.keysym, event.utf8.as_deref(), true);
        if self.app.wants_exit() {
            self.exit = true;
        }
        self.sync_visibility();
        self.redraw();
    }

    fn repeat_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.app.key(event.keysym, event.utf8.as_deref(), true);
        self.redraw();
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        event: KeyEvent,
    ) {
        self.app.key(event.keysym, None, false);
        self.redraw();
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
    }
}

impl PointerHandler for Base {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        let Some(layer) = &self.layer else {
            return;
        };
        let surface = layer.wl_surface();
        let mut redraw = false;
        for event in events {
            if &event.surface != surface {
                continue;
            }
            let (x, y) = event.position;
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Leave { .. } => {}
                PointerEventKind::Motion { .. } => {
                    redraw |= self.app.pointer_motion_dirty(x, y);
                }
                PointerEventKind::Press { button, .. } => {
                    self.app.pointer_button(x, y, button, true);
                    redraw = true;
                }
                PointerEventKind::Release { button, .. } => {
                    self.app.pointer_button(x, y, button, false);
                    redraw = true;
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } => {
                    redraw |= self
                        .app
                        .pointer_axis_dirty(horizontal.absolute, vertical.absolute);
                }
            }
        }
        if self.app.wants_exit() {
            self.exit = true;
        }
        self.sync_visibility();
        if redraw {
            self.redraw();
        }
    }
}

impl LayerShellHandler for Base {
    fn closed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
    ) {
        self.layer = None;
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        // sctk already acknowledges the serial before this handler runs.
        // Never commit from inside it: the compositor arranges the layer on
        // every commit and would send another configure, feeding an endless
        // configure/commit loop that burns CPU.
        let mut resized = false;
        if configure.new_size.0 > 0 && configure.new_size.0 != self.width {
            self.width = configure.new_size.0;
            resized = true;
        }
        if configure.new_size.1 > 0 && configure.new_size.1 != self.height {
            self.height = configure.new_size.1;
            resized = true;
        }
        if self
            .pixmap
            .as_ref()
            .map(|p| p.width() != self.width || p.height() != self.height)
            .unwrap_or(true)
        {
            self.pixmap = Pixmap::new(self.width, self.height);
            self.pool = None;
            resized = true;
        }
        // The real surface size is only known now: install the full input
        // region so pointer events reach the panel. Repeat it only when the
        // size changed - committing from inside this handler would make the
        // compositor arrange the layer again and send another configure,
        // feeding an endless configure/commit loop.
        if resized || self.input_region.is_none() {
            self.apply_visibility();
        }
        if resized {
            self.dirty = true;
        }
    }
}

impl ShmHandler for Base {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Base {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Base);
delegate_dispatch2!(Base);
