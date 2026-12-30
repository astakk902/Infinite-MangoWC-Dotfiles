//! Shared runtime state for every Infinite Shell surface.

use crate::apps::{self, AppEntry};
use crate::config::{cache_dir, current_wallpaper, Config};
use crate::equalizer::{self, CavaHandle, EqController};
use crate::lyrics::{Lyrics, LyricsClient};
use crate::mpris::{self, MprisCmd, MprisState, SharedMpris};
use crate::palette::{self, ShellPalette};
use crate::system::{self, SharedMango, SharedSystem};
use crate::wallpaper::{self, WallpaperManager};
use crate::weather::{self, WeatherHandle};
use crate::widgets::{self, CustomWidget, CustomWidgetRunner};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tiny_skia::Pixmap;

pub const TABS: &[(&str, &str, &str)] = &[
    ("control", "Centro", "\u{f015}"),
    ("appearance", "Aparência", "\u{f1fc}"),
    ("wallpaper", "Papel de parede", "\u{f03e}"),
    ("bar", "Bar", "\u{f1de}"),
    ("dock", "Dock", "\u{f108}"),
    ("cursor", "Cursor e ponteiro", "\u{f245}"),
    ("desktop", "Área de trabalho", "\u{f108}"),
    ("workspaces", "Workspaces", "\u{f24d}"),
    ("windows", "Janelas", "\u{f2d0}"),
    ("effects", "Efeitos e animações", "\u{f0d0}"),
    ("launcher", "Launcher", "\u{f00a}"),
    ("monitors", "Monitores", "\u{f26c}"),
    ("keyboard", "Teclado e atalhos", "\u{f11c}"),
    ("mouse", "Mouse e touchpad", "\u{f245}"),
    ("audio", "Áudio", "\u{f028}"),
    ("network", "Bluetooth e rede", "\u{f1eb}"),
    ("notifications", "Notificações", "\u{f0f3}"),
    ("power", "Energia", "\u{f0e7}"),
    ("privacy", "Privacidade e segurança", "\u{f023}"),
    ("accessibility", "Acessibilidade", "\u{f29a}"),
    ("language", "Idioma e região", "\u{f0ac}"),
    ("extensions", "Extensões e plugins", "\u{f12e}"),
    ("apps", "Aplicativos", "\u{f009}"),
    ("session", "Inicialização e sessão", "\u{f011}"),
    ("advanced", "Avançado", "\u{f0ad}"),
    ("about", "Sobre o Pulsar", "\u{f05a}"),
    ("quick_controls", "Controles rápidos", "\u{f013}"),
    ("music", "Música", "\u{f001}"),
    ("profile", "Perfil", "\u{f007}"),
    ("widgets", "Widgets", "\u{f009}"),
    ("system", "Sistema", "\u{f0e4}"),
];

pub fn tab_index(name: &str) -> Option<usize> {
    let n = name.trim().to_lowercase();
    // Exact tab ids always win over legacy aliases (e.g. "power").
    if let Some(pos) = TABS.iter().position(|(id, _, _)| *id == n) {
        return Some(pos);
    }
    let alias = match n.as_str() {
        "center" | "centro" | "control" | "controle" | "home" => "control",
        "music" | "musica" | "música" => "music",
        "appearance" | "aparencia" | "aparência" | "theme" | "tema" => "appearance",
        "launcher" | "app" => "launcher",
        "system" | "sistema" => "system",
        "profile" | "perfil" | "user" | "usuario" => "profile",
        "widgets" | "loja" | "store" => "widgets",
        "dock" => "dock",
        "bar" | "painel" | "paineis" | "painéis" | "panel" => "bar",
        "wallpaper" | "papel" | "papel de parede" => "wallpaper",
        "cursor" | "ponteiro" => "cursor",
        "desktop" | "area de trabalho" | "área de trabalho" => "desktop",
        "workspaces" | "workspace" => "workspaces",
        "windows" | "janelas" | "janela" => "windows",
        "effects" | "efeitos" | "animacoes" | "animações" => "effects",
        "monitors" | "monitores" | "telas" => "monitors",
        "keyboard" | "teclado" | "atalhos" => "keyboard",
        "mouse" | "touchpad" => "mouse",
        "audio" | "som" => "audio",
        "network" | "rede" | "bluetooth" | "wifi" => "network",
        "notifications" | "notificacoes" | "notificações" => "notifications",
        "power" | "energia" => "power",
        "privacy" | "privacidade" | "seguranca" | "segurança" => "privacy",
        "accessibility" | "acessibilidade" => "accessibility",
        "language" | "idioma" | "regiao" | "região" => "language",
        "extensions" | "extensoes" | "extensões" | "plugins" => "extensions",
        "apps" | "aplicativos" => "apps",
        "session" | "sessao" | "sessão" | "inicializacao" | "inicialização" => "session",
        "advanced" | "avancado" | "avançado" => "advanced",
        "quick_controls" | "controles" => "quick_controls",
        "about" | "sobre" => "about",
        _ => n.as_str(),
    };
    TABS.iter().position(|(id, _, _)| *id == alias)
}

pub fn tab_id(idx: usize) -> &'static str {
    TABS.get(idx).map(|t| t.0).unwrap_or("control")
}

pub fn socket_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join("infinite-shell.sock")
}

/* ------------------------------------------------------------------ */
/* Local time helpers (libc, no chrono dependency)                     */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalTime {
    pub hour: i32,
    pub min: i32,
    pub sec: i32,
    pub weekday: i32,
    pub day: i32,
    pub month: i32,
    pub year: i32,
}

