//! Top bar with floating islands, attached, compact and frame modes.

use crate::core::{local_time, Core, LocalTime, RevWatch};
use crate::draw::{fill_round_rect, stroke_round_rect, Painter};
use crate::mpris::{MprisCmd, MprisState};
use crate::palette::ShellPalette;
use crate::profile;
use crate::system::{self, MangoState, SystemState};
use crate::ui::*;
use crate::weather::WeatherData;
use crate::dropdown::{DropdownApp, dropdown_layer_options};
use crate::config::Config;
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tiny_skia::Pixmap;

pub fn bar_metrics(cfg: &Config) -> (u32, i32, i32, i32) {
    // (height, margin_top, margin_side, exclusive_zone)
    let base = if cfg.bar.height > 0 {
        cfg.bar.height.clamp(22, 64) as i32
    } else {
        match cfg.bar.mode.as_str() {
            "compact" => 28,
            _ => 36,
        }
    };
    let mut ez = 0;
    match cfg.bar.mode.as_str() {
        "attached" => ez = base,
        "frame" => ez = base + 10,
        _ => {}
    }
    if cfg.bar.zone_enabled {
        // Percentage (0-100) of the bar height used for the exclusive zone.
        let pct = (cfg.bar.zone_pct.clamp(0.0, 100.0) / 100.0).min(1.0);
        ez = (base as i64 * (pct * 100.0).round() as i64 / 100).max(0) as i32;
    }
    match cfg.bar.mode.as_str() {
        "attached" => (base as u32, 0, 0, ez),
        "compact" => (base as u32, 6, 12, 0),
        "frame" => (base as u32, 10, 10, ez),
        _ => (base as u32, 8, 8, ez),
    }
}

