//! Infinite Lock — lightweight Caelestia-inspired lock screen / greeter.
//!
//! Runs as a single wlr-layer-shell overlay surface with exclusive keyboard,
//! authenticates through the system PAM stack and shows live stats, weather
//! and MPRIS media without spawning heavy dependencies.

use rust_panels::config::{self, Config};
use rust_panels::core::full_date_string;
use rust_panels::draw::{draw_pixmap_scaled, fill_round_rect, round_pixmap, stroke_round_rect, Painter};
use rust_panels::mpris::{self, MprisCmd, MprisState, SharedMpris};
use rust_panels::pam;
use rust_panels::profile::{self, SystemUser};
use rust_panels::ui::*;
use rust_panels::weather::{self, WeatherData, WeatherHandle};
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use tiny_skia::{Color, Pixmap};

fn card_bg() -> Color { Color::from_rgba8(13, 16, 21, 160) }
fn card_border() -> Color { Color::from_rgba8(255, 255, 255, 34) }
fn text_col() -> Color { Color::from_rgba8(248, 249, 252, 246) }
fn dim_col() -> Color { Color::from_rgba8(240, 242, 248, 158) }
fn error_col() -> Color { Color::from_rgba8(255, 126, 126, 245) }

macro_rules! CARD_BG { () => { card_bg() } }
macro_rules! CARD_BORDER { () => { card_border() } }
macro_rules! TEXT { () => { text_col() } }
macro_rules! DIM { () => { dim_col() } }
macro_rules! ERROR { () => { error_col() } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum LockAct {
    Submit,
    PlayPause,
    Prev,
    Next,
    UserPrev,
    UserNext,
    FocusUser,
    FocusPass,
}

#[derive(Clone, Copy)]
struct Hit {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    act: LockAct,
}

#[derive(Clone, Debug, Default)]
struct SysStats {
    cpu: f32,
    mem_used_mb: u64,
    mem_total_mb: u64,
    uptime_secs: u64,
    load1: f32,
    battery: Option<(u8, bool)>,
}

fn read_cpu_times() -> (u64, u64) {
    let Ok(text) = std::fs::read_to_string("/proc/stat") else {
        return (0, 0);
    };
    let Some(line) = text.lines().next() else {
        return (0, 0);
    };
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse::<u64>().ok())
        .collect();
    if vals.len() < 4 {
        return (0, 0);
    }
    // user nice system idle [iowait irq softirq steal]
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    let total: u64 = vals.iter().take(8).sum();
    (total, idle)
}

fn read_meminfo() -> (u64, u64) {
    let Ok(text) = std::fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let get = |key: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let total = get("MemTotal:");
    let avail = get("MemAvailable:");
    let used = total.saturating_sub(avail);
    (used / 1024, total / 1024)
}

fn read_uptime() -> u64 {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok()))
        .map(|v| v as u64)
        .unwrap_or(0)
}

fn read_load1() -> f32 {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse::<f32>().ok()))
        .unwrap_or(0.0)
}

fn read_battery() -> Option<(u8, bool)> {
    let rd = std::fs::read_dir("/sys/class/power_supply").ok()?;
    for e in rd.flatten() {
        let p = e.path();
        let typ = std::fs::read_to_string(p.join("type")).unwrap_or_default();
        if !typ.trim().eq_ignore_ascii_case("Battery") {
            continue;
        }
        let cap = std::fs::read_to_string(p.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok());
        if let Some(c) = cap {
            let status = std::fs::read_to_string(p.join("status")).unwrap_or_default();
            let charging = status.to_lowercase().contains("charg");
            return Some((c, charging));
        }
    }
    None
}

fn format_uptime(secs: u64) -> String {
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    if d > 0 {
        format!("{d}d {h}h {m}min")
    } else if h > 0 {
        format!("{h}h {m}min")
    } else {
        format!("{m}min")
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn decode_wallpaper(path: &Path, tw: u32, th: u32, blur: bool) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let (iw, ih) = (img.width().max(1), img.height().max(1));
    let target = tw as f32 / th as f32;
    let src = iw as f32 / ih as f32;
    let (cw, ch) = if src > target {
        (((ih as f32) * target).round() as u32, ih)
    } else {
        (iw, ((iw as f32) / target).round() as u32)
    };
    let cw = cw.clamp(1, iw);
    let ch = ch.clamp(1, ih);
    let x = (iw - cw) / 2;
    let y = (ih - ch) / 2;
    let cropped = img.crop_imm(x, y, cw, ch);
    let resized = if blur {
        let small = cropped.resize_exact((tw / 10).max(1), (th / 10).max(1), image::imageops::FilterType::Triangle);
        small.resize_exact(tw, th, image::imageops::FilterType::Triangle)
    } else {
        cropped.resize_exact(tw, th, image::imageops::FilterType::Triangle)
    };
    let rgba = resized.to_rgba8();
    let mut pm = Pixmap::new(tw.max(1), th.max(1))?;
    for (src, dst) in rgba.pixels().zip(pm.data_mut().chunks_exact_mut(4)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = src[3];
    }
    Some(pm)
}

fn decode_cover(path: &Path, size: u32) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let side = w.min(h);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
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
    round_pixmap(&pm, size as f32 * 0.14)
}

fn find_wallpaper(cfg: &Config) -> Option<PathBuf> {
    if let Some(p) = config::current_wallpaper() {
        let pb = config::expand_tilde(&p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let dir = config::wallpaper_dir(cfg);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && matches!(
                    p.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()).as_deref(),
                    Some("png" | "jpg" | "jpeg" | "webp")
                )
        })
        .collect();
    files.sort();
    files.into_iter().next()
}

