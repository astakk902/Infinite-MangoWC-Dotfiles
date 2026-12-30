//! Persistent configuration for the Infinite Shell suite.
//!
//! Everything lives under `$HOME/.config/infinite-shell/` (or
//! `$XDG_CONFIG_HOME/infinite-shell`).  The small `palette.conf` and
//! `wallpaper.conf` files are key=value mirrors consumed by the bash scripts
//! (`wallpaper.sh`) so they never have to parse TOML.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
}

pub fn config_dir() -> PathBuf {
    if let Ok(v) = std::env::var("INFINITE_SHELL_CONFIG_DIR") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("infinite-shell");
        }
    }
    home().join(".config/infinite-shell")
}

pub fn cache_dir() -> PathBuf {
    if let Ok(v) = std::env::var("INFINITE_SHELL_CACHE_DIR") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("infinite-shell");
        }
    }
    home().join(".cache/infinite-shell")
}

pub fn data_dir() -> PathBuf {
    home().join(".local/share/infinite-shell")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn palette_state_path() -> PathBuf {
    config_dir().join("palette.conf")
}

pub fn wallpaper_state_path() -> PathBuf {
    config_dir().join("wallpaper.conf")
}

pub fn colors_path() -> PathBuf {
    config_dir().join("colors.conf")
}

pub fn expand_tilde(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        home().join(rest)
    } else if p == "~" {
        home()
    } else {
        PathBuf::from(p)
    }
}

pub fn wallpaper_dir(cfg: &Config) -> PathBuf {
    expand_tilde(&cfg.wallpaper.dir)
}

