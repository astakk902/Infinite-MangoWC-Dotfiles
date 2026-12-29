use std::collections::HashMap;

use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, Transform,
};
use ttf_parser::{Face, OutlineBuilder};

pub fn default_font_path() -> String {
    if let Ok(p) = std::env::var("INFINITE_SHELL_FONT") {
        if std::path::Path::new(&p).is_file() {
            return p;
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let candidates = [
        format!("{home}/.local/share/fonts/JetBrainsMonoNerd/JetBrainsMonoNerdFont-Regular.ttf"),
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf".to_string(),
        "/usr/share/fonts/jetbrains-mono-nerd/JetBrainsMonoNerdFont-Regular.ttf".to_string(),
        "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf".to_string(),
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf".to_string(),
        "/usr/share/fonts/truetype/freefont/FreeMono.ttf".to_string(),
    ];
    for c in &candidates {
        if std::path::Path::new(c).is_file() {
            return c.clone();
        }
    }
    // Last resort: ask fontconfig for the default monospace font.
    if let Ok(out) = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "monospace"])
        .output()
    {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if std::path::Path::new(&p).is_file() {
                return p;
            }
        }
    }
    candidates[0].clone()
}

static FONT_DATA: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

fn load_font_data(font_path: &str) -> &'static [u8] {
    *FONT_DATA.get_or_init(|| {
        let mut paths: Vec<String> = vec![font_path.to_string(), default_font_path()];
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        paths.push(format!("{home}/.local/share/fonts/JetBrainsMonoNerd/JetBrainsMonoNerdFont-Regular.ttf"));
        paths.push("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".into());
        for p in paths {
            if let Ok(bytes) = std::fs::read(&p) {
                if !bytes.is_empty() {
                    return Box::leak(bytes.into_boxed_slice()) as &'static [u8];
                }
            }
        }
        panic!("could not load any font (install a monospace/Nerd font)");
    })
}

struct Glyph {
    coverage: Vec<u8>,
    width: u32,
    height: u32,
    xmin: i32,
    ymin: i32,
    advance: f32,
}

/// Small immediate-mode painter on top of tiny-skia, with glyphs rasterized on
/// demand from ttf-parser (only the glyphs actually used are kept in memory).
pub struct Painter {
    face: Face<'static>,
    units_per_em: f32,
    glyphs: HashMap<(char, u32), Glyph>,
}

impl Painter {
    pub fn new(font_path: &str) -> Self {
        let data = load_font_data(font_path);
        let face = Face::parse(data, 0)
            .unwrap_or_else(|_| panic!("could not load font {font_path}"));
        let units_per_em = face.units_per_em() as f32;
        Self {
            face,
            units_per_em: if units_per_em > 0.0 { units_per_em } else { 1000.0 },
            glyphs: HashMap::new(),
        }
    }

    fn glyph(&mut self, ch: char, size: f32) -> &Glyph {
        let key = (ch, (size * 4.0) as u32);
        if !self.glyphs.contains_key(&key) {
            let glyph = self.rasterize(ch, size);
            self.glyphs.insert(key, glyph);
        }
        self.glyphs.get(&key).expect("just inserted")
    }

