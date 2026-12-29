//! Wallpaper listing, cached thumbnails (background worker) and applying.

use crate::config::{cache_dir, config_dir, current_wallpaper};
use image::{DynamicImage, RgbaImage};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use tiny_skia::Pixmap;

#[derive(Clone, Debug)]
pub struct WallpaperItem {
    pub path: PathBuf,
    pub name: String,
    pub is_video: bool,
}

pub fn list_wallpapers(dir: &Path) -> Vec<WallpaperItem> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let path = e.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .map(|x| x.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_video = matches!(ext.as_str(), "mp4" | "webm" | "mkv" | "mov");
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif") && !is_video {
            continue;
        }
        let name = path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        out.push(WallpaperItem { path, name, is_video });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

pub fn current_path() -> Option<PathBuf> {
    current_wallpaper().map(PathBuf::from)
}

/// Bundled wallpaper applier (keeps `awww`, `matugen`, transitions and the
/// `palette.conf` / `wallpaper.conf` contracts in sync with the shell).
pub const SCRIPT: &str = include_str!("../scripts/wallpaper.sh");

/// Writes the bundled script under the shell config directory when missing or
/// outdated.  Cheap enough to call on startup (only touches the disk when the
/// content really changed).
pub fn ensure_script() -> PathBuf {
    let dir = config_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("wallpaper.sh");
    let outdated = fs::read_to_string(&path)
        .map(|s| s != SCRIPT)
        .unwrap_or(true);
    if outdated {
        let tmp = path.with_extension("sh.new");
        if fs::write(&tmp, SCRIPT).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            }
            let _ = fs::rename(&tmp, &path);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(&path) {
            if meta.permissions().mode() & 0o111 == 0 {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
            }
        }
    }
    path
}

pub fn apply_script() -> PathBuf {
    let bundled = ensure_script();
    if bundled.exists() {
        return bundled;
    }
    let local = PathBuf::from(crate::config::home()).join(".config/mango/scripts/wallpaper.sh");
    if local.exists() {
        return local;
    }
    let alt = PathBuf::from(crate::config::home()).join(".local/bin/wallpaper");
    if alt.exists() {
        return alt;
    }
    PathBuf::from("wallpaper.sh")
}

pub fn run_apply(path: &Path) -> Result<(), String> {
    let script = apply_script();
    let out = Command::new("bash")
        .arg(&script)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("wallpaper.sh: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { "falha ao aplicar wallpaper".into() } else { err })
    }
}

#[derive(Clone)]
pub struct ThumbResult {
    pub path: PathBuf,
    pub rgba: RgbaImage,
}

enum Job {
    Thumb(PathBuf),
}

pub struct WallpaperManager {
    pub items: Vec<WallpaperItem>,
    pub current: Option<PathBuf>,
    pub dir: PathBuf,
    pub thumbs: std::collections::HashMap<PathBuf, Pixmap>,
    pub failed: HashSet<PathBuf>,
    requested: HashSet<PathBuf>,
    tx: Sender<Job>,
    rx: Receiver<ThumbResult>,
    pub version: u64,
}

impl WallpaperManager {
    pub fn new(dir: PathBuf) -> Self {
        let (tx, job_rx) = mpsc::channel::<Job>();
        let (res_tx, rx) = mpsc::channel::<ThumbResult>();
        thread::Builder::new()
            .name("wallpaper-thumbs".into())
            .spawn(move || {
                while let Ok(Job::Thumb(path)) = job_rx.recv() {
                    if let Some(rgba) = load_thumb(&path) {
                        if res_tx.send(ThumbResult { path, rgba }).is_err() {
                            break;
                        }
                    } else {
                        let _ = res_tx.send(ThumbResult { path, rgba: RgbaImage::new(1, 1) });
                    }
                }
            })
            .ok();
        let mut m = Self {
            items: Vec::new(),
            current: current_path(),
            dir,
            thumbs: Default::default(),
            failed: HashSet::new(),
            requested: HashSet::new(),
            tx,
            rx,
            version: 0,
        };
        m.rescan();
        m
    }

    pub fn rescan(&mut self) {
        self.items = list_wallpapers(&self.dir);
        self.current = current_path();
        self.version = self.version.wrapping_add(1);
    }

