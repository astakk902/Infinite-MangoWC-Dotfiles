use crate::apps::AppEntry;
use fontdue::{Font, FontSettings};
use std::path::PathBuf;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

pub const WIDTH: u32 = 420;
pub const HEIGHT: u32 = 380;
pub const PADDING: i32 = 14;
pub const SEARCH_TOP: i32 = 14;
pub const SEARCH_FONT: f32 = 14.0;
pub const SEPARATOR_Y: i32 = 48;
pub const LIST_TOP: i32 = 56;
pub const ROW_HEIGHT: i32 = 34;
pub const ROW_FONT: f32 = 12.0;
pub const VISIBLE_ROWS: usize =
    ((HEIGHT as i32 - LIST_TOP - PADDING) / ROW_HEIGHT) as usize;

// Palette mirroring the waybar theme (matugen wallpaper colors).
const BG: (u8, u8, u8, u8) = (0x15, 0x12, 0x18, 0xf2);
const FG: (u8, u8, u8) = (0xe7, 0xe0, 0xe8);
const DIM: (u8, u8, u8) = (0x95, 0x8e, 0x99);
const ACCENT: (u8, u8, u8) = (0xd4, 0xbb, 0xfc);
const HOVER: (u8, u8, u8, u8) = (0x2c, 0x29, 0x2f, 0xff);
const BORDER: (u8, u8, u8, u8) = (0x95, 0x8e, 0x99, 0x50);

fn font_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        out.push(home.join(".local/share/fonts/JetBrainsMonoNerd/JetBrainsMonoNerdFont-Regular.ttf"));
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            out.push(PathBuf::from(data).join("fonts/JetBrainsMonoNerd/JetBrainsMonoNerdFont-Regular.ttf"));
        }
        out.push(home.join(".nix-profile/share/fonts/truetype/JetBrainsMonoNerdFont-Regular.ttf"));
    }
    out.push(PathBuf::from("/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf"));
    out.push(PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"));
    out
}

