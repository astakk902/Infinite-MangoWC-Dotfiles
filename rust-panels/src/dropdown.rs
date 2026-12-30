//! Quick Controls dropdown — a separate layer surface that appears above the bar.

use crate::bar::{BarAction, Hit};
use crate::core::{Core, RevWatch};
use crate::draw::{fill_round_rect, stroke_round_rect, Painter};
use crate::palette::ShellPalette;
use crate::shell::{App, LayerOptions, run};
use crate::system::{self, SystemState};
use crate::ui::*;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tiny_skia::Pixmap;

pub fn dropdown_layer_options() -> LayerOptions {
    LayerOptions {
        namespace: "infinite-shell-dropdown",
        width: 0,
        height: 0,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        layer: Layer::Overlay,
        margin_top: 0,
        margin_right: 0,
        margin_bottom: 0,
        margin_left: 0,
        keyboard: KeyboardInteractivity::None,
        exclusive_zone: 0,
    }
}

pub struct DropdownApp {
    core: Arc<Core>,
    stop: Arc<AtomicBool>,
    pal: ShellPalette,
    hits: Vec<Hit>,
    hover: Option<usize>,
    next_key: usize,
    width: f32,
    height: f32,
}

impl DropdownApp {
    pub fn new(core: Arc<Core>, stop: Arc<AtomicBool>) -> Self {
        let pal = core.palette();
        Self {
            core,
            stop,
            pal,
            hits: Vec::new(),
            hover: None,
            next_key: 1,
            width: 280.0,
            height: 400.0,
        }
    }

    pub fn set_size(&mut self, w: f32, h: f32) {
        self.width = w;
        self.height = h;
    }
}

