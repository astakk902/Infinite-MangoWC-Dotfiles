//! System sampling, audio/network controls, power profiles and light modes.

use crate::config::{cache_dir, config_dir, home};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Battery {
    pub capacity: u8,
    pub status: String,
    pub power_w: f32,
}

#[derive(Clone, Debug, Default)]
pub struct WifiState {
    pub ssid: Option<String>,
    pub signal: u8,
    pub connected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SystemState {
    pub cpu: f32,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub swap_used_mb: u64,
    pub load1: f32,
    pub uptime_secs: u64,
    pub battery: Option<Battery>,
    pub brightness: Option<u8>,
    pub volume: u8,
    pub muted: bool,
    pub mic_muted: bool,
    pub wifi: WifiState,
    pub ethernet: bool,
    pub bt_powered: bool,
    pub bt_connected: u32,
    pub hostname: String,
    pub user: String,
    pub os_name: String,
    pub kernel: String,
    pub cpu_model: String,
    pub power_mode: String,
    pub light_mode: String,
    pub memory_percent: f32,
}

#[derive(Clone, Debug, Default)]
pub struct TagInfo {
    pub index: u32,
    pub active: bool,
    pub urgent: bool,
    pub client_count: u32,
    pub layout: String,
}

#[derive(Clone, Debug, Default)]
pub struct ClientInfo {
    pub id: u64,
    pub appid: String,
    pub title: String,
    pub tags: Vec<u32>,
    pub focused: bool,
    pub minimized: bool,
    pub monitor: String,
    pub fullscreen: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MangoState {
    pub monitor: String,
    pub tags: Vec<TagInfo>,
    pub active_tag: u32,
    pub active_title: String,
    pub active_appid: String,
    pub active_id: u64,
    pub clients: Vec<ClientInfo>,
    pub available: bool,
}

pub type SharedSystem = Arc<Mutex<SystemState>>;
pub type SharedMango = Arc<Mutex<MangoState>>;

static PANGO_SOCKET: Mutex<Option<String>> = Mutex::new(None);

pub fn mango_socket() -> Option<String> {
    if let Ok(envs) = std::env::var("MANGO_INSTANCE_SIGNATURE") {
        if Path::new(&envs).exists() {
            return Some(envs);
        }
    }
    if let Ok(guard) = PANGO_SOCKET.lock() {
        if let Some(s) = guard.as_ref() {
            if Path::new(s).exists() {
                return Some(s.clone());
            }
        }
    }
    let uid = unsafe { libc::getuid() };
    let dir = PathBuf::from(format!("/run/user/{uid}"));
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("mango-") && name.ends_with(".sock") {
                let p = e.path().to_string_lossy().to_string();
                if let Ok(mut g) = PANGO_SOCKET.lock() {
                    *g = Some(p.clone());
                }
                return Some(p);
            }
        }
    }
    None
}

pub fn mmsg_cmd(args: &[&str]) -> Option<Command> {
    let sock = mango_socket()?;
    let mut c = Command::new("mmsg");
    c.args(args);
    c.env("MANGO_INSTANCE_SIGNATURE", sock);
    Some(c)
}

