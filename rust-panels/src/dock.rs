//! Configurable bottom dock with pinned and running apps.

use crate::apps;
use crate::config::Config;
use crate::core::{Core, RevWatch};
use crate::draw::{fill_round_rect, stroke_round_rect, Painter};
use crate::palette::ShellPalette;
use crate::system::{self, MangoState};
use crate::ui::*;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::Pixmap;

#[derive(Clone)]
struct DockItem {
    id: String,
    name: String,
    glyph: String,
    pinned: bool,
    clients: Vec<u64>,
}

pub fn dock_height(cfg: &Config) -> u32 {
    let icon = cfg.dock.icon_size as f32;
    let extra = if cfg.dock.magnify { icon * 0.28 } else { 0.0 };
    (icon + 18.0 + extra).ceil() as u32
}

pub fn dock_width(cfg: &Config, count: usize) -> u32 {
    let icon = cfg.dock.icon_size as f32;
    let gap = 8.0;
    let pad = 12.0;
    let n = count.max(1) as f32;
    (n * (icon + gap) - gap + pad * 2.0).ceil().max(84.0) as u32
}

fn build_items(cfg: &Config, mango: &MangoState, apps_list: &[apps::AppEntry]) -> Vec<DockItem> {
    let mut items: Vec<DockItem> = Vec::new();
    let name_for = |id: &str, app: Option<&apps::AppEntry>| -> String {
        if let Some(a) = app {
            a.name.clone()
        } else {
            id.to_string()
        }
    };
    let glyph_for = |id: &str, app: Option<&apps::AppEntry>| -> String {
        if let Some(a) = app {
            apps::app_glyph(a).to_string()
        } else {
            id.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "\u{f009}".into())
        }
    };
    let matches_client = |client_appid: &str, id: &str, app: Option<&apps::AppEntry>| -> bool {
        let ca = client_appid.to_lowercase();
        let low = id.to_lowercase();
        if ca == low {
            return true;
        }
        if let Some(a) = app {
            let aid = a.id.to_lowercase();
            let short = aid.rsplit('.').next().unwrap_or(&aid);
            let cshort = ca.rsplit('.').next().unwrap_or(&ca);
            if aid == ca || short == cshort || ca == short || aid == cshort {
                return true;
            }
            let exec = a.exec.to_lowercase();
            if exec.split_whitespace().next().map(|p| p.rsplit('/').next().unwrap_or(p)).unwrap_or("") == ca {
                return true;
            }
        }
        false
    };
    for pid in &cfg.dock.pinned {
        let app = apps::find_app(apps_list, pid).or_else(|| apps::find_for_appid(apps_list, pid));
        let clients: Vec<u64> = mango
            .clients
            .iter()
            .filter(|c| matches_client(&c.appid, pid, app))
            .map(|c| c.id)
            .collect();
        items.push(DockItem {
            id: pid.clone(),
            name: name_for(pid, app),
            glyph: glyph_for(pid, app),
            pinned: true,
            clients,
        });
    }
    if cfg.dock.show_running {
        let mut seen_ids: Vec<String> = Vec::new();
        for c in &mango.clients {
            if c.appid.is_empty() {
                continue;
            }
            let already = items.iter().any(|it| {
                matches_client(&c.appid, &it.id, apps::find_app(apps_list, &it.id))
            });
            if already {
                continue;
            }
            let key = c.appid.to_lowercase();
            if seen_ids.contains(&key) {
                continue;
            }
            seen_ids.push(key);
            let app = apps::find_for_appid(apps_list, &c.appid);
            let name = app.map(|a| a.name.clone()).unwrap_or_else(|| c.appid.clone());
            let glyph = app
                .map(|a| apps::app_glyph(a).to_string())
                .unwrap_or_else(|| {
                    c.appid
                        .rsplit('.')
                        .next()
                        .and_then(|s| s.chars().next())
                        .map(|ch| ch.to_uppercase().to_string())
                        .unwrap_or_else(|| "\u{f009}".into())
                });
            let clients: Vec<u64> = mango
                .clients
                .iter()
                .filter(|x| x.appid.eq_ignore_ascii_case(&c.appid))
                .map(|x| x.id)
                .collect();
            items.push(DockItem {
                id: c.appid.clone(),
                name,
                glyph,
                pinned: false,
                clients,
            });
        }
    }
    items.truncate(14);
    items
}