pub fn local_time() -> LocalTime {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return LocalTime::default();
        }
    }
    LocalTime {
        hour: tm.tm_hour,
        min: tm.tm_min,
        sec: tm.tm_sec,
        weekday: tm.tm_wday,
        day: tm.tm_mday,
        month: tm.tm_mon + 1,
        year: tm.tm_year + 1900,
    }
}

pub fn date_string(t: LocalTime, year: bool) -> String {
    let months = [
        "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
    ];
    let m = months
        .get((t.month.saturating_sub(1)).clamp(0, 11) as usize)
        .unwrap_or(&"");
    if year {
        format!("{:02} {} {}", t.day, m, t.year)
    } else {
        format!("{:02} {}", t.day, m)
    }
}

pub fn full_date_string() -> String {
    let t = local_time();
    let wd = ["Domingo", "Segunda", "Terça", "Quarta", "Quinta", "Sexta", "Sábado"];
    let months = [
        "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto",
        "setembro", "outubro", "novembro", "dezembro",
    ];
    format!(
        "{}, {} de {} de {}",
        wd.get(t.weekday.clamp(0, 6) as usize).unwrap_or(&""),
        t.day,
        months.get((t.month.saturating_sub(1)).clamp(0, 11) as usize).unwrap_or(&""),
        t.year
    )
}

/* ------------------------------------------------------------------ */
/* Cover art cache                                                     */
/* ------------------------------------------------------------------ */

struct CoverState {
    source_key: String,
    loaded_key: String,
    loading_key: String,
    pixmap: Option<Arc<Pixmap>>,
    size: u32,
}

fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn decode_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = if let Some(r) = rest.strip_prefix("localhost/") {
        format!("/{r}")
    } else {
        rest.to_string()
    };
    let mut out = String::new();
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&path[i + 1..i + 3], 16) {
                out.push(v as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    Some(PathBuf::from(out))
}

fn cover_source_key(state: &MprisState) -> String {
    if !state.art_url.is_empty() {
        state.art_url.clone()
    } else if state.has_track() {
        format!("{}-{}", state.artist, state.album)
    } else {
        String::new()
    }
}

/* ------------------------------------------------------------------ */
/* Core                                                                */
/* ------------------------------------------------------------------ */

pub struct Core {
    pub cfg: Mutex<Config>,
    pub palette: Mutex<ShellPalette>,
    pub system: SharedSystem,
    pub mango: SharedMango,
    pub mpris: SharedMpris,
    pub mpris_tx: Sender<MprisCmd>,
    pub weather: WeatherHandle,
    lyrics_client: Mutex<LyricsClient>,
    lyrics_state: Mutex<Lyrics>,
    lyrics_requested: Mutex<String>,
    pub cava: CavaHandle,
    eq: Mutex<EqController>,
    eq_status: Mutex<String>,
    wallpapers: Mutex<WallpaperManager>,
    custom_runner: Mutex<CustomWidgetRunner>,
    custom_widgets: Mutex<Vec<CustomWidget>>,
    custom_sig: Mutex<(u64, String)>,
    cover: Mutex<CoverState>,
    pub config_rev: AtomicU64,
    pub palette_rev: AtomicU64,
    pub profile_rev: AtomicU64,
    pub data_rev: AtomicU64,
    pub wallpaper_rev: AtomicU64,
    pub wallpaper_thumb_rev: AtomicU64,
    overlay_open: AtomicBool,
    overlay_tab: AtomicU64,
    pub quit: AtomicBool,
    palette_applying: AtomicBool,
    last_tick_ms: AtomicU64,
    colors_mtime_ms: AtomicU64,
    last_sig: Mutex<u64>,
    notice: Mutex<(String, u64)>,
    pub apps_cache: Mutex<Option<Vec<AppEntry>>>,
    self_ptr: AtomicU64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn file_mtime_ms(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Core {
    pub fn new() -> Arc<Self> {
        let cfg = Config::load();
        palette::ensure_setup();
        palette::sync_matugen_config(&cfg);
        let _ = wallpaper::ensure_script();
        cfg.write_state_files();
        let (system, mango) = system::spawn_monitors();
        let (mpris, mpris_tx) = mpris::spawn_mpris(cfg.music.preferred_player.clone());
        let weather = weather::spawn_weather(cfg.weather.clone());
        let cava = equalizer::spawn_cava();
        let eq = EqController::load_from_config(&cfg);
        let eq_status = eq.status.clone();
        let wm = WallpaperManager::new(crate::config::wallpaper_dir(&cfg));
        let custom = widgets::load_custom_widgets();
        let mut runner = CustomWidgetRunner::new();
        runner.sync(&custom);
        let pal = ShellPalette::load();
        Arc::new(Self {
            cfg: Mutex::new(cfg),
            palette: Mutex::new(pal),
            system,
            mango,
            mpris,
            mpris_tx,
            weather,
            lyrics_client: Mutex::new(LyricsClient::new()),
            lyrics_state: Mutex::new(Lyrics::default()),
            lyrics_requested: Mutex::new(String::new()),
            cava,
            eq: Mutex::new(eq),
            eq_status: Mutex::new(eq_status),
            wallpapers: Mutex::new(wm),
            custom_runner: Mutex::new(runner),
            custom_widgets: Mutex::new(custom),
            custom_sig: Mutex::new((0, String::new())),
            cover: Mutex::new(CoverState {
                source_key: String::new(),
                loaded_key: String::new(),
                loading_key: String::new(),
                pixmap: None,
                size: 0,
            }),
            config_rev: AtomicU64::new(1),
            palette_rev: AtomicU64::new(1),
            profile_rev: AtomicU64::new(1),
            data_rev: AtomicU64::new(1),
            wallpaper_rev: AtomicU64::new(1),
            wallpaper_thumb_rev: AtomicU64::new(0),
            overlay_open: AtomicBool::new(false),
            overlay_tab: AtomicU64::new(0),
            quit: AtomicBool::new(false),
            palette_applying: AtomicBool::new(false),
            last_tick_ms: AtomicU64::new(0),
            colors_mtime_ms: AtomicU64::new(file_mtime_ms(&crate::config::colors_path())),
            last_sig: Mutex::new(0),
            notice: Mutex::new((String::new(), 0)),
            apps_cache: Mutex::new(None),
            self_ptr: AtomicU64::new(0),
        })
    }

    pub fn cfg(&self) -> Config {
        self.cfg.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Mutates and persists the config.  `sync_matugen` also filters the
    /// Matugen template list according to enabled palette apps.
    pub fn update_config(&self, f: impl FnOnce(&mut Config), sync_matugen: bool) {
        let snapshot = {
            let mut g = match self.cfg.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            f(&mut g);
            g.sanitize();
            g.save();
            if sync_matugen {
                palette::sync_matugen_config(&g);
            }
            g.clone()
        };
        let _ = snapshot;
        self.config_rev.fetch_add(1, Ordering::Relaxed);
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn palette(&self) -> ShellPalette {
        self.palette
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| ShellPalette::load())
    }

    pub fn reload_palette(&self) {
        let p = ShellPalette::load();
        if let Ok(mut g) = self.palette.lock() {
            *g = p;
        }
        self.palette_rev.fetch_add(1, Ordering::Relaxed);
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_notice(&self, msg: impl Into<String>) {
        if let Ok(mut n) = self.notice.lock() {
            *n = (msg.into(), now_ms());
        }
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn notice(&self) -> Option<String> {
        let n = self.notice.lock().ok()?;
        if n.0.is_empty() || now_ms().saturating_sub(n.1) > 5000 {
            return None;
        }
        Some(n.0.clone())
    }

    pub fn apps(&self) -> Vec<AppEntry> {
        if let Ok(mut c) = self.apps_cache.lock() {
            if c.is_none() {
                *c = Some(apps::load_apps());
            }
            if let Some(v) = c.as_ref() {
                return v.clone();
            }
        }
        apps::load_apps()
    }

    pub fn refresh_apps(&self) {
        let list = apps::load_apps();
        if let Ok(mut c) = self.apps_cache.lock() {
            *c = Some(list);
        }
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    /* ----------------------- overlay visibility ---------------------- */

    pub fn overlay_open(&self) -> bool {
        self.overlay_open.load(Ordering::Relaxed)
    }

    pub fn overlay_tab(&self) -> usize {
        self.overlay_tab.load(Ordering::Relaxed) as usize
    }

    pub fn open_overlay(&self, tab: Option<usize>, toggle: bool) {
        if let Some(t) = tab {
            let same = self.overlay_tab() == t;
            self.overlay_tab.store(t as u64, Ordering::Relaxed);
            if toggle && same && self.overlay_open() {
                self.overlay_open.store(false, Ordering::Relaxed);
            } else {
                self.overlay_open.store(true, Ordering::Relaxed);
            }
        } else if toggle && self.overlay_open() {
            self.overlay_open.store(false, Ordering::Relaxed);
        } else {
            self.overlay_open.store(true, Ordering::Relaxed);
        }
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn close_overlay(&self) {
        self.overlay_open.store(false, Ordering::Relaxed);
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_tab(&self, idx: usize) {
        self.overlay_tab.store(idx as u64, Ordering::Relaxed);
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    /* -------------------------- services ----------------------------- */

    pub fn lyrics(&self) -> Lyrics {
        self.lyrics_state.lock().map(|l| l.clone()).unwrap_or_default()
    }

    pub fn custom_output(&self, id: &str) -> Option<String> {
        self.custom_runner.lock().ok()?.output(id)
    }

    pub fn sync_custom_widgets(&self) {
        let list = widgets::load_custom_widgets();
        if let Ok(mut r) = self.custom_runner.lock() {
            r.sync(&list);
        }
        if let Ok(mut c) = self.custom_widgets.lock() {
            *c = list.clone();
        }
        self.data_rev.fetch_add(1, Ordering::Relaxed);
    }

    pub fn custom_widgets(&self) -> Vec<CustomWidget> {
        self.custom_widgets
            .lock()
            .map(|c| c.clone())
            .unwrap_or_else(|_| widgets::load_custom_widgets())
    }

    pub fn eq_status(&self) -> String {
        self.eq_status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn request_eq(&self, enabled: bool, preset: &str) {
        let preset = preset.to_string();
        self.update_config(
            |c| {
                c.music.eq_enabled = enabled;
                c.music.equalizer_preset = preset.clone();
            },
            false,
        );
        let core = self.arc_handle();
        thread::spawn(move || {
            let res = if let Ok(mut eq) = core.eq.lock() {
                if enabled {
                    eq.set_preset(&preset).and_then(|_| {
                        if eq.is_enabled() {
                            Ok(())
                        } else {
                            eq.enable(&preset)
                        }
                    })
                } else {
                    eq.disable();
                    Ok(())
                }
            } else {
                Err("equalizer ocupado".to_string())
            };
            match res {
                Ok(()) => {
                    let msg = core.eq_status();
                    if !msg.is_empty() {
                        core.set_notice(msg);
                    }
                }
                Err(e) => core.set_notice(format!("Equalizer: {e}")),
            }
            core.data_rev.fetch_add(1, Ordering::Relaxed);
        });
    }

    pub fn request_palette_apply(&self) {
        if self.palette_applying.swap(true, Ordering::SeqCst) {
            self.set_notice("Paleta: já aplicando…");
            return;
        }
        let cfg = self.cfg();
        palette::sync_matugen_config(&cfg);
        let core = self.arc_handle();
        thread::spawn(move || {
            let res = palette::apply_current_palette(&cfg);
            core.palette_applying.store(false, Ordering::SeqCst);
            match res {
                Ok(()) => {
                    core.reload_palette();
                    core.set_notice("Paleta aplicada");
                }
                Err(e) => {
                    let msg: String = e.lines().last().unwrap_or("erro").chars().take(120).collect();
                    core.set_notice(format!("Paleta: {msg}"));
                }
            }
            core.palette_rev.fetch_add(1, Ordering::Relaxed);
            core.data_rev.fetch_add(1, Ordering::Relaxed);
        });
    }

    pub fn apply_wallpaper(&self, path: PathBuf) {
        let core = self.arc_handle();
        self.set_notice(format!(
            "Aplicando wallpaper {}…",
            path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()
        ));
        thread::spawn(move || {
            match wallpaper::run_apply(&path) {
                Ok(()) => {
                    if let Ok(mut wm) = core.wallpapers.lock() {
                        wm.current = Some(path.clone());
                    }
                    core.wallpaper_rev.fetch_add(1, Ordering::Relaxed);
                    core.reload_palette();
                    core.set_notice("Wallpaper aplicado");
                }
                Err(e) => core.set_notice(format!("Wallpaper: {e}")),
            }
            core.data_rev.fetch_add(1, Ordering::Relaxed);
        });
    }

    pub fn wallpapers(&self) -> std::sync::MutexGuard<'_, WallpaperManager> {
        match self.wallpapers.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        }
    }

    pub fn set_power_mode(&self, mode: &str) {
        let mode = mode.to_string();
        let core = self.arc_handle();
        thread::spawn(move || match system::set_power_mode(&mode) {
            Ok(()) => {
                core.update_config(
                    |c| {
                        c.power.mode = mode.clone();
                    },
                    false,
                );
                core.set_notice(format!("Modo de energia: {mode}"));
            }
            Err(e) => core.set_notice(e),
        });
    }

    pub fn set_light_mode(&self, mode: &str) {
        let mode = mode.to_string();
        let core = self.arc_handle();
        thread::spawn(move || {
            let res = system::set_light_mode(&mode);
            core.update_config(
                |c| {
                    c.power.light_mode = mode.clone();
                },
                false,
            );
            match res {
                Ok(()) => core.set_notice(format!("Modo: {mode}")),
                Err(e) => core.set_notice(e),
            }
        });
    }

    pub fn mpris_cover_path(&self) -> Option<PathBuf> {
        let url = {
            let s = self.mpris.lock().ok()?;
            s.art_url.clone()
        };
        if url.is_empty() {
            return None;
        }
        if let Some(p) = decode_file_url(&url) {
            if p.is_file() {
                return Some(p);
            }
        } else if !url.starts_with("http") && Path::new(&url).is_file() {
            return Some(PathBuf::from(url));
        }
        let key = hash_str(&url);
        let dir = cache_dir().join("art");
        let _ = fs::create_dir_all(&dir);
        for ext in ["img", "jpg", "jpeg", "png", "webp"] {
            let p = dir.join(format!("{key:016x}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    fn start_cover_download(&self, url: &str) {
        let dir = cache_dir().join("art");
        let _ = fs::create_dir_all(&dir);
        let key = hash_str(url);
        let dest = dir.join(format!("{key:016x}.img"));
        let core = self.arc_handle();
        let u = url.to_string();
        thread::spawn(move || {
            let status = Command::new("curl")
                .args(["-fsSL", "--max-time", "10", "-o"])
                .arg(&dest)
                .arg(&u)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let ok = status.map(|s| s.success()).unwrap_or(false);
            if ok && dest.is_file() {
                // Keep the canonical `.img` extension; decoding sniffs the
                // real image format from the file content.
            } else {
                let _ = fs::remove_file(&dest);
            }
            core.data_rev.fetch_add(1, Ordering::Relaxed);
        });
    }

    /// Loads the current album cover at `size`x`size` (cached, async download).
    pub fn cover(&self, size: u32) -> Option<Arc<Pixmap>> {
        let url = {
            let s = self.mpris.lock().ok()?;
            if !s.has_track() {
                String::new()
            } else {
                s.art_url.clone()
            }
        };
        let key = if url.is_empty() { String::new() } else { url.clone() };
        let mut st = self.cover.lock().ok()?;
        if st.loaded_key == key && st.size == size {
            return st.pixmap.clone();
        }
        if key.is_empty() {
            st.loaded_key.clear();
            st.pixmap = None;
            st.size = size;
            return None;
        }
        let path = if let Some(p) = decode_file_url(&key) {
            if p.is_file() { Some(p) } else { None }
        } else if key.starts_with("http") {
            let dir = cache_dir().join("art");
            let h = hash_str(&key);
            let mut found = None;
            for ext in ["img", "png", "jpg", "jpeg", "webp"] {
                let p = dir.join(format!("{h:016x}.{ext}"));
                if p.is_file() {
                    found = Some(p);
                    break;
                }
            }
            if found.is_none() && st.loading_key != key {
                st.loading_key = key.clone();
                drop(st);
                self.start_cover_download(&key);
                return None;
            }
            found
        } else if Path::new(&key).is_file() {
            Some(PathBuf::from(&key))
        } else {
            None
        };
        let Some(path) = path else {
            return None;
        };
        let pm = load_square_cover(&path, size);
        if let Some(pm) = pm {
            let arc = Arc::new(pm);
            st.loaded_key = key;
            st.pixmap = Some(arc.clone());
            st.size = size;
            Some(arc)
        } else {
            None
        }
    }

    fn refresh_cover_source(&self) {
        let src = {
            let s = self.mpris.lock().ok();
            s.map(|s| cover_source_key(&s)).unwrap_or_default()
        };
        let Ok(mut st) = self.cover.lock() else { return };
        if st.source_key != src {
            st.source_key = src;
            st.loaded_key.clear();
            st.pixmap = None;
            st.loading_key.clear();
            drop(st);
            self.data_rev.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Background polling shared by surfaces; returns the current data
    /// revision.  Cheap to call frequently.
    pub fn tick(&self) -> u64 {
        let now = now_ms();
        let last = self.last_tick_ms.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 50 {
            return self.data_rev.load(Ordering::Relaxed);
        }
        self.last_tick_ms.store(now, Ordering::Relaxed);

        // Matugen (run asynchronously by wallpaper.sh or the palette worker)
        // updates colors.conf in place; reload it as soon as it changes.
        let cm = file_mtime_ms(&crate::config::colors_path());
        if cm != 0 && cm != self.colors_mtime_ms.load(Ordering::Relaxed) {
            self.colors_mtime_ms.store(cm, Ordering::Relaxed);
            self.reload_palette();
        }

        // Lyrics requests/polling.
        let track = {
            let s = match self.mpris.lock() {
                Ok(s) => s.clone(),
                Err(p) => p.into_inner().clone(),
            };
            s
        };
        let key = if track.has_track() {
            format!("{}|{}|{}", track.title, track.artist, track.album)
        } else {
            String::new()
        };
        let mut need_request: Option<(String, String, String, String, i64)> = None;
        if let Ok(mut req) = self.lyrics_requested.lock() {
            if *req != key {
                *req = key.clone();
                if !key.is_empty() {
                    need_request = Some((
                        key.clone(),
                        track.title.clone(),
                        track.artist.clone(),
                        track.album.clone(),
                        track.length_us / 1_000_000,
                    ));
                }
                if let Ok(mut ls) = self.lyrics_state.lock() {
                    *ls = Lyrics { key: key.clone(), loading: !key.is_empty(), ..Default::default() };
                }
                self.data_rev.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some((k, title, artist, album, dur)) = need_request {
            if let Ok(client) = self.lyrics_client.lock() {
                client.request(&k, &title, &artist, &album, dur);
            }
        }
        if let Ok(client) = self.lyrics_client.lock() {
            if let Some(new) = client.poll() {
                if let Ok(mut ls) = self.lyrics_state.lock() {
                    if ls.key == new.key {
                        *ls = new;
                        self.data_rev.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }

        // Wallpaper thumbnails.
        let mut wall_dirty = false;
        if let Ok(mut wm) = self.wallpapers.lock() {
            if wm.poll() {
                wall_dirty = true;
            }
            if let Some(cur) = current_wallpaper().map(PathBuf::from) {
                if wm.current.as_deref() != Some(cur.as_path()) {
                    wm.current = Some(cur);
                    wall_dirty = true;
                }
            }
        }
        if wall_dirty {
            self.wallpaper_thumb_rev.fetch_add(1, Ordering::Relaxed);
        }

        // Cover art reset on track change.
        self.refresh_cover_source();

        // Cava only runs while the visualizer is actually on screen and
        // audio is playing.
        let cfg_cava_widget = {
            let cfg_a = self.cfg.lock().ok().map(|c| {
                c.bar.left.iter().chain(c.bar.center.iter()).chain(c.bar.right.iter()).any(|w| w == "cava")
            });
            cfg_a.unwrap_or(false)
        };
        let want_cava = track.is_playing()
            && (cfg_cava_widget || (self.overlay_open() && self.overlay_tab() == 26));
        self.cava.set_active(want_cava);

        // Custom widget outputs fingerprint.
        let custom_list = self.custom_widgets.lock().map(|c| c.clone()).unwrap_or_default();
        let mut cparts = String::new();
        let mut sig: u64 = 1469598103934665603;
        for w in &custom_list {
            if let Some(o) = self.custom_output(&w.id) {
                cparts.push_str(&w.id);
                cparts.push('=');
                cparts.push_str(&o);
                cparts.push(';');
            }
        }
        sig ^= hash_str(&cparts);
        let custom_changed = {
            if let Ok(mut cs) = self.custom_sig.lock() {
                let changed = cs.0 != sig;
                cs.0 = sig;
                cs.1 = cparts;
                changed
            } else {
                false
            }
        };

        // Global display fingerprint.
        let mut fp = signature(
            &self.system,
            &self.mango,
            &track,
            &self.weather.snapshot(),
            self.lyrics_state.lock().ok().and_then(|l| {
                l.current(track.position_now_us()).map(|(i, _, _)| i as u64)
            }),
        );
        // Clock minute.
        let t = local_time();
        fp ^= ((t.hour * 60 + t.min) as u64).wrapping_mul(0x9e3779b97f4a7c15);
        let changed = {
            if let Ok(mut prev) = self.last_sig.lock() {
                let ch = *prev != fp;
                *prev = fp;
                ch
            } else {
                false
            }
        };
        if changed || custom_changed {
            self.data_rev.fetch_add(1, Ordering::Relaxed);
        }
        // Overlay 'now playing' progress and lyric transitions need updates
        // while visible even if the global signature is stable.
        self.data_rev.load(Ordering::Relaxed)
    }

    pub fn request_quit(&self) {
        self.quit.store(true, Ordering::Relaxed);
    }

    pub fn quitting(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }

    pub fn shutdown(&self) {
        if let Ok(mut eq) = self.eq.lock() {
            if eq.is_enabled() {
                eq.disable();
            }
        }
        self.cava.set_active(false);
        let _ = fs::remove_file(socket_path());
    }

    pub fn arc_handle(&self) -> Arc<Core> {
        // SAFETY: Core is always created inside an Arc and kept alive for the
        // entire process lifetime; this helper reconstructs a handle from the
        // raw pointer stored in `self_weak`.
        let ptr = self.self_ptr.load(Ordering::Relaxed) as *const Core;
        unsafe {
            let arc = Arc::from_raw(ptr);
            let cloned = arc.clone();
            std::mem::forget(arc);
            cloned
        }
    }

    /// Registers the owning Arc pointer.  Must be called right after creation.
    pub fn bind_self(self: &Arc<Self>) {
        // Keeps one strong reference alive for the entire process lifetime so
        // `arc_handle()` can safely clone handles from worker threads.
        let _ = Arc::into_raw(self.clone());
        self.self_ptr.store(Arc::as_ptr(self) as u64, Ordering::Relaxed);
    }

    /* ----------------------------- IPC ------------------------------- */

    pub fn handle_ipc(&self, line: &str) -> String {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            return "err vazio\n".into();
        }
        match parts[0] {
            "toggle" => {
                let tab = parts.get(1).and_then(|n| tab_index(n));
                self.open_overlay(tab, true);
                format!("ok {}\n", if self.overlay_open() { "open" } else { "closed" })
            }
            "open" => {
                let tab = parts.get(1).and_then(|n| tab_index(n));
                if let Some(t) = tab {
                    self.set_tab(t);
                }
                self.open_overlay(None, false);
                "ok open\n".into()
            }
            "close" => {
                self.close_overlay();
                "ok closed\n".into()
            }
            "tab" => {
                if let Some(t) = parts.get(1).and_then(|n| tab_index(n)) {
                    self.set_tab(t);
                    "ok\n".into()
                } else {
                    "err aba inválida\n".into()
                }
            }
            "status" => {
                let cfg = self.cfg();
                format!(
                    "open={} tab={} bar_mode={} light={} power={}\n",
                    self.overlay_open(),
                    tab_id(self.overlay_tab()),
                    cfg.bar.mode,
                    cfg.power.light_mode,
                    cfg.power.mode
                )
            }
            "reload" => {
                let fresh = Config::load();
                if let Ok(mut g) = self.cfg.lock() {
                    *g = fresh.clone();
                }
                self.reload_palette();
                self.weather.update(&fresh.weather);
                self.config_rev.fetch_add(1, Ordering::Relaxed);
                self.data_rev.fetch_add(1, Ordering::Relaxed);
                "ok reloaded\n".into()
            }
            "quit" => {
                self.request_quit();
                "ok quitting\n".into()
            }
            "lock" => {
                spawn_lock_screen();
                "ok lock\n".into()
            }
            "wallpaper" => {
                let arg = parts.get(1).copied().unwrap_or("");
                if arg.is_empty() {
                    return "err uso: wallpaper <caminho>\n".into();
                }
                let path = crate::config::expand_tilde(arg);
                if path.is_file() {
                    self.apply_wallpaper(path);
                    "ok wallpaper\n".into()
                } else {
                    "err wallpaper não encontrado\n".into()
                }
            }
            "brightness" => {
                let arg = parts.get(1).copied().unwrap_or("");
                let cur = system::read_brightness().unwrap_or(50) as i32;
                let val = match arg {
                    "up" | "+" => (cur + 5).min(100),
                    "down" | "-" => (cur - 5).max(5),
                    other => other.parse::<i32>().unwrap_or(cur).clamp(1, 100),
                };
                match system::set_brightness(val as u8) {
                    Ok(()) => {
                        if let Ok(mut s) = self.system.lock() {
                            s.brightness = Some(val as u8);
                        }
                        self.data_rev.fetch_add(1, Ordering::Relaxed);
                        "ok brightness\n".into()
                    }
                    Err(e) => format!("err {e}\n"),
                }
            }
            "volume" => {
                let arg = parts.get(1).copied().unwrap_or("");
                let cur = self.system.lock().map(|s| s.volume).unwrap_or(50) as i32;
                let mut new_volume: Option<(u8, bool)> = None;
                let res = match arg {
                    "mute" => match system::toggle_mute() {
                        Ok(()) => {
                            let muted = !self.system.lock().map(|s| s.muted).unwrap_or(false);
                            new_volume = Some((cur.clamp(0, 100) as u8, muted));
                            "ok\n".into()
                        }
                        Err(e) => format!("err {e}\n"),
                    },
                    "up" | "+" => match system::set_volume((cur + 5).clamp(0, 100) as u8) {
                        Ok(()) => {
                            new_volume = Some(((cur + 5).clamp(0, 100) as u8, false));
                            "ok\n".into()
                        }
                        Err(e) => format!("err {e}\n"),
                    },
                    "down" | "-" => match system::set_volume((cur - 5).clamp(0, 100) as u8) {
                        Ok(()) => {
                            new_volume = Some(((cur - 5).clamp(0, 100) as u8, false));
                            "ok\n".into()
                        }
                        Err(e) => format!("err {e}\n"),
                    },
                    other => {
                        if let Ok(v) = other.parse::<i32>() {
                            match system::set_volume(v.clamp(0, 100) as u8) {
                                Ok(()) => {
                                    new_volume = Some((v.clamp(0, 100) as u8, false));
                                    "ok\n".into()
                                }
                                Err(e) => format!("err {e}\n"),
                            }
                        } else {
                            "err volume inválido\n".into()
                        }
                    }
                };
                if let Some((vol, muted)) = new_volume {
                    if let Ok(mut s) = self.system.lock() {
                        s.volume = vol;
                        s.muted = muted;
                    }
                    self.data_rev.fetch_add(1, Ordering::Relaxed);
                }
                res
            }
            "power" => {
                let mode = parts.get(1).copied().unwrap_or("");
                if ["economy", "balanced", "performance"].contains(&mode) {
                    self.set_power_mode(mode);
                    "ok\n".into()
                } else {
                    "err modo inválido\n".into()
                }
            }
            "light" => {
                let mode = parts.get(1).copied().unwrap_or("");
                if ["normal", "light", "ultra"].contains(&mode) {
                    self.set_light_mode(mode);
                    "ok\n".into()
                } else {
                    "err modo inválido\n".into()
                }
            }
            "eq" => {
                let arg = parts.get(1).copied().unwrap_or("");
                if arg == "off" {
                    self.request_eq(false, &self.cfg().music.equalizer_preset);
                } else if arg == "on" {
                    let p = self.cfg().music.equalizer_preset;
                    self.request_eq(true, &p);
                } else if !arg.is_empty() {
                    self.request_eq(true, arg);
                }
                "ok\n".into()
            }
            "palette" => {
                match parts.get(1).copied() {
                    Some("adaptive") => {
                        let val = matches!(parts.get(2).copied(), Some("on" | "1" | "true"));
                        self.update_config(
                            |c| {
                                c.palette.adaptive = val;
                                c.palette.source = if val { "wallpaper".into() } else { "color".into() };
                            },
                            true,
                        );
                        if val {
                            self.request_palette_apply();
                        }
                        "ok\n".into()
                    }
                    _ => {
                        self.request_palette_apply();
                        "ok palette\n".into()
                    }
                }
            }
            "notify" => {
                self.set_notice(parts[1..].join(" "));
                "ok\n".into()
            }
            other => format!("err comando desconhecido: {other}\n"),
        }
    }
}


/// Executes a system power action using the first available mechanism.
pub fn system_power_action(action: &str) -> Result<(), String> {
    let candidates: &[&[&str]] = match action {
        "reboot" => &[
            &["systemctl", "reboot"],
            &["loginctl", "reboot"],
            &["sudo", "-n", "reboot"],
            &["sudo", "-n", "/sbin/reboot"],
        ],
        "poweroff" => &[
            &["systemctl", "poweroff"],
            &["loginctl", "poweroff"],
            &["sudo", "-n", "poweroff"],
            &["sudo", "-n", "/sbin/poweroff"],
        ],
        "suspend" => &[
            &["systemctl", "suspend"],
            &["loginctl", "suspend"],
            &["zzz"],
            &["sudo", "-n", "pm-suspend"],
        ],
        _ => return Err(format!("ação desconhecida: {action}")),
    };
    for cmd in candidates {
        if which_available(cmd[0]) {
            let out = Command::new(cmd[0])
                .args(&cmd[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if let Ok(st) = out {
                if st.success() {
                    return Ok(());
                }
            }
        }
    }
    Err(format!("não foi possível executar {action}"))
}

fn which_available(prog: &str) -> bool {
    if prog.contains('/') {
        return Path::new(prog).is_file();
    }
    std::env::var("PATH")
        .map(|p| p.split(':').any(|d| Path::new(d).join(prog).is_file()))
        .unwrap_or(false)
}

/// Opens the installer in the configured terminal.
pub fn open_installer(cfg: &Config) {
    let mut terms: Vec<String> = vec![cfg.launcher.terminal.clone()];
    for t in ["foot", "kitty", "alacritty", "xterm", "konsole"] {
        if !terms.iter().any(|x| x == t) {
            terms.push(t.to_string());
        }
    }
    let exe = std::env::current_exe().ok();
    let installer = exe
        .as_ref()
        .and_then(|e| {
            let p = e.with_file_name("infinite-installer");
            if p.is_file() { Some(p) } else { None }
        })
        .unwrap_or_else(|| PathBuf::from("infinite-installer"));
    for t in terms {
        if !which_available(&t) {
            continue;
        }
        let child = Command::new(&t)
            .arg("-e")
            .arg(&installer)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            // Reap the terminal when it closes so the daemon never keeps zombies.
            let _ = std::thread::Builder::new()
                .name("installer-wait".into())
                .spawn(move || {
                    let _ = child.wait();
                });
            return;
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// Adds the hidden pointer used by `arc_handle`.  Declared separately so the
// struct definition above stays readable.
impl Core {
    pub fn init() -> Arc<Self> {
        let core = Core::new();
        core.bind_self();
        core
    }
}

fn signature(
    system: &SharedSystem,
    mango: &SharedMango,
    track: &MprisState,
    weather: &weather::WeatherData,
    lyric_idx: Option<u64>,
) -> u64 {
    let mut s: u64 = 1469598103934665603;
    let mut mix = |v: u64| {
        s ^= v;
        s = s.wrapping_mul(1099511628211);
    };
    if let Ok(sys) = system.lock() {
        // Quantize noisy samples so an idle bar is not redrawn every second.
        mix((sys.cpu / 4.0).round() as u64);
        mix(sys.mem_used_mb / 64);
        mix(sys.swap_used_mb / 64);
        mix(sys.volume as u64);
        mix(sys.muted as u64);
        mix(sys.mic_muted as u64);
        mix(sys.brightness.unwrap_or(0) as u64);
        mix((sys.wifi.signal / 10) as u64);
        mix(sys.wifi.connected as u64);
        mix(sys.ethernet as u64);
        mix(sys.bt_powered as u64);
        mix(sys.bt_connected as u64);
        mix(hash_str(&sys.power_mode));
        mix(hash_str(&sys.light_mode));
        if let Some(b) = &sys.battery {
            mix(b.capacity as u64);
            mix(b.status.len() as u64);
        }
        if let Some(ssid) = &sys.wifi.ssid {
            mix(hash_str(ssid));
        }
    }
    if let Ok(m) = mango.lock() {
        mix(m.active_tag as u64);
        mix(m.clients.len() as u64);
        mix(hash_str(&m.active_title));
        mix(m.active_id);
    }
    mix(track.status.len() as u64);
    mix(hash_str(&track.title));
    mix(hash_str(&track.artist));
    mix(track.player.len() as u64);
    mix(lyric_idx.unwrap_or(0));
    mix(hash_str(&weather.description));
    mix((weather.temp_c * 10.0) as i64 as u64);
    s
}

fn load_square_cover(path: &Path, size: u32) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = img.crop_imm(x, y, side, side);
    let resized = cropped
        .resize_exact(size, size, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let mut pm = Pixmap::new(size, size)?;
    for (src, dst) in resized.pixels().zip(pm.data_mut().chunks_exact_mut(4)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = src[3];
    }
    crate::draw::round_pixmap(&pm, size as f32 * 0.08)
}

/// Executes `infinite-lock` (sibling binary or PATH) detached.
pub fn spawn_lock_screen() {
    let exe = std::env::current_exe().ok();
    let sibling = exe.as_ref().and_then(|e| {
        let p = e.with_file_name("infinite-lock");
        if p.is_file() { Some(p) } else { None }
    });
    let prog = sibling.unwrap_or_else(|| PathBuf::from("infinite-lock"));
    if let Ok(mut child) = Command::new(prog)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        // Reap the lock process after unlock; the daemon stays alive meanwhile.
        let _ = std::thread::Builder::new()
            .name("lock-wait".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

/// Sends a command to a running daemon over the Unix socket.
pub fn ipc_send(cmd: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let mut stream =
        UnixStream::connect(socket_path()).map_err(|e| format!("daemon não está rodando ({e})"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .ok();
    stream
        .write_all(format!("{cmd}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let _ = reader.read_line(&mut line);
    Ok(line.trim().to_string())
}

/// Helper for surfaces: keeps track of the last seen revisions and returns
/// true when a redraw is needed.
#[derive(Default)]
pub struct RevWatch {
    pub data: u64,
    pub config: u64,
    pub palette: u64,
    pub profile: u64,
    pub wallpaper: u64,
    pub thumbs: u64,
}

impl RevWatch {
    pub fn changed(&mut self, core: &Core) -> bool {
        let d = core.tick();
        let c = core.config_rev.load(Ordering::Relaxed);
        let p = core.palette_rev.load(Ordering::Relaxed);
        let pr = core.profile_rev.load(Ordering::Relaxed);
        let w = core.wallpaper_rev.load(Ordering::Relaxed);
        let t = core.wallpaper_thumb_rev.load(Ordering::Relaxed);
        let first = self.data == 0 && self.config == 0;
        let changed = first
            || d != self.data
            || c != self.config
            || p != self.palette
            || pr != self.profile
            || w != self.wallpaper
            || t != self.thumbs;
        self.data = d;
        self.config = c;
        self.palette = p;
        self.profile = pr;
        self.wallpaper = w;
        self.thumbs = t;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_ids_and_aliases_resolve() {
        assert_eq!(TABS.len(), 31);
        for (i, (id, _, _)) in TABS.iter().enumerate() {
            assert_eq!(tab_index(id), Some(i), "aba {id} deve resolver para {i}");
            assert_eq!(tab_id(i), *id);
        }
        assert_eq!(tab_index("tema"), tab_index("appearance"));
        assert_eq!(tab_index("papel de parede"), tab_index("wallpaper"));
        assert_eq!(tab_index("paineis"), tab_index("bar"));
        assert_eq!(tab_index("janelas"), tab_index("windows"));
        assert_eq!(tab_index("idioma"), tab_index("language"));
        assert_eq!(tab_index("sobre"), tab_index("about"));
        assert_eq!(tab_index("loja"), tab_index("widgets"));
        assert_eq!(tab_index("perfil"), tab_index("profile"));
        assert_eq!(tab_index("musica"), tab_index("music"));
        assert_eq!(tab_index("power"), Some(17));
        assert_eq!(tab_index("apps"), Some(22));
        assert_eq!(tab_index("system"), Some(30));
        assert_eq!(tab_index("controles"), Some(26));
        assert_eq!(tab_index("nao-existe"), None);
    }
}
