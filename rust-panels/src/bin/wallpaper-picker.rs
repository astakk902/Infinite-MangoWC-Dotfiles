use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rust_panels::colors::Palette;
use rust_panels::draw::{
    Painter, draw_pixmap_scaled, fill_round_rect, round_pixmap, stroke_round_rect,
    upscale_bilinear_opaque,
};
use rust_panels::shell::{App, LayerOptions, run};
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/home/qprisma".into()))
}
fn wallpaper_dir() -> PathBuf {
    home_dir().join("Imagens/wallpapers")
}
fn apply_script() -> PathBuf {
    home_dir().join(".config/mango/scripts/wallpaper.sh")
}
fn state_file() -> PathBuf {
    home_dir().join(".config/wallpaper/current")
}
fn favorites_file() -> PathBuf {
    home_dir().join(".config/wallpaper/favorites")
}
fn colors_file() -> PathBuf {
    home_dir().join(".config/rust-panels/colors.conf")
}
const THUMB_W: u32 = 640;
const THUMB_H: u32 = 360;
const BACKDROP_W: u32 = 32;
const BACKDROP_H: u32 = 18;
const THUMB_RADIUS: f32 = 20.0;
/// Margin baked around each cached card for its shadow.
const CARD_PAD: f32 = 16.0;
/// Bump to invalidate the on-disk thumbnail cache when decoding changes.
const THUMB_VERSION: u32 = 2;
/// Minimum gap between redraws that only react to thumbnails arriving, so
/// loading 33 wallpapers does not repaint the whole picker on every result.
const LOAD_REDRAW_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Pictures,
    Live,
    Favorites,
}