pub fn mmsg_dispatch(func: &str) {
    if let Some(mut c) = mmsg_cmd(&["dispatch", func]) {
        let _ = c
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn mmsg_get(args: &[&str]) -> Option<String> {
    let mut c = mmsg_cmd(args)?;
    let out = c.stderr(Stdio::null()).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

pub fn spawn_monitors() -> (SharedSystem, SharedMango) {
    let sys = Arc::new(Mutex::new(SystemState::default()));
    let mango = Arc::new(Mutex::new(MangoState::default()));

    let s = sys.clone();
    thread::Builder::new()
        .name("sys-monitor".into())
        .spawn(move || sys_loop(s))
        .ok();
    let m = mango.clone();
    thread::Builder::new()
        .name("mango-mon".into())
        .spawn(move || mango_watch_loop(m, false))
        .ok();
    let m2 = mango.clone();
    thread::Builder::new()
        .name("mango-cli".into())
        .spawn(move || mango_watch_loop(m2, true))
        .ok();
    (sys, mango)
}

fn mango_watch_loop(shared: SharedMango, clients_mode: bool) {
    loop {
        let Some(mut cmd) = mmsg_cmd(&["watch", if clients_mode { "all-clients" } else { "all-monitors" }]) else {
            if let Ok(mut g) = shared.lock() {
                g.available = false;
            }
            thread::sleep(Duration::from_secs(5));
            continue;
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut child) = cmd.spawn() else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.wait();
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if let Ok(mut guard) = shared.lock() {
                guard.available = true;
                if clients_mode {
                    if let Some(arr) = v.get("clients").and_then(|x| x.as_array()) {
                        let mut clients = Vec::new();
                        for c in arr {
                            let tags: Vec<u32> = c
                                .get("tags")
                                .and_then(|t| t.as_array())
                                .map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect())
                                .unwrap_or_default();
                            clients.push(ClientInfo {
                                id: c.get("id").and_then(|x| x.as_u64()).unwrap_or(0),
                                appid: c.get("appid").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                title: c.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                tags,
                                focused: c.get("is_focused").and_then(|x| x.as_bool()).unwrap_or(false),
                                minimized: c.get("is_minimized").and_then(|x| x.as_bool()).unwrap_or(false),
                                monitor: c.get("monitor").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                fullscreen: c
                                    .get("fullscreen")
                                    .or_else(|| c.get("is_fullscreen"))
                                    .and_then(|x| x.as_bool())
                                    .unwrap_or(false),
                            });
                        }
                        guard.clients = clients;
                        if let Some(f) = guard.clients.iter().find(|c| c.focused) {
                            let (id, appid, title) = (f.id, f.appid.clone(), f.title.clone());
                            guard.active_id = id;
                            guard.active_appid = appid;
                            guard.active_title = title;
                        }
                    }
                } else if let Some(arr) = v.get("monitors").and_then(|x| x.as_array()) {
                    let chosen = arr
                        .iter()
                        .find(|m| m.get("active").and_then(|x| x.as_bool()).unwrap_or(true))
                        .or_else(|| arr.first());
                    if let Some(m) = chosen {
                        guard.monitor = m.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        guard.tags = m
                            .get("tags")
                            .and_then(|x| x.as_array())
                            .map(|a| {
                                a.iter()
                                    .map(|t| TagInfo {
                                        index: t.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                        active: t.get("is_active").and_then(|x| x.as_bool()).unwrap_or(false),
                                        urgent: t.get("is_urgent").and_then(|x| x.as_bool()).unwrap_or(false),
                                        client_count: t.get("client_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                                        layout: t.get("layout").and_then(|x| x.as_str()).unwrap_or("T").to_string(),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        guard.active_tag = m
                            .get("active_tags")
                            .and_then(|x| x.as_array())
                            .and_then(|a| a.first())
                            .and_then(|x| x.as_u64())
                            .unwrap_or(1) as u32;
                        if let Some(c) = m.get("active_client").filter(|x| !x.is_null()) {
                            guard.active_id = c.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                            guard.active_appid = c.get("appid").and_then(|x| x.as_str()).unwrap_or("").to_string();
                            guard.active_title = c.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        } else if clients_mode == false && guard.active_id == 0 {
                            guard.active_title.clear();
                            guard.active_appid.clear();
                        }
                    }
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        if let Ok(mut g) = shared.lock() {
            g.available = false;
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn sys_loop(shared: SharedSystem) {
    let mut prev_total = 0u64;
    let mut prev_idle = 0u64;
    let mut tick = 0u64;
    let mut cache = SystemState::default();
    cache.power_mode = crate::config::Config::load().power.mode;
    cache.light_mode = crate::config::Config::load().power.light_mode;
    loop {
        let s = sample_cpu(&mut prev_total, &mut prev_idle);
        cache.cpu = s;
        let (used, total, swap) = sample_memory();
        cache.mem_used_mb = used;
        cache.mem_total_mb = total;
        cache.swap_used_mb = swap;
        cache.memory_percent = if total > 0 { used as f32 / total as f32 * 100.0 } else { 0.0 };
        cache.load1 = fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse().ok()))
            .unwrap_or(0.0);
        cache.uptime_secs = fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|t| t.split_whitespace().next().and_then(|v| v.parse().ok()))
            .unwrap_or(0);
        cache.battery = sample_battery();
        cache.brightness = read_brightness();
        // External tools are the expensive part of sampling: run them rarely
        // and keep the cheap /proc and sysfs reads on the 1 s cadence.
        if tick == 0 || tick % 4 == 0 {
            let (vol, muted) = read_volume().unwrap_or((cache.volume, cache.muted));
            cache.volume = vol;
            cache.muted = muted;
            cache.mic_muted = read_mic_muted().unwrap_or(cache.mic_muted);
        }
        if tick == 0 || tick % 60 == 0 {
            populate_static(&mut cache);
        }
        if tick == 0 || tick % 20 == 0 {
            cache.wifi = read_wifi();
            cache.ethernet = read_ethernet();
        }
        if tick == 1 || tick % 60 == 0 {
            let (p, c) = read_bluetooth();
            cache.bt_powered = p;
            cache.bt_connected = c;
        }
        if tick == 0 || tick % 4 == 0 {
            if let Ok(cfg) = fs::read_to_string(crate::config::config_path()) {
                if let Ok(c) = toml::from_str::<crate::config::Config>(&cfg) {
                    cache.power_mode = c.power.mode;
                    cache.light_mode = c.power.light_mode;
                }
            }
        }
        tick += 1;
        if let Ok(mut guard) = shared.lock() {
            *guard = cache.clone();
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn populate_static(cache: &mut SystemState) {
    cache.hostname = fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "linux".into());
    cache.user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    cache.kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    cache.os_name = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("PRETTY_NAME="))
                .map(|l| l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".into());
    cache.cpu_model = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "CPU".into());
}

fn sample_cpu(prev_total: &mut u64, prev_idle: &mut u64) -> f32 {
    let Ok(text) = fs::read_to_string("/proc/stat") else { return 0.0 };
    let Some(line) = text.lines().next() else { return 0.0 };
    let mut it = line.split_whitespace().skip(1).filter_map(|v| v.parse::<u64>().ok());
    let vals: Vec<u64> = it.by_ref().take(8).collect();
    if vals.len() < 5 {
        return 0.0;
    }
    let idle = vals[3] + vals[4];
    let total: u64 = vals.iter().sum();
    let dt = total.saturating_sub(*prev_total);
    let di = idle.saturating_sub(*prev_idle);
    *prev_total = total;
    *prev_idle = idle;
    if dt == 0 {
        0.0
    } else {
        ((dt.saturating_sub(di)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0)
    }
}

fn sample_memory() -> (u64, u64, u64) {
    let mut total = 0u64;
    let mut avail = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            let mut it = line.split_whitespace();
            let key = it.next().unwrap_or("");
            let val: u64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            match key {
                "MemTotal:" => total = val,
                "MemAvailable:" => avail = val,
                "SwapTotal:" => swap_total = val,
                "SwapFree:" => swap_free = val,
                _ => {}
            }
        }
    }
    let used = (total.saturating_sub(avail)) / 1024;
    (used, total / 1024, swap_total.saturating_sub(swap_free) / 1024)
}

fn sample_battery() -> Option<Battery> {
    let base = Path::new("/sys/class/power_supply");
    let rd = fs::read_dir(base).ok()?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("BAT") && !name.starts_with("bat") {
            continue;
        }
        let dir = e.path();
        let cap: u8 = fs::read_to_string(dir.join("capacity")).ok()?.trim().parse().ok()?;
        let status = fs::read_to_string(dir.join("status")).unwrap_or_default().trim().to_string();
        let power_now: Option<f32> = fs::read_to_string(dir.join("power_now"))
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|uw| uw / 1_000_000.0);
        let power_w = power_now.unwrap_or_else(|| {
            let current = fs::read_to_string(dir.join("current_now")).ok().and_then(|v| v.trim().parse::<f32>().ok());
            let voltage = fs::read_to_string(dir.join("voltage_now")).ok().and_then(|v| v.trim().parse::<f32>().ok());
            match (current, voltage) {
                (Some(c), Some(v)) => c * v / 1_000_000_000_000.0,
                _ => 0.0,
            }
        });
        return Some(Battery { capacity: cap, status, power_w });
    }
    None
}

fn backlight_dir() -> Option<PathBuf> {
    let rd = fs::read_dir("/sys/class/backlight").ok()?;
    rd.flatten().next().map(|e| e.path())
}

pub fn read_brightness() -> Option<u8> {
    let dir = backlight_dir()?;
    let cur: u32 = fs::read_to_string(dir.join("brightness")).ok()?.trim().parse().ok()?;
    let max: u32 = fs::read_to_string(dir.join("max_brightness")).ok()?.trim().parse().ok()?;
    if max == 0 {
        None
    } else {
        Some(((cur as f32 / max as f32) * 100.0).round().clamp(0.0, 100.0) as u8)
    }
}

pub fn set_brightness(pct: u8) -> Result<(), String> {
    let pct = pct.min(100);
    if let Some(dir) = backlight_dir() {
        if let Ok(max_txt) = fs::read_to_string(dir.join("max_brightness")) {
            if let Ok(max) = max_txt.trim().parse::<u32>() {
                let val = ((max as f32) * pct as f32 / 100.0).round() as u32;
                if fs::write(dir.join("brightness"), format!("{val}\n")).is_ok() {
                    return Ok(());
                }
            }
        }
    }
    if which("brightnessctl").is_some() {
        let ok = Command::new("brightnessctl")
            .args(["set", &format!("{pct}%")])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Ok(());
        }
    }
    if which("light").is_some() {
        let ok = Command::new("light")
            .args(["-S", &pct.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Ok(());
        }
    }
    Err("brilho: sem permissão (rode o instalador para habilitar o helper)".into())
}

pub fn which(name: &str) -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let p = Path::new(dir).join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn run_out(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

pub fn read_volume() -> Option<(u8, bool)> {
    if let Some(out) = run_out("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
        let muted = out.contains("[MUTED]");
        let num = out
            .split_whitespace()
            .find_map(|w| w.parse::<f32>().ok())
            .unwrap_or(0.0);
        return Some(((num * 100.0).round().clamp(0.0, 150.0) as u8, muted));
    }
    if let Some(out) = run_out("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]) {
        let pct = out
            .split('%')
            .next()
            .and_then(|s| s.split_whitespace().last())
            .and_then(|v| v.parse::<u8>().ok())
            .unwrap_or(0);
        let muted = run_out("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
            .map(|s| s.contains("yes"))
            .unwrap_or(false);
        return Some((pct, muted));
    }
    if let Some(out) = run_out("amixer", &["get", "Master"]) {
        let muted = out.contains("[off]");
        let pct = out
            .split('[')
            .find_map(|part| part.split('%').next().and_then(|n| n.trim().parse::<u8>().ok()))
            .unwrap_or(0);
        return Some((pct, muted));
    }
    None
}

fn read_mic_muted() -> Option<bool> {
    let out = run_out("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"])?;
    Some(out.contains("[MUTED]"))
}

pub fn set_volume(pct: u8) -> Result<(), String> {
    let pct = pct.min(150);
    if run_out("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{pct}%")]).is_some() {
        return Ok(());
    }
    if run_out("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{pct}%")]).is_some() {
        return Ok(());
    }
    Err("volume: wpctl/pactl indisponível".into())
}

pub fn toggle_mute() -> Result<(), String> {
    if run_out("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).is_some() {
        return Ok(());
    }
    if run_out("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]).is_some() {
        return Ok(());
    }
    Err("mudo: wpctl/pactl indisponível".into())
}

pub fn toggle_mic_mute() -> Result<(), String> {
    if run_out("wpctl", &["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]).is_some() {
        return Ok(());
    }
    Err("microfone: wpctl indisponível".into())
}

pub fn read_wifi() -> WifiState {
    if let Some(out) = run_out("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL", "dev", "wifi"]) {
        for line in out.lines() {
            let mut parts = line.splitn(3, ':');
            let in_use = parts.next().unwrap_or("");
            let ssid = parts.next().unwrap_or("").replace("\\:", ":").replace("\\\\", "\\");
            let signal = parts.next().and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(0);
            if in_use.trim() == "*" && !ssid.is_empty() {
                return WifiState { ssid: Some(ssid), signal, connected: true };
            }
        }
    }
    // Fallback: /proc/net/wireless / iwgetid
    if let Some(ssid) = run_out("iwgetid", &["-r"]).map(|s| s.trim().to_string()) {
        if !ssid.is_empty() {
            return WifiState { ssid: Some(ssid), signal: 70, connected: true };
        }
    }
    WifiState::default()
}

pub fn read_ethernet() -> bool {
    if let Ok(rd) = fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "lo" || name.starts_with("wl") || name.starts_with("p2p") || name.starts_with("docker") || name.starts_with("veth") {
                continue;
            }
            let state = fs::read_to_string(e.path().join("operstate")).unwrap_or_default();
            if state.trim() == "up" {
                return true;
            }
        }
    }
    false
}

pub fn toggle_wifi() -> Result<(), String> {
    let st = read_wifi();
    let current = run_out("nmcli", &["radio", "wifi"]).unwrap_or_default();
    let next = if current.trim() == "enabled" { "off" } else { "on" };
    if run_out("nmcli", &["radio", "wifi", next]).is_some() {
        let _ = st;
        Ok(())
    } else {
        Err("Wi-Fi: nmcli indisponível".into())
    }
}

#[derive(Clone, Debug)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
}

pub fn wifi_scan() -> Vec<WifiNetwork> {
    let mut out = Vec::new();
    if let Some(text) = run_out("nmcli", &["-t", "-f", "SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", "yes"]) {
        for line in text.lines() {
            let mut parts = line.splitn(3, ':');
            let ssid = parts.next().unwrap_or("").replace("\\:", ":").trim().to_string();
            if ssid.is_empty() {
                continue;
            }
            let signal = parts.next().and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(0);
            let security = parts.next().unwrap_or("").trim().to_string();
            if !out.iter().any(|n: &WifiNetwork| n.ssid == ssid) {
                out.push(WifiNetwork { ssid, signal, security });
            }
        }
    }
    out.sort_by(|a, b| b.signal.cmp(&a.signal));
    out
}

pub fn wifi_connect(ssid: &str, password: &str) -> Result<(), String> {
    let mut c = Command::new("nmcli");
    c.args(["dev", "wifi", "connect", ssid]);
    if !password.is_empty() {
        c.args(["password", password]);
    }
    let out = c.stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() { "falha ao conectar".into() } else { msg })
    }
}