    pub fn set_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.thumbs.clear();
        self.requested.clear();
        self.failed.clear();
        self.rescan();
    }

    pub fn current_name(&self) -> String {
        self.current
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_else(|| "Nenhum".into())
    }

    pub fn is_current(&self, p: &Path) -> bool {
        self.current.as_deref() == Some(p)
    }

    pub fn request(&mut self, path: &Path) {
        if self.thumbs.contains_key(path) || self.failed.contains(path) || self.requested.contains(path) {
            return;
        }
        if self.tx.send(Job::Thumb(path.to_path_buf())).is_ok() {
            self.requested.insert(path.to_path_buf());
        }
    }

    /// Poll background thumbnails; returns true if new images arrived.
    pub fn poll(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(res) = self.rx.try_recv() {
            self.requested.remove(&res.path);
            if res.rgba.width() <= 1 && res.rgba.height() <= 1 {
                self.failed.insert(res.path);
                continue;
            }
            if let Some(pm) = rgba_to_pixmap(&res.rgba) {
                let rounded = crate::draw::round_pixmap(&pm, 10.0).unwrap_or(pm);
                self.thumbs.insert(res.path, rounded);
                dirty = true;
            }
        }
        dirty
    }
}

fn cache_key(path: &Path, mtime: u64, len: u64) -> String {
    let mut h: u64 = 1469598103934665603;
    for b in path.to_string_lossy().as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h ^= mtime.wrapping_mul(0x9e3779b97f4a7c15);
    h = h.wrapping_mul(1099511628211) ^ len;
    format!("{h:016x}")
}

fn load_thumb(path: &Path) -> Option<RgbaImage> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cache_dir = cache_dir().join("wallpaper-thumbs");
    let _ = fs::create_dir_all(&cache_dir);
    let key = cache_key(path, mtime, meta.len());
    let cache_file = cache_dir.join(format!("{key}.png"));
    if let Ok(img) = image::open(&cache_file) {
        let rgba = img.to_rgba8();
        if rgba.width() > 1 && rgba.height() > 1 {
            return Some(rgba);
        }
    }
    let is_video = matches!(
        path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default().as_str(),
        "mp4" | "webm" | "mkv" | "mov"
    );
    let rgba = if is_video {
        let frame = cache_dir.join(format!("{key}-frame.png"));
        if !frame.exists() {
            let status = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-ss", "1", "-i"])
                .arg(path)
                .args(["-frames:v", "1"])
                .arg(&frame)
                .status()
                .ok()?;
            if !status.success() {
                return None;
            }
        }
        let img = image::open(&frame).ok()?;
        cover_rgba(&img, 192, 108)
    } else {
        let img = image::open(path).ok()?;
        cover_rgba(&img, 192, 108)
    };
    if let Some(parent) = cache_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = rgba.save(&cache_file);
    Some(rgba)
}

fn cover_rgba(img: &DynamicImage, tw: u32, th: u32) -> RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let scale = (tw as f32 / w as f32).max(th as f32 / h as f32);
    let nw = ((w as f32 * scale).ceil() as u32).max(tw);
    let nh = ((h as f32 * scale).ceil() as u32).max(th);
    let resized = img.resize_exact(nw, nh, image::imageops::FilterType::Triangle);
    let x = (nw - tw) / 2;
    let y = (nh - th) / 2;
    resized.crop_imm(x, y, tw, th).to_rgba8()
}

pub fn rgba_to_pixmap(rgba: &RgbaImage) -> Option<Pixmap> {
    let (w, h) = (rgba.width(), rgba.height());
    let mut pm = Pixmap::new(w, h)?;
    for (src, dst) in rgba.pixels().zip(pm.data_mut().chunks_exact_mut(4)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = src[3];
    }
    Some(pm)
}

/// Decodes the wallpaper for the lock screen / panel backdrop at `tw`x`th`.
pub fn load_cover_pixmap(path: &Path, tw: u32, th: u32) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let rgba = cover_rgba(&img, tw, th);
    rgba_to_pixmap(&rgba).and_then(|pm| crate::draw::round_pixmap(&pm, 0.0))
}

/// Reads the wallpaper animation configuration mirror file.
pub fn animation_config() -> (String, f32, u32) {
    let map = crate::config::read_kv_map(&crate::config::wallpaper_state_path());
    let anim = map.get("animation").cloned().unwrap_or_else(|| "fade".into());
    let dur = map.get("duration").and_then(|v| v.parse().ok()).unwrap_or(0.8);
    let fps = map.get("fps").and_then(|v| v.parse().ok()).unwrap_or(60);
    (anim, dur, fps)
}

pub fn config_dir_for_wallpapers() -> PathBuf {
    config_dir()
}