impl Filter {
    const ALL: [Filter; 4] = [Filter::All, Filter::Pictures, Filter::Live, Filter::Favorites];
    fn label(self) -> &'static str {
        match self {
            Filter::All => "Todos",
            Filter::Pictures => "Imagens",
            Filter::Live => "Live",
            Filter::Favorites => "Favoritos",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Search,
    Filter(Filter),
    Prev,
    Next,
    Apply,
    Star,
    Close,
}

fn opaque(color: Color) -> Color {
    let c = color.to_color_u8();
    Color::from_rgba8(c.red(), c.green(), c.blue(), 255)
}

struct Wallpaper {
    path: PathBuf,
    name: String,
    is_live: bool,
    favorite: bool,
    thumb: Option<Pixmap>,
    backdrop: Option<Pixmap>,
    error: Option<String>,
}

struct Job {
    index: usize,
    path: PathBuf,
}

struct ThumbResult {
    index: usize,
    thumb: Option<Pixmap>,
    backdrop: Option<Pixmap>,
    error: Option<String>,
}

/// A fully composed carousel card (shadow, scaled thumbnail, border) kept at
/// its exact on-screen size, so a frame only has to blit it.
struct CachedCard {
    w: u32,
    h: u32,
    pm: Pixmap,
}

struct ApplyResult {
    path: PathBuf,
    name: String,
    ok: bool,
    message: String,
}

struct Picker {
    colors: Palette,
    wallpapers: Vec<Wallpaper>,
    filtered: Vec<usize>,
    current: Option<PathBuf>,
    /// Actual index into `wallpapers`.
    selected: usize,
    hover: Option<Hit>,
    exit: bool,
    error: String,
    status: String,
    query: String,
    filter: Filter,
    search_focus: bool,
    axis_accum: f64,
    hits: Vec<(Hit, f32, f32, f32, f32)>,
    _job_tx: Sender<Job>,
    thumb_rx: Receiver<ThumbResult>,
    apply_rx: Option<Receiver<ApplyResult>>,
    applying: Option<String>,
    apply_started: Instant,
    bg_cache: Option<(usize, u32, u32, Pixmap)>,
    /// Selection whose backdrop still needs to be rebuilt, with the moment
    /// it became the selection (used to debounce while scrolling).
    bg_pending: Option<(usize, Instant)>,
    card_cache: HashMap<usize, CachedCard>,
    last_draw: Instant,
    pending_dirty: bool,
    pending_thumbs: usize,
    dims: (u32, u32),
}

fn scan_wallpapers() -> Vec<Wallpaper> {
    let favorites = load_favorites();
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(wallpaper_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_live = matches!(ext.as_str(), "gif" | "webp" | "mp4" | "webm" | "mkv" | "mov");
            let is_picture = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif");
            if !is_picture && !is_live {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("?")
                .to_string();
            let favorite = favorites.iter().any(|f| f == &path);
            out.push(Wallpaper {
                path,
                name,
                is_live,
                favorite,
                thumb: None,
                backdrop: None,
                error: None,
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn load_favorites() -> Vec<PathBuf> {
    std::fs::read_to_string(favorites_file())
        .map(|s| {
            s.lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

fn save_favorites(wallpapers: &[Wallpaper]) {
    if let Some(parent) = Path::new(&favorites_file()).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text: String = wallpapers
        .iter()
        .filter(|w| w.favorite)
        .map(|w| format!("{}\n", w.path.display()))
        .collect();
    let _ = std::fs::write(favorites_file(), text);
}

fn rgba_to_pixmap(rgba: &image::RgbaImage) -> Option<Pixmap> {
    let (w, h) = (rgba.width(), rgba.height());
    let mut pm = Pixmap::new(w, h)?;
    for (src, dst) in rgba.pixels().zip(pm.data_mut().chunks_exact_mut(4)) {
        // tiny-skia expects premultiplied RGBA. Our images are opaque.
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = 255;
    }
    Some(pm)
}

fn cover_resize(img: &image::DynamicImage, tw: u32, th: u32) -> image::RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let scale = (tw as f32 / w as f32).max(th as f32 / h as f32);
    let nw = ((w as f32 * scale).ceil() as u32).max(tw);
    let nh = ((h as f32 * scale).ceil() as u32).max(th);
    let resized = img.resize_exact(nw, nh, image::imageops::FilterType::Triangle);
    let x = (nw - tw) / 2;
    let y = (nh - th) / 2;
    image::imageops::crop_imm(&resized.to_rgba8(), x, y, tw, th).to_image()
}

fn load_image(path: &Path) -> Result<image::DynamicImage, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "mp4" | "webm" | "mkv" | "mov") {
        // Extract one frame already scaled and cropped to the thumbnail
        // size: decoding a 4K video frame and resizing it afterwards was by
        // far the most expensive job of the whole picker.
        let vf = format!(
            "scale={THUMB_W}:{THUMB_H}:force_original_aspect_ratio=increase,crop={THUMB_W}:{THUMB_H}"
        );
        let raw_len = (THUMB_W * THUMB_H * 4) as usize;
        for seek in ["1", "0"] {
            let out = Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-ss",
                    seek,
                    "-i",
                    path.to_str().unwrap_or(""),
                    "-frames:v",
                    "1",
                    "-vf",
                    &vf,
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgba",
                    "-",
                ])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("ffmpeg: {e}"))?;
            if out.status.success() && out.stdout.len() >= raw_len {
                let img = image::RgbaImage::from_raw(THUMB_W, THUMB_H, out.stdout[..raw_len].to_vec())
                    .ok_or_else(|| "quadro de vídeo inválido".to_string())?;
                return Ok(image::DynamicImage::ImageRgba8(img));
            }
        }
        Err("não foi possível extrair quadro do vídeo".into())
    } else {
        image::open(path).map_err(|e| e.to_string())
    }
}

fn cache_file(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| {
            std::env::var("HOME").map(|home| PathBuf::from(home).join(".cache"))
        })
        .ok()?;
    let dir = base.join("wallpaper-picker").join("thumbs");
    std::fs::create_dir_all(&dir).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    mtime.hash(&mut hasher);
    meta.len().hash(&mut hasher);
    THUMB_VERSION.hash(&mut hasher);
    THUMB_W.hash(&mut hasher);
    THUMB_H.hash(&mut hasher);
    Some(dir.join(format!("{:016x}.rgba", hasher.finish())))
}

fn thumb_from_cover(rgba: &image::RgbaImage) -> Option<(Pixmap, Pixmap)> {
    let thumb = rgba_to_pixmap(rgba)
        .and_then(|pm| round_pixmap(&pm, THUMB_RADIUS).or(Some(pm)))?;
    let small = image::imageops::resize(
        rgba,
        BACKDROP_W,
        BACKDROP_H,
        image::imageops::FilterType::Triangle,
    );
    let backdrop = rgba_to_pixmap(&small)?;
    Some((thumb, backdrop))
}

/// Decodes one wallpaper at thumbnail size, reusing the on-disk cache so
/// opening the picker again is nearly instant.
fn decode_wallpaper(path: &Path) -> Result<(Pixmap, Pixmap), String> {
    let raw_len = (THUMB_W * THUMB_H * 4) as usize;
    let cache = cache_file(path);
    if let Some(cache) = &cache {
        if let Ok(bytes) = std::fs::read(cache) {
            if bytes.len() == raw_len {
                if let Some(cover) = image::RgbaImage::from_raw(THUMB_W, THUMB_H, bytes) {
                    if let Some(result) = thumb_from_cover(&cover) {
                        return Ok(result);
                    }
                }
            }
        }
    }
    let img = load_image(path)?;
    let cover = cover_resize(&img, THUMB_W, THUMB_H);
    if let Some(cache) = &cache {
        let _ = std::fs::write(cache, cover.as_raw());
    }
    thumb_from_cover(&cover).ok_or_else(|| "falha ao criar miniatura".to_string())
}

/// Reads only the cached thumbnail (never decodes the original), used to
/// have the selected wallpaper's backdrop ready on the very first frame.
fn cached_wallpaper(path: &Path) -> Option<(Pixmap, Pixmap)> {
    let cache = cache_file(path)?;
    let bytes = std::fs::read(cache).ok()?;
    if bytes.len() != (THUMB_W * THUMB_H * 4) as usize {
        return None;
    }
    let cover = image::RgbaImage::from_raw(THUMB_W, THUMB_H, bytes)?;
    thumb_from_cover(&cover)
}

fn worker_loop(rx: Arc<Mutex<Receiver<Job>>>, tx: Sender<ThumbResult>) {
    loop {
        let job = {
            let guard = match rx.lock() {
                Ok(g) => g,
                Err(_) => break,
            };
            match guard.recv() {
                Ok(job) => job,
                Err(_) => break,
            }
        };
        let result = match decode_wallpaper(&job.path) {
            Ok((thumb, backdrop)) => ThumbResult {
                index: job.index,
                thumb: Some(thumb),
                backdrop: Some(backdrop),
                error: None,
            },
            Err(err) => ThumbResult {
                index: job.index,
                thumb: None,
                backdrop: None,
                error: Some(err),
            },
        };
        if tx.send(result).is_err() {
            break;
        }
    }
}

impl Picker {
    fn new() -> Self {
        let colors = Palette::load(Path::new(&colors_file()));
        let mut wallpapers = scan_wallpapers();
        let current = std::fs::read_to_string(state_file())
            .ok()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty());
        let selected = current
            .as_ref()
            .and_then(|cur| wallpapers.iter().position(|w| &w.path == cur))
            .unwrap_or(0);
        let n = wallpapers.len();

        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (thumb_tx, thumb_rx) = mpsc::channel::<ThumbResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        // One worker: the machine has two cores, and the UI thread must stay
        // responsive while thumbnails decode.
        {
            let rx = Arc::clone(&job_rx);
            let tx = thumb_tx.clone();
            std::thread::spawn(move || worker_loop(rx, tx));
        }
        // The selected wallpaper usually comes straight from the disk
        // cache, so the picker opens with its real backdrop without ever
        // blocking on a full decode.
        let mut pending = 0usize;
        if n > 0 {
            if let Some((thumb, backdrop)) = cached_wallpaper(&wallpapers[selected].path) {
                wallpapers[selected].thumb = Some(thumb);
                wallpapers[selected].backdrop = Some(backdrop);
            }
            // Nearest wallpapers first: the cards around the selection are
            // the ones on screen.
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by_key(|&i| i.abs_diff(selected));
            for i in order {
                if wallpapers[i].thumb.is_some() {
                    continue;
                }
                if job_tx
                    .send(Job {
                        index: i,
                        path: wallpapers[i].path.clone(),
                    })
                    .is_ok()
                {
                    pending += 1;
                }
            }
        }

        let mut picker = Self {
            colors,
            wallpapers,
            filtered: Vec::new(),
            current,
            selected: if n == 0 { 0 } else { selected },
            hover: None,
            exit: false,
            error: String::new(),
            status: String::new(),
            query: String::new(),
            filter: Filter::All,
            search_focus: false,
            axis_accum: 0.0,
            hits: Vec::new(),
            _job_tx: job_tx,
            thumb_rx,
            apply_rx: None,
            applying: None,
            apply_started: Instant::now(),
            bg_cache: None,
            bg_pending: None,
            card_cache: HashMap::new(),
            last_draw: Instant::now() - Duration::from_millis(LOAD_REDRAW_MS),
            pending_dirty: false,
            pending_thumbs: pending,
            dims: (1366, 768),
        };
        picker.recompute();
        picker
    }

    fn fg(&self) -> Color {
        self.colors.color("onSurface", 0xf1dedcff)
    }
    fn dim(&self) -> Color {
        self.colors.color("outline", 0xa08c8aff)
    }
    fn accent(&self) -> Color {
        self.colors.color("primary", 0xffb4acff)
    }
    fn red(&self) -> Color {
        self.colors.color("error", 0xffb4abff)
    }
    fn bg(&self) -> Color {
        opaque(self.colors.color("bgAlpha", 0xcc140c0b))
    }
    fn strong(&self) -> Color {
        opaque(self.colors.color("bgStrong", 0xee322826))
    }
    fn border(&self) -> Color {
        self.colors.color("borderFg", 0x55ffffff)
    }
    fn border_strong(&self) -> Color {
        self.colors.color("borderStrong", 0xffb4acff)
    }
    fn soft(&self) -> Color {
        self.colors.color("softFg", 0x33ffffff)
    }
    fn hover_bg(&self) -> Color {
        self.colors.color("hoverFg", 0x55ffffff)
    }
    fn accent_soft(&self) -> Color {
        self.colors.color("accentSoft", 0x44ffb4ac)
    }

    fn recompute(&mut self) {
        let needle = self.query.to_lowercase();
        self.filtered = self
            .wallpapers
            .iter()
            .enumerate()
            .filter(|(_, w)| {
                let filter_ok = match self.filter {
                    Filter::All => true,
                    Filter::Pictures => !w.is_live || w.path.extension().map(|e| e == "gif" || e == "webp").unwrap_or(false),
                    Filter::Live => w.is_live,
                    Filter::Favorites => w.favorite,
                };
                let query_ok = needle.is_empty() || w.name.to_lowercase().contains(&needle);
                filter_ok && query_ok
            })
            .map(|(i, _)| i)
            .collect();
        if !self.filtered.contains(&self.selected) {
            self.selected = self.filtered.first().copied().unwrap_or(0);
        }
    }

    fn filtered_pos(&self) -> Option<usize> {
        self.filtered.iter().position(|&i| i == self.selected)
    }

    fn selected_pos(&self) -> usize {
        self.filtered_pos().unwrap_or(0)
    }

    fn move_selection(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let cur = self.selected_pos() as isize;
        let next = ((cur + delta) % len + len) % len;
        self.selected = self.filtered[next as usize];
    }

    fn select_pos(&mut self, pos: usize) {
        if let Some(&idx) = self.filtered.get(pos) {
            self.selected = idx;
        }
    }

    fn toggle_favorite(&mut self) {
        if let Some(w) = self.wallpapers.get_mut(self.selected) {
            w.favorite = !w.favorite;
        }
        save_favorites(&self.wallpapers);
        if self.filter == Filter::Favorites {
            self.recompute();
        }
    }

    fn apply_selected(&mut self) {
        if self.applying.is_some() {
            return;
        }
        let Some(w) = self.wallpapers.get(self.selected) else {
            return;
        };
        let path = w.path.clone();
        if self.current.as_ref().map(|c| c == &path).unwrap_or(false) {
            return;
        }
        let name = w.name.clone();
        self.error.clear();
        self.status = format!("Aplicando {name}…");
        self.applying = Some(name.clone());
        self.apply_started = Instant::now();
        let (tx, rx) = mpsc::channel::<ApplyResult>();
        self.apply_rx = Some(rx);
        std::thread::spawn(move || {
            let output = Command::new(apply_script())
                .arg(&path)
                .stdin(Stdio::null())
                .output();
            let result = match output {
                Ok(out) => {
                    let ok = out.status.success();
                    let msg = if ok {
                        String::new()
                    } else {
                        let err = String::from_utf8_lossy(&out.stderr);
                        let err = err.trim();
                        if err.is_empty() {
                            format!("script terminou com {}", out.status)
                        } else {
                            err.lines().last().unwrap_or(err).to_string()
                        }
                    };
                    ApplyResult {
                        path,
                        name,
                        ok,
                        message: msg,
                    }
                }
                Err(err) => ApplyResult {
                    path,
                    name,
                    ok: false,
                    message: format!("erro ao aplicar: {err}"),
                },
            };
            let _ = tx.send(result);
        });
    }

    fn card_metrics(&self, w: f32, h: f32) -> (f32, f32, f32, f32, f32) {
        let top = 84.0f32;
        let footer_h = 86.0f32;
        let available = (h - top - footer_h).max(160.0);
        let mut card_w = (w * 0.50).clamp(420.0, 860.0);
        let mut card_h = card_w * 9.0 / 16.0;
        let max_h = (available - 86.0).max(120.0);
        if card_h > max_h {
            card_h = max_h;
            card_w = card_h * 16.0 / 9.0;
        }
        let step = card_w + 42.0;
        let center_x = w / 2.0;
        let card_y = top + (available - card_h) / 2.0 - 12.0;
        (card_w, card_h, step, center_x, card_y)
    }

    fn hit_test(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .find(|(_, hx, hy, hw, hh)| x >= *hx && x <= hx + hw && y >= *hy && y <= hy + hh)
            .map(|(hit, ..)| *hit)
    }

    fn sync_bg_cache(&mut self, w: u32, h: u32) -> Option<&Pixmap> {
        let key = self.selected;
        let valid = self
            .bg_cache
            .as_ref()
            .map(|(i, cw, ch, _)| *i == key && *cw == w && *ch == h)
            .unwrap_or(false);
        if !valid {
            // While the user scrolls through wallpapers, keep the previous
            // backdrop on screen and only rebuild it once the selection
            // settles: the upscale is the single most expensive draw step.
            let stale_usable = self
                .bg_cache
                .as_ref()
                .map(|(_, cw, ch, _)| *cw == w && *ch == h)
                .unwrap_or(false);
            if stale_usable {
                match self.bg_pending {
                    Some((i, t)) if i == key && t.elapsed() < Duration::from_millis(120) => {
                        return self.bg_cache.as_ref().map(|(_, _, _, pm)| pm);
                    }
                    Some((i, _)) if i == key => {}
                    _ => {
                        self.bg_pending = Some((key, Instant::now()));
                        return self.bg_cache.as_ref().map(|(_, _, _, pm)| pm);
                    }
                }
            }
            let backdrop = self.wallpapers.get(key).and_then(|wp| wp.backdrop.as_ref());
            if let Some(backdrop) = backdrop {
                let mut bg = Pixmap::new(w, h)?;
                upscale_bilinear_opaque(backdrop, &mut bg);
                self.bg_cache = Some((key, w, h, bg));
                self.bg_pending = None;
            } else {
                // Nothing to rebuild from (decode error): stop asking.
                self.bg_pending = None;
                return None;
            }
        }
        self.bg_pending = None;
        self.bg_cache.as_ref().map(|(_, _, _, pm)| pm)
    }

    /// Returns the composed card at its exact display size, (re)building it
    /// only when the wallpaper, the window size or the selected state changed.
    /// The expensive scaled draw happens once per card instead of per frame.
    fn card_cache(&mut self, index: usize, w: f32, h: f32) -> Option<&Pixmap> {
        let cw = w.round() as u32;
        let ch = h.round() as u32;
        let stale = self
            .card_cache
            .get(&index)
            .map(|c| c.w != cw || c.h != ch)
            .unwrap_or(true);
        if stale {
            let thumb = self.wallpapers.get(index).and_then(|wp| wp.thumb.as_ref())?;
            let side = CARD_PAD as u32;
            let mut pm = Pixmap::new(cw + side * 2, ch + side * 2)?;
            fill_round_rect(
                &mut pm,
                CARD_PAD - 5.0,
                CARD_PAD + 6.0,
                w + 10.0,
                h + 10.0,
                THUMB_RADIUS + 6.0,
                Color::from_rgba8(0, 0, 0, 110),
            );
            draw_pixmap_scaled(&mut pm, thumb, CARD_PAD, CARD_PAD, w, h, 1.0);
            stroke_round_rect(
                &mut pm,
                CARD_PAD,
                CARD_PAD,
                w,
                h,
                THUMB_RADIUS,
                1.0,
                self.border(),
            );
            self.card_cache.insert(
                index,
                CachedCard {
                    w: cw,
                    h: ch,
                    pm,
                },
            );
        }
        self.card_cache.get(&index).map(|c| &c.pm)
    }
}

impl App for Picker {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let w = pm.width();
        let h = pm.height();
        self.dims = (w, h);
        self.last_draw = Instant::now();
        if w == 0 || h == 0 {
            return;
        }
        let (wf, hf) = (w as f32, h as f32);
        let bg = self.bg();
        let fg = self.fg();
        let dim = self.dim();
        let accent = self.accent();
        let red = self.red();
        let strong = self.strong();
        let border = self.border();
        let border_strong = self.border_strong();
        let soft = self.soft();
        let hover_bg = self.hover_bg();
        let accent_soft = self.accent_soft();
        let field_bg = self.colors.color("surfaceContainer", 0xff1d2024);

