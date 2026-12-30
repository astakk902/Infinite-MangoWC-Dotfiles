//! Full-screen overlay panel with all shell sections.

mod tab_appearance;
mod tab_control;
mod tab_dock;
mod tab_launcher;
mod tab_bar;
mod tab_music;
mod tab_profile;
mod tab_system;
mod tab_widgets;
mod tab_settings;

use crate::core::{local_time, Core, RevWatch, TABS};
use crate::draw::{fill_round_rect, stroke_round_rect, Painter};
use crate::palette::ShellPalette;
use crate::profile;
use crate::system;
use crate::ui::*;
use crate::widgets::CustomWidget;
use crate::config::Config;
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_skia::{Color, Pixmap};

pub(crate) const TAB_COUNT: usize = 30;

#[derive(Clone, Debug)]
pub(crate) enum Act {
    Tab(usize),
    Close,
    Lock,
    // Control center
    ToggleWifi,
    ToggleBt,
    ToggleMic,
    ToggleMute,
    CyclePower,
    CycleLight,
    // Music
    PlayPause,
    NextTrack,
    PrevTrack,
    EqToggle(bool),
    EqPreset(String),
    Wallpaper(PathBuf),
    WallPage(i32),
    RescanWalls,
    // Appearance
    SetAdaptive(bool),
    SetPaletteMode(String),
    SetScheme(String),
    SetSource(String),
    SetSwatch(String),
    ApplyHex,
    SetAnimation(String),
    SetBarMode(String),
    SetBarZone(bool),
    SetBarZonePct(f32),
    SetIconTheme(String),
    ToggleDock,
    SetDockAutoHide(String),
    DockMagnify,
    DockShowRunning,
    TogglePin(String),
    TogglePaletteApp(String),
    // Launcher
    OpenLauncher,
    SetLayout(String),
    SetLauncherOpt(String, bool),
    Focus(Focus),
    // System
    PowerMode(String),
    LightMode(String),
    ReloadConfig,
    OpenInstaller,
    PowerAction(String),
    // Profile
    Avatar(PathBuf),
    RefreshAvatars,
    SaveName,
    ChangePassword,
    // Widgets
    WidgetAdd(String, String),
    WidgetRemove(String),
    WidgetCycle(String),
    StoreRefresh,
    StoreInstall(String, String),
    CustomRemove(String),
    // Generic settings (25-session spec)
    ToggleSetting(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    None,
    LauncherTerminal,
    ProfileName,
    PwOld,
    PwNew,
    PwConfirm,
    PaletteHex,
    WeatherCity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SliderKind {
    Volume,
    Brightness,
    Progress,
    MusicVolume,
    Contrast,
    BarOpacity,
    BarRadius,
    DockOpacity,
    DockSize,
    WallDur,
    WallFps,
}

#[derive(Clone)]
pub(crate) struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: Act,
}

#[derive(Clone)]
struct SliderGeom {
    kind: SliderKind,
    x: f32,
    y: f32,
    w: f32,
}

#[derive(PartialEq, Eq)]
struct ChromeKey {
    w: u32,
    h: u32,
    tab: usize,
    side_scroll: u32,
    hover: Option<usize>,
    chrome_hits: usize,
    hour: i32,
    min: i32,
    profile: String,
    pal: u64,
}

pub(crate) struct OverlayApp {
    pub(crate) core: Arc<Core>,
    stop: Arc<AtomicBool>,
    watch: RevWatch,
    pub(crate) cfg: Config,
    pub(crate) pal: ShellPalette,
    pub(crate) hits: Vec<Hit>,
    sliders: Vec<SliderGeom>,
    pub(crate) hover: Option<usize>,
    pub(crate) scroll: [f32; TAB_COUNT],
    pub(crate) max_scroll: [f32; TAB_COUNT],
    content_origin: (f32, f32),
    content_size: (f32, f32),
    content_pm: Option<Pixmap>,
    chrome_pm: Option<Pixmap>,
    chrome_key: Option<ChromeKey>,
    card_rect: (f32, f32, f32, f32),
    pub(crate) pointer: (f32, f32),
    pub(crate) focus: Focus,
    drag: Option<SliderKind>,
    drag_val: f32,
    pub(crate) search: String,
    pub(crate) apps_loaded: bool,
    pub(crate) apps: Vec<crate::apps::AppEntry>,
    pub(crate) store_rx: Option<Receiver<Result<Vec<CustomWidget>, String>>>,
    pub(crate) store_items: Vec<CustomWidget>,
    pub(crate) store_loading: bool,
    pub(crate) store_requested: bool,
    pub(crate) store_status: String,
    pub(crate) avatar_cache: Option<(String, Arc<Pixmap>)>,
    pub(crate) avatar_thumbs: HashMap<PathBuf, Arc<Pixmap>>,
    pub(crate) candidates: Vec<PathBuf>,
    pub(crate) candidates_loaded: bool,
    pub(crate) name_input: String,
    pub(crate) pw_old: String,
    pub(crate) pw_new: String,
    pub(crate) pw_confirm: String,
    pub(crate) pw_pending: bool,
    pub(crate) pw_msg: Option<(bool, String)>,
    pw_result: Arc<Mutex<Option<Result<(), String>>>>,
    pub(crate) wallpage: usize,
    pub(crate) icon_theme: String,
    sidebar_scroll: f32,
    last_tab: usize,
    pub(crate) confirm_power: Option<String>,
    pub(crate) users: Vec<profile::SystemUser>,
    pub(crate) last_cava: Vec<f32>,
    cava_was_active: bool,
    last_pos_step: i64,
    last_live_refresh: Instant,
}

impl OverlayApp {
    pub fn new(core: Arc<Core>, stop: Arc<AtomicBool>) -> Self {
        let cfg = core.cfg();
        let pal = core.palette();
        let tab = core.overlay_tab().min(TAB_COUNT - 1);
        let users = profile::system_users();
        let name_input = cfg.profile.name.clone();
        let mut app = Self {
            core,
            stop,
            watch: RevWatch::default(),
            icon_theme: cfg.launcher.icon_theme.clone(),
            cfg,
            pal,
            hits: Vec::new(),
            sliders: Vec::new(),
            hover: None,
            scroll: [0.0; TAB_COUNT],
            max_scroll: [0.0; TAB_COUNT],
            content_origin: (0.0, 0.0),
            content_size: (0.0, 0.0),
            content_pm: None,
            chrome_pm: None,
            chrome_key: None,
            card_rect: (0.0, 0.0, 0.0, 0.0),
            pointer: (-1.0, -1.0),
            focus: Focus::None,
            drag: None,
            drag_val: 0.0,
            search: String::new(),
            apps_loaded: false,
            apps: Vec::new(),
            store_rx: None,
            store_items: Vec::new(),
            store_loading: false,
            store_requested: false,
            store_status: String::new(),
            avatar_cache: None,
            avatar_thumbs: HashMap::new(),
            candidates: Vec::new(),
            candidates_loaded: false,
            name_input,
            pw_old: String::new(),
            pw_new: String::new(),
            pw_confirm: String::new(),
            pw_pending: false,
            pw_msg: None,
            pw_result: Arc::new(Mutex::new(None)),
            wallpage: 0,
            sidebar_scroll: 0.0,
            last_tab: tab,
            confirm_power: None,
            users,
            last_cava: Vec::new(),
            cava_was_active: false,
            last_pos_step: -1,
            last_live_refresh: Instant::now(),
        };
        // Start store fetch immediately if opened on widgets tab.
        if tab == 28 {
            app.start_store_fetch();
        }
        app
    }