    fn rasterize(&self, ch: char, size: f32) -> Glyph {
        let scale = size / self.units_per_em;
        let Some(gid) = self.face.glyph_index(ch) else {
            return Glyph {
                coverage: Vec::new(),
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance: 0.0,
            };
        };
        let advance = self
            .face
            .glyph_hor_advance(gid)
            .map(|a| a as f32 * scale)
            .unwrap_or(0.0);
        let mut outline = SkiaOutline {
            pb: PathBuilder::new(),
            scale,
        };
        if self.face.outline_glyph(gid, &mut outline).is_none() {
            return Glyph {
                coverage: Vec::new(),
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance,
            };
        }
        let Some(path) = outline.pb.finish() else {
            return Glyph {
                coverage: Vec::new(),
                width: 0,
                height: 0,
                xmin: 0,
                ymin: 0,
                advance,
            };
        };
        let bounds = path.bounds();
        let xmin = bounds.x().floor() as i32 - 1;
        let ymin = bounds.y().floor() as i32 - 1;
        let width = (bounds.width().ceil() as u32 + 3).max(1);
        let height = (bounds.height().ceil() as u32 + 3).max(1);
        let mut pm = Pixmap::new(width, height).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
        let mut paint = Paint::default();
        paint.set_color(Color::WHITE);
        paint.anti_alias = true;
        pm.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_translate(-xmin as f32, -ymin as f32),
            None,
        );
        let mut coverage = Vec::with_capacity((width * height) as usize);
        for px in pm.pixels() {
            coverage.push(px.alpha());
        }
        Glyph {
            coverage,
            width,
            height,
            xmin,
            ymin,
            advance,
        }
    }

    pub fn text_width(&mut self, text: &str, size: f32) -> f32 {
        text.chars().map(|ch| self.glyph(ch, size).advance).sum()
    }

    pub fn ascent(&self, size: f32) -> f32 {
        self.face.ascender() as f32 * size / self.units_per_em
    }

    /// Draws text with `baseline` as the baseline y coordinate. Returns the
    /// advance width. Glyph pixels are blended straight into the destination
    /// buffer, avoiding a temporary pixmap allocation per glyph.
    pub fn text(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        baseline: f32,
        text: &str,
        size: f32,
        color: Color,
    ) -> f32 {
        let mut pen = x;
        let pm_w = pm.width() as i32;
        let pm_h = pm.height() as i32;
        let cr = color.red();
        let cg = color.green();
        let cb = color.blue();
        let ca = color.alpha();
        for ch in text.chars() {
            let glyph = self.glyph(ch, size);
            let gw = glyph.width as i32;
            let gh = glyph.height as i32;
            if gw > 0 && gh > 0 && ca > 0.0 {
                let gx = pen.round() as i32 + glyph.xmin;
                let gy = baseline.round() as i32 + glyph.ymin;
                let x0 = gx.max(0);
                let y0 = gy.max(0);
                let x1 = (gx + gw).min(pm_w);
                let y1 = (gy + gh).min(pm_h);
                if x1 > x0 && y1 > y0 {
                    let data = pm.data_mut();
                    for py in y0..y1 {
                        let row = ((py - gy) as usize) * (gw as usize);
                        let dst_row = (py as usize) * (pm_w as usize);
                        for px in x0..x1 {
                            let cov = glyph.coverage[row + (px - gx) as usize] as f32 / 255.0;
                            if cov <= 0.0 {
                                continue;
                            }
                            let sa = ca * cov;
                            let inv = 1.0 - sa;
                            let i = (dst_row + px as usize) * 4;
                            let dst_a = data[i + 3] as f32 / 255.0;
                            let out_a = sa + dst_a * inv;
                            if out_a <= 0.0 {
                                continue;
                            }
                            // tiny-skia stores premultiplied RGBA.
                            let sr = cr * ca * cov;
                            let sg = cg * ca * cov;
                            let sb = cb * ca * cov;
                            let dr = data[i] as f32 / 255.0;
                            let dg = data[i + 1] as f32 / 255.0;
                            let db = data[i + 2] as f32 / 255.0;
                            data[i] = ((sr + dr * inv) * 255.0).round().min(255.0) as u8;
                            data[i + 1] = ((sg + dg * inv) * 255.0).round().min(255.0) as u8;
                            data[i + 2] = ((sb + db * inv) * 255.0).round().min(255.0) as u8;
                            data[i + 3] = (out_a * 255.0).round().min(255.0) as u8;
                        }
                    }
                }
            }
            pen += glyph.advance;
        }
        pen - x
    }

    /// Draws text with `top` as the top of the line box.
    pub fn text_top(
        &mut self,
        pm: &mut Pixmap,
        x: f32,
        top: f32,
        text: &str,
        size: f32,
        color: Color,
    ) -> f32 {
        let baseline = top + self.ascent(size);
        self.text(pm, x, baseline, text, size, color)
    }
}

struct SkiaOutline {
    pb: PathBuilder,
    scale: f32,
}

impl OutlineBuilder for SkiaOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(x * self.scale, -y * self.scale);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(x * self.scale, -y * self.scale);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(
            x1 * self.scale,
            -y1 * self.scale,
            x * self.scale,
            -y * self.scale,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(
            x1 * self.scale,
            -y1 * self.scale,
            x2 * self.scale,
            -y2 * self.scale,
            x * self.scale,
            -y * self.scale,
        );
    }

    fn close(&mut self) {
        self.pb.close();
    }
}

pub fn round_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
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

pub fn fill_round_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: Color,
) {
    let Some(path) = round_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_round_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    color: Color,
) {
    let Some(outer) = round_rect_path(x, y, w, h, r) else {
        return;
    };
    let inner_r = (r - width).max(0.0);
    let Some(inner) = round_rect_path(
        x + width,
        y + width,
        w - 2.0 * width,
        h - 2.0 * width,
        inner_r,
    ) else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_path(&outer);
    pb.push_path(&inner);
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::EvenOdd, Transform::identity(), None);
}

/// Applies rounded corners to an image once, so it can be drawn 1:1 later.
pub fn round_pixmap(image: &Pixmap, radius: f32) -> Option<Pixmap> {
    let w = image.width();
    let h = image.height();
    let mut mask_pm = Pixmap::new(w, h)?;
    fill_round_rect(
        &mut mask_pm,
        0.0,
        0.0,
        w as f32,
        h as f32,
        radius,
        Color::WHITE,
    );
    let mask = tiny_skia::Mask::from_pixmap(mask_pm.as_ref(), tiny_skia::MaskType::Alpha);
    let mut out = Pixmap::new(w, h)?;
    out.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        Some(&mask),
    );
    Some(out)
}