        // Fullscreen opaque backdrop from the selected wallpaper. No dark
        // translucent overlay: the picker must not look like a see-through
        // black panel over the desktop. The cached backdrop is opaque, so a
        // straight copy is enough and much cheaper than a full-screen blend.
        if let Some(backdrop) = self.sync_bg_cache(w, h) {
            pm.data_mut().copy_from_slice(backdrop.data());
        } else {
            fill_round_rect(pm, 0.0, 0.0, wf, hf, 0.0, bg);
        }

        let mut hits: Vec<(Hit, f32, f32, f32, f32)> = Vec::new();

        // --- Top pill bar ---------------------------------------------------
        let bar_x = (wf * 0.028).max(24.0);
        let bar_y = 22.0;
        let bar_w = wf - bar_x * 2.0;
        let bar_h = 54.0;
        fill_round_rect(pm, bar_x, bar_y, bar_w, bar_h, 27.0, strong);
        stroke_round_rect(pm, bar_x + 0.5, bar_y + 0.5, bar_w - 1.0, bar_h - 1.0, 27.0, 1.0, border);

        let mut cursor_x = bar_x + 26.0;
        let text_y = bar_y + (bar_h - 13.0) / 2.0;
        painter.text_top(pm, cursor_x, text_y, "󰸉", 17.0, accent);
        cursor_x += 30.0;
        painter.text_top(pm, cursor_x, text_y + 1.0, "Wallpapers", 14.0, fg);
        let title_w = painter.text_width("Wallpapers", 14.0);
        cursor_x += title_w + 12.0;
        let count_text = format!("{}", self.filtered.len());
        painter.text_top(pm, cursor_x, text_y + 3.0, &count_text, 10.0, dim);
        cursor_x += painter.text_width(&count_text, 10.0) + 24.0;

