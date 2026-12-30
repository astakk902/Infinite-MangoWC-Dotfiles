//! Palette loading, Matugen integration and per-application palette toggles.

use crate::colors::{parse_hex, Palette};
use crate::config::{
    colors_path, config_dir, current_wallpaper, home, Config, PALETTE_APPS,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SCHEMES: &[(&str, &str)] = &[
    ("scheme-tonal-spot", "Tonal Spot"),
    ("scheme-vibrant", "Vibrant"),
    ("scheme-expressive", "Expressive"),
    ("scheme-content", "Content"),
    ("scheme-fidelity", "Fidelity"),
    ("scheme-neutral", "Neutral"),
    ("scheme-monochrome", "Monochrome"),
    ("scheme-rainbow", "Rainbow"),
    ("scheme-fruit-salad", "Fruit Salad"),
    ("scheme-smart", "Smart"),
];

pub const SWATCHES: &[(&str, &str)] = &[
    ("#a0cafd", "Azul"),
    ("#d4bbfc", "Lavanda"),
    ("#8fba7c", "Verde"),
    ("#f1b7c3", "Rosa"),
    ("#ffb77c", "Laranja"),
    ("#f28b82", "Vermelho"),
    ("#7dd3fc", "Ciano"),
    ("#f5e6a8", "Areia"),
];

#[derive(Clone)]
pub struct ShellPalette {
    raw: Palette,
}

fn blend(a: tiny_skia::Color, b: tiny_skia::Color, t: f32) -> tiny_skia::Color {
    let t = t.clamp(0.0, 1.0);
    tiny_skia::Color::from_rgba(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        a.alpha() + (b.alpha() - a.alpha()) * t,
    )
    .unwrap_or(a)
}

impl ShellPalette {
    pub fn load() -> Self {
        let p = Palette::load(&colors_path());
        // Fall back to the legacy panel palette when Matugen has not produced
        // the new file yet.
        if p.color("onSurface", 0).alpha() == 0.0 {
            let legacy = Palette::load(&home().join(".config/rust-panels/colors.conf"));
            return Self { raw: legacy };
        }
        Self { raw: p }
    }

    pub fn color(&self, name: &str, fallback: u32) -> tiny_skia::Color {
        self.raw.color(name, fallback)
    }
    pub fn bg(&self) -> tiny_skia::Color {
        self.color("bgAlpha", 0xcc0b0e13)
    }
    pub fn bg_strong(&self) -> tiny_skia::Color {
        self.color("bgStrong", 0xee1b1d22)
    }
    pub fn fg(&self) -> tiny_skia::Color {
        self.color("onSurface", 0xffe1e2e8)
    }
    pub fn dim(&self) -> tiny_skia::Color {
        self.color("outline", 0xff8d9199)
    }
    pub fn primary(&self) -> tiny_skia::Color {
        self.color("primary", 0xffa0cafd)
    }
    pub fn tertiary(&self) -> tiny_skia::Color {
        self.color("tertiary", 0xffd6bee4)
    }
    pub fn error(&self) -> tiny_skia::Color {
        self.color("error", 0xffffb4ab)
    }
    pub fn surface(&self) -> tiny_skia::Color {
        self.color("surfaceContainer", 0xff1d2024)
    }
    pub fn border(&self) -> tiny_skia::Color {
        self.color("borderFg", 0x55ffffff)
    }
    pub fn border_strong(&self) -> tiny_skia::Color {
        self.color("borderStrong", 0x66a0cafd)
    }
    pub fn hover(&self) -> tiny_skia::Color {
        self.color("hoverFg", 0x26ffffff)
    }
    pub fn soft(&self) -> tiny_skia::Color {
        self.color("softFg", 0x14ffffff)
    }
    pub fn accent_soft(&self) -> tiny_skia::Color {
        self.color("accentSoft", 0x33a0cafd)
    }

    /// Material 3 / DMS-inspired tonal helpers derived from the shell
    /// palette so they work with any Matugen scheme (dark or light).
    pub fn secondary_container(&self) -> tiny_skia::Color {
        let c = self.color("secondaryContainer", 0);
        if c.alpha() > 0.0 {
            c
        } else {
            blend(self.surface(), self.primary(), 0.20)
        }
    }

    pub fn on_secondary_container(&self) -> tiny_skia::Color {
        blend(self.fg(), self.primary(), 0.20)
    }

    pub fn container_high(&self) -> tiny_skia::Color {
        let c = self.color("surfaceContainerHigh", 0);
        if c.alpha() > 0.0 {
            c
        } else {
            blend(self.surface(), self.bg_strong(), 0.55)
        }
    }

    pub fn container_highest(&self) -> tiny_skia::Color {
        let c = self.color("surfaceContainerHighest", 0);
        if c.alpha() > 0.0 {
            c
        } else {
            blend(self.surface(), self.fg(), 0.07)
        }
    }

    /// Cheap fingerprint of the colors used to paint the static panel
    /// chrome; when unchanged the cached chrome pixmap can be reused.
    pub fn fingerprint(&self) -> u64 {
        let mut hash: u64 = 0xcbf29ce484222325;
        let mut mix = |c: tiny_skia::Color| {
            let u = c.premultiply().to_color_u8();
            for b in [u.red(), u.green(), u.blue(), u.alpha()] {
                hash ^= b as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
        };
        for c in [
            self.bg(),
            self.bg_strong(),
            self.fg(),
            self.dim(),
            self.primary(),
            self.tertiary(),
            self.error(),
            self.surface(),
            self.border(),
            self.border_strong(),
            self.hover(),
            self.soft(),
            self.accent_soft(),
            self.secondary_container(),
            self.container_high(),
            self.container_highest(),
        ] {
            mix(c);
        }
        hash
    }
}

/// The colors file produced by the new `infinite-shell` template.  Uses the
/// `.default` Matugen keys so dark and light modes both work.
pub const SHELL_TEMPLATE: &str = r#"# gerado pelo matugen - paleta do Infinite Shell
bgAlpha=#CC{{colors.surface_container_lowest.default.hex_stripped}}
bgStrong=#F2{{colors.surface_container_high.default.hex_stripped}}
onSurface={{colors.on_surface.default.hex}}
outline={{colors.outline.default.hex}}
primary={{colors.primary.default.hex}}
tertiary={{colors.tertiary.default.hex}}
error={{colors.error.default.hex}}
surfaceContainer={{colors.surface_container.default.hex}}
borderFg=#55{{colors.outline_variant.default.hex_stripped}}
borderStrong=#66{{colors.primary.default.hex_stripped}}
hoverFg=#26{{colors.on_surface.default.hex_stripped}}
softFg=#12{{colors.on_surface.default.hex_stripped}}
accentSoft=#33{{colors.primary.default.hex_stripped}}
"#;

pub fn matugen_config_path() -> PathBuf {
    home().join(".config/matugen/config.toml")
}

pub fn matugen_template_path() -> PathBuf {
    home().join(".config/matugen/templates/infinite-shell.conf")
}

fn base_config_path() -> PathBuf {
    config_dir().join("matugen-base.toml")
}

const SHELL_TEMPLATE_BLOCK: &str = r#"
# --- INFINITE SHELL (barra, paineis, dock e lockscreen) ---
[templates.infinite_shell]
input_path = "~/.config/matugen/templates/infinite-shell.conf"
output_path = "~/.config/infinite-shell/colors.conf"
"#;

fn ensure_shell_block(text: &mut String) {
    if !text.contains("[templates.infinite_shell]") {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(SHELL_TEMPLATE_BLOCK);
    }
}

/// Prepares the Matugen template and config without touching enabled/disabled
/// choices.  Safe to call on every shell startup.
pub fn ensure_setup() {
    let tpl = matugen_template_path();
    if !tpl.exists() {
        if let Some(p) = tpl.parent() {
            let _ = fs::create_dir_all(p);
        }
        let _ = fs::write(&tpl, SHELL_TEMPLATE);
    }
    let active = matugen_config_path();
    if let Some(p) = active.parent() {
        let _ = fs::create_dir_all(p);
    }
    let mut current = fs::read_to_string(&active).unwrap_or_else(|_| {
        // No Matugen config at all: build a minimal one so palettes still work.
        let mut s = String::from("[config]\n\n");
        if let Ok(t) = fs::read_to_string(home().join(".config/matugen/templates/foot.ini")) {
            let _ = t;
            s.push_str("[templates.foot]\ninput_path = \"~/.config/matugen/templates/foot.ini\"\noutput_path = \"~/.config/foot/colors.ini\"\n");
        }
        s
    });
    let before = current.clone();
    ensure_shell_block(&mut current);
    if before != current {
        let _ = fs::write(&active, &current);
    }
    let base = base_config_path();
    if !base.exists() {
        let _ = fs::create_dir_all(config_dir());
        let _ = fs::write(&base, &current);
    }
}

fn split_blocks(text: &str) -> Vec<(Option<String>, String)> {
    let mut blocks: Vec<(Option<String>, String)> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current = String::new();
    for line in text.lines() {
        let t = line.trim();
        let is_heading = t.starts_with('[') && t.ends_with(']') && !t.starts_with("[[");
        if is_heading {
            if current_name.is_some() || !current.trim().is_empty() {
                blocks.push((current_name.take(), std::mem::take(&mut current)));
            }
            let name = t.trim_matches(|c| c == '[' || c == ']').to_string();
            current_name = Some(name);
            current.push_str(line);
            current.push('\n');
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    if current_name.is_some() || !current.trim().is_empty() {
        blocks.push((current_name, current));
    }
    blocks
}

fn app_for_template(tpl: &str) -> Option<&'static str> {
    for (app, _, _, names) in PALETTE_APPS {
        if names.contains(&tpl) {
            return Some(app);
        }
    }
    None
}

/// Regenerates `~/.config/matugen/config.toml` from the base snapshot, keeping
/// only templates belonging to enabled apps.  Unknown user templates are kept.
pub fn sync_matugen_config(cfg: &Config) {
    ensure_setup();
    let base = fs::read_to_string(base_config_path()).unwrap_or_default();
    let mut out = String::new();
    for (name, block) in split_blocks(&base) {
        let keep = match name.as_deref() {
            Some(n) if n.starts_with("templates.") => {
                let tpl = n.trim_start_matches("templates.");
                match app_for_template(tpl) {
                    Some(app) => cfg.palette_app_enabled(app),
                    None => true,
                }
            }
            _ => true,
        };
        if keep {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            out.push_str(&block);
        }
    }
    if let Ok(existing) = fs::read_to_string(matugen_config_path()) {
        // If the user added a template after our base snapshot, keep it.
        for (name, block) in split_blocks(&existing) {
            if let Some(n) = name.as_deref() {
                if n.starts_with("templates.") && !base.contains(&format!("[{n}]")) {
                    out.push_str(&block);
                }
            }
        }
    }
    ensure_shell_block(&mut out);
    if let Some(p) = matugen_config_path().parent() {
        let _ = fs::create_dir_all(p);
    }
    let _ = fs::write(matugen_config_path(), out);
}

pub enum PaletteSource {
    Wallpaper,
    Color(String),
}

fn log_path() -> PathBuf {
    cache_root().join("wallpaper-matugen.log")
}

fn cache_root() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x);
        }
    }
    home().join(".cache")
}