fn load_font() -> Font {
    for path in font_candidates() {
        if let Ok(data) = std::fs::read(&path) {
            if let Ok(font) = Font::from_bytes(data, FontSettings::default()) {
                return font;
            }
        }
    }
    panic!("mlauncher: no usable font found (tried JetBrainsMono Nerd Font and DejaVu Sans Mono)");
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    let r = radius.min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

pub struct Renderer {
    font: Font,
}

impl Renderer {
    pub fn new() -> Self {
        Self { font: load_font() }
    }

    fn baseline(&self, px: f32, top: f32, height: f32) -> f32 {
        let (ascent, descent) = self
            .font
            .horizontal_line_metrics(px)
            .map(|m| (m.ascent, m.descent))
            .unwrap_or((px, -px * 0.2));
        top + (height - (ascent - descent)) / 2.0 + ascent
    }

    pub fn text_width(&self, text: &str, px: f32) -> f32 {
        text.chars().map(|c| self.font.metrics(c, px).advance_width).sum()
    }

    fn draw_text(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        baseline: f32,
        px: f32,
        color: (u8, u8, u8),
        max_x: f32,
    ) {
        let mut pen = x;
        for ch in text.chars() {
            let (metrics, bitmap) = self.font.rasterize(ch, px);
            if pen + metrics.advance_width > max_x {
                // Ellipsis when the text does not fit the available width.
                let (em, eb) = self.font.rasterize('…', px);
                if pen + em.advance_width <= max_x && em.width > 0 && em.height > 0 {
                    let gx = pen.round() as i32 + em.xmin;
                    let gy = baseline.round() as i32 - em.ymin - em.height as i32;
                    blend_bitmap(pixmap, &eb, em.width, em.height, gx, gy, color);
                }
                return;
            }
            if metrics.width > 0 && metrics.height > 0 {
                let gx = pen.round() as i32 + metrics.xmin;
                let gy = baseline.round() as i32 - metrics.ymin - metrics.height as i32;
                blend_bitmap(pixmap, &bitmap, metrics.width, metrics.height, gx, gy, color);
            }
            pen += metrics.advance_width;
        }
    }

    pub fn draw(
        &self,
        pixmap: &mut Pixmap,
        query: &str,
        apps: &[&AppEntry],
        selected: usize,
        scroll: usize,
    ) {
        pixmap.fill(Color::TRANSPARENT);

        let panel = rounded_rect(0.5, 0.5, WIDTH as f32 - 1.0, HEIGHT as f32 - 1.0, 14.0);
        if let Some(path) = &panel {
            let mut paint = Paint::default();
            paint.set_color_rgba8(BG.0, BG.1, BG.2, BG.3);
            pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            paint.set_color_rgba8(BORDER.0, BORDER.1, BORDER.2, BORDER.3);
            pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
        }

        let search_baseline = self.baseline(SEARCH_FONT, SEARCH_TOP as f32, 20.0);
        let text_x = PADDING as f32 + 2.0;
        let text_max_x = WIDTH as f32 - PADDING as f32 - 8.0;
        if query.is_empty() {
            self.draw_text(pixmap, "Buscar aplicativo…", text_x, search_baseline, SEARCH_FONT, DIM, text_max_x);
        } else {
            self.draw_text(pixmap, query, text_x, search_baseline, SEARCH_FONT, FG, text_max_x);
        }
        let caret_x = (text_x + self.text_width(query, SEARCH_FONT) + 1.0).min(text_max_x);
        let mut caret = Paint::default();
        caret.set_color_rgba8(ACCENT.0, ACCENT.1, ACCENT.2, 0xff);
        paint_rect(pixmap, &caret, caret_x, search_baseline - 11.0, 1.5, 14.0);

        let mut sep = Paint::default();
        sep.set_color_rgba8(BORDER.0, BORDER.1, BORDER.2, BORDER.3);
        paint_rect(
            pixmap,
            &sep,
            PADDING as f32,
            SEPARATOR_Y as f32,
            (WIDTH as i32 - 2 * PADDING) as f32,
            1.0,
        );

        if apps.is_empty() {
            let baseline = self.baseline(ROW_FONT, LIST_TOP as f32, ROW_HEIGHT as f32);
            self.draw_text(pixmap, "Nenhum aplicativo encontrado", text_x, baseline, ROW_FONT, DIM, text_max_x);
            return;
        }

        for (i, app) in apps.iter().enumerate().skip(scroll).take(VISIBLE_ROWS) {
            let row_y = LIST_TOP + (i - scroll) as i32 * ROW_HEIGHT;
            if i == selected {
                if let Some(path) = rounded_rect(
                    PADDING as f32,
                    row_y as f32 + 1.0,
                    (WIDTH as i32 - 2 * PADDING) as f32,
                    ROW_HEIGHT as f32 - 2.0,
                    8.0,
                ) {
                    let mut paint = Paint::default();
                    paint.set_color_rgba8(HOVER.0, HOVER.1, HOVER.2, HOVER.3);
                    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
            let baseline = self.baseline(ROW_FONT, row_y as f32, ROW_HEIGHT as f32);
            let color = if i == selected { ACCENT } else { FG };
            self.draw_text(pixmap, &app.name, text_x, baseline, ROW_FONT, color, text_max_x);
        }
    }
}

fn paint_rect(pixmap: &mut Pixmap, paint: &Paint, x: f32, y: f32, w: f32, h: f32) {
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        if let Some(path) = pb.finish() {
            pixmap.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn blend_bitmap(
    pixmap: &mut Pixmap,
    bitmap: &[u8],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    color: (u8, u8, u8),
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let (cr, cg, cb) = (
        color.0 as f32 / 255.0,
        color.1 as f32 / 255.0,
        color.2 as f32 / 255.0,
    );
    for row in 0..bh as i32 {
        let py = y + row;
        if py < 0 || py >= ph {
            continue;
        }
        for col in 0..bw as i32 {
            let pxx = x + col;
            if pxx < 0 || pxx >= pw {
                continue;
            }
            let cov = bitmap[row as usize * bw + col as usize];
            if cov == 0 {
                continue;
            }
            let sa = cov as f32 / 255.0;
            let idx = (py as usize * pw as usize + pxx as usize) * 4;
            let da = data[idx + 3] as f32 / 255.0;
            let dr = data[idx] as f32 / 255.0;
            let dg = data[idx + 1] as f32 / 255.0;
            let db = data[idx + 2] as f32 / 255.0;
            let oa = sa + da * (1.0 - sa);
            let or = cr * sa + dr * (1.0 - sa);
            let og = cg * sa + dg * (1.0 - sa);
            let ob = cb * sa + db * (1.0 - sa);
            data[idx] = (or * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 1] = (og * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 2] = (ob * 255.0).round().clamp(0.0, 255.0) as u8;
            data[idx + 3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}
