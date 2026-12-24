use std::os::unix::net::UnixListener;

use sctk::compositor::{CompositorHandler, CompositorState};
use sctk::output::{OutputHandler, OutputState};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::registry_handlers;
use sctk::seat::{
    keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
    pointer::{PointerEvent, PointerEventKind, PointerHandler},
    Capability, SeatHandler, SeatState,
};
use sctk::shell::{
    wlr_layer::{
        Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
        LayerSurfaceConfigure,
    },
    WaylandSurface,
};
use sctk::shm::{slot::SlotPool, Shm, ShmHandler};
use sctk::{delegate_dispatch2, delegate_registry};

use sctk::reexports::calloop::{generic::Generic, EventLoop, Interest, Mode, PostAction};
use sctk::reexports::calloop_wayland_source::WaylandSource;
use sctk::reexports::client::{
    globals::{registry_queue_init, GlobalList},
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};

use crate::apps::{self, AppEntry};
use crate::ipc;
use crate::matcher;
use crate::render::{self, Renderer};

pub fn run(
    query: String,
    listener: Option<UnixListener>,
) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let mut app = App::new(&globals, &qh, query)?;

    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    let handle = event_loop.handle();
    WaylandSource::new(conn, event_queue).insert(handle.clone())?;

    if let Some(listener) = listener {
        handle.insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            |_, listener, app: &mut App| {
                if ipc::read_toggle(listener) {
                    app.exit = true;
                }
                Ok(PostAction::Continue)
            },
        )?;
    }

    while !app.exit {
        event_loop.dispatch(None, &mut app)?;
    }
    Ok(())
}

struct App {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    mods: Modifiers,
    width: u32,
    height: u32,
    first_configure: bool,
    exit: bool,

    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    query: String,
    selected: usize,
    scroll: usize,
    renderer: Renderer,
}

impl App {
    fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        query: String,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let compositor = CompositorState::bind(globals, qh)?;
        let layer_shell = LayerShell::bind(globals, qh)?;
        let shm = Shm::bind(globals, qh)?;

        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("mlauncher"),
            None,
        );
        layer.set_anchor(Anchor::TOP);
        layer.set_margin(38, 0, 0, 0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_exclusive_zone(0);
        layer.set_size(render::WIDTH, render::HEIGHT);
        layer.commit();

        let pool = SlotPool::new(
            (render::WIDTH * render::HEIGHT * 4) as usize,
            &shm,
        )?;

        let mut app = App {
            registry_state: RegistryState::new(globals),
            seat_state: SeatState::new(globals, qh),
            output_state: OutputState::new(globals, qh),
            shm,
            pool,
            layer,
            keyboard: None,
            pointer: None,
            mods: Modifiers::default(),
            width: render::WIDTH,
            height: render::HEIGHT,
            first_configure: true,
            exit: false,
            apps: apps::load(),
            filtered: Vec::new(),
            query,
            selected: 0,
            scroll: 0,
            renderer: Renderer::new(),
        };
        app.refilter();
        Ok(app)
    }

    fn refilter(&mut self) {
        self.filtered = matcher::filter(&self.query, &self.apps);
        if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len().saturating_sub(1);
        }
        self.scroll_to_selected();
    }

    fn scroll_to_selected(&mut self) {
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + render::VISIBLE_ROWS {
            self.scroll = self.selected + 1 - render::VISIBLE_ROWS;
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let last = self.filtered.len() as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
        self.scroll_to_selected();
        self.draw();
    }

    fn launch_selected(&mut self) {
        if let Some(&index) = self.filtered.get(self.selected) {
            self.apps[index].launch();
        }
        self.exit = true;
    }

    fn handle_key(&mut self, event: &KeyEvent) {
        if event.keysym == Keysym::Escape {
            self.exit = true;
        } else if event.keysym == Keysym::Return || event.keysym == Keysym::KP_Enter {
            self.launch_selected();
        } else if event.keysym == Keysym::BackSpace {
            if self.query.pop().is_some() {
                self.refilter();
                self.draw();
            }
        } else if event.keysym == Keysym::Up {
            self.move_selection(-1);
        } else if event.keysym == Keysym::Down {
            self.move_selection(1);
        } else if event.keysym == Keysym::Page_Up {
            self.move_selection(-(render::VISIBLE_ROWS as isize));
        } else if event.keysym == Keysym::Page_Down {
            self.move_selection(render::VISIBLE_ROWS as isize);
        } else if event.keysym == Keysym::Home {
            self.selected = 0;
            self.scroll = 0;
            self.draw();
        } else if event.keysym == Keysym::End {
            self.selected = self.filtered.len().saturating_sub(1);
            self.scroll_to_selected();
            self.draw();
        } else if !self.mods.ctrl && !self.mods.alt {
            if let Some(text) = &event.utf8 {
                if !text.is_empty() && !text.chars().any(|c| c.is_control()) {
                    self.query.push_str(text);
                    self.refilter();
                    self.draw();
                }
            }
        }
    }

    fn row_at(&self, y: f64) -> Option<usize> {
        if self.filtered.is_empty() {
            return None;
        }
        let y = y as i32;
        if !(render::LIST_TOP..render::HEIGHT as i32).contains(&y) {
            return None;
        }
        let row = ((y - render::LIST_TOP) / render::ROW_HEIGHT) as usize;
        if row >= render::VISIBLE_ROWS {
            return None;
        }
        let index = self.scroll + row;
        (index < self.filtered.len()).then_some(index)
    }

    fn draw(&mut self) {
        let width = self.width;
        let height = self.height;
        let Some(mut pixmap) = tiny_skia::Pixmap::new(width, height) else {
            return;
        };
        {
            let list: Vec<&AppEntry> = self.filtered.iter().map(|&i| &self.apps[i]).collect();
            self.renderer
                .draw(&mut pixmap, &self.query, &list, self.selected, self.scroll);
        }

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
        for (src, dst) in pixmap.data().chunks_exact(4).zip(canvas.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }

        self.layer
            .wl_surface()
            .damage_buffer(0, 0, width as i32, height as i32);
        if buffer.attach_to(self.layer.wl_surface()).is_ok() {
            self.layer.commit();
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

    fn new_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}

    fn update_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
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
        if configure.new_size.0 > 0 {
            self.width = configure.new_size.0;
        }
        if configure.new_size.1 > 0 {
            self.height = configure.new_size.1;
        }
        if self.first_configure {
            self.first_configure = false;
            self.draw();
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            if let Ok(keyboard) = self.seat_state.get_keyboard(qh, &seat, None) {
                self.keyboard = Some(keyboard);
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            if let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) {
                self.pointer = Some(pointer);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(keyboard) = self.keyboard.take() {
                keyboard.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _keysyms: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(&event);
    }

    fn repeat_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.handle_key(&event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _event: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
        self.mods = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        use PointerEventKind::*;
        for event in events {
            if &event.surface != self.layer.wl_surface() {
                continue;
            }
            match event.kind {
                Enter { .. } | Motion { .. } => {
                    if let Some(index) = self.row_at(event.position.1) {
                        if index != self.selected {
                            self.selected = index;
                            self.scroll_to_selected();
                            self.draw();
                        }
                    }
                }
                Press { button, .. } => {
                    if button == 0x110 {
                        if let Some(index) = self.row_at(event.position.1) {
                            self.selected = index;
                            self.launch_selected();
                        }
                    }
                }
                Axis { vertical, .. } => {
                    if vertical.absolute > 0.0 {
                        self.move_selection(1);
                    } else if vertical.absolute < 0.0 {
                        self.move_selection(-1);
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_dispatch2!(App);