    pub(crate) fn start_store_fetch(&mut self) {
        if self.store_loading {
            return;
        }
        self.store_requested = true;
        self.store_loading = true;
        self.store_status = "Carregando loja…".into();
        let url = self.cfg.store.index_url.clone();
        self.store_rx = Some(crate::widgets::fetch_index(url));
    }

    pub(crate) fn ensure_apps(&mut self) {
        if !self.apps_loaded {
            self.apps = self.core.apps();
            self.apps_loaded = true;
        }
    }

    pub(crate) fn ensure_candidates(&mut self, force: bool) {
        if !self.candidates_loaded || force {
            self.candidates = profile::avatar_candidates();
            self.candidates_loaded = true;
            self.avatar_thumbs.clear();
        }
    }

    pub(crate) fn hit(&mut self, lx: f32, ly: f32, w: f32, h: f32, action: Act) {
        // Only register hits fully inside the visible content viewport.
        if self.content_size.1 > 0.0 && (ly < 0.0 || ly + h > self.content_size.1) {
            return;
        }
        self.hits.push(Hit {
            x: self.content_origin.0 + lx,
            y: self.content_origin.1 + ly,
            w,
            h,
            action,
        });
    }

    fn hit_screen(&mut self, x: f32, y: f32, w: f32, h: f32, action: Act) {
        self.hits.push(Hit { x, y, w, h, action });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn button(
        &mut self,
        painter: &mut Painter,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        icon: Option<&str>,
        active: bool,
        action: Option<Act>,
        size: f32,
    ) {
        let idx = self.hits.len();
        let hover = self.hover == Some(idx);
        let pal = &self.pal;
        let bg = if active {
            with_alpha_value(pal.primary(), 0.92)
        } else if hover {
            pal.hover()
        } else {
            pal.soft()
        };
        fill_round_rect(pm, x, y, w, h, h.min(18.0) / 2.0, bg);
        if !active {
            stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, h.min(18.0) / 2.0, 1.0, pal.border());
        }
        let text_col = pill_text_color(pal, active);
        let text_w = painter.text_width(label, size);
        let icon_w = icon.map(|g| painter.text_width(g, size) + 5.0).unwrap_or(0.0);
        let total = text_w + icon_w;
        let mut tx = x + (w - total) / 2.0;
        let cy = y + h / 2.0;
        if let Some(g) = icon {
            let gw = painter.text_width(g, size);
            painter.text(pm, tx, cy + painter.ascent(size) * 0.35, g, size, text_col);
            tx += gw + 5.0;
        }
        painter.text(pm, tx, cy + painter.ascent(size) * 0.35, label, size, text_col);
        if let Some(a) = action {
            self.hit(x, y, w, h, a);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn field(
        &mut self,
        painter: &mut Painter,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        placeholder: &str,
        focus: Focus,
        mask: bool,
    ) {
        let focused = self.focus == focus;
        let pal = &self.pal;
        let bg = with_alpha_value(pal.bg(), 0.75);
        fill_round_rect(pm, x, y, w, h, 10.0, bg);
        stroke_round_rect(
            pm,
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            10.0,
            if focused { 1.6 } else { 1.0 },
            if focused { pal.primary() } else { pal.border() },
        );
        let shown = if mask {
            "•".repeat(text.chars().count().min(40))
        } else {
            text.to_string()
        };
        let size = 11.5;
        let cy = y + h / 2.0;
        if shown.is_empty() {
            painter.text(pm, x + 12.0, cy + painter.ascent(size) * 0.35, placeholder, size, with_alpha_value(pal.dim(), 0.8));
        } else {
            let max_w = (w - 24.0).max(10.0);
            let fitted = fit_text(painter, &shown, size, max_w);
            let tw = painter.text(pm, x + 12.0, cy + painter.ascent(size) * 0.35, &fitted, size, pal.fg());
            if focused && ((local_time().sec % 2) == 0 || true) {
                fill_round_rect(pm, x + 12.0 + tw + 2.0, cy - 8.0, 1.5, 16.0, 0.75, pal.primary());
            }
        }
        self.hit(x, y, w, h, Act::Focus(focus));
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slider(
        &mut self,
        painter: &mut Painter,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        kind: SliderKind,
        actual: f32,
        label: &str,
        value_text: &str,
    ) {
        let pal = &self.pal;
        let size = 10.5;
        if !label.is_empty() {
            painter.text(pm, x, y - 16.0, label, size, pal.dim());
            draw_text_right(painter, pm, x + w, y - 16.0, value_text, size, pal.fg());
        }
        let frac = if self.drag == Some(kind) { self.drag_val } else { actual.clamp(0.0, 1.0) };
        let idx = self.hits.len();
        let hover = self.hover == Some(idx);
        let cy = y + 8.0;
        ui_slider_draw(painter, pm, pal, x, cy, w, frac, hover);
        if self.content_size.1 > 0.0 && (cy - 12.0 < 0.0 || cy + 12.0 > self.content_size.1) {
            return;
        }
        let sx = self.content_origin.0 + x - 10.0;
        let sy = self.content_origin.1 + cy - 12.0;
        self.sliders.push(SliderGeom { kind, x: sx, y: sy, w: w + 20.0 });
        // Invisible hit rect for hover tracking (sliders are handled before
        // the regular hit list on click).
        self.hits.push(Hit {
            x: sx,
            y: sy,
            w: w + 20.0,
            h: 24.0,
            action: Act::Tab(usize::MAX),
        });
    }

    pub(crate) fn section(
        &self,
        pm: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        title: Option<&str>,
        painter: &mut Painter,
    ) {
        let pal = &self.pal;
        fill_round_rect(pm, x, y, w, h, 14.0, with_alpha_value(pal.surface(), 0.62));
        stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 14.0, 1.0, pal.border());
        if let Some(t) = title {
            painter.text(pm, x + 14.0, y + 20.0, t, 11.0, pal.dim());
        }
    }

    pub(crate) fn load_avatar_cached(&mut self, path: &std::path::Path, size: u32) -> Option<Arc<Pixmap>> {
        let key = format!("{}:{}", path.display(), size);
        if let Some((k, pm)) = &self.avatar_cache {
            if *k == key {
                return Some(pm.clone());
            }
        }
        let pm = profile::load_avatar(path, size).map(Arc::new)?;
        self.avatar_cache = Some((key, pm.clone()));
        Some(pm)
    }

    pub(crate) fn candidate_thumb(&mut self, path: &std::path::Path) -> Option<Arc<Pixmap>> {
        if let Some(p) = self.avatar_thumbs.get(path) {
            return Some(p.clone());
        }
        let pm = profile::load_avatar(path, 46).map(Arc::new)?;
        self.avatar_thumbs.insert(path.to_path_buf(), pm.clone());
        Some(pm)
    }

    /* ------------------------- action handling ----------------------- */

    fn execute(&mut self, action: Act) {
        match action {
            Act::Tab(i) => {
                if i < TAB_COUNT {
                    self.core.set_tab(i);
                    self.after_tab_change(i);
                }
            }
            Act::Close => self.core.close_overlay(),
            Act::Lock => {
                self.core.close_overlay();
                crate::core::spawn_lock_screen();
            }
            Act::ToggleWifi => {
                let _ = system::toggle_wifi();
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
            }
            Act::ToggleBt => {
                let _ = system::toggle_bluetooth();
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
            }
            Act::ToggleMic => {
                let _ = system::toggle_mic_mute();
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
            }
            Act::ToggleMute => {
                let _ = system::toggle_mute();
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
            }
            Act::CyclePower => {
                let next = match self.cfg.power.mode.as_str() {
                    "economy" => "balanced",
                    "balanced" => "performance",
                    _ => "economy",
                };
                self.core.set_power_mode(next);
            }
            Act::CycleLight => {
                let next = match self.cfg.power.light_mode.as_str() {
                    "normal" => "light",
                    "light" => "ultra",
                    _ => "normal",
                };
                self.core.set_light_mode(next);
            }
            Act::PlayPause => {
                let _ = self.core.mpris_tx.send(crate::mpris::MprisCmd::PlayPause);
            }
            Act::NextTrack => {
                let _ = self.core.mpris_tx.send(crate::mpris::MprisCmd::Next);
            }
            Act::PrevTrack => {
                let _ = self.core.mpris_tx.send(crate::mpris::MprisCmd::Previous);
            }
            Act::EqToggle(on) => {
                let preset = self.cfg.music.equalizer_preset.clone();
                self.core.request_eq(on, &preset);
            }
            Act::EqPreset(id) => {
                self.core.request_eq(true, &id);
            }
            Act::Wallpaper(path) => {
                self.core.apply_wallpaper(path);
            }
            Act::WallPage(delta) => {
                let total = self.core.wallpapers().items.len();
                let pages = (total + 7) / 8;
                if pages > 1 {
                    let cur = self.wallpage as i32 + delta;
                    self.wallpage = cur.rem_euclid(pages as i32) as usize;
                }
            }
            Act::RescanWalls => {
                self.core.wallpapers().rescan();
                self.core.wallpaper_thumb_rev.fetch_add(1, Ordering::Relaxed);
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
                self.core.set_notice("Wallpapers atualizados");
            }
            Act::SetAdaptive(v) => {
                self.core.update_config(
                    |c| {
                        c.palette.adaptive = v;
                        c.palette.source = if v { "wallpaper".into() } else { "color".into() };
                    },
                    true,
                );
                if v {
                    self.core.request_palette_apply();
                }
            }
            Act::SetPaletteMode(m) => {
                self.core.update_config(|c| c.palette.mode = m, false);
                self.core.request_palette_apply();
            }
            Act::SetScheme(s) => {
                self.core.update_config(|c| c.palette.scheme = s, false);
                self.core.request_palette_apply();
            }
            Act::SetSource(s) => {
                let is_color = s == "color";
                self.core.update_config(
                    |c| {
                        c.palette.source = s.clone();
                        c.palette.adaptive = !is_color;
                    },
                    true,
                );
                self.core.request_palette_apply();
            }
            Act::SetSwatch(hex) => {
                self.core.update_config(
                    |c| {
                        c.palette.adaptive = false;
                        c.palette.source = "color".into();
                        c.palette.color = hex;
                    },
                    true,
                );
                self.core.request_palette_apply();
            }
            Act::ApplyHex => {
                if let Some(hex) = crate::palette::validate_hex(&self.search) {
                    self.execute(Act::SetSwatch(hex));
                    self.focus = Focus::None;
                } else {
                    self.core.set_notice("Cor inválida (use #RRGGBB)");
                }
            }
            Act::SetAnimation(a) => {
                self.core.update_config(|c| c.wallpaper.animation = a, false);
            }
            Act::SetBarMode(m) => {
                self.core.update_config(|c| c.bar.mode = m, false);
            }
            Act::SetBarZone(b) => {
                self.core.update_config(|c| c.bar.zone_enabled = b, false);
            }
            Act::SetBarZonePct(v) => {
                self.core.update_config(|c| c.bar.zone_pct = v.clamp(0.0, 100.0), false);
            }
            Act::SetIconTheme(s) => {
                self.icon_theme = s.clone();
                self.core.update_config(|c| c.launcher.icon_theme = s, false);
            }
            Act::ToggleSetting(key) => {
                self.core.update_config(|c| {
                    match key.as_str() {
                        "fx.animations" | "a11y.reduce_motion" => {
                            c.general.animations = !c.general.animations;
                        }
                        "net.wifi" => { /* toggled via rfkill/nmcli elsewhere; keep as setting */ 
                            let v = c.settings.get(&key).copied().unwrap_or(false);
                            c.settings.insert(key.clone(), !v);
                        }
                        "pwr.auto_suspend" => {
                            let v = c.settings.get(&key).copied().unwrap_or(false);
                            c.settings.insert(key.clone(), !v);
                        }
                        _ => {
                            let v = c.settings.get(&key).copied().unwrap_or(false);
                            c.settings.insert(key, !v);
                        }
                    }
                }, false);
            }
            Act::ToggleDock => self.core.update_config(|c| c.dock.enabled = !c.dock.enabled, false),
            Act::SetDockAutoHide(s) => {
                self.core.update_config(|c| c.dock.auto_hide = s, false);
            }
            Act::DockMagnify => self.core.update_config(|c| c.dock.magnify = !c.dock.magnify, false),
            Act::DockShowRunning => {
                self.core.update_config(|c| c.dock.show_running = !c.dock.show_running, false)
            }
            Act::TogglePin(id) => {
                self.core.update_config(
                    |c| {
                        if let Some(pos) = c.dock.pinned.iter().position(|x| x == &id) {
                            c.dock.pinned.remove(pos);
                        } else {
                            c.dock.pinned.push(id);
                        }
                    },
                    false,
                );
            }
            Act::TogglePaletteApp(id) => {
                self.core.update_config(
                    |c| {
                        if let Some(pos) = c.palette.enabled_apps.iter().position(|x| x == &id) {
                            c.palette.enabled_apps.remove(pos);
                        } else {
                            c.palette.enabled_apps.push(id);
                        }
                    },
                    true,
                );
                self.core.request_palette_apply();
            }
            Act::SetLayout(l) => {
                self.core.update_config(|c| c.launcher.layout = l, false);
            }
            Act::OpenLauncher => {
                self.core.close_overlay();
                let _ = crate::launcher::toggle();
            }
            Act::SetLauncherOpt(key, val) => {
                self.core.update_config(
                    |c| match key.as_str() {
                        "close_on_launch" => c.launcher.close_on_launch = val,
                        "show_descriptions" => c.launcher.show_descriptions = val,
                        _ => {}
                    },
                    false,
                );
            }
            Act::Focus(f) => {
                match f {
                    Focus::ProfileName => self.name_input = self.cfg.profile.name.clone(),
                    Focus::PaletteHex => self.search = String::new(),
                    Focus::WeatherCity => self.search = self.cfg.weather.city.clone(),
                    Focus::LauncherTerminal => self.search = self.cfg.launcher.terminal.clone(),
                    Focus::PwOld | Focus::PwNew | Focus::PwConfirm | Focus::None => {}
                }
                self.focus = f;
            }
            Act::PowerMode(m) => self.core.set_power_mode(&m),
            Act::LightMode(m) => self.core.set_light_mode(&m),
            Act::ReloadConfig => {
                let fresh = Config::load();
                if let Ok(mut g) = self.core.cfg.lock() {
                    *g = fresh.clone();
                }
                self.core.reload_palette();
                self.core.weather.update(&fresh.weather);
                self.core.config_rev.fetch_add(1, Ordering::Relaxed);
                self.core.data_rev.fetch_add(1, Ordering::Relaxed);
                self.core.set_notice("Configuração recarregada");
            }
            Act::OpenInstaller => {
                crate::core::open_installer(&self.cfg);
            }
            Act::PowerAction(a) => {
                if a == "lock" {
                    self.core.close_overlay();
                    crate::core::spawn_lock_screen();
                } else if a == "suspend" {
                    self.core.close_overlay();
                    let _ = crate::core::system_power_action("suspend");
                } else if self.confirm_power.as_deref() == Some(a.as_str()) {
                    self.confirm_power = None;
                    self.core.close_overlay();
                    let core = self.core.clone();
                    core.set_notice(format!("Executando {a}…"));
                    std::thread::spawn(move || {
                        if let Err(e) = crate::core::system_power_action(&a) {
                            core.set_notice(e);
                        }
                    });
                } else {
                    self.confirm_power = Some(a.clone());
                    self.core.set_notice("Clique novamente para confirmar");
                }
            }
            Act::Avatar(path) => {
                let s = path.to_string_lossy().to_string();
                self.core.update_config(
                    |c| {
                        c.profile.avatar = s.clone();
                    },
                    false,
                );
                self.core.profile_rev.fetch_add(1, Ordering::Relaxed);
                self.core.set_notice("Avatar atualizado");
            }
            Act::RefreshAvatars => {
                self.ensure_candidates(true);
                self.avatar_cache = None;
            }
            Act::SaveName => {
                let name = self.name_input.trim().to_string();
                self.core.update_config(
                    |c| {
                        c.profile.name = name.clone();
                    },
                    false,
                );
                self.core.profile_rev.fetch_add(1, Ordering::Relaxed);
                self.core.set_notice("Nome do perfil salvo");
                self.focus = Focus::None;
            }
            Act::ChangePassword => {
                self.submit_password();
            }
            Act::WidgetAdd(id, slot) => {
                let id2 = id.clone();
                self.core.update_config(
                    |c| {
                        c.set_widget(&id2, &slot);
                    },
                    false,
                );
                self.core.set_notice(format!("Widget {id} adicionado"));
            }
            Act::WidgetRemove(id) => {
                let id2 = id.clone();
                self.core.update_config(
                    |c| {
                        for s in [&mut c.bar.left, &mut c.bar.center, &mut c.bar.right] {
                            s.retain(|w| w != &id2);
                        }
                    },
                    false,
                );
            }
            Act::WidgetCycle(id) => {
                let id2 = id.clone();
                self.core.update_config(
                    |c| {
                        let in_left = c.bar.left.iter().position(|w| w == &id2);
                        let in_center = c.bar.center.iter().position(|w| w == &id2);
                        let in_right = c.bar.right.iter().position(|w| w == &id2);
                        if let Some(p) = in_left {
                            c.bar.left.remove(p);
                            c.bar.center.push(id2.clone());
                        } else if let Some(p) = in_center {
                            c.bar.center.remove(p);
                            c.bar.right.push(id2.clone());
                        } else if let Some(p) = in_right {
                            c.bar.right.remove(p);
                        } else {
                            let slot = crate::widgets::widget_display_name(&id2);
                            let _ = slot;
                            c.bar.right.push(id2.clone());
                        }
                    },
                    false,
                );
            }
            Act::StoreRefresh => {
                self.store_requested = false;
                self.store_items.clear();
                self.store_loading = false;
                self.start_store_fetch();
            }
            Act::StoreInstall(id, slot) => {
                if let Some(w) = self.store_items.iter().find(|w| w.id == id).cloned() {
                    match crate::widgets::save_custom_widget(&w) {
                        Ok(()) => {
                            self.core.sync_custom_widgets();
                            self.core.update_config(
                                |c| {
                                    c.set_widget(&id, &slot);
                                },
                                false,
                            );
                            self.core.set_notice(format!("Widget {} instalado", w.name));
                        }
                        Err(e) => self.core.set_notice(format!("Loja: {e}")),
                    }
                }
            }
            Act::CustomRemove(id) => {
                crate::widgets::remove_custom_widget(&id);
                self.core.sync_custom_widgets();
                let id2 = id.clone();
                self.core.update_config(
                    |c| {
                        for s in [&mut c.bar.left, &mut c.bar.center, &mut c.bar.right] {
                            s.retain(|w| w != &id2);
                        }
                    },
                    false,
                );
            }
        }
    }

    fn after_tab_change(&mut self, tab: usize) {
        self.last_tab = tab;
        self.focus = Focus::None;
        self.confirm_power = None;
        if tab == 28 {
            if !self.store_requested {
                self.start_store_fetch();
            }
        }
        if tab == 27 {
            self.ensure_candidates(false);
            self.users = profile::system_users();
        }
        if tab == 1 {
            self.ensure_apps();
        }
    }

    pub(crate) fn submit_password(&mut self) {
        if self.pw_pending {
            return;
        }
        if self.pw_old.is_empty() || self.pw_new.is_empty() {
            self.pw_msg = Some((false, "Preencha a senha atual e a nova senha".into()));
            return;
        }
        if self.pw_new != self.pw_confirm {
            self.pw_msg = Some((false, "A nova senha e a confirmação não coincidem".into()));
            return;
        }
        if self.pw_new.len() < 4 {
            self.pw_msg = Some((false, "A nova senha é muito curta".into()));
            return;
        }
        self.pw_pending = true;
        self.pw_msg = Some((true, "Alterando senha…".into()));
        let user = profile::current_username();
        let old = self.pw_old.clone();
        let new = self.pw_new.clone();
        let res = self.pw_result.clone();
        std::thread::spawn(move || {
            let r = crate::pam::change_password(&user, &old, &new);
            if let Ok(mut g) = res.lock() {
                *g = Some(r);
            }
        });
    }

    fn click_at(&mut self, x: f32, y: f32, button: u32) {
        // 1) Sliders have priority.
        for s in self.sliders.clone() {
            if x >= s.x && x <= s.x + s.w && y >= s.y && y <= s.y + 24.0 {
                let frac = ((x - (s.x + 10.0)) / (s.w - 20.0).max(1.0)).clamp(0.0, 1.0);
                self.drag = Some(s.kind);
                self.drag_val = frac;
                self.apply_slider_live(s.kind, frac);
                return;
            }
        }
        // 2) Buttons/hits (last drawn is on top).
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h)
            .cloned();
        if let Some(h) = hit {
            if let Act::Tab(usize::MAX) = h.action {
                return;
            }
            self.execute(h.action);
            return;
        }
        // 3) Click outside panel closes.
        let (cx, cy, cw, ch) = self.card_rect;
        if x < cx || x > cx + cw || y < cy || y > cy + ch {
            self.core.close_overlay();
        } else if button == 0x111 {
            // Right click inside empty area also closes.
            self.core.close_overlay();
        }
    }

    fn apply_slider_live(&mut self, kind: SliderKind, frac: f32) {
        match kind {
            SliderKind::Volume => {
                let v = (frac * 100.0).round().clamp(0.0, 100.0) as u8;
                if system::set_volume(v).is_ok() {
                    if let Ok(mut s) = self.core.system.lock() {
                        s.volume = v;
                        s.muted = false;
                    }
                }
            }
            SliderKind::Brightness => {
                let v = (frac * 100.0).round().clamp(5.0, 100.0) as u8;
                if system::set_brightness(v).is_ok() {
                    if let Ok(mut s) = self.core.system.lock() {
                        s.brightness = Some(v);
                    }
                }
            }
            SliderKind::Progress => {
                let _ = self.core.mpris_tx.send(crate::mpris::MprisCmd::SetProgress(frac));
            }
            SliderKind::MusicVolume => {
                let _ = self.core.mpris_tx.send(crate::mpris::MprisCmd::SetVolume(frac));
            }
            _ => {}
        }
    }

    fn commit_slider(&mut self, kind: SliderKind, frac: f32) {
        match kind {
            SliderKind::Volume | SliderKind::Brightness | SliderKind::Progress | SliderKind::MusicVolume => {
                self.apply_slider_live(kind, frac);
            }
            SliderKind::Contrast => {
                let v = (frac * 1.0).clamp(0.0, 1.0);
                self.core.update_config(|c| c.palette.contrast = v, false);
                self.core.request_palette_apply();
            }
            SliderKind::BarOpacity => {
                let v = (0.3 + frac * 0.7).clamp(0.3, 1.0);
                self.core.update_config(|c| c.bar.opacity = v, false);
            }
            SliderKind::BarRadius => {
                let v = (frac * 24.0).clamp(0.0, 24.0);
                self.core.update_config(|c| c.bar.radius = v, false);
            }
            SliderKind::DockOpacity => {
                let v = (0.3 + frac * 0.7).clamp(0.3, 1.0);
                self.core.update_config(|c| c.dock.opacity = v, false);
            }
            SliderKind::DockSize => {
                let v = (28.0 + frac * 36.0).round().clamp(24.0, 64.0) as u32;
                self.core.update_config(|c| c.dock.icon_size = v, false);
            }
            SliderKind::WallDur => {
                let v = (0.1 + frac * 2.9).clamp(0.1, 3.0);
                self.core.update_config(|c| c.wallpaper.duration = v, false);
            }
            SliderKind::WallFps => {
                let v = (15.0 + frac * 105.0).round().clamp(15.0, 120.0) as u32;
                self.core.update_config(|c| c.wallpaper.fps = v, false);
            }
        }
    }

    /* ------------------------- drawing ------------------------------- */

    fn draw_inner(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        self.sliders.clear();
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        let core = self.core.clone();
        let cur = core.overlay_tab().min(TAB_COUNT - 1);
        if cur != self.last_tab {
            self.after_tab_change(cur);
        }
        let pal = self.pal.clone();

        let margin = if w < 1000.0 || h < 650.0 { 12.0 } else { 24.0 };
        let card_w = (w - margin * 2.0).min(1060.0);
        let card_h = (h - margin * 2.0).min(690.0);
        let cx = (w - card_w) / 2.0;
        let cy = (h - card_h) / 2.0;
        self.card_rect = (cx, cy, card_w, card_h);

        let side_w = if card_w < 780.0 { 146.0 } else { 176.0 };
        let tab_x = cx + 10.0;
        let tab_w = side_w - 20.0;
        let tab_h = 28.0f32;
        let tab_step = tab_h + 2.0;
        let side_top = cy + 64.0;
        let side_bottom = cy + card_h - 64.0;
        let side_h = (side_bottom - side_top).max(40.0);
        let total_h = TABS.len() as f32 * tab_step + 6.0 * 18.0;
        let max_side_scroll = (total_h - side_h).max(0.0);
        if self.sidebar_scroll > max_side_scroll {
            self.sidebar_scroll = max_side_scroll;
        }
        if self.sidebar_scroll < 0.0 {
            self.sidebar_scroll = 0.0;
        }
        let sidebar_scroll = self.sidebar_scroll;
        let group_of = |i: usize| -> Option<&'static str> {
            match i {
                1 => Some("PERSONALIZAÇÃO"),
                6 => Some("AMBIENTE DE TRABALHO"),
                11 => Some("DISPOSITIVOS"),
                16 => Some("SISTEMA"),
                21 => Some("GERENCIAMENTO"),
                26 => Some("SHELL"),
                _ => None,
            }
        };
        let mut rows: Vec<(usize, f32)> = Vec::new();
        let mut groups: Vec<(&'static str, f32)> = Vec::new();
        let mut ty = side_top - sidebar_scroll;
        for (i, _) in TABS.iter().enumerate() {
            if let Some(g) = group_of(i) {
                let gy = ty;
                ty += 18.0;
                if gy + 14.0 >= side_top && gy <= side_bottom {
                    groups.push((g, gy));
                }
            }
            let row_y = ty;
            ty += tab_step;
            if row_y + tab_h < side_top || row_y > side_bottom {
                continue;
            }
            rows.push((i, row_y));
        }

        // Register the static chrome hits first; content hits are appended
        // afterwards during content draw, keeping the hover indices stable.
        for (i, row_y) in &rows {
            self.hit_screen(tab_x, *row_y, tab_w, tab_h, Act::Tab(*i));
        }
        let name = profile::display_name(&self.cfg.profile.name);
        let init = profile::initial_of(&name);
        let fy = cy + card_h - 56.0;
        self.hit_screen(tab_x, fy, tab_w, 40.0, Act::Tab(27));
        let lock_x = cx + card_w - 74.0;
        let lock_y = cy + 15.0;
        self.hit_screen(lock_x, lock_y, 28.0, 28.0, Act::Lock);
        let close_x = cx + card_w - 40.0;
        self.hit_screen(close_x, lock_y, 28.0, 28.0, Act::Close);
        let chrome_hits = self.hits.len();
        let chrome_hover = self.hover.filter(|i| *i < chrome_hits);
        let lock_idx = rows.len() + 1;
        let close_idx = rows.len() + 2;

        let main_x = cx + side_w + 1.0;
        let main_w = card_w - side_w - 1.0;
        let header_h = 54.0;
        let t = local_time();
        let key = ChromeKey {
            w: pm.width(),
            h: pm.height(),
            tab: cur,
            side_scroll: sidebar_scroll.to_bits(),
            hover: chrome_hover,
            chrome_hits,
            hour: t.hour,
            min: t.min,
            profile: name.clone(),
            pal: pal.fingerprint(),
        };
        let size_ok = self
            .chrome_pm
            .as_ref()
            .map(|p| p.width() == pm.width() && p.height() == pm.height())
            .unwrap_or(false);
        if !size_ok {
            self.chrome_pm = Pixmap::new(pm.width(), pm.height());
            self.chrome_key = None;
        }
        if self.chrome_key.as_ref() != Some(&key) {
            if let Some(cpm) = self.chrome_pm.as_mut() {
                // Full-screen dim fill (fast direct fill instead of a path).
                cpm.fill(Color::from_rgba8(0, 0, 0, 120));
                draw_panel_bg(cpm, &pal, cx, cy, card_w, card_h, 20.0, 0.97);
                fill_round_rect(cpm, cx + side_w, cy + 18.0, 1.0, card_h - 36.0, 0.0, pal.border());

                // Brand.
                let bx = cx + 18.0;
                let by = cy + 18.0;
                fill_round_rect(cpm, bx, by, 30.0, 30.0, 10.0, pal.primary());
                draw_icon_box(painter, cpm, bx + 15.0, by + 15.0, ICON_LAUNCHER, 13.0, pal.color("onPrimary", 0xff101418));
                painter.text(cpm, bx + 38.0, by + 14.0, "Pulsar", 13.0, pal.fg());
                painter.text(cpm, bx + 38.0, by + 27.0, "Shell", 9.5, pal.dim());

                for (g, gy) in &groups {
                    painter.text_top(cpm, tab_x + 4.0, *gy + 2.0, g, 7.5, pal.dim());
                }
                for (vi, (i, row_y)) in rows.iter().enumerate() {
                    let hover = chrome_hover == Some(vi);
                    let active = *i == cur;
                    let bg = if active {
                        with_alpha_value(pal.primary(), 0.92)
                    } else if hover {
                        pal.hover()
                    } else {
                        Color::TRANSPARENT
                    };
                    if active || hover {
                        fill_round_rect(cpm, tab_x, *row_y, tab_w, tab_h, 9.0, bg);
                    }
                    let col = if active { pal.color("onPrimary", 0xff101418) } else { pal.fg() };
                    let (_, label, glyph) = TABS[*i];
                    draw_icon_box(painter, cpm, tab_x + 18.0, *row_y + tab_h / 2.0, glyph, 11.0, col);
                    let lbl = fit_text(painter, label, 9.5, tab_w - 34.0);
                    painter.text(
                        cpm,
                        tab_x + 34.0,
                        *row_y + tab_h / 2.0 + painter.ascent(9.5) * 0.35,
                        &lbl,
                        9.5,
                        col,
                    );
                }
                // Sidebar scroll indicator.
                if max_side_scroll > 1.0 {
                    let track_x = cx + side_w - 5.0;
                    let track_h = side_h;
                    fill_round_rect(cpm, track_x, side_top, 2.0, track_h, 1.0, with_alpha_value(pal.fg(), 0.08));
                    let view_frac = (side_h / (side_h + max_side_scroll)).clamp(0.08, 1.0);
                    let thumb_h = (track_h * view_frac).max(16.0);
                    let thumb_y = side_top + (sidebar_scroll / max_side_scroll) * (track_h - thumb_h);
                    fill_round_rect(cpm, track_x, thumb_y, 2.0, thumb_h, 1.0, with_alpha_value(pal.primary(), 0.65));
                }

                // Sidebar footer: profile.
                fill_round_rect(cpm, tab_x, fy, tab_w, 40.0, 12.0, with_alpha_value(pal.soft(), 0.7));
                fill_round_rect(cpm, tab_x + 8.0, fy + 8.0, 24.0, 24.0, 12.0, pal.primary());
                draw_text_center(painter, cpm, tab_x + 20.0, fy + 12.5, &init, 11.0, pal.color("onPrimary", 0xff101418));
                let shown = fit_text(painter, &name, 10.5, tab_w - 48.0);
                painter.text(cpm, tab_x + 38.0, fy + 24.0, &shown, 10.5, pal.fg());

                // Header.
                let (_, title, _) = TABS[cur];
                let subtitles = [
                    "Controles rápidos, mídia, clima e desempenho",
                    "Paleta, tema, ícones, barra, dock e animações",
                    "Imagem, slides, ajuste e comportamento do wallpaper",
                    "Posição, tamanho, opacidade e zona exclusiva da barra",
                    "Posição, auto-hide, tamanho e apps fixados",
                    "Tema, tamanho e comportamento do cursor",
                    "Ícones, grade e comportamento da área de trabalho",
                    "Quantidade, navegação e comportamento dos workspaces",
                    "Foco, tiling, gaps e regras de janelas",
                    "Duração, curvas, blur, sombras e transições",
                    "Layouts, busca e comportamento do launcher",
                    "Resolução, escala, orientação e luz noturna",
                    "Layout, repetição e atalhos",
                    "Velocidade, rolagem e gestos",
                    "Saída, entrada, volume e sons",
                    "Wi-Fi, Bluetooth, VPN e DNS",
                    "Regras, DND e histórico de notificações",
                    "Perfis de energia e suspensão",
                    "Bloqueio, permissões e privacidade",
                    "Contraste, texto e redução de animações",
                    "Idioma, formatos e fuso horário",
                    "Plugins, repositórios e permissões",
                    "Apps padrão, autostart e associações",
                    "Login, sessão e serviços do shell",
                    "Logs, renderização, debug e reset",
                    "Versão, licença e informações do Pulsar Shell",
                    "Player, letras, equalizador e wallpapers",
                    "Nome, avatar, usuários e senha",
                    "Widgets da barra e loja de widgets",
                    "Informações, energia e ações do sistema",
                ];
                painter.text(cpm, main_x + 22.0, cy + 24.0, title, 16.0, pal.fg());
                painter.text(
                    cpm,
                    main_x + 22.0,
                    cy + 41.0,
                    subtitles.get(cur).copied().unwrap_or(""),
                    9.5,
                    pal.dim(),
                );
                let clock = format!("{:02}:{:02}", t.hour, t.min);
                draw_text_right(painter, cpm, cx + card_w - 88.0, cy + 19.0, &clock, 15.0, pal.fg());
                draw_text_right(
                    painter,
                    cpm,
                    cx + card_w - 88.0,
                    cy + 36.0,
                    &format!(
                        "{} {:02}",
                        ["Dom", "Seg", "Ter", "Qua", "Qui", "Sex", "Sáb"]
                            .get(t.weekday.clamp(0, 6) as usize)
                            .unwrap_or(&""),
                        t.day
                    ),
                    9.0,
                    pal.dim(),
                );
                draw_icon_button(
                    painter,
                    cpm,
                    &pal,
                    lock_x,
                    lock_y,
                    28.0,
                    ICON_LOCK,
                    false,
                    chrome_hover == Some(lock_idx),
                );
                draw_icon_button(
                    painter,
                    cpm,
                    &pal,
                    close_x,
                    lock_y,
                    28.0,
                    ICON_CLOSE,
                    false,
                    chrome_hover == Some(close_idx),
                );
            }
            self.chrome_key = Some(key);
        }
        if let Some(cpm) = &self.chrome_pm {
            pm.data_mut().copy_from_slice(cpm.data());
        }

        // Content area with reusable offscreen pixmap (provides clipping).
        let content_x = main_x;
        let content_y = cy + header_h;
        let content_w = main_w;
        let content_h = card_h - header_h;
        self.content_origin = (content_x, content_y);
        self.content_size = (content_w, content_h);
        let cw = content_w.round().max(1.0) as u32;
        let ch = content_h.round().max(1.0) as u32;
        let recreate = self
            .content_pm
            .as_ref()
            .map(|p| p.width() != cw || p.height() != ch)
            .unwrap_or(true);
        if recreate {
            self.content_pm = Pixmap::new(cw, ch);
        }
        if let Some(mut cpm_owned) = self.content_pm.take() {
            if self.scroll[cur] > self.max_scroll[cur] {
                self.scroll[cur] = self.max_scroll[cur];
            }
            cpm_owned.fill(Color::TRANSPARENT);
            match cur {
                0 => tab_control::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                1 => tab_appearance::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                2 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "wallpaper", cur),
                3 => tab_bar::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                4 => tab_dock::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                5 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "cursor", cur),
                6 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "desktop", cur),
                7 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "workspaces", cur),
                8 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "windows", cur),
                9 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "effects", cur),
                10 => tab_launcher::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                11 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "monitors", cur),
                12 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "keyboard", cur),
                13 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "mouse", cur),
                14 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "audio", cur),
                15 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "network", cur),
                16 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "notifications", cur),
                17 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "power", cur),
                18 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "privacy", cur),
                19 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "accessibility", cur),
                20 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "language", cur),
                21 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "extensions", cur),
                22 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "apps", cur),
                23 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "session", cur),
                24 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "advanced", cur),
                25 => tab_settings::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32, "about", cur),
                26 => tab_music::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                27 => tab_profile::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                28 => tab_widgets::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                29 => tab_system::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
                _ => tab_control::draw(self, painter, &mut cpm_owned, cw as f32, ch as f32),
            }
            pm.draw_pixmap(
                content_x as i32,
                content_y as i32,
                cpm_owned.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
            self.content_pm = Some(cpm_owned);
        }

        // Slim scroll indicator when the active tab is scrollable.
        let max_sc = self.max_scroll[cur];
        if max_sc > 1.0 {
            let track_x = content_x + content_w - 6.0;
            let track_y = content_y + 6.0;
            let track_h = content_h - 12.0;
            fill_round_rect(pm, track_x, track_y, 3.0, track_h, 1.5, with_alpha_value(pal.fg(), 0.08));
            let view_frac = (content_h / (content_h + max_sc)).clamp(0.08, 1.0);
            let thumb_h = (track_h * view_frac).max(18.0);
            let progress = (self.scroll[cur] / max_sc).clamp(0.0, 1.0);
            let thumb_y = track_y + (track_h - thumb_h) * progress;
            fill_round_rect(pm, track_x, thumb_y, 3.0, thumb_h, 1.5, with_alpha_value(pal.primary(), 0.7));
        }

        // Notice toast.
        if let Some(msg) = core.notice() {
            let tw = painter.text_width(&msg, 10.5) + 24.0;
            let nx = (w - tw) / 2.0;
            let ny = cy + card_h - 38.0;
            draw_pill(pm, &pal, nx, ny, tw, 26.0, false, false);
            painter.text(pm, nx + 12.0, ny + 17.0, &msg, 10.5, pal.fg());
        }
        let _ = &mut self.store_items;
    }
}