        // Close button on the far right.
        let close_w = 34.0;
        let close_x = bar_x + bar_w - close_w - 10.0;
        painter.text_top(pm, close_x + 9.0, bar_y + 17.0, "✕", 15.0, dim);
        hits.push((Hit::Close, close_x, bar_y + 8.0, close_w, bar_h - 16.0));

        // Filter chips on the right before close.
        let chip_gap = 8.0;
        let mut chip_widths: Vec<(Filter, f32, f32)> = Vec::new();
        let mut total_chips = 0.0f32;
        for f in Filter::ALL {
            let tw = painter.text_width(f.label(), 11.0);
            let cw = (tw + 26.0).max(52.0);
            chip_widths.push((f, cw, tw));
            total_chips += cw;
        }
        total_chips += chip_gap * (Filter::ALL.len() as f32 - 1.0);
        let mut chip_x = close_x - 12.0 - total_chips;
        let search_right = chip_x - chip_gap - 16.0;
        for (f, cw, tw) in chip_widths {
            let active = self.filter == f;
            fill_round_rect(
                pm,
                chip_x,
                bar_y + 10.0,
                cw,
                bar_h - 20.0,
                (bar_h - 20.0) / 2.0,
                if active { accent_soft } else { Color::TRANSPARENT },
            );
            if active {
                stroke_round_rect(
                    pm,
                    chip_x + 0.5,
                    bar_y + 10.5,
                    cw - 1.0,
                    bar_h - 21.0,
                    (bar_h - 20.0) / 2.0,
                    1.0,
                    border_strong,
                );
            }
            painter.text_top(
                pm,
                chip_x + (cw - tw) / 2.0,
                bar_y + 20.0,
                f.label(),
                11.0,
                if active { fg } else { dim },
            );
            hits.push((Hit::Filter(f), chip_x, bar_y + 8.0, cw, bar_h - 16.0));
            chip_x += cw + chip_gap;
        }