/// Builds the Matugen command (serialized with wallpaper.sh through flock).
pub fn matugen_command(cfg: &Config, source: &PaletteSource) -> Command {
    let root = cache_root();
    let lock = root.join("wallpaper-matugen.lock");
    let _ = fs::create_dir_all(&root);
    let mut cmd;
    if let Ok(flock) = which("flock") {
        cmd = Command::new(flock);
        cmd.arg("-w").arg("30").arg(&lock).arg("matugen");
    } else {
        cmd = Command::new("matugen");
    }
    cmd.arg("-q")
        .arg("-c")
        .arg(matugen_config_path())
        .arg("-t")
        .arg(&cfg.palette.scheme)
        .arg("-m")
        .arg(&cfg.palette.mode)
        .arg("--contrast")
        .arg(format!("{:.2}", cfg.palette.contrast));
    match source {
        PaletteSource::Wallpaper => {
            let wall = current_wallpaper().unwrap_or_default();
            cmd.arg("image").arg(wall).arg("--source-color-index").arg("0");
        }
        PaletteSource::Color(hex) => {
            let clean = validate_hex(hex).unwrap_or_else(|| "#a0cafd".to_string());
            cmd.arg("color").arg("hex").arg(clean);
        }
    }
    cmd
}

pub fn apply_palette(cfg: &Config, source: &PaletteSource) -> Result<(), String> {
    ensure_setup();
    let log = log_path();
    let _ = fs::create_dir_all(cache_root());
    let log_file = fs::File::create(&log).map_err(|e| e.to_string())?;
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = matugen_command(cfg, source);
    let out = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(log_file))
        .stderr(std::process::Stdio::from(log_err))
        .status()
        .map_err(|e| format!("matugen: {e}"))?;
    if out.success() {
        Ok(())
    } else {
        let detail = fs::read_to_string(&log).unwrap_or_default();
        Err(format!("matugen falhou: {}", detail.trim()))
    }
}