fn dock_signature(cfg: &Config) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        cfg.dock.enabled,
        cfg.dock.auto_hide,
        cfg.dock.icon_size,
        cfg.dock.magnify,
        cfg.dock.show_running,
        cfg.dock.opacity,
        cfg.dock.pinned.join(",")
    )
}

struct Hit {
    x: f32,
    w: f32,
}

pub struct DockApp {
    core: Arc<Core>,
    stop: Arc<AtomicBool>,
    watch: RevWatch,
    cfg: Config,
    pal: ShellPalette,
    items: Vec<DockItem>,
    clients_sig: String,
    cfg_sig: String,
    hits: Vec<Hit>,
    hover: Option<usize>,
    expanded: bool,
    last_activity: Instant,
    was_overlay_open: bool,
    surface_w: f32,
    surface_h: f32,
}

impl DockApp {
    /// Rect of the collapsed dock handle (bottom center, 46x5).
    fn collapsed_handle_rect(&self) -> (f32, f32, f32, f32) {
        let w = self.surface_w.max(1.0);
        let hw = 46.0f32;
        let hh = 5.0f32;
        let hx = (w - hw) / 2.0;
        let hy = self.surface_h.max(0.0) - hh - 4.0;
        (hx, hy, hw, hh)
    }

    pub fn new(core: Arc<Core>, stop: Arc<AtomicBool>) -> Self {
        let cfg = core.cfg();
        let pal = core.palette();
        let mango = core.mango.lock().map(|m| m.clone()).unwrap_or_default();
        let apps_list = core.apps();
        let items = build_items(&cfg, &mango, &apps_list);
        let clients_sig = clients_signature(&mango);
        let cfg_sig = dock_signature(&cfg);
        let mode = crate::config::DockAutoHide::parse(&cfg.dock.auto_hide);
        let expanded = !matches!(mode, crate::config::DockAutoHide::Hover);
        Self {
            core,
            stop,
            watch: RevWatch::default(),
            cfg,
            pal,
            items,
            clients_sig,
            cfg_sig,
            hits: Vec::new(),
            hover: None,
            expanded,
            last_activity: Instant::now(),
            was_overlay_open: false,
            surface_w: 0.0,
            surface_h: 0.0,
        }
    }

    fn has_fullscreen_client(&self) -> bool {
        let mango = self.core.mango.lock().map(|m| m.clone()).unwrap_or_default();
        mango.clients.iter().any(|c| c.fullscreen)
    }

    fn click(&mut self, idx: usize, button: u32) {
        let Some(item) = self.items.get(idx).cloned() else { return };
        let mango = self.core.mango.lock().map(|m| m.clone()).unwrap_or_default();
        match button {
            0x111 => {
                // Right click: close all clients of this item.
                for id in &item.clients {
                    system::mmsg_dispatch(&format!("killclient,client,{id}"));
                }
            }
            0x112 => {
                self.launch(&item);
            }
            _ => {
                if let Some(id) = item.clients.iter().rev().next().copied() {
                    let _ = mango;
                    system::mmsg_dispatch(&format!("focusid,client,{id}"));
                } else {
                    self.launch(&item);
                }
            }
        }
        self.last_activity = Instant::now();
        self.expanded = true;
    }

    fn launch(&self, item: &DockItem) {
        let apps_list = self.core.apps();
        if let Some(app) = apps::find_app(&apps_list, &item.id)
            .or_else(|| apps::find_for_appid(&apps_list, &item.id))
        {
            let _ = apps::launch_app(app, &self.cfg.launcher.terminal);
        } else {
            let _ = apps::shell_command(&item.id);
        }
    }
}

fn clients_signature(m: &MangoState) -> String {
    let mut ids: Vec<String> = m.clients.iter().map(|c| format!("{}:{}", c.appid, c.id)).collect();
    ids.sort();
    ids.join(",")
}