impl App for DropdownApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        self.next_key = 1;

        let pal = self.pal.clone();
        let sys = self.core.system.lock().map(|s| s.clone()).unwrap_or_default();

        let dd_w = self.width;
        let dd_h = self.height;
        let radius = 16.0f32;

        // Background panel (full surface)
        let bg = with_alpha_value(mix(pal.bg_strong(), pal.surface(), 0.4), 0.95);
        fill_round_rect(pm, 0.0, 0.0, dd_w, dd_h, radius, bg);
        stroke_round_rect(pm, 0.5, 0.5, dd_w - 1.0, dd_h - 1.0, radius, 1.0, pal.border());

        let inner_x = 16.0;
        let inner_w = dd_w - 32.0;
        let mut y = 16.0;

        // Title
        painter.text_top(pm, inner_x, y, "Controles rápidos", 13.0, pal.fg());
        y += 28.0;
        fill_round_rect(pm, inner_x, y, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.1));
        y += 12.0;

        // Bluetooth
        let bt_on = sys.bt_powered;
        let bt_x = inner_x + inner_w - 46.0;
        fill_round_rect(pm, inner_x, y, 36.0, 36.0, 12.0, pal.container_highest());
        draw_icon_box(painter, pm, inner_x + 18.0, y + 18.0, ICON_BLUETOOTH, 14.0, pal.primary());
        painter.text_top(pm, inner_x + 48.0, y + 8.0, "Bluetooth", 11.0, pal.fg());
        painter.text_top(pm, inner_x + 48.0, y + 24.0, bt_on.then_some("Ligado").unwrap_or("Desligado"), 9.0, pal.dim());
        self.draw_toggle_inline(pm, &pal, bt_x, y + 6.0, bt_on);
        self.dd_hit(inner_x - 8.0, y - 2.0, inner_w + 16.0, 40.0, BarAction::ToggleBt);
        y += 52.0;

        // Wi-Fi
        let wifi_on = sys.wifi.connected || sys.ethernet;
        let wifi_x = inner_x + inner_w - 46.0;
        fill_round_rect(pm, inner_x, y, 36.0, 36.0, 12.0, pal.container_highest());
        draw_icon_box(painter, pm, inner_x + 18.0, y + 18.0, ICON_WIFI, 14.0, pal.primary());
        painter.text_top(pm, inner_x + 48.0, y + 8.0, "Wi-Fi", 11.0, pal.fg());
        painter.text_top(pm, inner_x + 48.0, y + 24.0, wifi_on.then_some("Conectado").unwrap_or("Desligado"), 9.0, pal.dim());
        self.draw_toggle_inline(pm, &pal, wifi_x, y + 6.0, wifi_on);
        self.dd_hit(inner_x - 8.0, y - 2.0, inner_w + 16.0, 40.0, BarAction::ToggleWifi);
        y += 52.0;

        // Volume / Mute
        let vol_glyph = if sys.muted { ICON_MUTE } else if sys.volume == 0 { ICON_MUTE } else { ICON_VOLUME };
        let vol_x = inner_x + inner_w - 46.0;
        fill_round_rect(pm, inner_x, y, 36.0, 36.0, 12.0, pal.container_highest());
        draw_icon_box(painter, pm, inner_x + 18.0, y + 18.0, vol_glyph, 14.0, pal.primary());
        painter.text_top(pm, inner_x + 48.0, y + 8.0, "Volume", 11.0, pal.fg());
        painter.text_top(pm, inner_x + 48.0, y + 24.0, &format!("{}%", sys.volume), 9.0, pal.dim());
        self.draw_toggle_inline(pm, &pal, vol_x, y + 6.0, !sys.muted);
        self.dd_hit(inner_x - 8.0, y - 2.0, inner_w + 16.0, 40.0, BarAction::ToggleMute);
        y += 52.0;

        // Power mode selector
        painter.text_top(pm, inner_x, y, "Perfil de energia", 11.0, pal.fg());
        y += 22.0;
        let modes = [("economy", "Economia"), ("balanced", "Equilibrado"), ("performance", "Desempenho")];
        let n = modes.len() as f32;
        let gap = 6.0f32;
        let bw = ((inner_w - gap * (n - 1.0)) / n).floor().max(60.0);
        for (i, (id, label)) in modes.iter().enumerate() {
            let on = sys.power_mode.eq_ignore_ascii_case(id);
            let btn_x = inner_x + i as f32 * (bw + gap);
            let bg = if on { with_alpha_value(pal.primary(), 0.9) } else { with_alpha_value(pal.container_highest(), 0.8) };
            fill_round_rect(pm, btn_x, y, bw, 32.0, 16.0, bg);
            let fg = if on { pal.color("onPrimary", 0xff101418) } else { pal.fg() };
            painter.text(pm, btn_x + bw / 2.0, y + 21.0, label, 10.0, fg);
            self.dd_hit(btn_x, y, bw, 32.0, BarAction::SetPowerMode((*id).into()));
        }
        y += 44.0;

        // Battery (if present)
        if let Some(bat) = &sys.battery {
            let bat_glyph = if bat.status.to_lowercase().contains("charg") { ICON_BOLT } else { ICON_BATTERY };
            fill_round_rect(pm, inner_x, y, 36.0, 36.0, 12.0, pal.container_highest());
            draw_icon_box(painter, pm, inner_x + 18.0, y + 18.0, bat_glyph, 14.0, pal.primary());
            painter.text_top(pm, inner_x + 48.0, y + 8.0, "Bateria", 11.0, pal.fg());
            painter.text_top(pm, inner_x + 48.0, y + 24.0, &format!("{}% · {}", bat.capacity, bat.status), 9.0, pal.dim());
            y += 52.0
        }

        // Close hint
        fill_round_rect(pm, inner_x, y, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.1));
        y += 8.0;
        painter.text_top(pm, inner_x, y, "Clique fora para fechar", 9.0, pal.dim());
    }

    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        let (x, y) = (x as f32, y as f32);
        let mut found = None;
        for h in &self.hits {
            if x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h {
                found = Some(h.key);
                break;
            }
        }
        if found != self.hover {
            self.hover = found;
            true
        } else {
            false
        }
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        if !pressed {
            return;
        }
        let (x, y) = (x as f32, y as f32);
        let hit = self
            .hits
            .iter()
            .find(|h| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h)
            .cloned();
        let Some(hit) = hit else { return };
        let action = match button {
            0x110 => hit.left,
            0x111 => hit.right,
            _ => BarAction::None,
        };
        // Close dropdown after any action
        self.stop.store(true, Ordering::Relaxed);
        // Perform action directly
        match action {
            BarAction::ToggleBt => {
                let _ = system::toggle_bluetooth();
            }
            BarAction::ToggleWifi => {
                let _ = system::toggle_wifi();
            }
            BarAction::ToggleMute => {
                let _ = system::toggle_mute();
            }
            BarAction::SetPowerMode(m) => {
                self.core.set_power_mode(&m);
            }
            _ => {}
        }
    }

    fn pointer_axis_dirty(&mut self, _dx: f64, _dy: f64) -> bool {
        false
    }

    fn key_dirty(&mut self, sym: sctk::seat::keyboard::Keysym, _utf8: Option<&str>, pressed: bool) -> bool {
        if pressed && sym == sctk::seat::keyboard::Keysym::Escape {
            self.stop.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    fn poll(&mut self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn visible(&self) -> bool {
        true
    }

    fn wants_exit(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl DropdownApp {
    /// Draws a toggle switch inline (44x24 Material 3 style).
    fn draw_toggle_inline(&self, pm: &mut Pixmap, pal: &ShellPalette, x: f32, y: f32, on: bool) {
        let track_w = 44.0f32;
        let track_h = 24.0f32;
        let thumb_r = 10.0f32;
        let thumb_on_x = x + track_w - thumb_r * 2.0 - 2.0;
        let thumb_off_x = x + 2.0;
        let thumb_x = if on { thumb_on_x } else { thumb_off_x };
        let track_bg = if on {
            with_alpha_value(pal.primary(), 0.9)
        } else {
            with_alpha_value(pal.container_highest(), 0.7)
        };
        fill_round_rect(pm, x, y, track_w, track_h, track_h / 2.0, track_bg);
        let thumb_bg = if on {
            pal.color("onPrimary", 0xff101418)
        } else {
            with_alpha_value(pal.fg(), 0.6)
        };
        fill_round_rect(pm, thumb_x, y + 2.0, thumb_r * 2.0, thumb_r * 2.0, thumb_r, thumb_bg);
    }

    /// Adds a hit area for dropdown items.
    fn dd_hit(&mut self, x: f32, y: f32, w: f32, h: f32, action: BarAction) {
        self.hits.push(Hit {
            x,
            y,
            w,
            h,
            key: self.next_key,
            left: action,
            right: BarAction::None,
        });
        self.next_key += 1;
    }
}

/// Spawns the dropdown layer surface.
pub fn spawn(core: Arc<Core>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let opts = dropdown_layer_options();
    run(Box::new(DropdownApp::new(core.clone(), stop.clone())), opts)
        .map_err(|e| eprintln!("dropdown: {e}"))
        .ok();
    std::thread::spawn(move || {
        // The run function blocks until the surface is closed
        // The stop flag is set by the app when an action is performed or ESC is pressed
        std::thread::sleep(std::time::Duration::from_secs(1));
    })
}