fn local_art_path(url: &str) -> Option<PathBuf> {
    if let Some(rest) = url.strip_prefix("file://") {
        let decoded = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some(PathBuf::from(decoded));
    }
    if url.starts_with('/') {
        let p = PathBuf::from(url);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

struct LockApp {
    cfg: Config,
    pal: rust_panels::palette::ShellPalette,
    greeter: bool,
    users: Vec<SystemUser>,
    user_idx: usize,
    username: String,
    password: String,
    focus_user: bool,
    auth_pending: bool,
    auth_rx: Option<Receiver<Result<(), String>>>,
    auth_ok: bool,
    error: String,
    blocked_until: Option<Instant>,
    mpris: Option<SharedMpris>,
    mpris_tx: Option<Sender<MprisCmd>>,
    weather: Option<WeatherHandle>,
    stats: SysStats,
    last_cpu: (u64, u64),
    hits: Vec<Hit>,
    hover: Option<usize>,
    wallpaper: Option<Pixmap>,
    wall_dims: (u32, u32),
    avatar: Option<Pixmap>,
    avatar_key: String,
    cover: Option<Pixmap>,
    cover_key: String,
    cover_pending: Option<(String, PathBuf)>,
    last_slow: Instant,
    last_stat_tick: Instant,
    last_clock: String,
    last_stats_sig: u64,
    pending_stats_sig: u64,
    pending_stats_count: u8,
    last_mpris_sig: u64,
    last_weather_sig: u64,
    last_progress_bucket: i64,
}

impl LockApp {
    fn selected_user(&self) -> Option<&SystemUser> {
        self.users.get(self.user_idx)
    }

    fn new(greeter: bool, user_override: Option<String>, services: bool) -> Self {
        let cfg = Config::load();
        let pal = rust_panels::palette::ShellPalette::load();
        let mut users = profile::system_users();
        let current = profile::current_username();
        let mut user_idx = users.iter().position(|u| u.name == current).unwrap_or(0);
        if let Some(name) = user_override.as_ref() {
            if let Some(i) = users.iter().position(|u| &u.name == name) {
                user_idx = i;
            } else {
                users.push(SystemUser {
                    name: name.clone(),
                    uid: 0,
                    gid: 0,
                    gecos: String::new(),
                    home: profile::user_home(name),
                    shell: String::new(),
                });
                user_idx = users.len() - 1;
            }
        }
        let username = if greeter {
            users
                .get(user_idx)
                .map(|u| u.name.clone())
                .unwrap_or_else(|| current.clone())
        } else {
            user_override.unwrap_or(current)
        };
        let (mpris, mpris_tx) = if services {
            let (m, tx) = mpris::spawn_mpris(cfg.music.preferred_player.clone());
            (Some(m), Some(tx))
        } else {
            (None, None)
        };
        let weather_handle = if services { Some(weather::spawn_weather(cfg.weather.clone())) } else { None };
        let (total, idle) = read_cpu_times();
        let mut app = Self {
            cfg,
            pal,
            greeter,
            users,
            user_idx,
            username,
            password: String::new(),
            focus_user: false,
            auth_pending: false,
            auth_rx: None,
            auth_ok: false,
            error: String::new(),
            blocked_until: None,
            mpris,
            mpris_tx,
            weather: weather_handle,
            stats: SysStats::default(),
            last_cpu: (total, idle),
            hits: Vec::new(),
            hover: None,
            wallpaper: None,
            wall_dims: (0, 0),
            avatar: None,
            avatar_key: String::new(),
            cover: None,
            cover_key: String::new(),
            cover_pending: None,
            last_slow: Instant::now() - Duration::from_secs(10),
            last_stat_tick: Instant::now() - Duration::from_secs(10),
            last_clock: String::new(),
            last_stats_sig: 0,
            pending_stats_sig: 0,
            pending_stats_count: 0,
            last_mpris_sig: 0,
            last_weather_sig: 0,
            last_progress_bucket: -1,
        };
        app.refresh_stats();
        app.last_stats_sig = app.stats_signature();
        app
    }

    fn refresh_stats(&mut self) {
        let (total, idle) = read_cpu_times();
        let (prev_total, prev_idle) = self.last_cpu;
        let cpu = if total > prev_total {
            let dt = (total - prev_total) as f32;
            let di = idle.saturating_sub(prev_idle) as f32;
            ((1.0 - di / dt) * 100.0).clamp(0.0, 100.0)
        } else {
            self.stats.cpu
        };
        self.last_cpu = (total, idle);
        let (used, total_mb) = read_meminfo();
        self.stats = SysStats {
            cpu,
            mem_used_mb: used,
            mem_total_mb: total_mb,
            uptime_secs: read_uptime(),
            load1: read_load1(),
            battery: read_battery(),
        };
    }

    fn stats_signature(&self) -> u64 {
        // Quantized so the full-screen redraw only happens when a displayed
        // value visibly changes (an idle lock screen stays well below 1% CPU).
        let b = self
            .stats
            .battery
            .map(|(c, ch)| (c as u64 / 2) | ((ch as u64) << 7))
            .unwrap_or(0);
        ((self.stats.cpu / 5.0) as u64 & 0xff)
            | ((self.stats.mem_used_mb / 64) << 8)
            | ((self.stats.uptime_secs / 300) << 32)
            | (b << 48)
    }

    fn ensure_wallpaper(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        if self.wall_dims == (w, h) {
            return;
        }
        self.wall_dims = (w, h);
        let pal = self.pal.clone();
        let wf = w as f32;
        let hf = h as f32;
        // Compose the wallpaper once; every redraw then only copies the
        // cached pixels (much cheaper than blending full-screen layers).
        let Some(bg) = (match find_wallpaper(&self.cfg)
            .and_then(|p| decode_wallpaper(&p, w, h, self.cfg.lock.blur))
        {
            Some(wp) => Some(wp),
            None => Pixmap::new(w, h).map(|mut pm| {
                pm.fill(pal.bg_strong());
                fill_round_rect(
                    &mut pm,
                    0.0,
                    hf * 0.4,
                    wf,
                    hf * 0.6,
                    0.0,
                    with_alpha_value(pal.primary(), 0.10),
                );
                pm
            }),
        }) else {
            self.wallpaper = None;
            return;
        };
        self.wallpaper = Some(bg);
    }

    fn ensure_avatar(&mut self) {
        let key = if self.greeter {
            self.selected_user().map(|u| u.name.clone()).unwrap_or_else(|| self.username.clone())
        } else {
            profile::current_username()
        };
        if key == self.avatar_key {
            return;
        }
        self.avatar_key = key.clone();
        let current = profile::current_username();
        let path = if key == current {
            profile::configured_avatar(&self.cfg.profile.avatar)
                .or_else(|| self.selected_user().and_then(profile::avatar_for_user))
        } else {
            self.selected_user().and_then(profile::avatar_for_user)
        };
        self.avatar = path.and_then(|p| profile::load_avatar(&p, 84));
    }

    fn ensure_cover(&mut self, track: &MprisState) {
        let key = if track.art_url.is_empty() {
            if track.has_track() {
                format!("{}-{}", track.artist, track.album)
            } else {
                String::new()
            }
        } else {
            track.art_url.clone()
        };
        if key == self.cover_key {
            return;
        }
        self.cover_key = key.clone();
        self.cover = None;
        self.cover_pending = None;
        if key.is_empty() || !track.has_track() {
            return;
        }
        // Local file art can be decoded right away; remote URLs are fetched
        // in a detached thread into the cache and picked up by poll().
        if let Some(path) = local_art_path(&track.art_url) {
            self.cover = decode_cover(&path, 98);
            return;
        }
        if track.art_url.starts_with("http://") || track.art_url.starts_with("https://") {
            let cache = config::cache_dir();
            let _ = std::fs::create_dir_all(&cache);
            let path = cache.join(format!("lock-cover-{:016x}.img", fnv(&track.art_url)));
            if let Some(pm) = decode_cover(&path, 98) {
                self.cover = Some(pm);
                return;
            }
            let url = track.art_url.clone();
            let tmp = cache.join(format!("lock-cover-{:016x}.part", fnv(&url)));
            let dest = path.clone();
            let _ = std::thread::Builder::new().name("lock-cover".into()).spawn(move || {
                let ok = Command::new("curl")
                    .args(["-fsSL", "--max-time", "10", "-o"])
                    .arg(&tmp)
                    .arg(&url)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok && std::fs::rename(&tmp, &dest).is_ok() {
                    // Ready for the next poll.
                } else {
                    let _ = std::fs::remove_file(&tmp);
                }
            });
            self.cover_pending = Some((key, path));
        }
    }

    fn cycle_user(&mut self, delta: i32) {
        if self.users.is_empty() {
            return;
        }
        let n = self.users.len() as i32;
        self.user_idx = (self.user_idx as i32 + delta).rem_euclid(n) as usize;
        self.username = self.users[self.user_idx].name.clone();
        self.password.clear();
        self.error.clear();
        self.avatar_key.clear();
        self.avatar = None;
    }

    fn submit(&mut self) {
        if self.auth_pending || self.auth_ok {
            return;
        }
        if let Some(until) = self.blocked_until {
            if Instant::now() < until {
                return;
            }
        }
        if self.password.is_empty() {
            self.error = "Digite sua senha".into();
            return;
        }
        let user = if self.greeter {
            self.username.clone()
        } else {
            profile::current_username()
        };
        let password = self.password.clone();
        let (tx, rx) = mpsc::channel();
        let greeter = self.greeter;
        let _ = std::thread::Builder::new().name("lock-pam".into()).spawn(move || {
            let res = pam::authenticate(&user, &password).and_then(|()| {
                if greeter {
                    // Best-effort session registration for greeter mode.
                    let _ = pam::open_session(&user, &password);
                }
                Ok(())
            });
            let _ = tx.send(res);
        });
        self.auth_rx = Some(rx);
        self.auth_pending = true;
        self.error.clear();
    }

    fn execute(&mut self, act: LockAct) {
        match act {
            LockAct::Submit => self.submit(),
            LockAct::PlayPause => {
                if let Some(tx) = &self.mpris_tx {
                    let _ = tx.send(MprisCmd::PlayPause);
                }
            }
            LockAct::Prev => {
                if let Some(tx) = &self.mpris_tx {
                    let _ = tx.send(MprisCmd::Previous);
                }
            }
            LockAct::Next => {
                if let Some(tx) = &self.mpris_tx {
                    let _ = tx.send(MprisCmd::Next);
                }
            }
            LockAct::UserPrev => self.cycle_user(-1),
            LockAct::UserNext => self.cycle_user(1),
            LockAct::FocusUser => self.focus_user = true,
            LockAct::FocusPass => self.focus_user = false,
        }
    }

    /* ------------------------------- drawing ------------------------------ */

    fn draw_lock(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        self.ensure_wallpaper(pm.width(), pm.height());
        self.ensure_avatar();

        let pal = self.pal.clone();
        let track = self
            .mpris
            .as_ref()
            .and_then(|m| m.lock().ok().map(|s| s.clone()))
            .unwrap_or_default();
        self.ensure_cover(&track);
        let weather = self
            .weather
            .as_ref()
            .map(|wh| wh.snapshot())
            .unwrap_or_default();

        // Background: cached wallpaper (or a solid base).
        if let Some(bg) = &self.wallpaper {
            pm.data_mut().copy_from_slice(bg.data());
        } else {
            fill_round_rect(pm, 0.0, 0.0, w, h, 0.0, pal.bg_strong());
            fill_round_rect(pm, 0.0, h * 0.4, w, h * 0.6, 0.0, with_alpha_value(pal.primary(), 0.10));
        }
        // Vignette: smooth top fade and bottom band.
        gradient_round_rect(
            pm,
            0.0,
            0.0,
            w,
            h * 0.4,
            0.0,
            Color::from_rgba8(0, 0, 0, 89),
            Color::from_rgba8(0, 0, 0, 0),
        );
        gradient_round_rect(
            pm,
            0.0,
            h * 0.72,
            w,
            h * 0.28,
            0.0,
            Color::from_rgba8(0, 0, 0, 40),
            Color::from_rgba8(0, 0, 0, 0),
        );

        // ------------------------------ clock ------------------------------
        let time_top = (h * 0.065).max(22.0);
        let time_size = if h < 700.0 { 58.0 } else { 78.0 };
        let t = rust_panels::core::local_time();
        let clock = format!("{:02}:{:02}", t.hour, t.min);
        draw_text_center(painter, pm, w / 2.0, time_top, &clock, time_size, TEXT!());
        let date = full_date_string();
        draw_text_center(painter, pm, w / 2.0, time_top + time_size + 2.0, &date, 14.0, DIM!());

        // --------------------------- auth card -----------------------------
        let card_w = (w - 40.0).min(440.0);
        let card_h = if self.greeter { 248.0 } else { 240.0 };
        let card_x = (w - card_w) / 2.0;
        let card_y = (time_top + time_size + 48.0).max(h * 0.25);
        fill_round_rect(pm, card_x, card_y, card_w, card_h, 22.0, CARD_BG!());
        stroke_round_rect(pm, card_x + 0.5, card_y + 0.5, card_w - 1.0, card_h - 1.0, 22.0, 1.0, CARD_BORDER!());

        let asz = 80.0f32;
        let ax = card_x + 22.0;
        let ay = card_y + 20.0;
        let display_name_src;
        let avatar_drawn = self.avatar.is_some();
        if let Some(av) = &self.avatar {
            draw_pixmap_scaled(pm, av, ax, ay, asz, asz, 1.0);
        } else {
            let name_for_initial = if self.greeter {
                self.selected_user()
                    .map(|u| if u.gecos.is_empty() { u.name.clone() } else { u.gecos.clone() })
                    .unwrap_or_else(|| self.username.clone())
            } else {
                profile::display_name(&self.cfg.profile.name)
            };
            display_name_src = name_for_initial;
            let init = profile::initial_of(&display_name_src);
            fill_round_rect(pm, ax, ay, asz, asz, asz / 2.0, with_alpha_value(pal.primary(), 0.94));
            draw_text_center(painter, pm, ax + asz / 2.0, ay + 20.0, &init, 28.0, pal.color("onPrimary", 0xff101418));
        }
        if !avatar_drawn {
            stroke_round_rect(pm, ax + 0.5, ay + 0.5, asz - 1.0, asz - 1.0, asz / 2.0, 1.5, CARD_BORDER!());
        }
        let tx = ax + asz + 18.0;
        let name = if self.greeter {
            self.selected_user()
                .map(|u| if u.gecos.is_empty() { u.name.clone() } else { u.gecos.clone() })
                .unwrap_or_else(|| self.username.clone())
        } else {
            profile::display_name(&self.cfg.profile.name)
        };
        let max_name_w = (card_x + card_w - 26.0 - tx - if self.greeter { 62.0 } else { 0.0 }).max(80.0);
        let shown_name = fit_text(painter, &name, 17.0, max_name_w);
        painter.text_top(pm, tx, ay + 10.0, &shown_name, 17.0, TEXT!());
        let handle = format!("@{}", self.username);
        let shown_handle = fit_text(painter, &handle, 10.5, max_name_w);
        painter.text_top(pm, tx, ay + 36.0, &shown_handle, 10.5, DIM!());
        if self.greeter {
            let sub = if self.focus_user { "Selecionando usuário" } else { "Usuário da sessão" };
            painter.text_top(pm, tx, ay + 54.0, sub, 8.8, with_alpha_value(pal.primary(), 0.92));
            // User arrows on the right.
            let by = ay + 4.0;
            let bw = 26.0f32;
            let nx = card_x + card_w - 26.0 - bw;
            let px = nx - 6.0 - bw;
            draw_lock_btn(self, painter, pm, px, by, bw, "‹", LockAct::UserPrev);
            draw_lock_btn(self, painter, pm, nx, by, bw, "›", LockAct::UserNext);
            // Clicking the user text selects it with the keyboard.
            let idx = self.hits.len();
            let hover = self.hover == Some(idx);
            if hover || self.focus_user {
                stroke_round_rect(pm, ax - 3.0, ay - 3.0, asz + 6.0, asz + 6.0, asz / 2.0 + 3.0, 1.4, with_alpha_value(pal.primary(), 0.8));
            }
            self.hits.push(Hit { x: ax, y: ay, w: asz, h: asz, act: LockAct::FocusUser });
        } else {
            let host = std::env::var("HOSTNAME").unwrap_or_default();
            if !host.is_empty() {
                let shown = fit_text(painter, &host, 9.0, max_name_w);
                painter.text_top(pm, tx, ay + 55.0, &shown, 9.0, with_alpha_value(DIM!(), 0.75));
            }
        }

        // Password field.
        let fx = card_x + 22.0;
        let fy = card_y + (if self.greeter { 128.0 } else { 120.0 });
        let fw = card_w - 44.0;
        let fh = 44.0f32;
        let focused_pass = !self.auth_pending && !self.greeter || !self.focus_user;
        let border = if focused_pass { with_alpha_value(pal.primary(), 0.85) } else { Color::from_rgba8(255, 255, 255, 36) };
        fill_round_rect(pm, fx, fy, fw, fh, 13.0, Color::from_rgba8(4, 6, 10, 128));
        stroke_round_rect(pm, fx + 0.5, fy + 0.5, fw - 1.0, fh - 1.0, 13.0, if focused_pass { 1.6 } else { 1.0 }, border);
        draw_icon_box(painter, pm, fx + 22.0, fy + fh / 2.0, ICON_LOCK, 14.0, DIM!());
        let text_x = fx + 42.0;
        let text_max = fw - 42.0 - 46.0;
        let cy_text = fy + fh / 2.0;
        let baseline = cy_text + painter.ascent(15.0) * 0.36;
        if self.password.is_empty() {
            painter.text(pm, text_x, baseline, "Digite sua senha", 12.5, with_alpha_value(DIM!(), 0.65));
        } else {
            let count = self.password.chars().count().min(32);
            let dots: String = "•".repeat(count);
            let shown = fit_text(painter, &dots, 15.0, text_max);
            let dw = painter.text(pm, text_x, baseline, &shown, 15.0, TEXT!());
            if focused_pass {
                fill_round_rect(pm, text_x + dw + 3.0, fy + 12.0, 1.6, fh - 24.0, 0.8, with_alpha_value(pal.primary(), 0.95));
            }
        }
        // Submit button inside field.
        let sb = 32.0f32;
        let sbx = fx + fw - sb - 6.0;
        let sby = fy + (fh - sb) / 2.0;
        let sidx = self.hits.len();
        let shover = self.hover == Some(sidx);
        let sbg = if shover { with_alpha_value(pal.primary(), 0.95) } else { with_alpha_value(pal.primary(), 0.78) };
        fill_round_rect(pm, sbx, sby, sb, sb, sb / 2.0, sbg);
        draw_icon_box(painter, pm, sbx + sb / 2.0, sby + sb / 2.0, ICON_FORWARD, 12.5, pal.color("onPrimary", 0xff101418));
        self.hits.push(Hit { x: sbx, y: sby, w: sb, h: sb, act: LockAct::Submit });
        // Clicking the field focuses password entry.
        self.hits.push(Hit { x: fx, y: fy, w: fw, h: fh, act: LockAct::FocusPass });

        // Status/hint line.
        let hint_y = fy + fh + 14.0;
        if self.auth_pending {
            draw_text_center(painter, pm, card_x + card_w / 2.0, hint_y, "Verificando senha…", 10.5, with_alpha_value(pal.primary(), 0.95));
        } else if !self.error.is_empty() {
            let shown = fit_text(painter, &self.error, 10.5, fw - 8.0);
            draw_text_center(painter, pm, card_x + card_w / 2.0, hint_y, &shown, 10.5, ERROR!());
        } else {
            let hint = if self.greeter {
                if self.focus_user {
                    "↑↓ escolhe usuário · Tab volta à senha"
                } else {
                    "Enter desbloqueia · Tab seleciona usuário"
                }
            } else {
                "Pressione Enter para desbloquear"
            };
            draw_text_center(painter, pm, card_x + card_w / 2.0, hint_y, hint, 9.5, with_alpha_value(DIM!(), 0.8));
        }

        // --------------------------- bottom cards ---------------------------
        let margin = if w < 1000.0 { 14.0 } else { 22.0 };
        let gap = 12.0f32;
        let card_h_bottom = 118.0f32;
        let by = h - margin - card_h_bottom;
        let total_w = w - margin * 2.0;
        let mut weights: Vec<f32> = Vec::new();
        if self.cfg.lock.show_music {
            weights.push(0.44);
        }
        if self.cfg.lock.show_stats {
            weights.push(0.28);
        }
        if self.cfg.lock.show_weather {
            weights.push(0.28);
        }
        let weight_sum: f32 = weights.iter().sum();
        if weight_sum > 0.0 && by > card_y + card_h + 20.0 {
            let usable = total_w - gap * (weights.len() as f32 - 1.0);
            let mut x = margin;
            let mut wi = 0usize;
            if self.cfg.lock.show_music {
                let cw = usable * (weights[wi] / weight_sum);
                wi += 1;
                draw_music_card(self, painter, pm, x, by, cw, card_h_bottom, &track, &pal);
                x += cw + gap;
            }
            if self.cfg.lock.show_stats {
                let cw = usable * (weights[wi] / weight_sum);
                wi += 1;
                draw_stats_card(self, painter, pm, x, by, cw, card_h_bottom, &pal);
                x += cw + gap;
            }
            if self.cfg.lock.show_weather {
                let cw = usable * (weights[wi] / weight_sum);
                draw_weather_card(self, painter, pm, x, by, cw, card_h_bottom, &weather, &pal);
            }
        }
    }
}

fn draw_lock_btn(
    app: &mut LockApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    size: f32,
    glyph: &str,
    act: LockAct,
) {
    let pal = app.pal.clone();
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_icon_button(painter, pm, &pal, x, y, size, glyph, false, hover);
    app.hits.push(Hit { x, y, w: size, h: size, act });
}

fn draw_music_card(
    app: &mut LockApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    track: &MprisState,
    pal: &rust_panels::palette::ShellPalette,
) {
    fill_round_rect(pm, x, y, w, h, 18.0, CARD_BG!());
    stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 18.0, 1.0, CARD_BORDER!());
    painter.text_top(pm, x + 16.0, y + 12.0, "TOCANDO AGORA", 8.0, DIM!());
    if !track.has_track() {
        draw_icon_box(painter, pm, x + 42.0, y + 64.0, ICON_MUSIC, 24.0, with_alpha_value(DIM!(), 0.75));
        painter.text_top(pm, x + 68.0, y + 48.0, "Nada tocando", 12.0, TEXT!());
        painter.text_top(pm, x + 68.0, y + 68.0, "Abra um player MPRIS", 9.0, DIM!());
        return;
    }
    let cover = app.cover.take();
    let cs = 78.0f32;
    let cx = x + 16.0;
    let cy = y + 26.0;
    if let Some(c) = &cover {
        draw_pixmap_scaled(pm, c, cx, cy, cs, cs, 1.0);
    } else {
        fill_round_rect(pm, cx, cy, cs, cs, 13.0, with_alpha_value(pal.surface(), 0.85));
        draw_icon_box(painter, pm, cx + cs / 2.0, cy + cs / 2.0, ICON_MUSIC, 26.0, with_alpha_value(DIM!(), 0.8));
    }
    app.cover = cover;
    let tx = cx + cs + 14.0;
    let tw = (x + w - 16.0 - tx).max(80.0);
    let title = if track.title.is_empty() { "Desconhecido" } else { track.title.as_str() };
    let shown_t = fit_text(painter, title, 13.0, tw);
    painter.text_top(pm, tx, y + 24.0, &shown_t, 13.0, TEXT!());
    let artist = if track.artist.is_empty() { track.player_name() } else { track.artist.clone() };
    let shown_a = fit_text(painter, &artist, 10.0, tw);
    painter.text_top(pm, tx, y + 43.0, &shown_a, 10.0, DIM!());
    draw_progress(pm, pal, tx, y + 63.0, tw, 4.0, track.progress(), with_alpha_value(pal.primary(), 0.95));
    let pos = track.position_now_us();
    let time_txt = format!("{} / {}", mpris::format_time(pos), mpris::format_time(track.length_us));
    painter.text_top(pm, tx, y + 72.0, &time_txt, 8.0, with_alpha_value(DIM!(), 0.8));
    let btn = 26.0f32;
    let by = y + 86.0;
    let mut bx = tx;
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_icon_button(painter, pm, pal, bx, by, btn, ICON_PREV, false, hover);
    app.hits.push(Hit { x: bx, y: by, w: btn, h: btn, act: LockAct::Prev });
    bx += btn + 6.0;
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_icon_button(painter, pm, pal, bx, by, btn, if track.is_playing() { ICON_PAUSE } else { ICON_PLAY }, false, hover);
    app.hits.push(Hit { x: bx, y: by, w: btn, h: btn, act: LockAct::PlayPause });
    bx += btn + 6.0;
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_icon_button(painter, pm, pal, bx, by, btn, ICON_NEXT, false, hover);
    app.hits.push(Hit { x: bx, y: by, w: btn, h: btn, act: LockAct::Next });
}

fn draw_stats_card(
    app: &LockApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pal: &rust_panels::palette::ShellPalette,
) {
    fill_round_rect(pm, x, y, w, h, 18.0, CARD_BG!());
    stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 18.0, 1.0, CARD_BORDER!());
    painter.text_top(pm, x + 16.0, y + 12.0, "SISTEMA", 8.0, DIM!());
    let s = &app.stats;
    let inner_w = w - 32.0;
    // CPU.
    painter.text_top(pm, x + 16.0, y + 28.0, "CPU", 9.0, DIM!());
    draw_text_right(painter, pm, x + w - 16.0, y + 27.0, &format!("{:.0}%", s.cpu), 10.5, TEXT!());
    draw_progress(pm, pal, x + 16.0, y + 43.0, inner_w, 3.5, (s.cpu / 100.0).clamp(0.0, 1.0), with_alpha_value(pal.primary(), 0.95));
    // RAM.
    let mem_frac = if s.mem_total_mb > 0 { s.mem_used_mb as f32 / s.mem_total_mb as f32 } else { 0.0 };
    let mem_txt = format!("{:.1}/{:.1} GB", s.mem_used_mb as f32 / 1024.0, s.mem_total_mb.max(1) as f32 / 1024.0);
    painter.text_top(pm, x + 16.0, y + 53.0, "RAM", 9.0, DIM!());
    draw_text_right(painter, pm, x + w - 16.0, y + 53.0, &mem_txt, 9.0, TEXT!());
    draw_progress(pm, pal, x + 16.0, y + 68.0, inner_w, 3.5, mem_frac.clamp(0.0, 1.0), with_alpha_value(pal.tertiary(), 0.95));
    // Bottom row: uptime + battery.
    let bat_txt = match s.battery {
        Some((cap, charging)) => {
            let glyph = battery_glyph(cap, charging);
            draw_icon_box(painter, pm, x + 22.0, y + 97.0, glyph, 12.5, with_alpha_value(pal.primary(), 0.95));
            painter.text_top(pm, x + 34.0, y + 89.0, &format!("{cap}%"), 10.0, TEXT!());
            true
        }
        None => false,
    };
    let up = format!("↑ {}", format_uptime(s.uptime_secs));
    if bat_txt {
        draw_text_right(painter, pm, x + w - 16.0, y + 89.0, &up, 9.5, DIM!());
    } else {
        painter.text_top(pm, x + 16.0, y + 88.0, &up, 9.5, DIM!());
        draw_text_right(painter, pm, x + w - 16.0, y + 88.0, &format!("load {:.2}", s.load1), 9.5, DIM!());
    }
}