/// Draws an image scaled into the destination box, clipped by a rounded rect.
pub fn draw_image_rounded(
    pm: &mut Pixmap,
    image: &Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let Some(mut mask_pm) = Pixmap::new(w.max(1.0) as u32, h.max(1.0) as u32) else {
        return;
    };
    fill_round_rect(&mut mask_pm, 0.0, 0.0, w, h, radius, Color::WHITE);
    let mask = tiny_skia::Mask::from_pixmap(mask_pm.as_ref(), tiny_skia::MaskType::Alpha);
    // The mask lives in destination coordinates, so composite in a temporary
    // pixmap first and then place it at (x, y).
    let Some(mut tmp) = Pixmap::new(w.max(1.0) as u32, h.max(1.0) as u32) else {
        return;
    };
    let sx = w / image.width() as f32;
    let sy = h / image.height() as f32;
    tmp.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::from_scale(sx, sy),
        Some(&mask),
    );
    pm.draw_pixmap(
        x as i32,
        y as i32,
        tmp.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

/// Draws an already rounded pixmap scaled into the destination box with
/// bilinear filtering. Rounding is baked into the pixmap so no per-frame mask
/// allocation is needed.
pub fn draw_pixmap_scaled(
    pm: &mut Pixmap,
    image: &Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    opacity: f32,
) {
    if w <= 0.0 || h <= 0.0 || image.width() == 0 || image.height() == 0 {
        return;
    }
    let sx = w / image.width() as f32;
    let sy = h / image.height() as f32;
    let paint = tiny_skia::PixmapPaint {
        opacity: opacity.clamp(0.0, 1.0),
        quality: tiny_skia::FilterQuality::Bilinear,
        ..Default::default()
    };
    // The transform is applied to the destination rectangle as well, so the
    // translation must be composed after the scale (x/y passed to draw_pixmap
    // would be scaled too and push the image off-screen).
    let transform = Transform::from_scale(sx, sy).post_translate(x.round(), y.round());
    pm.draw_pixmap(0, 0, image.as_ref(), &paint, transform, None);
}

/// Fast fixed-point bilinear upscale of an opaque pixmap into `dst`.
///
/// tiny-skia's generic paint pipeline costs tens of cycles per destination
/// pixel. This separable version interpolates each source row once and then
/// blends whole packed RGBA words with 16-bit lanes, which is several times
/// faster for the full-screen backdrop case.
pub fn upscale_bilinear_opaque(src: &Pixmap, dst: &mut Pixmap) {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let dw = dst.width() as usize;
    let dh = dst.height() as usize;
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }

    // Horizontal source pair and weight (8.8 fixed point) per column.
    let wx: Vec<(usize, usize, u32)> = (0..dw)
        .map(|dx| {
            let fixed = (dx as u64 * sw as u64 * 256) / dw as u64;
            let x0 = ((fixed >> 8) as usize).min(sw - 1);
            (x0, (x0 + 1).min(sw - 1), (fixed & 0xff) as u32)
        })
        .collect();

    // One horizontally interpolated row per source row, packed as RGBA.
    let sd = src.data();
    let mut hrows: Vec<u32> = vec![0; sh * dw];
    for y in 0..sh {
        let row = &sd[y * sw * 4..(y + 1) * sw * 4];
        for (dx, &(x0, x1, fx)) in wx.iter().enumerate() {
            let a = u32::from_ne_bytes([row[x0 * 4], row[x0 * 4 + 1], row[x0 * 4 + 2], 255]);
            let b = u32::from_ne_bytes([row[x1 * 4], row[x1 * 4 + 1], row[x1 * 4 + 2], 255]);
            hrows[y * dw + dx] = lerp_rgba(a, b, fx);
        }
    }

    let dd = dst.data_mut();
    for dy in 0..dh {
        let fixed = (dy as u64 * sh as u64 * 256) / dh as u64;
        let y0 = ((fixed >> 8) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let fy = (fixed & 0xff) as u32;
        let r0 = &hrows[y0 * dw..(y0 + 1) * dw];
        let r1 = &hrows[y1 * dw..(y1 + 1) * dw];
        let out = &mut dd[dy * dw * 4..(dy + 1) * dw * 4];
        for dx in 0..dw {
            let v = lerp_rgba(r0[dx], r1[dx], fy);
            out[dx * 4..dx * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
    }
}

/// Interpolates two packed RGBA words channel by channel using 16-bit lanes.
#[inline(always)]
fn lerp_rgba(a: u32, b: u32, f: u32) -> u32 {
    let n = 256 - f;
    let ae = a & 0x00ff00ff;
    let ao = (a >> 8) & 0x00ff00ff;
    let be = b & 0x00ff00ff;
    let bo = (b >> 8) & 0x00ff00ff;
    let re = ((ae * n + be * f) >> 8) & 0x00ff00ff;
    let ro = ((ao * n + bo * f) >> 8) & 0x00ff00ff;
    re | (ro << 8)
}