fn ui_slider_draw(
    painter: &mut Painter,
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    frac: f32,
    hover: bool,
) {
    let _ = painter;
    let frac = frac.clamp(0.0, 1.0);
    fill_round_rect(pm, x, y - 3.0, w, 6.0, 3.0, with_alpha_value(pal.fg(), 0.14));
    if frac > 0.0 {
        fill_round_rect(pm, x, y - 3.0, (w * frac).max(6.0), 6.0, 3.0, with_alpha_value(pal.primary(), 0.95));
    }
    let kx = x + w * frac;
    let r = if hover { 8.0 } else { 6.5 };
    fill_round_rect(pm, kx - r, y - r, r * 2.0, r * 2.0, r, pal.fg());
    stroke_round_rect(pm, kx - r, y - r, r * 2.0, r * 2.0, r, 2.0, with_alpha_value(pal.primary(), 0.9));
}

impl crate::shell::App for OverlayApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.draw_inner(painter, pm);
    }

    fn opaque(&self) -> bool {
        // draw_inner paints the full-screen backdrop itself (cached chrome).
        true
    }

    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        let (x, y) = (x as f32, y as f32);
        self.pointer = (x, y);
        let mut changed = false;
        if let Some(kind) = self.drag {
            if let Some(s) = self.sliders.iter().find(|s| s.kind == kind).cloned() {
                let frac = ((x - (s.x + 10.0)) / (s.w - 20.0).max(1.0)).clamp(0.0, 1.0);
                if (frac - self.drag_val).abs() > 0.001 {
                    self.drag_val = frac;
                    self.apply_slider_live(kind, frac);
                    changed = true;
                }
            }
            return changed;
        }
        let found = self
            .hits
            .iter()
            .enumerate()
            .rev()
            .find(|(_, h)| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h)
            .map(|(i, _)| i);
        if found != self.hover {
            self.hover = found;
            changed = true;
        }
        changed
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        let (x, y) = (x as f32, y as f32);
        if !pressed {
            if let Some(kind) = self.drag.take() {
                let val = self.drag_val;
                self.commit_slider(kind, val);
            }
            return;
        }
        if button == 0x110 || button == 0x111 {
            self.click_at(x, y, button);
        }
    }

    fn pointer_axis_dirty(&mut self, dx: f64, dy: f64) -> bool {
        let cur = self.core.overlay_tab().min(TAB_COUNT - 1);
        let (ox, oy) = self.content_origin;
        let (cw, ch) = self.content_size;
        let (px, py) = self.pointer;
        let (cx, cy, card_w, card_h) = self.card_rect;
        let side_w = if card_w < 780.0 { 146.0 } else { 176.0 };
        let in_sidebar = px >= cx && px <= cx + side_w && py >= cy && py <= cy + card_h;
        // Some compositors only send axis to the surface without prior motion;
        // if the pointer is unknown, scroll the active tab anyway.
        let in_content = if px < 0.0 {
            true
        } else {
            px >= ox && px <= ox + cw && py >= oy && py <= oy + ch
        };
        let delta = if dy.abs() > dx.abs() { dy } else { dx };
        if delta == 0.0 || self.drag.is_some() {
            return false;
        }
        if in_sidebar && !in_content {
            let step = delta as f32;
            let side_top = cy + 64.0;
            let side_bottom = cy + card_h - 64.0;
            let side_h = (side_bottom - side_top).max(40.0);
            let total_h = TABS.len() as f32 * 30.0 + 6.0 * 18.0;
            let max = (total_h - side_h).max(0.0);
            let next = (self.sidebar_scroll + step * 0.55).clamp(0.0, max);
            if (next - self.sidebar_scroll).abs() > 0.01 {
                self.sidebar_scroll = next;
                return true;
            }
            return false;
        }
        if in_content {
            let step = delta as f32;
            let max = self.max_scroll[cur];
            let next = (self.scroll[cur] + step * 0.55).clamp(0.0, max);
            if (next - self.scroll[cur]).abs() > 0.01 {
                self.scroll[cur] = next;
                return true;
            }
        }
        false
    }

    fn key(&mut self, sym: Keysym, utf8: Option<&str>, pressed: bool) {
        if !pressed {
            return;
        }
        if sym == Keysym::Escape {
            match self.focus {
                Focus::ProfileName
                | Focus::PwOld
                | Focus::PwNew
                | Focus::PwConfirm
                | Focus::PaletteHex
                | Focus::WeatherCity
                | Focus::LauncherTerminal => {
                    self.focus = Focus::None;
                    return;
                }
                Focus::None => {
                    self.core.close_overlay();
                    return;
                }
            }
        }
        if sym == Keysym::Return || sym == Keysym::KP_Enter {
            match self.focus {
                Focus::LauncherTerminal => {
                    let term = self.search.trim().to_string();
                    if !term.is_empty() {
                        self.core.update_config(
                            |c| {
                                c.launcher.terminal = term.clone();
                            },
                            false,
                        );
                        self.core.set_notice("Terminal do launcher atualizado");
                    }
                    self.focus = Focus::None;
                }
                Focus::ProfileName => {
                    let name = self.name_input.trim().to_string();
                    self.core.update_config(
                        |c| {
                            c.profile.name = name.clone();
                        },
                        false,
                    );
                    self.core.profile_rev.fetch_add(1, Ordering::Relaxed);
                    self.core.set_notice("Nome do perfil salvo");
                    self.focus = Focus::None;
                }
                Focus::PaletteHex => {
                    if let Some(hex) = crate::palette::validate_hex(&self.search) {
                        self.execute(Act::SetSwatch(hex));
                        self.focus = Focus::None;
                    } else {
                        self.core.set_notice("Cor inválida (use #RRGGBB)");
                    }
                }
                Focus::WeatherCity => {
                    let city = self.search.trim().to_string();
                    self.core.update_config(
                        |c| {
                            c.weather.city = city.clone();
                        },
                        false,
                    );
                    let wcfg = self.core.cfg().weather;
                    self.core.weather.update(&wcfg);
                    self.core.set_notice("Cidade do clima atualizada");
                    self.focus = Focus::None;
                }
                Focus::PwOld => {
                    self.focus = Focus::PwNew;
                }
                Focus::PwNew => {
                    self.focus = Focus::PwConfirm;
                }
                Focus::PwConfirm => {
                    self.submit_password();
                }
                Focus::None => {}
            }
            return;
        }
        if sym == Keysym::BackSpace || sym == Keysym::Delete {
            match self.focus {
                Focus::LauncherTerminal => {
                    self.search.pop();
                }
                Focus::ProfileName => {
                    self.name_input.pop();
                }
                Focus::PwOld => {
                    self.pw_old.pop();
                }
                Focus::PwNew => {
                    self.pw_new.pop();
                }
                Focus::PwConfirm => {
                    self.pw_confirm.pop();
                }
                Focus::PaletteHex | Focus::WeatherCity => {
                    self.search.pop();
                }
                Focus::None => {}
            }
            return;
        }
        if sym == Keysym::Up || sym == Keysym::Down {
            return;
        }
        if let Some(text) = utf8 {
            for ch in text.chars() {
                if ch.is_control() {
                    continue;
                }
                match self.focus {
                    Focus::LauncherTerminal => {
                        if self.search.chars().count() < 64 {
                            self.search.push(ch);
                        }
                    }
                    Focus::ProfileName => {
                        if self.name_input.chars().count() < 40 {
                            self.name_input.push(ch);
                        }
                    }
                    Focus::PwOld => {
                        if self.pw_old.chars().count() < 128 {
                            self.pw_old.push(ch);
                        }
                    }
                    Focus::PwNew => {
                        if self.pw_new.chars().count() < 128 {
                            self.pw_new.push(ch);
                        }
                    }
                    Focus::PwConfirm => {
                        if self.pw_confirm.chars().count() < 128 {
                            self.pw_confirm.push(ch);
                        }
                    }
                    Focus::PaletteHex => {
                        if self.search.chars().count() < 9 {
                            self.search.push(ch);
                        }
                    }
                    Focus::WeatherCity => {
                        if self.search.chars().count() < 40 {
                            self.search.push(ch);
                        }
                    }
                    Focus::None => {}
                }
            }
        }
    }

    fn poll(&mut self) -> bool {
        if !self.core.overlay_open() {
            return false;
        }
        let mut dirty = false;
        if self.watch.changed(&self.core) {
            self.cfg = self.core.cfg();
            self.pal = self.core.palette();
            if self.focus != Focus::ProfileName {
                self.name_input = self.cfg.profile.name.clone();
            }
            dirty = true;
        }
        let cur = self.core.overlay_tab().min(TAB_COUNT - 1);
        if cur != self.last_tab {
            self.after_tab_change(cur);
            self.last_live_refresh = Instant::now();
            dirty = true;
        }
        // CPU/RAM/battery cards on control/system refresh at a modest cadence
        // while visible instead of forcing a full redraw every second.
        if (cur == 0 || cur == 29) && self.last_live_refresh.elapsed() >= Duration::from_secs(3) {
            self.last_live_refresh = Instant::now();
            dirty = true;
        }
        if cur == 1 && !self.apps_loaded {
            self.ensure_apps();
            dirty = true;
        }
        if cur == 27 && !self.candidates_loaded {
            self.ensure_candidates(false);
            dirty = true;
        }
        if cur == 28 {
            if !self.store_requested {
                self.start_store_fetch();
                dirty = true;
            }
            if let Some(rx) = &self.store_rx {
                match rx.try_recv() {
                    Ok(Ok(items)) => {
                        self.store_items = items;
                        self.store_loading = false;
                        self.store_status = String::new();
                        self.store_rx = None;
                        dirty = true;
                    }
                    Ok(Err(e)) => {
                        self.store_loading = false;
                        self.store_status = format!("Loja indisponível: {e}");
                        self.store_rx = None;
                        dirty = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => {
                        self.store_loading = false;
                        self.store_rx = None;
                    }
                }
            }
        }
        if self.pw_pending {
            let res = self.pw_result.lock().ok().and_then(|mut g| g.take());
            if let Some(r) = res {
                self.pw_pending = false;
                match r {
                    Ok(()) => {
                        self.pw_msg = Some((true, "Senha alterada com sucesso".into()));
                        self.pw_old.clear();
                        self.pw_new.clear();
                        self.pw_confirm.clear();
                        self.focus = Focus::None;
                    }
                    Err(e) => {
                        self.pw_msg = Some((false, e));
                    }
                }
                dirty = true;
            }
        }
        // Progress/position refresh while playing.
        let pos = self.core.mpris.lock().ok().and_then(|m| {
            if m.is_playing() {
                Some(m.position_now_us())
            } else {
                None
            }
        });
        if let Some(pos) = pos {
            let step = pos / 500_000;
            if step != self.last_pos_step {
                self.last_pos_step = step;
                dirty = true;
            }
        }
        // Cava bars on music tab.
        let active = cur == 26 && self.core.cava.active();
        if active {
            let bars = self.core.cava.bars();
            if bars != self.last_cava {
                self.last_cava = bars;
                dirty = true;
            }
        } else if self.cava_was_active {
            self.last_cava.clear();
            dirty = true;
        }
        self.cava_was_active = active;
        dirty
    }

    fn busy(&self) -> bool {
        self.core.overlay_tab() == 26 && self.core.cava.active()
    }

    fn idle_ms(&self) -> u64 {
        80
    }

    fn visible(&self) -> bool {
        self.core.overlay_open()
    }

    fn wants_exit(&self) -> bool {
        !self.core.overlay_open() || self.core.quitting() || self.stop.load(Ordering::Relaxed)
    }
}

pub fn spawn(core: Arc<Core>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let app = OverlayApp::new(core, stop);
    let opts = crate::shell::LayerOptions {
        namespace: "infinite-shell-panel",
        width: 0,
        height: 0,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        layer: Layer::Overlay,
        margin_top: 0,
        margin_right: 0,
        margin_bottom: 0,
        margin_left: 0,
        keyboard: KeyboardInteractivity::Exclusive,
        exclusive_zone: 0,
    };
    std::thread::Builder::new()
        .name("panel".into())
        .spawn(move || {
            if let Err(e) = crate::shell::run(Box::new(app), opts) {
                eprintln!("infinite-shell panel: {e}");
            }
        })
        .expect("spawn panel thread")
}