fn draw_weather_card(
    app: &LockApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    weather: &WeatherData,
    pal: &rust_panels::palette::ShellPalette,
) {
    let _ = app;
    fill_round_rect(pm, x, y, w, h, 18.0, CARD_BG!());
    stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 18.0, 1.0, CARD_BORDER!());
    painter.text_top(pm, x + 16.0, y + 12.0, "CLIMA", 8.0, DIM!());
    if weather.fetched_epoch == 0 {
        draw_icon_box(painter, pm, x + 38.0, y + 62.0, ICON_CLOUD, 22.0, with_alpha_value(DIM!(), 0.75));
        let msg = if weather.error.is_some() { "Clima indisponível" } else { "Carregando clima…" };
        painter.text_top(pm, x + 58.0, y + 54.0, msg, 10.0, DIM!());
        return;
    }
    draw_icon_box(painter, pm, x + 38.0, y + 56.0, weather_glyph(weather.code), 28.0, with_alpha_value(pal.primary(), 0.95));
    painter.text_top(pm, x + 64.0, y + 34.0, &format!("{:.0}°C", weather.temp_c), 25.0, TEXT!());
    let desc = fit_text(painter, &weather.description, 10.0, w - 76.0);
    painter.text_top(pm, x + 64.0, y + 65.0, &desc, 10.0, DIM!());
    let feels = format!("Sensação {:.0}°C", weather.feels_c);
    painter.text_top(pm, x + 16.0, y + 100.0, &feels, 8.8, DIM!());
    let city = if weather.city.is_empty() { "Agora" } else { &weather.city };
    let shown_city = fit_text(painter, city, 8.8, (w - 32.0) * 0.52);
    draw_text_right(painter, pm, x + w - 16.0, y + 100.0, &shown_city, 8.8, with_alpha_value(pal.primary(), 0.92));
}