        // Search field between the title and the filter chips.
        let search_x = cursor_x;
        let search_w = (search_right - search_x).max(150.0);
        let search_h = bar_h - 18.0;
        let search_y = bar_y + 9.0;
        fill_round_rect(pm, search_x, search_y, search_w, search_h, search_h / 2.0, field_bg);
        if self.search_focus {
            stroke_round_rect(
                pm,
                search_x + 0.5,
                search_y + 0.5,
                search_w - 1.0,
                search_h - 1.0,
                search_h / 2.0,
                1.0,
                accent,
            );
        }
        painter.text_top(pm, search_x + 16.0, search_y + 8.0, "󰍉", 12.0, dim);
        let query_x = search_x + 38.0;
        let max_query_w = search_w - 54.0;
        if self.query.is_empty() {
            painter.text_top(pm, query_x, search_y + 8.0, "Buscar…", 11.0, dim);
        } else {
            let mut shown = self.query.clone();
            while painter.text_width(&shown, 11.0) > max_query_w && shown.chars().count() > 2 {
                shown.remove(0);
            }
            let qw = painter.text_top(pm, query_x, search_y + 8.0, &shown, 11.0, fg);
            if self.search_focus {
                fill_round_rect(pm, query_x + qw + 2.0, search_y + 7.0, 1.5, 14.0, 0.0, accent);
            }
        }
        hits.push((Hit::Search, search_x, search_y, search_w, search_h));

        // --- Carousel -------------------------------------------------------
        let (card_w, card_h, step, center_x, card_y) = self.card_metrics(wf, hf);
        let filtered_snapshot: Vec<usize> = self.filtered.clone();
        let sel_pos = self.selected_pos();
        let current_path = self.current.clone();