pub fn read_bluetooth() -> (bool, u32) {
    let powered = run_out("bluetoothctl", &["show"])
        .map(|s| s.lines().any(|l| l.to_lowercase().contains("powered: yes")))
        .unwrap_or(false);
    let connected = run_out("bluetoothctl", &["devices", "Connected"])
        .map(|s| s.lines().filter(|l| l.starts_with("Device ")).count() as u32)
        .unwrap_or(0);
    (powered, connected)
}

pub fn toggle_bluetooth() -> Result<(), String> {
    let (powered, _) = read_bluetooth();
    let arg = if powered { "off" } else { "on" };
    if run_out("bluetoothctl", &["power", arg]).is_some() {
        Ok(())
    } else {
        Err("Bluetooth: bluetoothctl indisponível".into())
    }
}

/* ------------------------------------------------------------------ */
/* Power profiles and light modes                                      */
/* ------------------------------------------------------------------ */

pub const POWER_MODES: &[(&str, &str, &str)] = &[
    ("economy", "Economia", "Menor consumo, clock reduzido"),
    ("balanced", "Balanceado", "Equilíbrio entre desempenho e bateria"),
    ("performance", "Performance", "Frequência máxima e latência baixa"),
];

pub const LIGHT_MODES: &[(&str, &str, &str)] = &[
    ("normal", "Normal", "Todos os efeitos e animações"),
    ("light", "Leve", "Sem blur, animações reduzidas, menos polling"),
    ("ultra", "Ultra leve", "Sem animações/blur, orçamento mínimo de memória"),
];