impl rust_panels::shell::App for LockApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.draw_lock(painter, pm);
    }

    fn opaque(&self) -> bool {
        true
    }

    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        let (x, y) = (x as f32, y as f32);
        let found = self
            .hits
            .iter()
            .enumerate()
            .rev()
            .find(|(_, h)| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h)
            .map(|(i, _)| i);
        if found != self.hover {
            self.hover = found;
            return true;
        }
        false
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        if !pressed || button != 0x110 {
            return;
        }
        let (x, y) = (x as f32, y as f32);
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h)
            .map(|h| h.act);
        if let Some(act) = hit {
            self.execute(act);
        }
    }

    fn key(&mut self, sym: Keysym, utf8: Option<&str>, pressed: bool) {
        if !pressed {
            return;
        }
        // Escape must never dismiss the lock screen.
        if sym == Keysym::Escape {
            if self.greeter && self.focus_user {
                self.focus_user = false;
            }
            return;
        }
        if self.greeter && sym == Keysym::Tab {
            self.focus_user = !self.focus_user;
            return;
        }
        if self.greeter && self.focus_user {
            match sym {
                Keysym::Left | Keysym::Up => self.cycle_user(-1),
                Keysym::Right | Keysym::Down => self.cycle_user(1),
                Keysym::Return | Keysym::KP_Enter => self.focus_user = false,
                _ => {}
            }
            return;
        }
        match sym {
            Keysym::Return | Keysym::KP_Enter => {
                self.submit();
                return;
            }
            Keysym::BackSpace | Keysym::Delete => {
                if !self.auth_pending {
                    self.password.pop();
                }
                return;
            }
            Keysym::ISO_Left_Tab => return,
            _ => {}
        }
        if self.auth_pending {
            return;
        }
        if let Some(text) = utf8 {
            for ch in text.chars() {
                if ch.is_control() {
                    continue;
                }
                if self.password.chars().count() < 128 {
                    self.password.push(ch);
                    self.error.clear();
                }
            }
        }
    }

    fn poll(&mut self) -> bool {
        let mut dirty = false;
        // Auth result arrives asynchronously.
        if let Some(rx) = &self.auth_rx {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.auth_rx = None;
                    self.auth_pending = false;
                    self.auth_ok = true;
                    return true;
                }
                Ok(Err(e)) => {
                    self.auth_rx = None;
                    self.auth_pending = false;
                    self.password.clear();
                    self.error = if e.is_empty() { "Falha na autenticação".into() } else { e };
                    self.blocked_until = Some(Instant::now() + Duration::from_millis(350));
                    dirty = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.auth_rx = None;
                    self.auth_pending = false;
                    self.error = "Falha na autenticação".into();
                    dirty = true;
                }
            }
        }
        let now = Instant::now();
        // Stats once per second (sampling deltas needs ~1 s spacing).
        if self.cfg.lock.show_stats
            && now.duration_since(self.last_stat_tick) >= Duration::from_millis(1000)
        {
            self.last_stat_tick = now;
            self.refresh_stats();
            let sig = self.stats_signature();
            if sig == self.last_stats_sig {
                self.pending_stats_count = 0;
            } else {
                // Require two consecutive samples in the same bucket so load
                // hovering at a boundary does not redraw the lock screen.
                if sig == self.pending_stats_sig {
                    self.pending_stats_count = self.pending_stats_count.saturating_add(1);
                } else {
                    self.pending_stats_sig = sig;
                    self.pending_stats_count = 1;
                }
                if self.pending_stats_count >= 2 {
                    self.last_stats_sig = sig;
                    self.pending_stats_count = 0;
                    dirty = true;
                }
            }
        }
        // Slower watch: clock, mpris, weather, cover cache.
        if now.duration_since(self.last_slow) >= Duration::from_millis(450) {
            self.last_slow = now;
            let clock = rust_panels::core::full_date_string();
            let t = rust_panels::core::local_time();
            let clock_key = format!("{:02}:{:02}-{clock}", t.hour, t.min);
            if clock_key != self.last_clock {
                self.last_clock = clock_key;
                dirty = true;
            }
            if let Some(m) = &self.mpris {
                if let Ok(s) = m.lock() {
                    let bucket = if s.is_playing() { s.position_now_us() / 1_000_000 } else { -1 };
                    let sig = fnv(&format!(
                        "{}|{}|{}|{}|{}|{bucket}",
                        s.status, s.title, s.artist, s.art_url, s.length_us
                    ));
                    if sig != self.last_mpris_sig || bucket != self.last_progress_bucket {
                        self.last_mpris_sig = sig;
                        self.last_progress_bucket = bucket;
                        dirty = true;
                    }
                }
            }
            if let Some(wh) = &self.weather {
                let s = wh.snapshot();
                let sig = fnv(&format!(
                    "{}|{}|{}|{}|{}",
                    s.fetched_epoch, s.temp_c, s.description, s.city, s.error.is_some()
                ));
                if sig != self.last_weather_sig {
                    self.last_weather_sig = sig;
                    dirty = true;
                }
            }
            if let Some((key, path)) = self.cover_pending.clone() {
                if key == self.cover_key && self.cover.is_none() && path.exists() {
                    if let Some(pm) = decode_cover(&path, 98) {
                        self.cover = Some(pm);
                        dirty = true;
                    }
                    self.cover_pending = None;
                }
            }
            if self.wallpaper.is_none() && self.wall_dims.0 != 0 {
                // Retry if the wallpaper was not ready at startup.
                self.wall_dims = (0, 0);
            }
        }
        dirty
    }

    fn wants_exit(&self) -> bool {
        self.auth_ok
    }
}