pub fn apply_current_palette(cfg: &Config) -> Result<(), String> {
    ensure_setup();
    sync_matugen_config(cfg);
    cfg.write_state_files();
    if cfg.palette.adaptive && cfg.palette.source == "wallpaper" {
        apply_palette(cfg, &PaletteSource::Wallpaper)
    } else {
        apply_palette(cfg, &PaletteSource::Color(cfg.palette.color.clone()))
    }
}

pub fn which(name: &str) -> Result<PathBuf, ()> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let p = Path::new(dir).join(name);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(())
}

pub fn validate_hex(s: &str) -> Option<String> {
    let t = s.trim();
    let with_hash = if t.starts_with('#') { t.to_string() } else { format!("#{t}") };
    let hex = with_hash.trim_start_matches('#');
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_lowercase()))
    } else {
        None
    }
}

pub fn swatch_color(hex: &str) -> tiny_skia::Color {
    parse_hex(hex).unwrap_or(tiny_skia::Color::WHITE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_validation() {
        assert_eq!(validate_hex("#AABBCC").as_deref(), Some("#aabbcc"));
        assert_eq!(validate_hex("aabbcc").as_deref(), Some("#aabbcc"));
        assert!(validate_hex("#abc").is_none());
        assert!(validate_hex("zzzzzz").is_none());
    }

    #[test]
    fn blocks_keep_unknown_templates() {
        let text = "[config]\n\n[templates.foot]\ninput_path = \"a\"\n[templates.custom]\ninput_path = \"b\"\n";
        let blocks = split_blocks(text);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[2].0.as_deref(), Some("templates.custom"));
    }

    #[test]
    fn color_source_uses_matugen_color_hex() {
        let cfg = Config::default();
        let args = |src: &str| -> Vec<String> {
            matugen_command(&cfg, &PaletteSource::Color(src.into()))
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let a = args("#AABBCC");
        let i = a.iter().position(|x| x == "color").expect("subcomando color");
        assert_eq!(a.get(i + 1).map(String::as_str), Some("hex"));
        assert_eq!(a.get(i + 2).map(String::as_str), Some("#aabbcc"));
        // Invalid values fall back to the default fixed color.
        let b = args("nope");
        let j = b.iter().position(|x| x == "color").expect("subcomando color");
        assert_eq!(b.get(j + 2).map(String::as_str), Some("#a0cafd"));
    }
}