impl crate::shell::App for DockApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        if matches!(
            crate::config::DockAutoHide::parse(&self.cfg.dock.auto_hide),
            crate::config::DockAutoHide::Fullscreen
        ) && self.has_fullscreen_client()
        {
            // Mode "fullscreen": keep the dock hidden while a fullscreen
            // window exists.
            return;
        }
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        self.surface_w = w;
        self.surface_h = h;
        let pal = &self.pal;
        let cfg = &self.cfg;
        let icon = cfg.dock.icon_size as f32;
        let gap = 8.0f32;
        let radius = (h / 2.0).min(24.0);

        if matches!(crate::config::DockAutoHide::parse(&cfg.dock.auto_hide), crate::config::DockAutoHide::Hover) && !self.expanded {
            // Collapsed handle.
            let hw = 46.0f32;
            let hh = 5.0f32;
            let hx = (w - hw) / 2.0;
            let hy = h - hh - 4.0;
            fill_round_rect(pm, hx, hy, hw, hh, hh / 2.0, with_alpha_value(pal.primary(), 0.55));
            self.hits.push(Hit { x: hx, w: hw });
            return;
        }

        let bg = with_alpha_value(
            mix(pal.bg_strong(), pal.surface(), 0.35),
            cfg.dock.opacity.clamp(0.25, 1.0),
        );
        fill_round_rect(pm, 0.0, 0.0, w, h, radius, bg);
        stroke_round_rect(pm, 0.5, 0.5, w - 1.0, h - 1.0, radius, 1.0, pal.border());

        let n = self.items.len();
        if n == 0 {
            draw_text_center(painter, pm, w / 2.0, h / 2.0 - 7.0, "Dock vazio", 11.0, pal.dim());
            return;
        }
        let total_w = n as f32 * (icon + gap) - gap;
        let start_x = (w - total_w) / 2.0;
        let cy = h / 2.0;

        for (i, item) in self.items.iter().enumerate() {
            let cell_x = start_x + i as f32 * (icon + gap);
            let hovered = self.hover == Some(i);
            self.hits.push(Hit { x: cell_x, w: icon + gap });
            // Magnification factor based on distance to hovered item.
            let mut scale = 1.0f32;
            if cfg.dock.magnify && self.expanded {
                if let Some(hv) = self.hover {
                    let d = (i as i32 - hv as i32).abs();
                    scale = match d {
                        0 => 1.26,
                        1 => 1.12,
                        2 => 1.04,
                        _ => 1.0,
                    };
                }
            }
            let sz = icon * scale;
            let ix = cell_x + (icon - sz) / 2.0;
            let iy = cy - sz / 2.0 - if scale > 1.0 { (sz - icon) * 0.35 } else { 0.0 };

            // Tile background: soft surface pill, tinted when running.
            let base_tile = with_alpha_value(mix(pal.surface(), pal.soft(), 0.5), 0.92);
            let tile_bg = if hovered {
                mix(base_tile, pal.primary(), 0.18)
            } else if !item.clients.is_empty() {
                mix(base_tile, pal.primary(), 0.12)
            } else {
                base_tile
            };
            let tile_r = (sz * 0.28).max(4.0);
            fill_round_rect(pm, ix, iy, sz, sz, tile_r, tile_bg);
            stroke_round_rect(
                pm,
                ix + 0.5,
                iy + 0.5,
                sz - 1.0,
                sz - 1.0,
                tile_r,
                1.0,
                if item.clients.is_empty() { pal.border() } else { with_alpha_value(pal.primary(), 0.55) },
            );
            let glyph_color = if item.clients.is_empty() { pal.dim() } else { pal.fg() };
            draw_icon_box(painter, pm, ix + sz / 2.0, iy + sz / 2.0 + 0.5, &item.glyph, sz * 0.46, glyph_color);

            // Running indicator or pinned dot.
            let dot_y = iy + sz + 2.0;
            if !item.clients.is_empty() {
                fill_round_rect(pm, cell_x + icon / 2.0 - 3.0, dot_y, 6.0, 3.0, 1.5, pal.primary());
            } else if item.pinned {
                fill_round_rect(pm, cell_x + icon / 2.0 - 1.5, dot_y + 1.0, 3.0, 2.0, 1.0, with_alpha_value(pal.dim(), 0.7));
            }
            let _ = item.name;
        }
    }

    fn pointer_motion_dirty(&mut self, x: f64, _y: f64) -> bool {
        let x = x as f32;
        let y = _y as f32;
        self.last_activity = Instant::now();
        if matches!(crate::config::DockAutoHide::parse(&self.cfg.dock.auto_hide), crate::config::DockAutoHide::Hover) && !self.expanded {
            // Only the collapsed handle (bottom center) expands the dock.
            let (hx, hy, hw, hh) = self.collapsed_handle_rect();
            if x >= hx && x <= hx + hw && y >= hy && y <= hy + hh {
                self.expanded = true;
                return true;
            }
            return false;
        }
        let mut found = None;
        for (i, hit) in self.hits.iter().enumerate() {
            if x >= hit.x && x <= hit.x + hit.w {
                found = Some(i);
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
        let x = x as f32;
        let y = y as f32;
        self.last_activity = Instant::now();
        if matches!(crate::config::DockAutoHide::parse(&self.cfg.dock.auto_hide), crate::config::DockAutoHide::Hover) && !self.expanded {
            let (hx, hy, hw, hh) = self.collapsed_handle_rect();
            if x >= hx && x <= hx + hw && y >= hy && y <= hy + hh {
                self.expanded = true;
            }
            return;
        }
        let idx = self
            .hits
            .iter()
            .position(|h| x >= h.x && x <= h.x + h.w);
        if let Some(i) = idx {
            self.click(i, button);
        }
    }

    fn poll(&mut self) -> bool {
        if self.watch.changed(&self.core) {
            let cfg = self.core.cfg();
            let sig = dock_signature(&cfg);
            if sig != self.cfg_sig || !cfg.dock.enabled {
                // Layout/behaviour changed: supervisor recreates the surface.
                self.stop.store(true, Ordering::Relaxed);
                return false;
            }
            self.cfg = cfg;
            self.pal = self.core.palette();
            let mango = self.core.mango.lock().map(|m| m.clone()).unwrap_or_default();
            let csig = clients_signature(&mango);
            let sig_pins: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
            if csig != self.clients_sig {
                // Running apps changed: rebuild item list; width might change,
                // so let the supervisor recreate the surface.
                let apps_list = self.core.apps();
                let new_items = build_items(&self.cfg, &mango, &apps_list);
                let new_ids: Vec<String> = new_items.iter().map(|i| i.id.clone()).collect();
                if new_ids != sig_pins {
                    self.stop.store(true, Ordering::Relaxed);
                    return false;
                }
                self.items = new_items;
                self.clients_sig = csig;
                return true;
            }
        }
        let overlay = self.core.overlay_open();
        if overlay != self.was_overlay_open {
            self.was_overlay_open = overlay;
            return true;
        }
        if matches!(crate::config::DockAutoHide::parse(&self.cfg.dock.auto_hide), crate::config::DockAutoHide::Hover) && self.expanded && !overlay {
            if self.last_activity.elapsed().as_secs_f32() > 4.0 {
                self.expanded = false;
                self.hover = None;
                return true;
            }
        }
        false
    }

    fn visible(&self) -> bool {
        if !self.cfg.dock.enabled || self.core.overlay_open() {
            return false;
        }
        if matches!(
            crate::config::DockAutoHide::parse(&self.cfg.dock.auto_hide),
            crate::config::DockAutoHide::Fullscreen
        ) && self.has_fullscreen_client()
        {
            return false;
        }
        true
    }


    fn wants_exit(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.core.quitting()
    }
}

pub fn spawn(core: Arc<Core>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let cfg = core.cfg();
    let app = DockApp::new(core, stop);
    let count = app.items.len();
    let mode = crate::config::DockAutoHide::parse(&cfg.dock.auto_hide);
    let layer = match mode {
        crate::config::DockAutoHide::Overlay => Layer::Overlay,
        crate::config::DockAutoHide::Below => Layer::Bottom,
        _ => Layer::Top,
    };
    // Overlay/below modes float above/below the windows: no exclusive zone.
    let ez = if matches!(mode, crate::config::DockAutoHide::Overlay | crate::config::DockAutoHide::Below) {
        0
    } else {
        dock_height(&cfg) as i32
    };
    let opts = crate::shell::LayerOptions {
        namespace: "infinite-shell-dock",
        width: dock_width(&cfg, count),
        height: dock_height(&cfg),
        anchor: Anchor::BOTTOM,
        layer,
        margin_top: 0,
        margin_right: 0,
        margin_bottom: 10,
        margin_left: 0,
        keyboard: KeyboardInteractivity::None,
        exclusive_zone: ez,
    };
    std::thread::Builder::new()
        .name("dock".into())
        .spawn(move || {
            if let Err(e) = crate::shell::run(Box::new(app), opts) {
                eprintln!("infinite-shell dock: {e}");
            }
        })
        .expect("spawn dock thread")
}