pub fn current_wallpaper() -> Option<String> {
    let raw = fs::read_to_string(home().join(".config/wallpaper/current")).ok()?;
    let s = raw.trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Groups of applications that receive (or not) the Matugen palette.
/// The key is stored in config, `templates` are `[templates.*]` blocks in the
/// user's matugen config.
pub const PALETTE_APPS: &[(&str, &str, &str, &[&str])] = &[
    ("shell", "Pulsar Shell", "Barra, painéis e lockscreen", &["infinite_shell", "rust_panels"]),
    ("foot", "Foot", "Terminal Wayland", &["foot", "foot_live"]),
    ("alacritty", "Alacritty", "Terminal GPU", &["alacritty"]),
    ("firefox", "Firefox (Pywalfox)", "Tema do navegador", &["firefox"]),
    ("zen", "Zen Browser", "userChrome.css", &["zen"]),
    ("mango", "Mango", "Bordas do compositor", &["mango"]),
    ("quickshell", "Quickshell", "Painéis legados", &["quickshell_wall"]),
    ("ascii_eye", "ASCII Eye", "Olho no wallpaper", &["ascii_eye"]),
    ("btop", "btop", "Monitor de sistema", &["btop"]),
    ("gtk", "GTK", "Aplicativos GTK", &["gtk"]),
    ("waybar", "Waybar (legado)", "Barra antiga", &["waybar"]),
];

pub fn all_palette_apps() -> Vec<String> {
    PALETTE_APPS.iter().map(|(id, _, _, _)| id.to_string()).collect()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: GeneralCfg,
    pub bar: BarCfg,
    pub dock: DockCfg,
    pub palette: PaletteCfg,
    pub wallpaper: WallpaperCfg,
    pub weather: WeatherCfg,
    pub music: MusicCfg,
    pub launcher: LauncherCfg,
    pub power: PowerCfg,
    pub profile: ProfileCfg,
    pub widgets: WidgetsCfg,
    pub lock: LockCfg,
    pub store: StoreCfg,
    /// Generic toggle settings for the 25-session spec (key -> enabled).
    pub settings: std::collections::BTreeMap<String, bool>,
    /// Generic choice settings for segmented controls (key -> option id).
    pub choices: std::collections::BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            general: GeneralCfg::default(),
            bar: BarCfg::default(),
            dock: DockCfg::default(),
            palette: PaletteCfg::default(),
            wallpaper: WallpaperCfg::default(),
            weather: WeatherCfg::default(),
            music: MusicCfg::default(),
            launcher: LauncherCfg::default(),
            power: PowerCfg::default(),
            profile: ProfileCfg::default(),
            widgets: WidgetsCfg::default(),
            lock: LockCfg::default(),
            store: StoreCfg::default(),
            settings: std::collections::BTreeMap::new(),
            choices: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralCfg {
    pub animations: bool,
    pub font_size: f32,
    pub language: String,
}
impl Default for GeneralCfg {
    fn default() -> Self {
        Self { animations: true, font_size: 12.0, language: "pt-BR".into() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BarCfg {
    /// floating | frame | attached | compact
    pub mode: String,
    pub height: u32,
    /// When true, the bar reserves part of its height as an exclusive zone.
    pub zone_enabled: bool,
    /// Percentage (0-100) of the bar height used for the exclusive zone.
    pub zone_pct: f32,
    pub opacity: f32,
    pub radius: f32,
    pub show_icons: bool,
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}
impl Default for BarCfg {
    fn default() -> Self {
        Self {
            mode: "floating".into(),
            height: 0,
            zone_enabled: false,
            zone_pct: 100.0,
            opacity: 0.82,
            radius: 14.0,
            show_icons: true,
            left: vec!["launcher".into(), "workspaces".into(), "window".into()],
            center: vec!["music".into()],
            right: vec![
                "system".into(),
                "volume".into(),
                "network".into(),
                "battery".into(),
                "clock".into(),
                "controls".into(),
            ],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DockCfg {
    pub enabled: bool,
    /// "off" | "hover" | "fullscreen" | "overlay" | "below".
    pub auto_hide: String,
    pub icon_size: u32,
    pub magnify: bool,
    pub show_running: bool,
    pub opacity: f32,
    pub pinned: Vec<String>,
}
/// Dock auto-hide mode.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockAutoHide {
    Off,
    Hover,
    Fullscreen,
    Overlay,
    Below,
}
impl DockAutoHide {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Self::Off,
            "fullscreen" => Self::Fullscreen,
            "overlay" => Self::Overlay,
            "below" => Self::Below,
            _ => Self::Hover,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Hover => "hover",
            Self::Fullscreen => "fullscreen",
            Self::Overlay => "overlay",
            Self::Below => "below",
        }
    }
}
impl Default for DockCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_hide: "hover".into(),
            icon_size: 38,
            magnify: true,
            show_running: true,
            opacity: 0.78,
            pinned: vec![
                "foot".into(),
                "firefox-esr".into(),
                "dolphin".into(),
                "lollypop".into(),
                "com.vscodium.codium".into(),
            ],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PaletteCfg {
    pub adaptive: bool,
    /// dark | light
    pub mode: String,
    /// scheme-tonal-spot, scheme-vibrant, ...
    pub scheme: String,
    /// wallpaper | color
    pub source: String,
    pub color: String,
    pub contrast: f32,
    pub enabled_apps: Vec<String>,
}
impl Default for PaletteCfg {
    fn default() -> Self {
        Self {
            adaptive: true,
            mode: "dark".into(),
            scheme: "scheme-tonal-spot".into(),
            source: "wallpaper".into(),
            color: "#a0cafd".into(),
            contrast: 0.0,
            enabled_apps: all_palette_apps(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperCfg {
    pub dir: String,
    /// fade | left | right | top | bottom | wipe | wave | grow | center | outer | random | none
    pub animation: String,
    pub duration: f32,
    pub fps: u32,
}
impl Default for WallpaperCfg {
    fn default() -> Self {
        Self {
            dir: "~/Imagens/wallpapers".into(),
            animation: "fade".into(),
            duration: 0.8,
            fps: 60,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    pub city: String,
    pub refresh_minutes: u32,
    pub show_week: bool,
}
impl Default for WeatherCfg {
    fn default() -> Self {
        Self { city: String::new(), refresh_minutes: 30, show_week: true }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicCfg {
    pub show_lyrics: bool,
    pub equalizer_preset: String,
    pub eq_enabled: bool,
    pub preferred_player: String,
}
impl Default for MusicCfg {
    fn default() -> Self {
        Self {
            show_lyrics: true,
            equalizer_preset: "flat".into(),
            eq_enabled: false,
            preferred_player: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherCfg {
    /// grid | list | compact | spotlight | sidebar | docked | rofi
    pub layout: String,
    pub terminal: String,
    /// Icon theme name (padrão, material, feather, octicons, liquid glass).
    pub icon_theme: String,
    /// Close the launcher right after an application is launched.
    pub close_on_launch: bool,
    /// Show application comments/descriptions in the launcher cards.
    pub show_descriptions: bool,
}

impl Default for LauncherCfg {
    fn default() -> Self {
        Self {
            layout: "grid".into(),
            terminal: "foot".into(),
            icon_theme: "padrão".into(),
            close_on_launch: true,
            show_descriptions: true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerCfg {
    /// economy | balanced | performance
    pub mode: String,
    /// normal | light | ultra
    pub light_mode: String,
}
impl Default for PowerCfg {
    fn default() -> Self {
        Self { mode: "balanced".into(), light_mode: "normal".into() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileCfg {
    pub name: String,
    pub avatar: String,
}
impl Default for ProfileCfg {
    fn default() -> Self {
        Self { name: String::new(), avatar: String::new() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetsCfg {
    pub installed: Vec<String>,
}
impl Default for WidgetsCfg {
    fn default() -> Self {
        Self {
            installed: vec![
                "launcher", "workspaces", "window", "music", "system", "volume", "network",
                "battery", "clock", "weather", "profile", "palette", "power", "cava", "notes",
                "calendar", "pomodoro",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LockCfg {
    pub idle_timeout_secs: u64,
    pub show_music: bool,
    pub show_stats: bool,
    pub show_weather: bool,
    pub blur: bool,
}
impl Default for LockCfg {
    fn default() -> Self {
        Self { idle_timeout_secs: 0, show_music: true, show_stats: true, show_weather: true, blur: false }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreCfg {
    pub index_url: String,
}
impl Default for StoreCfg {
    fn default() -> Self {
        Self {
            index_url: "https://raw.githubusercontent.com/astakk902/Infinite-MangoWC-Dotfiles/main/widgets/index.json".into(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    cfg
                }
                Err(e) => {
                    eprintln!("infinite-shell: erro em {}: {e}; usando padrões", path.display());
                    let _ = fs::copy(&path, path.with_extension("toml.bak"));
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(text) = toml::to_string_pretty(self) {
            let tmp = dir.join("config.toml.tmp");
            if fs::write(&tmp, text).is_ok() {
                let _ = fs::rename(tmp, dir.join("config.toml"));
            }
        }
        self.write_state_files();
    }

    pub fn sanitize(&mut self) {
        if !["floating", "frame", "attached", "compact"].contains(&self.bar.mode.as_str()) {
            self.bar.mode = "floating".into();
        }
        if self.palette.enabled_apps.is_empty() {
            self.palette.enabled_apps = all_palette_apps();
        }
        if self.dock.icon_size < 24 {
            self.dock.icon_size = 38;
        }
        if self.dock.icon_size > 64 {
            self.dock.icon_size = 64;
        }
        if !["grid", "list", "compact", "spotlight", "sidebar", "docked", "rofi", "mint"].contains(&self.launcher.layout.as_str()) {
            self.launcher.layout = "grid".into();
        }
        if !["economy", "balanced", "performance"].contains(&self.power.mode.as_str()) {
            self.power.mode = "balanced".into();
        }
        if !["normal", "light", "ultra"].contains(&self.power.light_mode.as_str()) {
            self.power.light_mode = "normal".into();
        }
        if self.wallpaper.duration <= 0.0 {
            self.wallpaper.duration = 0.8;
        }
        if self.wallpaper.fps == 0 {
            self.wallpaper.fps = 60;
        }
        if self.weather.refresh_minutes == 0 {
            self.weather.refresh_minutes = 30;
        }
    }

    /// Writes key=value files read by `wallpaper.sh`.
    pub fn write_state_files(&self) {
        let dir = config_dir();
        let _ = fs::create_dir_all(&dir);
        let pal = format!(
            "adaptive={}\nmode={}\nscheme={}\nsource={}\ncolor={}\ncontrast={}\n",
            if self.palette.adaptive { 1 } else { 0 },
            self.palette.mode,
            self.palette.scheme,
            if self.palette.adaptive { "wallpaper" } else { self.palette.source.as_str() },
            self.palette.color,
            self.palette.contrast,
        );
        let _ = fs::write(palette_state_path(), pal);
        let anim = match self.wallpaper.animation.as_str() {
            "fade" | "left" | "right" | "top" | "bottom" | "wipe" | "wave" | "grow" | "center"
            | "outer" | "random" | "none" => self.wallpaper.animation.as_str(),
            _ => "fade",
        };
        let wp = format!(
            "animation={}\nduration={:.2}\nfps={}\n",
            anim,
            self.wallpaper.duration.clamp(0.1, 5.0),
            self.wallpaper.fps.clamp(15, 120)
        );
        let _ = fs::write(wallpaper_state_path(), wp);
    }

    pub fn palette_app_enabled(&self, id: &str) -> bool {
        self.palette.enabled_apps.iter().any(|x| x == id)
    }

    pub fn set_widget(&mut self, widget: &str, slot: &str) -> bool {
        let slot_name = match slot {
            "left" => "left",
            "center" => "center",
            _ => "right",
        };
        for s in ["left", "center", "right"] {
            if let Some(v) = self.slot_mut(s) {
                v.retain(|w| w != widget);
            }
        }
        if !self.widgets.installed.iter().any(|x| x == widget) {
            self.widgets.installed.push(widget.to_string());
        }
        if let Some(v) = self.slot_mut(slot_name) {
            v.push(widget.to_string());
        }
        true
    }

    pub fn slot_mut(&mut self, slot: &str) -> Option<&mut Vec<String>> {
        match slot {
            "left" => Some(&mut self.bar.left),
            "center" => Some(&mut self.bar.center),
            "right" => Some(&mut self.bar.right),
            _ => None,
        }
    }

    pub fn slot(&self, slot: &str) -> &[String] {
        match slot {
            "left" => &self.bar.left,
            "center" => &self.bar.center,
            _ => &self.bar.right,
        }
    }
}

/// Simple key=value reader for the small state files.
pub fn read_kv(path: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                out.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    out
}

pub fn read_kv_map(path: &Path) -> std::collections::HashMap<String, String> {
    read_kv(path).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip() {
        let c = Config::default();
        let s = toml::to_string_pretty(&c).unwrap();
        let c2: Config = toml::from_str(&s).unwrap();
        assert_eq!(c2.bar.mode, "floating");
        assert!(c2.palette.adaptive);
    }
}
