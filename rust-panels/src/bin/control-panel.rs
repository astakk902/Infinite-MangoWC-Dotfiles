use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use rust_panels::colors::Palette;
use rust_panels::draw::{Painter, fill_round_rect, stroke_round_rect};
use rust_panels::shell::{App, LayerOptions, run};
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use tiny_skia::{Color, Pixmap};

const PANEL_W: u32 = 340;
const PANEL_H: u32 = 400;
fn colors_file() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_else(|| "/home/qprisma".into());
    std::path::PathBuf::from(home).join(".config/rust-panels/colors.conf")
}
const SOCKET_NAME: &str = "rust-control-panel.sock";

fn backlight_dir() -> Option<std::path::PathBuf> {
    let mut dirs: Vec<_> = std::fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("brightness").exists() && path.join("max_brightness").exists())
        .collect();
    dirs.sort();
    dirs.into_iter().next()
}

/// Runs a command synchronously and returns its stdout when it exits 0.
fn run_cmd(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn sysfs_backlight() -> Option<(std::path::PathBuf, i32, i32)> {
    let dir = backlight_dir()?;
    let cur: i32 = std::fs::read_to_string(dir.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let max: i32 = std::fs::read_to_string(dir.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if max <= 0 {
        return None;
    }
    Some((dir, cur, max))
}

fn parse_brightness_percent(text: &str) -> Option<i32> {
    let t = text.trim();
    let first = t.split_whitespace().next().unwrap_or(t);
    let n: f32 = first.trim_end_matches('%').parse().ok()?;
    let pct = if t.contains('%') { n } else if (0.0..=1.0).contains(&n) { n * 100.0 } else { n };
    Some(pct.round().clamp(0.0, 100.0) as i32)
}

/// Reads the current brightness using every backend available on the system:
/// sysfs (backlight), brightnessctl, light and logind/busctl.
fn read_brightness() -> Option<i32> {
    if let Some((_, cur, max)) = sysfs_backlight() {
        return Some((cur * 100 / max).clamp(0, 100));
    }
    if let Some(out) = run_cmd("brightnessctl", &["get"]) {
        if let Some(cur) = out.trim().parse::<i64>().ok() {
            if let Some(max_out) = run_cmd("brightnessctl", &["max"]) {
                if let Ok(max) = max_out.trim().parse::<i64>() {
                    if max > 0 {
                        return Some(((cur * 100 / max).clamp(0, 100)) as i32);
                    }
                }
            }
        }
    }
    if let Some(out) = run_cmd("light", &["-G"]) {
        if let Some(pct) = parse_brightness_percent(&out) {
            return Some(pct);
        }
    }
    None
}

/// Writes brightness through the first backend that accepts the change.
/// Order: sysfs, logind (polkit, works without udev rules), brightnessctl,
/// light. This keeps it working on systemd/non-systemd and minimal systems.
fn write_brightness(pct: i32) -> Result<(), String> {
    let pct = pct.clamp(0, 100);
    let mut errors: Vec<String> = Vec::new();

    if let Some((dir, _, max)) = sysfs_backlight() {
        let value = (max * pct / 100).max(1);
        if let Err(err) = std::fs::write(dir.join("brightness"), format!("{value}\n")) {
            errors.push(err.to_string());
            // logind exposes brightness changes through polkit for the active
            // session, which is the usual fallback when sysfs is root-only.
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                let val = value.to_string();
                if run_cmd(
                    "busctl",
                    &[
                        "call",
                        "org.freedesktop.login1",
                        "/org/freedesktop/login1/session/auto",
                        "org.freedesktop.login1.Session",
                        "SetBrightness",
                        "ssu",
                        "backlight",
                        name,
                        &val,
                    ],
                )
                .is_some()
                {
                    return Ok(());
                }
                errors.push("logind indisponível".into());
            }
        } else {
            return Ok(());
        }
    } else if let Some((ok_out, max)) = run_cmd("brightnessctl", &["max"])
        .and_then(|m| m.trim().parse::<i64>().ok())
        .map(|m| (m, m))
    {
        let value = (ok_out * pct as i64 / 100).max(1).to_string();
        if run_cmd("brightnessctl", &["set", &value]).is_some() {
            return Ok(());
        }
        errors.push(format!("brightnessctl falhou (max {max})"));
    }

    if let Some(max) = run_cmd("brightnessctl", &["max"])
        .and_then(|m| m.trim().parse::<i64>().ok())
        .filter(|m| *m > 0)
    {
        let value = (max * pct as i64 / 100).max(1).to_string();
        if run_cmd("brightnessctl", &["set", &value]).is_some() {
            return Ok(());
        }
        errors.push("brightnessctl falhou".into());
    }

    let p = pct.to_string();
    if run_cmd("light", &["-S", &p]).is_some() {
        return Ok(());
    }
    errors.push("light falhou".into());

    if errors.is_empty() {
        Err("sem backlight/ferramenta de brilho".into())
    } else {
        Err(format!("Brilho sem permissão: {}", errors[0]))
    }
}

// ---------------------------------------------------------------------------
// Volume backends (PipeWire, PulseAudio/PipeWire-pulse, ALSA, pamixer)
// ---------------------------------------------------------------------------

fn parse_percent(text: &str) -> Option<i32> {
    let idx = text.find('%')?;
    let before = &text[..idx];
    let digits: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    digits.parse::<i32>().ok().map(|v| v.clamp(0, 150))
}

fn parse_amixer_percent(text: &str) -> Option<i32> {
    // First "NN%" inside brackets, e.g. "[75%] [ON]".
    let mut best = None;
    for (i, _) in text.match_indices('%') {
        let before = &text[..i];
        let digits: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(v) = digits.parse::<i32>() {
            best = Some(v.clamp(0, 100));
            break;
        }
    }
    best
}

fn read_volume() -> Option<(i32, bool)> {
    // 1. PipeWire (wpctl).
    if let Some(out) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
        if let Some(rest) = out.split("Volume:").nth(1) {
            let token = rest.split_whitespace().next().unwrap_or("");
            if let Ok(vol) = token.parse::<f32>() {
                let muted = out.contains("[MUTED]");
                return Some((((vol * 100.0).round() as i32).clamp(0, 150), muted));
            }
        }
    }
    // 2. PulseAudio / PipeWire-pulse (pactl).
    if let Some(out) = run_cmd("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]) {
        if let Some(vol) = parse_percent(&out) {
            let muted = run_cmd("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
                .map(|m| m.to_ascii_lowercase().contains("yes"))
                .unwrap_or(false);
            return Some((vol, muted));
        }
    }
    // 3. ALSA (amixer).
    for args in [
        &["get", "Master"][..],
        &["get", "PCM"][..],
        &["get", "Speaker"][..],
    ] {
        if let Some(out) = run_cmd("amixer", args) {
            if let Some(vol) = parse_amixer_percent(&out) {
                let muted = out.contains("[off]");
                return Some((vol, muted));
            }
        }
    }
    // 4. pamixer.
    if let Some(out) = run_cmd("pamixer", &["--get-volume"]) {
        if let Ok(vol) = out.trim().parse::<i32>() {
            let muted = run_cmd("pamixer", &["--get-mute"])
                .map(|m| m.trim() == "true")
                .unwrap_or(false);
            return Some((vol.clamp(0, 100), muted));
        }
    }
    None
}

fn set_volume_backend(pct: i32) -> Result<(), String> {
    let pct = pct.clamp(0, 150);
    let wp = format!("{:.2}", pct as f32 / 100.0);
    if run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &wp]).is_some() {
        return Ok(());
    }
    let pulse = format!("{pct}%");
    if run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &pulse]).is_some() {
        return Ok(());
    }
    if run_cmd("amixer", &["-q", "set", "Master", &pulse]).is_some()
        || run_cmd("amixer", &["-q", "set", "PCM", &pulse]).is_some()
        || run_cmd("amixer", &["-q", "set", "Speaker", &pulse]).is_some()
    {
        return Ok(());
    }
    let p = pct.to_string();
    if run_cmd("pamixer", &["--set-volume", &p]).is_some() {
        return Ok(());
    }
    Err("nenhum backend de volume disponível (wpctl/pactl/amixer/pamixer)".into())
}