pub fn bar_layer_options(cfg: &Config) -> crate::shell::LayerOptions {
    let (h, mt, ms, ez) = bar_metrics(cfg);
    crate::shell::LayerOptions {
        namespace: "infinite-shell-bar",
        width: 0,
        height: h,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        layer: Layer::Top,
        margin_top: mt,
        margin_right: ms,
        margin_bottom: 0,
        margin_left: ms,
        keyboard: KeyboardInteractivity::None,
        exclusive_zone: ez,
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum BarAction {
    OpenTab(usize),
    Launcher,
    Launch(String),
    ViewTag(u32),
    Focus(u64),
    ToggleMute,
    ToggleWifi,
    ToggleBt,
    VolumeDelta(i32),
    PlayPause,
    Next,
    Prev,
    Lock,
    PowerMode,
    LightMode,
    QuickControls,
    SetPowerMode(String),
    None,
}

#[derive(Clone)]
pub struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub key: usize,
    pub left: BarAction,
    pub right: BarAction,
}

struct Snap {
    core: Arc<Core>,
    cfg: Config,
    pal: ShellPalette,
    sys: SystemState,
    mango: MangoState,
    mpris: MprisState,
    weather: WeatherData,
    lyrics: crate::lyrics::Lyrics,
    time: LocalTime,
    custom_defs: Vec<(String, char, usize)>,
    custom_out: Vec<(String, String)>,
}

impl Snap {
    fn new(core: Arc<Core>, cfg: Config, pal: ShellPalette) -> Self {
        let sys = core.system.lock().map(|s| s.clone()).unwrap_or_default();
        let mango = core.mango.lock().map(|m| m.clone()).unwrap_or_default();
        let mpris = core.mpris.lock().map(|m| m.clone()).unwrap_or_default();
        let weather = core.weather.snapshot();
        let lyrics = core.lyrics();
        let custom_defs: Vec<(String, char, usize)> = core
            .custom_widgets()
            .into_iter()
            .map(|w| (w.id.clone(), w.glyph_char(), w.max_chars))
            .collect();
        let mut custom_out = Vec::new();
        for (id, _, _) in &custom_defs {
            if let Some(o) = core.custom_output(id.as_str()) {
                custom_out.push((id.clone(), o));
            }
        }
        Self {
            core,
            cfg,
            pal,
            sys,
            mango,
            mpris,
            weather,
            lyrics,
            time: local_time(),
            custom_defs,
            custom_out,
        }
    }
    fn custom(&self, id: &str) -> Option<&str> {
        self.custom_out
            .iter()
            .find(|(k, _)| k == id)
            .map(|(_, v)| v.as_str())
    }
}

pub struct BarApp {
    core: Arc<Core>,
    stop: Arc<AtomicBool>,
    watch: RevWatch,
    cfg: Config,
    pal: ShellPalette,
    hits: Vec<Hit>,
    hover: Option<usize>,
    next_key: usize,
    last_cava: Vec<f32>,
    cava_was_active: bool,

    dropdown_handle: Option<std::thread::JoinHandle<()>>,
    dropdown_stop: Option<Arc<AtomicBool>>,
}

impl BarApp {
    pub fn new(core: Arc<Core>, stop: Arc<AtomicBool>) -> Self {
        let cfg = core.cfg();
        let pal = core.palette();
        Self {
            core,
            stop,
            watch: RevWatch::default(),
            cfg,
            pal,
            hits: Vec::new(),
            hover: None,
            next_key: 1,
            last_cava: Vec::new(),
            cava_was_active: false,
            dropdown_handle: None,
            dropdown_stop: None,
        }
    }

    fn perform(&mut self, action: &BarAction) {
        match action {
            BarAction::OpenTab(t) => self.core.open_overlay(Some(*t), false),
            BarAction::Launcher => {
                let _ = crate::launcher::toggle();
            }
            BarAction::QuickControls => {
                self.toggle_dropdown();
            }
            BarAction::SetPowerMode(m) => {
                self.core.set_power_mode(m);
            }
            BarAction::Launch(id) => {
                let apps = self.core.apps();
                if let Some(app) = crate::apps::find_app(&apps, id)
                    .or_else(|| crate::apps::find_for_appid(&apps, id))
                {
                    let _ = crate::apps::launch_app(app, &self.cfg.launcher.terminal);
                } else {
                    let _ = crate::apps::shell_command(id);
                }
            }
            BarAction::ViewTag(tag) => {
                system::mmsg_dispatch(&format!("view,{tag},0"));
            }
            BarAction::Focus(id) => {
                system::mmsg_dispatch(&format!("focusid,client,{id}"));
            }
            BarAction::ToggleMute => {
                let _ = system::toggle_mute();
            }
            BarAction::ToggleWifi => {
                let _ = system::toggle_wifi();
            }
            BarAction::ToggleBt => {
                let _ = system::toggle_bluetooth();
            }
            BarAction::VolumeDelta(d) => {
                let cur = self.core.system.lock().map(|s| s.volume).unwrap_or(50) as i32;
                let v = (cur + d).clamp(0, 100) as u8;
                let _ = system::set_volume(v);
            }
            BarAction::PlayPause => {
                let _ = self.core.mpris_tx.send(MprisCmd::PlayPause);
            }
            BarAction::Next => {
                let _ = self.core.mpris_tx.send(MprisCmd::Next);
            }
            BarAction::Prev => {
                let _ = self.core.mpris_tx.send(MprisCmd::Previous);
            }
            BarAction::Lock => crate::core::spawn_lock_screen(),
            BarAction::PowerMode => {
                let cur = self.cfg.power.mode.as_str();
                let next = match cur {
                    "economy" => "balanced",
                    "balanced" => "performance",
                    _ => "economy",
                };
                self.core.set_power_mode(next);
            }
            BarAction::LightMode => {
                let cur = self.cfg.power.light_mode.as_str();
                let next = match cur {
                    "normal" => "light",
                    "light" => "ultra",
                    _ => "normal",
                };
                self.core.set_light_mode(next);
            }
            BarAction::None => {}
        }
    }

    fn toggle_dropdown(&mut self) {
        if let Some(handle) = self.dropdown_handle.take() {
            // Dropdown is open, close it
            if let Some(stop) = self.dropdown_stop.take() {
                stop.store(true, Ordering::Relaxed);
            }
            let _ = handle.join();
        } else {
            // Dropdown is closed, open it
            let stop = Arc::new(AtomicBool::new(false));
            self.dropdown_stop = Some(stop.clone());
            let core = self.core.clone();
            let handle = crate::dropdown::spawn(core, stop);
            self.dropdown_handle = Some(handle);
        }
    }

    fn hit_add(
        &mut self,
        drawn: bool,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        key: usize,
        left: BarAction,
        right: BarAction,
    ) {
        if drawn && (!matches!(left, BarAction::None) || !matches!(right, BarAction::None)) {
            self.hits.push(Hit { x, y, w, h, key, left, right });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget(
        &mut self,
        painter: &mut Painter,
        mut pm: Option<&mut Pixmap>,
        s: &Snap,
        id: &str,
        x: f32,
        y: f32,
        h: f32,
        key: usize,
    ) -> f32 {
        let pal = &s.pal;
        let size = (s.cfg.general.font_size * 0.95).clamp(10.0, 15.0);
        let small = (size - 1.5).max(8.5);
        let cy = y + h / 2.0;
        let hovered = self.hover == Some(key);
        let dim = pal.dim();
        let fg = pal.fg();
        let ipad = 7.0;
        let mut drawn = false;

        // Widgets draw inside a region starting at x with a leading pad.
        let cx = x + ipad;
        let content_w: f32;

        let measure_icon_text = |painter: &mut Painter, glyph: &str, icon_sz: f32, text: &str, tsz: f32| -> f32 {
            painter.text_width(glyph, icon_sz) + 5.0 + painter.text_width(text, tsz)
        };

        let mut action_left = BarAction::None;
        let mut action_right = BarAction::None;

        match id {
            "launcher" => {
                content_w = 20.0;
                action_left = BarAction::Launcher;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    if hovered {
                        fill_round_rect(p, cx - 4.0, cy - 13.0, 28.0, 26.0, 13.0, pal.hover());
                    }
                    draw_icon_box(painter, p, cx + 10.0, cy, ICON_LAUNCHER, size + 2.0, pal.primary());
                }
            }
            "workspaces" => {
                let tags: &[system::TagInfo] = &s.mango.tags;
                if tags.is_empty() {
                    // Still show tags 1-9 so the widget remains useful before Mango reports.
                    let count = 9u32;
                    let cell = 20.0f32;
                    content_w = count as f32 * cell;
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        for i in 0..count {
                            let tx = cx + i as f32 * cell;
                            let active = (i + 1) == s.mango.active_tag.max(1);
                            if active {
                                fill_round_rect(p, tx + 1.0, cy - 11.0, cell - 2.0, 22.0, 11.0, pal.primary());
                            }
                            let c = if active { pill_text_color(pal, true) } else { dim };
                            draw_text_center(painter, p, tx + cell / 2.0, cy - 7.5, &(i + 1).to_string(), size - 0.5, c);
                            let tag = i + 1;
                            self.hits.push(Hit {
                                x: tx, y, w: cell, h, key: 1_000_000 + key * 100 + i as usize,
                                left: BarAction::ViewTag(tag), right: BarAction::None,
                            });
                        }
                    }
                } else {
                    let cell = 21.0f32;
                    content_w = tags.len() as f32 * cell;
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        for (i, t) in tags.iter().enumerate() {
                            let tx = cx + i as f32 * cell;
                            let active = t.active || (t.index == s.mango.active_tag);
                            if active {
                                fill_round_rect(p, tx + 1.0, cy - 11.0, cell - 2.0, 22.0, 11.0, pal.primary());
                            }
                            let c = if active {
                                pill_text_color(pal, true)
                            } else if t.urgent {
                                pal.error()
                            } else {
                                dim
                            };
                            let label = if t.index > 0 { t.index.to_string() } else { (i + 1).to_string() };
                            draw_text_center(painter, p, tx + cell / 2.0, cy - 7.5, &label, size - 0.5, c);
                            if t.client_count > 0 && !active {
                                fill_round_rect(p, tx + cell / 2.0 - 1.5, cy + 8.5, 3.0, 3.0, 1.5, pal.primary());
                            }
                            self.hits.push(Hit {
                                x: tx, y, w: cell, h, key: 1_000_000 + key * 100 + i,
                                left: BarAction::ViewTag(t.index.max(1)), right: BarAction::None,
                            });
                        }
                    }
                }
            }
            "window" => {
                let title = s.mango.active_title.trim();
                if title.is_empty() {
                    return 0.0;
                }
                let txt = fit_text(painter, title, small + 0.5, 190.0);
                content_w = painter.text_width(ICON_DESKTOP, size - 0.5) + 6.0 + painter.text_width(&txt, small + 0.5);
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let c = if hovered { fg } else { dim };
                    let mut px = cx;
                    px += painter.text(p, px, cy + painter.ascent(size - 0.5) * 0.35, ICON_DESKTOP, size - 0.5, dim);
                    px += 6.0;
                    painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, c);
                    if s.mango.active_id != 0 {
                        let _ = hovered;
                    }
                }
            }
            "music" => {
                let has = s.mpris.has_track();
                let compact = h < 32.5;
                if !has {
                    let txt = "Sem música";
                    content_w = painter.text_width(ICON_MUSIC, size) + 6.0 + painter.text_width(txt, small);
                    action_left = BarAction::None;
                    action_right = BarAction::PlayPause;
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        let mut px = cx;
                        px += painter.text(p, px, cy + painter.ascent(size) * 0.35, ICON_MUSIC, size, dim);
                        px += 6.0;
                        painter.text(p, px, cy + painter.ascent(small) * 0.35, txt, small, dim);
                    }
                } else {
                    let max_w = 340.0f32;
                    let player_name = s.mpris.player_name();
                    let title = format!(
                        "{} — {}",
                        if s.mpris.title.is_empty() { "Desconhecido" } else { &s.mpris.title },
                        if s.mpris.artist.is_empty() { player_name.as_str() } else { &s.mpris.artist }
                    );
                    let pos = s.mpris.position_now_us();
                    let lyric = if s.cfg.music.show_lyrics {
                        if let Some(text) = s.lyrics.current_text(pos) {
                            text.trim().to_string()
                        } else if s.lyrics.instrumental {
                            "♪ instrumental".to_string()
                        } else if s.lyrics.loading {
                            "carregando letra…".to_string()
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    let top = fit_text(painter, &title, small + 0.5, max_w);
                    let bottom = if lyric.is_empty() { String::new() } else { fit_text(painter, &lyric, small - 1.0, max_w) };
                    let text_w = painter
                        .text_width(&top, small + 0.5)
                        .max(if bottom.is_empty() { 0.0 } else { painter.text_width(&bottom, small - 1.0) });
                    content_w = painter.text_width(ICON_MUSIC, size) + 6.0 + text_w;
                    action_left = BarAction::None;
                    action_right = BarAction::PlayPause;
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        let iw = painter.text(p, cx, cy + painter.ascent(size) * 0.35, ICON_MUSIC, size, pal.primary());
                        let tx = cx + iw + 6.0;
                        if compact || bottom.is_empty() {
                            painter.text(p, tx, cy - painter.ascent(small - 0.5) * 0.35, &top, small + 0.5, fg);
                        } else {
                            painter.text(p, tx, cy - 2.5, &top, small + 0.5, fg);
                            painter.text(p, tx, cy + 11.5, &bottom, small - 1.0, pal.primary());
                        }
                    }
                }
            }
            "system" => {
                let txt = format!("{:.0}%  RAM {:.0}%", s.sys.cpu, s.sys.memory_percent);
                content_w = measure_icon_text(painter, "\u{f2db}", size - 0.5, &txt, small + 0.5);
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    px += painter.text(p, px, cy + painter.ascent(size - 0.5) * 0.35, "\u{f2db}", size - 0.5, pal.primary());
                    px += 5.0;
                    painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, fg);
                }
            }
            "volume" => {
                let glyph = if s.sys.muted { ICON_MUTE } else if s.sys.volume == 0 { ICON_MUTE } else { ICON_VOLUME };
                let txt = format!("{}%", s.sys.volume);
                content_w = measure_icon_text(painter, glyph, size, &txt, small + 0.5);
                action_left = BarAction::None;
                action_right = BarAction::ToggleMute;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    let c = if s.sys.muted { dim } else { fg };
                    px += painter.text(p, px, cy + painter.ascent(size) * 0.35, glyph, size, pal.primary());
                    px += 5.0;
                    painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, c);
                }
            }
            "network" => {
                let (glyph, txt) = if s.sys.wifi.connected {
                    let ssid = s.sys.wifi.ssid.clone().unwrap_or_else(|| "Wi-Fi".into());
                    (ICON_WIFI, fit_text(painter, &ssid, small + 0.5, 130.0))
                } else if s.sys.ethernet {
                    (ICON_GLOBE, "Ethernet".to_string())
                } else {
                    (ICON_WIFI, "Sem rede".to_string())
                };
                content_w = measure_icon_text(painter, glyph, size, &txt, small + 0.5);
                action_left = BarAction::None;
                action_right = BarAction::ToggleWifi;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    let c = if s.sys.wifi.connected || s.sys.ethernet { pal.primary() } else { dim };
                    px += painter.text(p, px, cy + painter.ascent(size) * 0.35, glyph, size, c);
                    px += 5.0;
                    painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, fg);
                }
            }
            "battery" => {
                if let Some(b) = &s.sys.battery {
                    let glyph = battery_glyph(b.capacity, b.status.to_lowercase().contains("charg"));
                    let txt = format!("{}%", b.capacity);
                    content_w = measure_icon_text(painter, glyph, size, &txt, small + 0.5);
                    action_left = BarAction::None;
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        let c = if b.capacity <= 15 { pal.error() } else { pal.primary() };
                        let mut px = cx;
                        px += painter.text(p, px, cy + painter.ascent(size) * 0.35, glyph, size, c);
                        px += 5.0;
                        painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, fg);
                    }
                } else {
                    return 0.0;
                }
            }
            "clock" => {
                let txt = format!("{:02}:{:02}", s.time.hour, s.time.min);
                let date = format!("{} {:02}", ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"].get(s.time.weekday.clamp(0, 6) as usize).unwrap_or(&""), s.time.day);
                content_w = painter.text_width(&txt, size + 0.5) + 7.0 + painter.text_width(&date, small - 0.5);
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    px += painter.text(p, px, cy + painter.ascent(size + 0.5) * 0.35, &txt, size + 0.5, fg);
                    px += 7.0;
                    painter.text(p, px, cy + painter.ascent(small - 0.5) * 0.4, &date, small - 0.5, dim);
                }
            }
            "weather" => {
                if let Some(err) = &s.weather.error {
                    if s.weather.fetched_epoch == 0 {
                        let _ = err;
                        return 0.0;
                    }
                }
                let glyph = weather_glyph(s.weather.code);
                let txt = format!("{:.0}°C", s.weather.temp_c);
                content_w = measure_icon_text(painter, glyph, size, &txt, small + 0.5);
                action_left = BarAction::None;
                action_right = BarAction::OpenTab(0);
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    px += painter.text(p, px, cy + painter.ascent(size) * 0.35, glyph, size, pal.primary());
                    px += 5.0;
                    painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, fg);
                }
            }
            "profile" => {
                let name_cfg = s.cfg.profile.name.clone();
                let name = profile::display_name(&name_cfg);
                let init = profile::initial_of(&name);
                let txt = fit_text(painter, &name, small + 0.5, 90.0);
                content_w = 14.0 + 7.0 + painter.text_width(&txt, small + 0.5) + 6.0;
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    fill_round_rect(p, cx - 1.0, cy - 7.0, 14.0, 14.0, 7.0, pal.primary());
                    draw_text_center(painter, p, cx + 6.0, cy - 5.5, &init, small - 0.5, pal.color("onPrimary", 0xff101418));
                    painter.text(p, cx + 18.0, cy + painter.ascent(small + 0.5) * 0.35, &txt, small + 0.5, fg);
                }
            }
            "palette" => {
                content_w = 18.0;
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    if hovered {
                        fill_round_rect(p, cx - 4.0, cy - 13.0, 26.0, 26.0, 13.0, pal.hover());
                    }
                    fill_round_rect(p, cx + 1.0, cy - 8.0, 16.0, 16.0, 8.0, pal.primary());
                    stroke_round_rect(p, cx + 1.0, cy - 8.0, 16.0, 16.0, 8.0, 1.5, pal.color("onPrimary", 0xff101418));
                }
            }
            "power" => {
                let (glyph, label) = match s.sys.power_mode.as_str() {
                    "economy" => (ICON_LEAF, "Eco"),
                    "performance" => (ICON_ROCKET, "Perf"),
                    _ => (ICON_BOLT, "Bal"),
                };
                content_w = measure_icon_text(painter, glyph, size - 0.5, label, small);
                action_left = BarAction::None;
                action_right = BarAction::PowerMode;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let mut px = cx;
                    px += painter.text(p, px, cy + painter.ascent(size - 0.5) * 0.35, glyph, size - 0.5, pal.tertiary());
                    px += 5.0;
                    painter.text(p, px, cy + painter.ascent(small) * 0.35, label, small, fg);
                }
            }
            "cava" => {
                let bars = s.core.cava.bars();
                let n = 9usize;
                let bw = 3.0f32;
                let gap = 2.0f32;
                content_w = n as f32 * (bw + gap) - gap;
                action_left = BarAction::None;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    let max_h = (h * 0.5).max(8.0);
                    for i in 0..n {
                        let idx = (i * bars.len() / n).min(bars.len().saturating_sub(1));
                        let v = bars.get(idx).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                        let bh = (2.0 + v * (max_h - 2.0)).max(2.0);
                        fill_round_rect(
                            p,
                            cx + i as f32 * (bw + gap),
                            cy + max_h / 2.0 - bh,
                            bw,
                            bh,
                            bw / 2.0,
                            with_alpha_value(pal.primary(), 0.55 + v * 0.45),
                        );
                    }
                }
            }
            "controls" => {
                content_w = 24.0;
                action_left = BarAction::QuickControls;
                if let Some(p) = pm.as_deref_mut() {
                    drawn = true;
                    if hovered {
                        fill_round_rect(p, cx - 4.0, cy - 13.0, 32.0, 26.0, 13.0, pal.hover());
                    }
                    draw_icon_box(painter, p, cx + 12.0, cy, ICON_COGS, size + 1.0, pal.primary());
                }
            }
            other => {
                if let Some((_, glyph, max_chars)) = s.custom_defs.iter().find(|(id, _, _)| id == other) {
                    let val = s.custom(other).unwrap_or("");
                    let val = fit_text(painter, val, small + 0.5, (*max_chars as f32) * (small * 0.62));
                    let g = glyph.to_string();
                    content_w = painter.text_width(&g, size - 0.5) + 5.0 + painter.text_width(&val, small + 0.5);
                    if let Some(p) = pm.as_deref_mut() {
                        drawn = true;
                        let mut px = cx;
                        px += painter.text(p, px, cy + painter.ascent(size - 0.5) * 0.35, &g, size - 0.5, pal.primary());
                        px += 5.0;
                        painter.text(p, px, cy + painter.ascent(small + 0.5) * 0.35, &val, small + 0.5, fg);
                    }
                } else {
                    return 0.0;
                }
            }
        }

        if content_w <= 0.0 {
            return 0.0;
        }
        let total = content_w + ipad * 2.0;
        self.hit_add(drawn, x, y, total, h, key, action_left, action_right);
        total
    }

    fn draw_inner(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        self.next_key = 1;
        let snap = Snap::new(self.core.clone(), self.cfg.clone(), self.pal.clone());
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        let pal = &snap.pal;
        let mode = snap.cfg.bar.mode.as_str();
        let pad_x = match mode {
            "attached" | "compact" => 12.0,
            _ => 8.0,
        };
        let radii = snap.cfg.bar.radius.min(h / 2.0).max(0.0);
        let bg = with_alpha_value(
            mix(pal.bg_strong(), pal.surface(), 0.35),
            snap.cfg.bar.opacity.clamp(0.25, 1.0),
        );
        let island_pad = pad_x;

        let left_ids: Vec<String> = snap.cfg.slot("left").to_vec();
        let center_ids: Vec<String> = snap.cfg.slot("center").to_vec();
        let right_ids: Vec<String> = snap.cfg.slot("right").to_vec();

        let measure = |this: &mut Self, painter: &mut Painter, ids: &[String]| -> f32 {
            let mut total = 0.0;
            for id in ids {
                let key = this.next_key;
                this.next_key += 1;
                total += this.draw_widget(painter, None, &snap, id, 0.0, 0.0, h, key);
            }
            total
        };
        let left_w = measure(self, painter, &left_ids);
        let center_w = measure(self, painter, &center_ids);
        let right_w = measure(self, painter, &right_ids);
        self.next_key = 1;

        if mode == "attached" {
            fill_round_rect(pm, 0.0, 0.0, w, h, 0.0, bg);
            fill_round_rect(pm, 0.0, h - 1.0, w, 1.0, 0.0, pal.border());
        } else if mode == "compact" {
            fill_round_rect(pm, 0.0, 0.0, w, h, radii, bg);
            stroke_round_rect(pm, 0.5, 0.5, w - 1.0, h - 1.0, radii, 1.0, pal.border());
        }

        if mode == "frame" {
            // Frame mode: one full-width bar with concise rounded corners,
            // like the Noctalia bar (no per-lane island boxes).
            fill_round_rect(pm, 0.0, 0.0, w, h, radii, bg);
            stroke_round_rect(pm, 0.5, 0.5, w - 1.0, h - 1.0, radii, 1.0, pal.border());
        }
        if mode == "floating" || mode == "frame" || mode == "compact" {
            let gap = 8.0f32;
            let left_total = if left_w > 0.0 { left_w + island_pad * 2.0 } else { 0.0 };
            let center_total = if center_w > 0.0 { center_w + island_pad * 2.0 } else { 0.0 };
            let right_total = if right_w > 0.0 { right_w + island_pad * 2.0 } else { 0.0 };
            let (l_x, c_x, r_x) = if mode == "compact" {
                let cx = ((w - (center_w + island_pad * 2.0)) / 2.0).max(left_total + gap);
                (0.0, cx, (w - right_total).max(0.0))
            } else {
                let cx = (w - center_total) / 2.0;
                let rx = (w - right_total).max(0.0);
                if mode != "frame" {
                    if left_total > 0.0 {
                        fill_round_rect(pm, 0.0, 0.0, left_total, h, radii, bg);
                        stroke_round_rect(pm, 0.5, 0.5, left_total - 1.0, h - 1.0, radii, 1.0, pal.border());
                    }
                    if center_total > 0.0 {
                        fill_round_rect(pm, cx, 0.0, center_total, h, radii, bg);
                        stroke_round_rect(pm, cx + 0.5, 0.5, center_total - 1.0, h - 1.0, radii, 1.0, pal.border());
                    }
                    if right_total > 0.0 {
                        fill_round_rect(pm, rx, 0.0, right_total, h, radii, bg);
                        stroke_round_rect(pm, rx + 0.5, 0.5, right_total - 1.0, h - 1.0, radii, 1.0, pal.border());
                    }
                }
                (0.0, cx, rx)
            };
            let mut cx = l_x + if mode == "compact" { pad_x } else { island_pad };
            for id in &left_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
            let mut cx = c_x + if mode == "compact" { island_pad } else { island_pad };
            for id in &center_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
            let mut cx = r_x + if mode == "compact" { pad_x } else { island_pad };
            for id in &right_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
        } else {
            let mut cx = 0.0 + island_pad;
            for id in &left_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
            let mut cx = ((w - center_w - island_pad * 2.0) / 2.0).max(left_w + 12.0);
            for id in &center_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
            let mut cx = (w - right_w - island_pad * 2.0).max(0.0);
            for id in &right_ids {
                let key = self.next_key;
                self.next_key += 1;
                cx += self.draw_widget(painter, Some(pm), &snap, id, cx, 0.0, h, key);
            }
        }
    }


}