fn helper_path() -> PathBuf {
    PathBuf::from("/usr/local/lib/infinite-shell/helper")
}

fn sysfs_roots() -> PathBuf {
    if let Ok(v) = std::env::var("INFINITE_SHELL_SYSFS_ROOT") {
        return PathBuf::from(v);
    }
    PathBuf::from("/sys")
}

fn available_governors() -> Vec<String> {
    fs::read_to_string(sysfs_roots().join("devices/system/cpu/cpu0/cpufreq/scaling_available_governors"))
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default()
}

fn write_governor(gov: &str) -> bool {
    let root = sysfs_roots().join("devices/system/cpu");
    let mut ok = false;
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let p = e.path().join("cpufreq/scaling_governor");
            if p.exists() && fs::write(&p, format!("{gov}\n")).is_ok() {
                ok = true;
            }
            let epp = e.path().join("cpufreq/energy_performance_preference");
            if epp.exists() {
                let pref = match gov {
                    "powersave" => "power",
                    "performance" => "performance",
                    _ => "balance_performance",
                };
                let _ = fs::write(&epp, format!("{pref}\n"));
            }
        }
    }
    ok
}

fn write_platform_profile(mode: &str) -> bool {
    let p = sysfs_roots().join("firmware/acpi/platform_profile");
    if p.exists() {
        fs::write(&p, format!("{mode}\n")).is_ok()
    } else {
        false
    }
}