fn toggle_mute_backend() -> Result<(), String> {
    if run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).is_some() {
        return Ok(());
    }
    if run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]).is_some() {
        return Ok(());
    }
    if run_cmd("amixer", &["-q", "set", "Master", "toggle"]).is_some()
        || run_cmd("amixer", &["-q", "set", "PCM", "toggle"]).is_some()
        || run_cmd("amixer", &["-q", "set", "Speaker", "toggle"]).is_some()
    {
        return Ok(());
    }
    if run_cmd("pamixer", &["--toggle-mute"]).is_some() {
        return Ok(());
    }
    Err("nenhum backend de volume disponível".into())
}

fn socket_path() -> String {
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    format!("{runtime}/{SOCKET_NAME}")
}

// ---------------------------------------------------------------------------
// External commands
// ---------------------------------------------------------------------------

struct Job {
    tag: String,
    child: Child,
}

#[derive(Default)]
struct Runner {
    jobs: Vec<Job>,
}

impl Runner {
    fn spawn(&mut self, tag: &str, program: &str, args: &[&str]) {
        if self.jobs.iter().any(|j| j.tag == tag) {
            return;
        }
        let Ok(child) = Command::new(program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        else {
            return;
        };
        self.jobs.push(Job {
            tag: tag.to_string(),
            child,
        });
    }

    fn shell(&mut self, tag: &str, command: &str) {
        self.spawn(tag, "sh", &["-c", command]);
    }

    fn busy(&self, tag: &str) -> bool {
        self.jobs.iter().any(|j| j.tag == tag)
    }

    /// Returns (tag, stdout, stderr) for finished jobs.
    fn poll(&mut self) -> Vec<(String, String, String)> {
        let mut done = Vec::new();
        let mut i = 0;
        while i < self.jobs.len() {
            let finished = self.jobs[i]
                .child
                .try_wait()
                .ok()
                .flatten()
                .is_some();
            if !finished {
                i += 1;
                continue;
            }
            let mut job = self.jobs.swap_remove(i);
            let mut out = String::new();
            let mut err = String::new();
            if let Some(pipe) = job.child.stdout.as_mut() {
                let _ = pipe.read_to_string(&mut out);
            }
            if let Some(pipe) = job.child.stderr.as_mut() {
                let _ = pipe.read_to_string(&mut err);
            }
            done.push((job.tag.clone(), out, err));
        }
        done
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Main,
    Wifi,
    Bright,
    Vol,
}

#[derive(Clone)]
struct Net {
    ssid: String,
    security: String,
    signal: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    Bright,
    Vol,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Close,
    Back,
    Row(usize),
    ToggleBt,
    Slider(SliderKind),
    Minus,
    Plus,
    Net(usize),
    Password,
    Connect,
    Mute,
}

struct ControlPanel {
    colors: Palette,
    visible: bool,
    mode: Mode,
    brightness: i32,
    has_backlight: bool,
    volume: i32,
    muted: bool,
    wifi_on: bool,
    wifi_label: String,
    bt_available: bool,
    bt_on: bool,
    error: String,
    nets: Vec<Net>,
    selected_net: Option<String>,
    password: String,
    pass_focus: bool,
    hover: Option<Hit>,
    dragging: Option<SliderKind>,
    hits: Vec<(Hit, f32, f32, f32, f32)>,
    runner: Runner,
    rx: Receiver<String>,
    refresh_at: Option<std::time::Instant>,
}

impl ControlPanel {
    fn new() -> Self {
        let colors = Palette::load(Path::new(&colors_file()));
        let (tx, rx) = mpsc::channel::<String>();
        let path = socket_path();
        // Replace a stale socket, but keep a live daemon.
        if Path::new(&path).exists() && UnixStream::connect(&path).is_err() {
            let _ = std::fs::remove_file(&path);
        }
        let Ok(listener) = UnixListener::bind(&path) else {
            // Another daemon owns the socket: do not create a second panel.
            std::process::exit(0);
        };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut buf = String::new();
                let mut stream = stream;
                let _ = stream.read_to_string(&mut buf);
                let _ = tx.send(buf.trim().to_string());
            }
        });
        Self {
            colors,
            visible: false,
            mode: Mode::Main,
            brightness: 0,
            has_backlight: false,
            volume: 0,
            muted: false,
            wifi_on: false,
            wifi_label: String::new(),
            bt_available: false,
            bt_on: false,
            error: String::new(),
            nets: Vec::new(),
            selected_net: None,
            password: String::new(),
            pass_focus: false,
            hover: None,
            dragging: None,
            hits: Vec::new(),
            runner: Runner::default(),
            rx,
            refresh_at: None,
        }
    }

    fn bg(&self) -> Color {
        self.colors.color("bgAlpha", 0x73151218)
    }
    fn fg(&self) -> Color {
        self.colors.color("onSurface", 0xe7e0e8ff)
    }
    fn dim(&self) -> Color {
        self.colors.color("outline", 0x958e99ff)
    }
    fn accent(&self) -> Color {
        self.colors.color("primary", 0xd4bbfcff)
    }
    fn green(&self) -> Color {
        self.colors.color("tertiary", 0xf1b7c3ff)
    }
    fn red(&self) -> Color {
        self.colors.color("error", 0xffb4abff)
    }
    fn track(&self) -> Color {
        self.colors.color("surfaceContainer", 0x211e24ff)
    }
    fn border(&self) -> Color {
        self.colors.color("borderFg", 0x33e7e0e8)
    }
    fn hover_bg(&self) -> Color {
        self.colors.color("hoverFg", 0x26e7e0e8)
    }
    fn soft(&self) -> Color {
        self.colors.color("softFg", 0x14e7e0e8)
    }
    fn accent_soft(&self) -> Color {
        self.colors.color("accentSoft", 0x33d4bbfc)
    }

    fn refresh(&mut self) {
        if let Some(v) = read_brightness() {
            self.brightness = v;
            self.has_backlight = true;
        } else {
            self.has_backlight = false;
        }
        if let Some((vol, muted)) = read_volume() {
            self.volume = vol.min(100);
            self.muted = muted;
        }
        self.runner.spawn(
            "wifistatus",
            "nmcli",
            &["-t", "-f", "TYPE,STATE,CONNECTION", "device", "status"],
        );
        self.runner.spawn("btstatus", "bluetoothctl", &["show"]);
        self.refresh_at = Some(std::time::Instant::now());
    }

    fn scan_wifi(&mut self) {
        self.runner.spawn(
            "wifilist",
            "nmcli",
            &[
                "-t", "-f", "IN-USE,SSID,SECURITY,SIGNAL", "dev", "wifi", "list",
                "--rescan", "yes",
            ],
        );
    }

    fn set_brightness(&mut self, value: i32) {
        let value = value.clamp(0, 100);
        match write_brightness(value) {
            Ok(()) => {
                self.has_backlight = true;
                self.brightness = value;
                self.error.clear();
            }
            Err(err) => {
                if !self.has_backlight {
                    self.error = "sem backlight detectado".into();
                } else {
                    self.error = err;
                }
            }
        }
    }

    fn set_volume(&mut self, value: i32) {
        let value = value.clamp(0, 100);
        self.volume = value;
        match set_volume_backend(value) {
            Ok(()) => self.error.clear(),
            Err(err) => self.error = err,
        }
    }

    fn toggle_mute(&mut self) {
        match toggle_mute_backend() {
            Ok(()) => {
                self.muted = !self.muted;
                self.error.clear();
            }
            Err(err) => self.error = err,
        }
    }

    fn toggle_bt(&mut self) {
        if !self.bt_available || self.runner.busy("btset") {
            return;
        }
        self.runner
            .spawn("btset", "bluetoothctl", &["power", if self.bt_on { "off" } else { "on" }]);
    }

    fn connect_net(&mut self, ssid: &str, pass: &str) {
        if self.runner.busy("wificonnect") {
            return;
        }
        let mut cmd = format!("nmcli dev wifi connect '{}'", ssid.replace('\'', "'\\''"));
        if !pass.is_empty() {
            cmd.push_str(&format!(" password '{}'", pass.replace('\'', "'\\''")));
        }
        self.runner.shell("wificonnect", &cmd);
        self.selected_net = None;
        self.pass_focus = false;
        self.password.clear();
    }

    fn open_net(&mut self, index: usize) {
        let Some(net) = self.nets.get(index).cloned() else {
            return;
        };
        self.error.clear();
        self.selected_net = Some(net.ssid.clone());
        if net.security.is_empty() || net.security == "--" {
            self.connect_net(&net.ssid, "");
        } else {
            self.password.clear();
            self.pass_focus = true;
        }
    }

    fn handle_ipc(&mut self, msg: &str) {
        match msg {
            "toggle" => {
                if self.visible {
                    self.hide();
                } else {
                    self.show();
                }
            }
            "open" => self.show(),
            "close" => self.hide(),
            "wifi" => {
                self.show();
                self.open_mode(Mode::Wifi);
            }
            "bright" => {
                self.show();
                self.open_mode(Mode::Bright);
            }
            "vol" => {
                self.show();
                self.open_mode(Mode::Vol);
            }
            _ => {}
        }
    }

    fn show(&mut self) {
        self.visible = true;
        // The palette is regenerated when the wallpaper changes.
        self.colors = Palette::load(Path::new(&colors_file()));
        self.refresh();
    }

    fn hide(&mut self) {
        self.visible = false;
        self.mode = Mode::Main;
        self.selected_net = None;
        self.pass_focus = false;
        self.password.clear();
        self.error.clear();
    }

    fn open_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.error.clear();
        if mode == Mode::Wifi {
            self.scan_wifi();
        }
    }

    fn handle_job(&mut self, tag: &str, out: &str, err: &str) {
        let out = out.trim();
        match tag {
            "volget" => {
                for token in out.split_whitespace() {
                    if let Ok(v) = token.parse::<f32>() {
                        if (0.0..=2.0).contains(&v) {
                            self.volume = (v * 100.0) as i32;
                        }
                    }
                }
                self.muted = out.contains("[MUTED]");
            }
            "wifistatus" => {
                self.wifi_on = false;
                self.wifi_label = "desligado".into();
                for line in out.lines() {
                    let parts: Vec<&str> = line.splitn(3, ':').collect();
                    if parts.len() == 3 && parts[0] == "wifi" {
                        self.wifi_on = parts[1] != "unavailable";
                        self.wifi_label = if parts[2].is_empty() {
                            parts[1].to_string()
                        } else {
                            parts[2].to_string()
                        };
                        break;
                    }
                }
            }
            "btstatus" => {
                self.bt_available = out.contains("Controller");
                self.bt_on = out.contains("Powered: yes");
            }
            "wifilist" => {
                let mut seen: Vec<Net> = Vec::new();
                for line in out.lines() {
                    let mut parts: Vec<String> = Vec::new();
                    let mut cur = String::new();
                    let mut escaped = false;
                    for ch in line.chars() {
                        if escaped {
                            cur.push(ch);
                            escaped = false;
                        } else if ch == '\\' {
                            escaped = true;
                        } else if ch == ':' {
                            parts.push(std::mem::take(&mut cur));
                        } else {
                            cur.push(ch);
                        }
                    }
                    parts.push(cur);
                    if parts.len() < 4 {
                        continue;
                    }
                    let signal = parts[parts.len() - 1].parse::<i32>().unwrap_or(0);
                    let security = parts[parts.len() - 2].clone();
                    let ssid = parts[1..parts.len() - 2].join(":");
                    if ssid.is_empty() {
                        continue;
                    }
                    if let Some(existing) = seen.iter_mut().find(|n| n.ssid == ssid) {
                        if existing.signal < signal {
                            existing.signal = signal;
                            existing.security = security;
                        }
                    } else {
                        seen.push(Net {
                            ssid,
                            security,
                            signal,
                        });
                    }
                }
                seen.sort_by(|a, b| b.signal.cmp(&a.signal));
                self.nets = seen;
            }
            "wificonnect" => {
                if !err.is_empty() {
                    self.error = err.lines().last().unwrap_or("").to_string();
                }
                self.runner.spawn(
                    "wifistatus",
                    "nmcli",
                    &["-t", "-f", "TYPE,STATE,CONNECTION", "device", "status"],
                );
            }
            "volset" | "btset" => {
                if !err.is_empty() {
                    self.error = err.lines().last().unwrap_or("").to_string();
                }
                self.refresh();
            }
            _ => {}
        }
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .find(|(_, hx, hy, hw, hh)| x >= *hx && x <= hx + hw && y >= *hy && y <= hy + hh)
            .map(|(hit, ..)| *hit)
    }

    fn push_hit(&mut self, hit: Hit, x: f32, y: f32, w: f32, h: f32) {
        self.hits.push((hit, x, y, w, h));
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

impl ControlPanel {
    fn draw_header(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let fg = self.fg();
        let dim = self.dim();
        if self.mode == Mode::Main {
            painter.text_top(pm, 16.0, 16.0, "󰒓  Controle", 12.0, fg);
        } else {
            painter.text_top(pm, 16.0, 16.0, "‹", 14.0, dim);
            self.push_hit(Hit::Back, 10.0, 10.0, 24.0, 24.0);
            let title = match self.mode {
                Mode::Wifi => "Wi-Fi",
                Mode::Bright => "Brilho",
                Mode::Vol => "Volume",
                Mode::Main => "",
            };
            painter.text_top(pm, 40.0, 16.0, title, 12.0, fg);
        }
        painter.text_top(pm, PANEL_W as f32 - 28.0, 17.0, "✕", 12.0, dim);
        self.push_hit(Hit::Close, PANEL_W as f32 - 34.0, 10.0, 24.0, 24.0);
    }

    fn draw_row(
        &mut self,
        painter: &mut Painter,
        pm: &mut Pixmap,
        idx: usize,
        y: f32,
        icon: &str,
        label: &str,
        value: &str,
    ) {
        let hovered = self.hover == Some(Hit::Row(idx));
        fill_round_rect(
            pm,
            16.0,
            y,
            PANEL_W as f32 - 32.0,
            40.0,
            10.0,
            if hovered { self.hover_bg() } else { self.soft() },
        );
        let fg = self.fg();
        let dim = self.dim();
        painter.text_top(pm, 26.0, y + 12.0, icon, 12.0, fg);
        painter.text_top(pm, 48.0, y + 12.0, label, 12.0, fg);
        let vw = painter.text_width(value, 11.0);
        painter.text_top(pm, PANEL_W as f32 - 52.0 - vw, y + 13.0, value, 11.0, dim);
        painter.text_top(pm, PANEL_W as f32 - 38.0, y + 13.0, "›", 12.0, dim);
        self.push_hit(Hit::Row(idx), 16.0, y, PANEL_W as f32 - 32.0, 40.0);
    }

    fn draw_slider(
        &mut self,
        pm: &mut Pixmap,
        kind: SliderKind,
        y: f32,
        value: i32,
    ) {
        let x = 16.0;
        let w = PANEL_W as f32 - 32.0;
        fill_round_rect(pm, x, y + 7.0, w, 4.0, 2.0, self.track());
        let filled = w * value.clamp(0, 100) as f32 / 100.0;
        fill_round_rect(pm, x, y + 7.0, filled, 4.0, 2.0, self.accent());
        let knob_x = (x + filled - 5.0).clamp(x, x + w - 10.0);
        fill_round_rect(pm, knob_x, y + 4.0, 10.0, 10.0, 5.0, self.fg());
        self.push_hit(Hit::Slider(kind), x, y - 4.0, w, 26.0);
    }

    fn draw_wifi(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let dim = self.dim();
        let fg = self.fg();
        let mut y = 58.0;
        let status = if self.wifi_on {
            format!("conectado: {}", self.wifi_label)
        } else {
            "Wi-Fi desligado".to_string()
        };
        painter.text_top(pm, 16.0, y, &status, 10.0, dim);
        y += 22.0;

        if let Some(ssid) = self.selected_net.clone() {
            painter.text_top(pm, 16.0, y, &format!("Senha de {ssid}"), 10.0, fg);
            y += 18.0;
            fill_round_rect(
                pm,
                16.0,
                y,
                PANEL_W as f32 - 32.0,
                26.0,
                6.0,
                if self.pass_focus {
                    self.hover_bg()
                } else {
                    self.soft()
                },
            );
            let shown: String = "•".repeat(self.password.chars().count());
            painter.text_top(pm, 24.0, y + 7.0, &shown, 12.0, fg);
            if self.pass_focus {
                let w = painter.text_width(&shown, 12.0);
                fill_round_rect(pm, 25.0 + w, y + 6.0, 1.5, 14.0, 0.0, self.accent());
            }
            self.push_hit(Hit::Password, 16.0, y, PANEL_W as f32 - 32.0, 26.0);
            y += 32.0;
            fill_round_rect(
                pm,
                16.0,
                y,
                PANEL_W as f32 - 32.0,
                26.0,
                8.0,
                self.accent_soft(),
            );
            painter.text_top(pm, 16.0 + (PANEL_W as f32 - 32.0) / 2.0 - 24.0, y + 7.0, "Conectar", 11.0, fg);
            self.push_hit(Hit::Connect, 16.0, y, PANEL_W as f32 - 32.0, 26.0);
            y += 32.0;
        }

        let list_h = (PANEL_H as f32 - y - 44.0).max(60.0);
        let row_h = 30.0;
        let visible = (list_h / row_h) as usize;
        let nets = self.nets.clone();
        for (i, net) in nets.iter().take(visible).enumerate() {
            let ry = y + i as f32 * row_h;
            let hovered = self.hover == Some(Hit::Net(i));
            if hovered {
                fill_round_rect(pm, 16.0, ry, PANEL_W as f32 - 32.0, row_h - 2.0, 8.0, self.hover_bg());
            }
            let icon = match net.signal {
                s if s > 75 => "󰤨",
                s if s > 50 => "󰤥",
                s if s > 25 => "󰤢",
                _ => "󰤟",
            };
            painter.text_top(pm, 24.0, ry + 8.0, icon, 11.0, fg);
            painter.text_top(pm, 46.0, ry + 8.0, &net.ssid, 11.0, fg);
            if !net.security.is_empty() && net.security != "--" {
                painter.text_top(pm, PANEL_W as f32 - 40.0, ry + 9.0, "", 10.0, dim);
            }
            self.push_hit(Hit::Net(i), 16.0, ry, PANEL_W as f32 - 32.0, row_h - 2.0);
        }
        if !self.error.is_empty() {
            painter.text_top(pm, 16.0, PANEL_H as f32 - 40.0, &self.error, 10.0, self.red());
        }
    }

    fn draw_bright(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let fg = self.fg();
        let label = if self.has_backlight {
            format!("󰃠  {}%", self.brightness)
        } else {
            "󰃠  --".to_string()
        };
        painter.text_top(pm, 16.0, 62.0, &label, 24.0, fg);
        self.draw_slider(pm, SliderKind::Bright, 110.0, self.brightness);
        let y = 150.0;
        fill_round_rect(pm, 16.0, y, 60.0, 28.0, 8.0, self.soft());
        painter.text_top(pm, 16.0 + 24.0, y + 7.0, "-", 14.0, fg);
        self.push_hit(Hit::Minus, 16.0, y, 60.0, 28.0);
        fill_round_rect(pm, 84.0, y, 60.0, 28.0, 8.0, self.soft());
        painter.text_top(pm, 84.0 + 24.0, y + 7.0, "+", 14.0, fg);
        self.push_hit(Hit::Plus, 84.0, y, 60.0, 28.0);
    }

    fn draw_vol(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let fg = self.fg();
        let text = if self.muted {
            "  mudo".to_string()
        } else {
            format!("󰕾  {}%", self.volume)
        };
        painter.text_top(pm, 16.0, 62.0, &text, 24.0, fg);
        self.push_hit(Hit::Mute, 16.0, 56.0, 200.0, 40.0);
        self.draw_slider(pm, SliderKind::Vol, 110.0, self.volume);
        painter.text_top(
            pm,
            16.0,
            160.0,
            "clique no ícone para mutar",
            10.0,
            self.dim(),
        );
    }
}

impl App for ControlPanel {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        self.hits.clear();
        if !self.visible {
            return;
        }
        let bg = self.bg();
        fill_round_rect(pm, 0.0, 0.0, PANEL_W as f32, PANEL_H as f32, 14.0, bg);
        stroke_round_rect(
            pm,
            0.5,
            0.5,
            PANEL_W as f32 - 1.0,
            PANEL_H as f32 - 1.0,
            14.0,
            1.0,
            self.border(),
        );

        self.draw_header(painter, pm);

        match self.mode {
            Mode::Main => {
                let mut y = 52.0;
                let wifi_icon = if self.wifi_on { "󰤨" } else { "󰤭" };
                let wifi_value = self.wifi_label.clone();
                self.draw_row(painter, pm, 0, y, wifi_icon, "Wi-Fi", &wifi_value);
                y += 50.0;
                let bright_value = if self.has_backlight {
                    format!("{}%", self.brightness)
                } else {
                    "--".to_string()
                };
                self.draw_row(painter, pm, 1, y, "󰃠", "Brilho", &bright_value);
                y += 50.0;
                let vol_icon = if self.muted { "󰖁" } else { "󰕾" };
                let vol_value = if self.muted {
                    "mudo".to_string()
                } else {
                    format!("{}%", self.volume)
                };
                self.draw_row(painter, pm, 2, y, vol_icon, "Volume", &vol_value);
                y += 50.0;

                fill_round_rect(pm, 16.0, y, PANEL_W as f32 - 32.0, 40.0, 10.0, self.soft());
                painter.text_top(pm, 26.0, y + 12.0, "󰂯", 12.0, self.fg());
                painter.text_top(pm, 48.0, y + 12.0, "Bluetooth", 12.0, self.fg());
                let bt_text = if self.bt_available {
                    if self.bt_on { "ligado" } else { "desligado" }
                } else {
                    "sem adaptador"
                };
                let tw = painter.text_width(bt_text, 11.0);
                painter.text_top(pm, PANEL_W as f32 - 76.0 - tw, y + 13.0, bt_text, 11.0, self.dim());
                // toggle switch
                let sw_x = PANEL_W as f32 - 66.0;
                fill_round_rect(
                    pm,
                    sw_x,
                    y + 12.0,
                    34.0,
                    16.0,
                    8.0,
                    if self.bt_on { self.green() } else { self.track() },
                );
                fill_round_rect(
                    pm,
                    if self.bt_on { sw_x + 20.0 } else { sw_x + 2.0 },
                    y + 14.0,
                    12.0,
                    12.0,
                    6.0,
                    self.bg(),
                );
                self.push_hit(Hit::ToggleBt, sw_x - 4.0, y + 8.0, 44.0, 24.0);

                if !self.error.is_empty() {
                    painter.text_top(pm, 16.0, y + 50.0, &self.error, 10.0, self.red());
                }
            }
            Mode::Wifi => self.draw_wifi(painter, pm),
            Mode::Bright => self.draw_bright(painter, pm),
            Mode::Vol => self.draw_vol(painter, pm),
        }
    }

    fn pointer_motion(&mut self, x: f64, y: f64) {
        let (x, y) = (x as f32, y as f32);
        self.hover = self.hit_test(x, y);
        if let Some(kind) = self.dragging {
            let value = ((x - 16.0) / (PANEL_W as f32 - 32.0) * 100.0).round() as i32;
            match kind {
                SliderKind::Bright => self.set_brightness(value),
                SliderKind::Vol => self.set_volume(value),
            }
        }
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        if button != 0x110 {
            return;
        }
        let (x, y) = (x as f32, y as f32);
        if !pressed {
            self.dragging = None;
            return;
        }
        let hit = self.hit_test(x, y);
        match hit {
            Some(Hit::Close) => self.hide(),
            Some(Hit::Back) => self.mode = Mode::Main,
            Some(Hit::Row(0)) => self.open_mode(Mode::Wifi),
            Some(Hit::Row(1)) => self.open_mode(Mode::Bright),
            Some(Hit::Row(2)) => self.open_mode(Mode::Vol),
            Some(Hit::Row(_)) => {}
            Some(Hit::ToggleBt) => self.toggle_bt(),
            Some(Hit::Slider(kind)) => {
                self.dragging = Some(kind);
                let value = ((x - 16.0) / (PANEL_W as f32 - 32.0) * 100.0).round() as i32;
                match kind {
                    SliderKind::Bright => self.set_brightness(value),
                    SliderKind::Vol => self.set_volume(value),
                }
            }
            Some(Hit::Minus) => self.set_brightness(self.brightness - 5),
            Some(Hit::Plus) => self.set_brightness(self.brightness + 5),
            Some(Hit::Net(i)) => self.open_net(i),
            Some(Hit::Mute) => self.toggle_mute(),
            Some(Hit::Password) => self.pass_focus = true,
            Some(Hit::Connect) => {
                if let Some(ssid) = self.selected_net.clone() {
                    let pass = self.password.clone();
                    self.connect_net(&ssid, &pass);
                }
            }
            None => {}
        }
    }

    fn key(&mut self, sym: Keysym, utf8: Option<&str>, pressed: bool) {
        if !pressed {
            return;
        }
        if self.pass_focus {
            match sym {
                Keysym::Escape => {
                    self.pass_focus = false;
                    self.selected_net = None;
                    self.password.clear();
                }
                Keysym::Return | Keysym::KP_Enter => {
                    if let Some(ssid) = self.selected_net.clone() {
                        let pass = self.password.clone();
                        self.connect_net(&ssid, &pass);
                    }
                }
                Keysym::BackSpace => {
                    self.password.pop();
                }
                _ => {
                    if let Some(text) = utf8 {
                        for ch in text.chars() {
                            if !ch.is_control() {
                                self.password.push(ch);
                            }
                        }
                    }
                }
            }
            return;
        }
        if sym == Keysym::Escape {
            if self.mode != Mode::Main {
                self.mode = Mode::Main;
            } else {
                self.hide();
            }
        }
    }

    fn poll(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_ipc(&msg);
            dirty = true;
        }
        for (tag, out, err) in self.runner.poll() {
            self.handle_job(&tag, &out, &err);
            dirty = true;
        }
        if self.visible && self.mode == Mode::Wifi {
            if let Some(at) = self.refresh_at {
                if at.elapsed() > Duration::from_secs(8) && !self.runner.busy("wifilist") {
                    self.scan_wifi();
                }
            }
        }
        if self.visible {
            if let Some(at) = self.refresh_at {
                if at.elapsed() > Duration::from_secs(2) {
                    self.refresh();
                }
            }
        }
        dirty
    }

    fn wants_exit(&self) -> bool {
        false
    }

    fn visible(&self) -> bool {
        self.visible
    }
}

fn toggle_running_instance() -> bool {
    let path = socket_path();
    let Ok(mut stream) = UnixStream::connect(&path) else {
        return false;
    };
    let _ = stream.write_all(b"toggle");
    true
}

fn main() {
    let want_toggle = std::env::args().any(|a| a == "--toggle");
    if want_toggle && toggle_running_instance() {
        return;
    }
    let mut panel = ControlPanel::new();
    if want_toggle {
        // No daemon yet: this process becomes it and opens the panel.
        panel.show();
    }
    let app = Box::new(panel);
    let opts = LayerOptions {
        namespace: "control-panel",
        width: PANEL_W,
        height: PANEL_H,
        anchor: Anchor::TOP | Anchor::RIGHT,
        layer: Layer::Overlay,
        margin_top: 38,
        margin_right: 10,
        margin_bottom: 0,
        margin_left: 0,
        keyboard: KeyboardInteractivity::OnDemand,
        exclusive_zone: 0,
    };
    if let Err(err) = run(app, opts) {
        eprintln!("control-panel: {err}");
        std::process::exit(1);
    }
}