        if filtered_snapshot.is_empty() {
            let msg = if self.wallpapers.is_empty() {
                "Nenhum wallpaper encontrado"
            } else {
                "Nada corresponde ao filtro ou à busca"
            };
            let tw = painter.text_width(msg, 16.0);
            painter.text_top(pm, center_x - tw / 2.0, hf / 2.0 - 12.0, msg, 16.0, dim);
        } else {
            let mut visible_cards: Vec<usize> = Vec::new();
            // Draw the farthest cards first so the centered card stays on top.
            for d in [2isize, -2, 1, -1, 0] {
                let pos_i = sel_pos as isize + d;
                if pos_i < 0 || pos_i as usize >= filtered_snapshot.len() {
                    continue;
                }
                let pos = pos_i as usize;
                let cx = center_x + d as f32 * step;
                let x = cx - card_w / 2.0;
                if x + card_w < -20.0 || x > wf + 20.0 {
                    continue;
                }
                let opacity = match d.abs() {
                    0 => 1.0,
                    1 => 0.70,
                    _ => 0.40,
                };
                let actual = filtered_snapshot[pos];
                if self.wallpapers[actual].thumb.is_some() {
                    if let Some(card) = self.card_cache(actual, card_w, card_h) {
                        let paint = PixmapPaint {
                            opacity,
                            ..Default::default()
                        };
                        pm.draw_pixmap(
                            (x - CARD_PAD).round() as i32,
                            (card_y - CARD_PAD).round() as i32,
                            card.as_ref(),
                            &paint,
                            Transform::identity(),
                            None,
                        );
                    }
                    if d == 0 {
                        stroke_round_rect(pm, x, card_y, card_w, card_h, THUMB_RADIUS, 2.5, accent);
                    }
                } else {
                    let radius = 20.0;
                    fill_round_rect(pm, x, card_y, card_w, card_h, radius, soft);
                    let ph = if self.wallpapers[actual].error.is_some() { "!" } else { "…" };
                    let tw = painter.text_width(ph, 22.0);
                    painter.text_top(
                        pm,
                        x + card_w / 2.0 - tw / 2.0,
                        card_y + card_h / 2.0 - 14.0,
                        ph,
                        22.0,
                        dim,
                    );
                }
                visible_cards.push(actual);

                if current_path.as_ref().map(|c| c == &self.wallpapers[actual].path).unwrap_or(false) {
                    let badge = "EM USO";
                    let bw = painter.text_width(badge, 9.0) + 22.0;
                    fill_round_rect(pm, x + 18.0, card_y + 18.0, bw, 26.0, 13.0, accent);
                    painter.text_top(pm, x + 29.0, card_y + 25.0, badge, 9.0, Color::from_rgba8(20, 12, 16, 255));
                }
                if self.wallpapers[actual].favorite && d == 0 {
                    let star = "★";
                    let sw = painter.text_width(star, 14.0);
                    fill_round_rect(pm, x + card_w - 42.0, card_y + 16.0, 28.0, 28.0, 14.0, Color::from_rgba8(15, 12, 18, 190));
                    painter.text_top(pm, x + card_w - 42.0 + (28.0 - sw) / 2.0, card_y + 21.0, star, 14.0, accent);
                }
                let _ = (fg, hover_bg);
            }
            // Keep only the cards on screen in the composed-card cache.
            self.card_cache.retain(|k, _| visible_cards.contains(k));
    
            // Selected wallpaper name below the carousel.
            let actual = self.filtered[self.selected_pos().min(self.filtered.len() - 1)];
            let name = self.wallpapers[actual].name.clone();
            let mut shown = name.clone();
            let max_name_w = wf * 0.72;
            while painter.text_width(&shown, 18.0) > max_name_w && shown.chars().count() > 4 {
                let chars: Vec<char> = shown.chars().collect();
                let mid = chars.len() / 2;
                shown = format!(
                    "{}…{}",
                    chars[..mid.saturating_sub(1)].iter().collect::<String>(),
                    chars[mid + 1..].iter().collect::<String>()
                );
            }
            let nw = painter.text_width(&shown, 18.0);
            let name_y = (card_y + card_h + 18.0).min(hf - 104.0);
            painter.text_top(pm, center_x - nw / 2.0, name_y, &shown, 18.0, fg);
            if self.wallpapers[actual].is_live {
                let tag = "LIVE";
                let tag_w = painter.text_width(tag, 8.0) + 14.0;
                fill_round_rect(pm, center_x + nw / 2.0 + 10.0, name_y + 7.0, tag_w, 17.0, 8.5, accent_soft);
                painter.text_top(pm, center_x + nw / 2.0 + 17.0, name_y + 11.0, tag, 8.0, accent);
            }
        }

        // Mouse navigation arrows on the sides of the carousel.
        if !filtered_snapshot.is_empty() {
            let arrow_size = 48.0;
            let arrow_y = (card_y + (card_h - arrow_size) / 2.0).max(bar_y + bar_h + 12.0);
            let left_x = (wf * 0.024).max(18.0);
            let right_x = wf - left_x - arrow_size;
            for (hit, ax, icon) in [
                (Hit::Prev, left_x, "‹"),
                (Hit::Next, right_x, "›"),
            ] {
                let hot = self.hover == Some(hit);
                fill_round_rect(
                    pm,
                    ax,
                    arrow_y,
                    arrow_size,
                    arrow_size,
                    arrow_size / 2.0,
                    if hot { accent } else { strong },
                );
                if !hot {
                    stroke_round_rect(
                        pm,
                        ax + 0.5,
                        arrow_y + 0.5,
                        arrow_size - 1.0,
                        arrow_size - 1.0,
                        arrow_size / 2.0,
                        1.0,
                        border,
                    );
                }
                let iw = painter.text_width(icon, 26.0);
                painter.text_top(
                    pm,
                    ax + (arrow_size - iw) / 2.0,
                    arrow_y + 9.0,
                    icon,
                    26.0,
                    if hot { Color::from_rgba8(20, 12, 16, 255) } else { fg },
                );
                hits.push((hit, ax - 6.0, arrow_y - 6.0, arrow_size + 12.0, arrow_size + 12.0));
            }
        }

        // --- Footer ---------------------------------------------------------
        let foot_h = 58.0;
        let foot_x = bar_x;
        let foot_y = hf - foot_h - 26.0;
        let foot_w = bar_w;
        fill_round_rect(pm, foot_x, foot_y, foot_w, foot_h, 29.0, strong);
        stroke_round_rect(pm, foot_x + 0.5, foot_y + 0.5, foot_w - 1.0, foot_h - 1.0, 29.0, 1.0, border);

        // Left: counter.
        let pos_txt = if self.filtered.is_empty() {
            "0 de 0".to_string()
        } else {
            format!("{} de {}", self.selected_pos() + 1, self.filtered.len())
        };
        painter.text_top(pm, foot_x + 28.0, foot_y + 22.0, &pos_txt, 12.0, fg);
        let pos_w = painter.text_width(&pos_txt, 12.0);
        let total_txt = format!("  ·  {} no total", self.wallpapers.len());
        painter.text_top(pm, foot_x + 28.0 + pos_w, foot_y + 23.0, &total_txt, 10.0, dim);