fn apply_power_local(mode: &str) -> Result<(), String> {
    let govs = available_governors();
    let preferred: &[&str] = match mode {
        "economy" => &["powersave", "schedutil", "ondemand", "conservative"],
        "performance" => &["performance"],
        _ => &["schedutil", "ondemand", "conservative", "powersave", "performance"],
    };
    let chosen = preferred
        .iter()
        .find(|g| govs.is_empty() || govs.iter().any(|x| x == *g))
        .copied()
        .or_else(|| govs.first().map(|s| s.as_str()))
        .unwrap_or("schedutil");
    let gov_ok = write_governor(chosen);
    let profile_ok = match mode {
        "economy" => write_platform_profile("low-power"),
        "performance" => write_platform_profile("performance"),
        _ => write_platform_profile("balanced"),
    };
    if gov_ok || profile_ok {
        Ok(())
    } else if govs.is_empty() && !sysfs_roots().join("firmware/acpi/platform_profile").exists() {
        Err("modo de energia: frequências/plataforma não suportadas neste hardware".into())
    } else {
        Err("modo de energia: permissão negada (instale o helper com o instalador)".into())
    }
}

fn run_helper(args: &[&str]) -> Result<(), String> {
    if unsafe { libc::geteuid() } == 0 {
        return helper_apply(args);
    }
    let helper = helper_path();
    if helper.exists() {
        let out = Command::new("sudo")
            .arg("-n")
            .arg(&helper)
            .args(args)
            .stdin(Stdio::null())
            .output();
        if let Ok(o) = out {
            if o.status.success() {
                return Ok(());
            }
            let msg = String::from_utf8_lossy(&o.stderr).trim().to_string();
            if !msg.is_empty() && !msg.contains("password") && !msg.contains("senha") {
                return Err(msg);
            }
        }
    }
    Err("permissão negada: instale o helper do Infinite Shell (infinite-shell install --system)".into())
}