fn usage() {
    println!(
        "infinite-lock — lockscreen e greeter do Infinite Shell

USO:
  infinite-lock [--greeter] [--user NOME] [--session CMD]
  infinite-lock --dump ARQUIVO.png [--greeter]

  --greeter     mostra o seletor de usuários (greeter/lockscreen de sessão)
  --user NOME   usuário inicial no modo greeter
  --session CMD comando iniciado após autenticar no modo greeter
                (ou variável INFINITE_SHELL_SESSION)
  --dump PATH   renderiza a tela em um PNG e sai (testes/headless)"
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut greeter = false;
    let mut dump: Option<String> = None;
    let mut user: Option<String> = None;
    let mut session: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--greeter" => greeter = true,
            "--user" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    user = Some(v.clone());
                }
            }
            "--session" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    session = Some(v.clone());
                }
            }
            "--dump" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    dump = Some(v.clone());
                }
            }
            "-h" | "--help" => {
                usage();
                std::process::exit(0);
            }
            "--version" => {
                println!("infinite-lock {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(cmd) = session {
        // Safe to mutate env in main before spawning worker threads.
        unsafe {
            std::env::set_var("INFINITE_SHELL_SESSION", cmd);
        }
    }

    if let Some(path) = dump {
        let mut app = LockApp::new(greeter, user, false);
        let (w, h) = (1366u32, 768u32);
        let mut pm = Pixmap::new(w, h).expect("pixmap");
        pm.fill(Color::BLACK);
        let mut painter = Painter::new(&rust_panels::draw::default_font_path());
        app.draw_lock(&mut painter, &mut pm);
        match pm.save_png(&path) {
            Ok(()) => {
                println!("lock dump salvo em {path}");
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("infinite-lock: falha ao salvar {path}: {e}");
                std::process::exit(1);
            }
        }
    }

    let app = LockApp::new(greeter, user, true);
    let opts = rust_panels::shell::LayerOptions {
        namespace: "infinite-lock",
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
    // Keep the session command available after authentication (lock exits
    // and main spawns it only when explicitly requested).
    let session_cmd = std::env::var("INFINITE_SHELL_SESSION").ok().filter(|s| !s.trim().is_empty());
    let greeter_session = greeter && session_cmd.is_some();
    if let Err(e) = rust_panels::shell::run(Box::new(app), opts) {
        eprintln!("infinite-lock: {e}");
        std::process::exit(1);
    }
    if greeter_session {
        if let Some(cmd) = session_cmd {
            let _ = Command::new("sh")
                .arg("-c")
                .arg(&cmd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
}