        // Star button next to the counter.
        if !self.filtered.is_empty() {
            let fav = self.wallpapers[self.selected].favorite;
            let star_x = foot_x + 28.0 + pos_w + painter.text_width(&total_txt, 10.0) + 18.0;
            let label = if fav { "★ Favorito" } else { "☆ Favoritar" };
            let lw = painter.text_width(label, 11.0);
            let sw = lw + 24.0;
            fill_round_rect(pm, star_x, foot_y + 13.0, sw, 32.0, 16.0, if fav { accent_soft } else { soft });
            painter.text_top(pm, star_x + 12.0, foot_y + 22.0, label, 11.0, if fav { accent } else { fg });
            hits.push((Hit::Star, star_x, foot_y + 10.0, sw, 38.0));
        }

        // Status / error in the middle.
        let status = if !self.error.is_empty() {
            self.error.clone()
        } else if let Some(name) = &self.applying {
            format!("Aplicando {name}…")
        } else {
            self.status.clone()
        };
        if !status.is_empty() {
            let mut shown = status.clone();
            let max_w = foot_w * 0.34;
            while painter.text_width(&shown, 10.0) > max_w && shown.chars().count() > 5 {
                shown.pop();
                shown.pop();
                shown.push('…');
            }
            let sw = painter.text_width(&shown, 10.0);
            painter.text_top(
                pm,
                center_x - sw / 2.0,
                foot_y + 24.0,
                &shown,
                10.0,
                if !self.error.is_empty() { red } else { dim },
            );
        }

        // Right: apply button.
        let in_use = self.current.as_ref().map(|c| {
            self.wallpapers
                .get(self.selected)
                .map(|w| &w.path == c)
                .unwrap_or(false)
        }).unwrap_or(false);
        let (btn_label, btn_enabled) = if self.applying.is_some() {
            ("Aplicando…", false)
        } else if in_use {
            ("✓ Em uso", false)
        } else {
            ("Definir como wallpaper", true)
        };
        let bw = painter.text_width(btn_label, 12.0) + 42.0;
        let bx = foot_x + foot_w - bw - 14.0;
        let by = foot_y + 10.0;
        let bh = foot_h - 20.0;
        let btn_color = if btn_enabled {
            accent
        } else if in_use {
            accent_soft
        } else {
            soft
        };
        fill_round_rect(pm, bx, by, bw, bh, bh / 2.0, btn_color);
        painter.text_top(
            pm,
            bx + 21.0,
            by + (bh - 12.0) / 2.0,
            btn_label,
            12.0,
            if btn_enabled { Color::from_rgba8(20, 12, 16, 255) } else if in_use { accent } else { dim },
        );
        // Register the button even when disabled so a click on it does not
        // fall through to the "click outside closes" backdrop handler.
        hits.push((Hit::Apply, bx, by, bw, bh));

        self.hits = hits;
    }

    fn pointer_motion(&mut self, x: f64, y: f64) {
        self.hover = self.hit_test(x as f32, y as f32);
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        if !pressed {
            return;
        }
        // Right click anywhere, or any click on the empty backdrop, closes.
        if button == 0x111 {
            self.exit = true;
            return;
        }
        if button != 0x110 {
            return;
        }
        let (x, y) = (x as f32, y as f32);
        if let Some(hit) = self.hit_test(x, y) {
            match hit {
                Hit::Close => self.exit = true,
                Hit::Search => {
                    self.search_focus = true;
                }
                Hit::Filter(f) => {
                    self.filter = f;
                    self.recompute();
                    self.search_focus = false;
                }
                Hit::Prev => {
                    self.move_selection(-1);
                    self.search_focus = false;
                }
                Hit::Next => {
                    self.move_selection(1);
                    self.search_focus = false;
                }
                Hit::Apply => self.apply_selected(),
                Hit::Star => self.toggle_favorite(),
            }
            return;
        }
        // Clicking on a carousel card selects it (the side cards included).
        let w = self.last_width();
        let h = self.last_height();
        let (card_w, card_h, step, center_x, card_y) = self.card_metrics(w, h);
        if y >= card_y - 8.0 && y <= card_y + card_h + 8.0 && !self.filtered.is_empty() {
            let offset = (x - center_x) / step;
            let pos = offset.round() as isize;
            if pos >= 0 && (pos as usize) < self.filtered.len() {
                let idx = pos as usize;
                let card_center = center_x + idx as f32 * step;
                if (x - card_center).abs() <= (card_w / 2.0).max(12.0) {
                    self.select_pos(idx);
                    self.search_focus = false;
                    return;
                }
            }
        }
        // Anywhere else on the backdrop closes the picker.
        self.search_focus = false;
        self.exit = true;
    }

    fn pointer_axis_dirty(&mut self, dx: f64, dy: f64) -> bool {
        let before = self.selected;
        self.pointer_axis(dx, dy);
        self.selected != before
    }

    fn pointer_axis(&mut self, dx: f64, dy: f64) {
        let delta = if dx.abs() > dy.abs() { dx } else { dy };
        if delta == 0.0 {
            return;
        }
        self.axis_accum += delta;
        // One notch per ~15 units (discrete scroll is 120 or 15*8).
        let steps = (self.axis_accum / 15.0).trunc();
        if steps != 0.0 {
            self.axis_accum -= steps * 15.0;
            self.move_selection(steps.signum() as isize);
        }
    }