pub fn set_power_mode(mode: &str) -> Result<(), String> {
    match apply_power_local(mode) {
        Ok(()) => Ok(()),
        Err(local_err) => {
            if let Ok(()) = run_helper(&["power", mode]) {
                return Ok(());
            }
            Err(local_err)
        }
    }
}

pub fn set_light_mode(mode: &str) -> Result<(), String> {
    // User-level optimizations always succeed: compositor override + shell
    // configuration.  Sysctl changes are best-effort through the helper.
    write_mango_light_override(mode);
    let _ = run_helper(&["light", mode]);
    Ok(())
}

pub fn write_mango_light_override(mode: &str) {
    let dir = config_dir();
    let _ = fs::create_dir_all(&dir);
    let content = match mode {
        "light" => "# gerado pelo Infinite Shell (modo leve)\nanimations=1\nlayer_animations=0\nblur=0\nblur_layer=0\nshadows=0\nlayer_shadows=0\ncanvas_animation_duration=80\ncanvas_buffer_memory_mb=64\nanimation_duration_open=120\nanimation_duration_tag=100\nanimation_duration_close=160\n",
        "ultra" => "# gerado pelo Infinite Shell (modo ultra leve)\nanimations=0\nlayer_animations=0\nblur=0\nblur_layer=0\nshadows=0\nlayer_shadows=0\ncanvas_animation_duration=0\ncanvas_buffer_memory_mb=32\nanimation_duration_open=0\nanimation_duration_tag=0\nanimation_duration_close=0\nanimation_duration_move=0\n",
        _ => "",
    };
    let _ = fs::write(dir.join("mango-mode.conf"), content);
    // Make sure mango's config loads our override file last.  This is a
    // one-time idempotent edit with a backup kept next to it.
    let mango_cfg = home().join(".config/mango/config.conf");
    if let Ok(text) = fs::read_to_string(&mango_cfg) {
        if !text.contains("infinite-shell/mango-mode.conf") {
            let _ = fs::copy(&mango_cfg, mango_cfg.with_extension("conf.pre-infinite-shell"));
            let mut new_text = text;
            if !new_text.ends_with('\n') {
                new_text.push('\n');
            }
            new_text.push_str("\n# Infinite Shell: overrides dos modos leve/ultra\nsource_optional=~/.config/infinite-shell/mango-mode.conf\n");
            let _ = fs::write(&mango_cfg, new_text);
        }
    }
    let _ = Command::new("mmsg")
        .args(["dispatch", "reload_config"])
        .env("MANGO_INSTANCE_SIGNATURE", mango_socket().unwrap_or_default())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Entry point for `infinite-shell helper ...` (run as root through sudo).
pub fn helper_apply(args: &[&str]) -> Result<(), String> {
    match args.first().copied() {
        Some("power") => {
            let mode = args.get(1).copied().unwrap_or("balanced");
            let govs = available_governors();
            let preferred: &[&str] = match mode {
                "economy" => &["powersave", "schedutil", "ondemand", "conservative"],
                "performance" => &["performance"],
                _ => &["schedutil", "ondemand", "conservative", "powersave", "performance"],
            };
            let chosen = preferred
                .iter()
                .find(|g| govs.is_empty() || govs.iter().any(|x| x == *g))
                .copied()
                .or_else(|| govs.first().map(|s| s.as_str()))
                .unwrap_or("schedutil");
            write_governor(chosen);
            let profile = match mode {
                "economy" => "low-power",
                "performance" => "performance",
                _ => "balanced",
            };
            write_platform_profile(profile);
            println!("power mode: {mode} (governor={chosen})");
            Ok(())
        }
        Some("light") => {
            let mode = args.get(1).copied().unwrap_or("normal");
            apply_light_sysctls(mode);
            println!("light mode: {mode}");
            Ok(())
        }
        _ => Err("uso: helper <power|light> <modo>".into()),
    }
}

fn apply_light_sysctls(mode: &str) {
    let keys = ["vm.swappiness", "vm.vfs_cache_pressure", "vm.dirty_writeback_centisecs", "vm.dirty_expire_centisecs"];
    let save = cache_dir().join("sysctl.orig");
    let defaults = [
        ("vm.swappiness", "60"),
        ("vm.vfs_cache_pressure", "100"),
        ("vm.dirty_writeback_centisecs", "500"),
        ("vm.dirty_expire_centisecs", "3000"),
    ];
    let path_for = |k: &str| PathBuf::from(format!("/proc/sys/{}", k.replace('.', "/")));
    let mut saved: Vec<(String, String)> = Vec::new();
    if let Ok(text) = fs::read_to_string(&save) {
        for l in text.lines() {
            if let Some((k, v)) = l.split_once('=') {
                saved.push((k.to_string(), v.to_string()));
            }
        }
    } else {
        for k in keys {
            if let Ok(v) = fs::read_to_string(path_for(k)) {
                saved.push((k.to_string(), v.trim().to_string()));
            }
        }
        let _ = fs::create_dir_all(cache_dir());
        let text: String = saved.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let _ = fs::write(&save, text);
    }
    let val_for = |k: &str| -> Option<String> {
        match mode {
            "ultra" => match k {
                "vm.swappiness" => Some("1".into()),
                "vm.vfs_cache_pressure" => Some("200".into()),
                "vm.dirty_writeback_centisecs" => Some("1500".into()),
                "vm.dirty_expire_centisecs" => Some("6000".into()),
                _ => None,
            },
            "light" => match k {
                "vm.swappiness" => Some("10".into()),
                "vm.vfs_cache_pressure" => Some("150".into()),
                "vm.dirty_writeback_centisecs" => Some("1000".into()),
                "vm.dirty_expire_centisecs" => Some("4500".into()),
                _ => None,
            },
            _ => None,
        }
    };
    for (k, orig) in &saved {
        let v = val_for(k).unwrap_or_else(|| orig.clone());
        let _ = fs::write(path_for(k), format!("{v}\n"));
    }
    let _ = defaults;
}

/// Synchronous helper for `infinite-shell self-check`/tests.
pub fn sample_cpu_once() -> f32 {
    let mut t = 0;
    let mut i = 0;
    sample_cpu(&mut t, &mut i);
    thread::sleep(Duration::from_millis(120));
    sample_cpu(&mut t, &mut i)
}

pub fn latest_uptime_string(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 { format!("{h}h {m}min") } else { format!("{m}min") }
}

#[allow(dead_code)]
fn _unused_deque(_: VecDeque<u8>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mem() {
        let (u, t, _) = sample_memory();
        assert!(t > 0);
        assert!(u <= t);
    }

    #[test]
    fn formats_uptime() {
        assert_eq!(latest_uptime_string(3700), "1h 1min");
    }
}