impl crate::shell::App for BarApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.draw_inner(painter, pm);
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
        self.perform(&action);
    }

    fn pointer_axis_dirty(&mut self, dx: f64, dy: f64) -> bool {
        if dy == 0.0 && dx == 0.0 {
            return false;
        }
        let hover = self.hover;
        if let Some(hit) = self.hits.iter().find(|h| Some(h.key) == hover) {
            if matches!(hit.left, BarAction::VolumeDelta(_)) || matches!(hit.right, BarAction::ToggleMute) {
                let step = if dy > 0.0 || dx > 0.0 { 5 } else { -5 };
                self.perform(&BarAction::VolumeDelta(step));
                return true;
            }
            // Scrolling over workspaces cycles tags.
            if matches!(hit.left, BarAction::ViewTag(_)) {
                let cur = self.core.mango.lock().map(|m| m.active_tag).unwrap_or(1) as i32;
                let step = if dy > 0.0 || dx > 0.0 { 1 } else { -1 };
                let next = ((cur - 1 + step).rem_euclid(9)) + 1;
                self.perform(&BarAction::ViewTag(next as u32));
                return true;
            }
        }
        false
    }

    fn key(&mut self, sym: Keysym, _utf8: Option<&str>, pressed: bool) {
        if pressed && sym == Keysym::Escape && self.core.overlay_open() {
            self.core.close_overlay();
        }
    }

    fn poll(&mut self) -> bool {
        if self.watch.changed(&self.core) {
            let fresh = self.core.cfg();
            let mode_changed = fresh.bar.mode != self.cfg.bar.mode
                || fresh.bar.height != self.cfg.bar.height;
            if mode_changed {
                // Surface size is fixed; ask the supervisor to recreate us.
                self.stop.store(true, Ordering::Relaxed);
                return false;
            }
            self.cfg = fresh;
            self.pal = self.core.palette();
            return true;
        }
        // Cava animation frames.
        let active = self.core.cava.active();
        let dirty = if active {
            let bars = self.core.cava.bars();
            if bars != self.last_cava {
                self.last_cava = bars;
                true
            } else {
                false
            }
        } else if self.cava_was_active {
            self.last_cava.clear();
            true
        } else {
            false
        };
        self.cava_was_active = active;
        dirty
    }

    fn busy(&self) -> bool {
        self.core.cava.active()
    }

    fn wants_exit(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.core.quitting()
    }
}

pub fn spawn(core: Arc<Core>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let cfg = core.cfg();
    let opts = bar_layer_options(&cfg);
    let app = BarApp::new(core, stop);
    std::thread::Builder::new()
        .name("bar".into())
        .spawn(move || {
            if let Err(e) = crate::shell::run(Box::new(app), opts) {
                eprintln!("infinite-shell bar: {e}");
            }
        })
        .expect("spawn bar thread")
}