    fn key(&mut self, sym: Keysym, utf8: Option<&str>, pressed: bool) {
        if !pressed {
            return;
        }
        if self.search_focus {
            match sym {
                Keysym::Escape => {
                    if self.search_focus {
                        if !self.query.is_empty() {
                            self.query.clear();
                            self.recompute();
                        } else {
                            self.search_focus = false;
                        }
                    } else {
                        self.exit = true;
                    }
                }
                Keysym::Return | Keysym::KP_Enter => {
                    self.search_focus = false;
                    self.apply_selected();
                }
                Keysym::BackSpace => {
                    self.query.pop();
                    self.recompute();
                }
                Keysym::Left => self.move_selection(-1),
                Keysym::Right => self.move_selection(1),
                _ => {
                    if let Some(text) = utf8 {
                        let mut changed = false;
                        for ch in text.chars() {
                            if !ch.is_control() {
                                self.query.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            self.recompute();
                        }
                    }
                }
            }
            return;
        }

        if let Some(text) = utf8 {
            match text {
                "/" => {
                    self.search_focus = true;
                    return;
                }
                "f" => {
                    self.toggle_favorite();
                    return;
                }
                "1" => {
                    self.filter = Filter::All;
                    self.recompute();
                    return;
                }
                "2" => {
                    self.filter = Filter::Pictures;
                    self.recompute();
                    return;
                }
                "3" => {
                    self.filter = Filter::Live;
                    self.recompute();
                    return;
                }
                "4" => {
                    self.filter = Filter::Favorites;
                    self.recompute();
                    return;
                }
                _ => {}
            }
        }
        match sym {
            Keysym::Escape => self.exit = true,
            Keysym::Return | Keysym::KP_Enter => self.apply_selected(),
            Keysym::Left => self.move_selection(-1),
            Keysym::Right => self.move_selection(1),
            Keysym::Up => self.move_selection(-1),
            Keysym::Down => self.move_selection(1),
            Keysym::Home => {
                if let Some(&first) = self.filtered.first() {
                    self.selected = first;
                }
            }
            Keysym::End => {
                if let Some(&last) = self.filtered.last() {
                    self.selected = last;
                }
            }
            _ => {}
        }
    }

    fn poll(&mut self) -> bool {
        let mut dirty = false;

        while let Ok(res) = self.thumb_rx.try_recv() {
            if let Some(w) = self.wallpapers.get_mut(res.index) {
                w.thumb = res.thumb;
                w.backdrop = res.backdrop;
                w.error = res.error;
            }
            self.pending_thumbs = self.pending_thumbs.saturating_sub(1);
            dirty = true;
        }

        if let Some(rx) = &self.apply_rx {
            let results: Vec<ApplyResult> = rx.try_iter().collect();
            if !results.is_empty() {
                for res in results {
                    self.applying = None;
                    self.apply_rx = None;
                    if res.ok {
                        self.current = Some(res.path.clone());
                        self.status = format!("Aplicado: {}", res.name);
                        self.error.clear();
                        self.colors = Palette::load(Path::new(&colors_file()));
                        self.bg_cache = None;
                        // Close after applying so the user immediately sees
                        // the new wallpaper instead of an opaque picker.
                        self.exit = true;
                    } else {
                        self.error = res.message;
                        self.status.clear();
                    }
                    dirty = true;
                }
            } else if self.apply_started.elapsed() > Duration::from_secs(30) {
                self.applying = None;
                self.apply_rx = None;
                self.error = "tempo esgotado ao aplicar wallpaper".into();
                dirty = true;
            }
        }

        // The backdrop settles after a short pause: repaint once then.
        if let Some((key, at)) = self.bg_pending {
            if key == self.selected && at.elapsed() >= Duration::from_millis(120) {
                if std::env::var_os("PDEBUG").is_some() { eprintln!("poll: bg settle"); }
                return true;
            }
        }

        // Thumbnails arriving in a burst must not repaint the whole picker for
        // every result: coalesce them into one redraw per LOAD_REDRAW_MS.
        self.pending_dirty |= dirty;
        if self.pending_dirty && self.last_draw.elapsed() >= Duration::from_millis(LOAD_REDRAW_MS) {
            self.pending_dirty = false;
            if std::env::var_os("PDEBUG").is_some() { eprintln!("poll: load redraw"); }
            return true;
        }
        false
    }

    fn busy(&self) -> bool {
        self.pending_thumbs > 0
            || self.pending_dirty
            || self.bg_pending.is_some()
            || self.applying.is_some()
    }

    fn opaque(&self) -> bool {
        true
    }

    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        let hover = self.hit_test(x as f32, y as f32);
        if hover == self.hover {
            return false;
        }
        self.hover = hover;
        true
    }

    fn wants_exit(&self) -> bool {
        self.exit
    }
}

impl Picker {
    fn last_width(&self) -> f32 {
        self.dims.0 as f32
    }
    fn last_height(&self) -> f32 {
        self.dims.1 as f32
    }
}

fn main() {
    // Single instance: a second SUPER+W press does nothing instead of
    // stacking two exclusive-keyboard layers.
    let lock_path = format!(
        "{}/wallpaper-picker.lock",
        std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())
    );
    let instance_lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&lock_path)
        .ok()
        .filter(|file| {
            use std::os::unix::io::AsRawFd;
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
        });
    if instance_lock.is_none() {
        eprintln!("wallpaper-picker: another instance is running");
        return;
    }
    let _instance_lock = instance_lock;

    if let Some(pos) = std::env::args().position(|a| a == "--dump") {
        let path = std::env::args()
            .nth(pos + 1)
            .unwrap_or_else(|| "/tmp/wallpaper-picker.png".to_string());
        let mut app = Picker::new();
        // Wait for thumbnails to arrive so the dump reflects a real session.
        let deadline = Instant::now() + Duration::from_secs(8);
        while app.pending_thumbs > 0 && Instant::now() < deadline {
            let _ = app.poll();
            app.dims = (1366, 768);
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut pm = Pixmap::new(1366, 768).expect("pixmap");
        let mut painter = Painter::new(&rust_panels::draw::default_font_path());
        app.dims = (1366, 768);
        app.draw(&mut painter, &mut pm);
        pm.save_png(&path).expect("save png");
        println!("{path}");
        return;
    }
    let app = Box::new(Picker::new());
    let opts = LayerOptions {
        namespace: "wallpaper-picker",
        // Zero size with all four edges anchored fills the whole output.
        width: 0,
        height: 0,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        layer: Layer::Overlay,
        margin_top: 0,
        margin_right: 0,
        margin_bottom: 0,
        margin_left: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    if let Err(err) = run(app, opts) {
        eprintln!("wallpaper-picker: {err}");
        std::process::exit(1);
    }
}
