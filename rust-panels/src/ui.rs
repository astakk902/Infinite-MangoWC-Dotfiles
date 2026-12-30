//! Shared drawing helpers for the bar, dock, overlay panel and lock screen.

use crate::draw::{fill_round_rect, round_rect_path, stroke_round_rect, Painter};
use crate::palette::ShellPalette;
use tiny_skia::{Color, FillRule, Paint, Pixmap, Transform};

pub const ICON_LAUNCHER: &str = "\u{f00a}";
pub const ICON_SEARCH: &str = "\u{f002}";
pub const ICON_MUSIC: &str = "\u{f001}";
pub const ICON_PLAY: &str = "\u{f04b}";
pub const ICON_PAUSE: &str = "\u{f04c}";
pub const ICON_NEXT: &str = "\u{f051}";
pub const ICON_PREV: &str = "\u{f048}";
pub const ICON_WIFI: &str = "\u{f1eb}";
pub const ICON_BLUETOOTH: &str = "\u{f293}";
pub const ICON_MIC: &str = "\u{f130}";
pub const ICON_MIC_OFF: &str = "\u{f131}";
pub const ICON_VOLUME: &str = "\u{f028}";
pub const ICON_MUTE: &str = "\u{f026}";
pub const ICON_LOCK: &str = "\u{f023}";
pub const ICON_COG: &str = "\u{f013}";
pub const ICON_SUN: &str = "\u{f185}";
pub const ICON_MOON: &str = "\u{f186}";
pub const ICON_CLOUD: &str = "\u{f0c2}";
pub const ICON_UMBRELLA: &str = "\u{f0e9}";
pub const ICON_BOLT: &str = "\u{f0e7}";
pub const ICON_SNOW: &str = "\u{f2dc}";
pub const ICON_BATTERY: &str = "\u{f240}";
pub const ICON_BATTERY_HALF: &str = "\u{f242}";
pub const ICON_BATTERY_EMPTY: &str = "\u{f244}";
pub const ICON_USER: &str = "\u{f007}";
pub const ICON_PALETTE: &str = "\u{f1fc}";
pub const ICON_TERMINAL: &str = "\u{f120}";
pub const ICON_FOLDER: &str = "\u{f07b}";
pub const ICON_GLOBE: &str = "\u{f0ac}";
pub const ICON_CLOCK: &str = "\u{f017}";
pub const ICON_CHECK: &str = "\u{f00c}";
pub const ICON_CLOSE: &str = "\u{f00d}";
pub const ICON_PLUS: &str = "\u{f067}";
pub const ICON_MINUS: &str = "\u{f068}";
pub const ICON_POWER: &str = "\u{f011}";
pub const ICON_POWER_MODE: &str = "\u{f0e7}";
pub const ICON_LEAF: &str = "\u{f06c}";
pub const ICON_ROCKET: &str = "\u{f135}";
pub const ICON_BRIGHTNESS: &str = "\u{f185}";
pub const ICON_BACK: &str = "\u{f053}";
pub const ICON_FORWARD: &str = "\u{f054}";
pub const ICON_PAINT: &str = "\u{f1fc}";
pub const ICON_WIDGETS: &str = "\u{f009}";
pub const ICON_SLIDERS: &str = "\u{f1de}";
pub const ICON_DESKTOP: &str = "\u{f108}";
pub const ICON_IMAGE: &str = "\u{f03e}";
pub const ICON_SHUFFLE: &str = "\u{f074}";
pub const ICON_INFO: &str = "\u{f05a}";
pub const ICON_COGS: &str = "\u{f085}";
pub const ICON_PEN: &str = "\u{f040}";
pub const ICON_BELL: &str = "\u{f0f3}";

pub fn with_alpha(mut c: Color, mult: f32) -> Color {
    c.set_alpha((c.alpha() * mult).clamp(0.0, 1.0));
    c
}

pub fn with_alpha_value(mut c: Color, a: f32) -> Color {
    c.set_alpha(a.clamp(0.0, 1.0));
    c
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        a.alpha() + (b.alpha() - a.alpha()) * t,
    )
    .unwrap_or(a)
}

pub fn draw_card(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    active: bool,
    hover: bool,
) {
    let base = if active {
        mix(pal.container_high(), pal.secondary_container(), 0.42)
    } else if hover {
        mix(pal.container_high(), pal.primary(), 0.06)
    } else {
        pal.container_high()
    };
    fill_round_rect(pm, x, y, w, h, radius, with_alpha_value(base, 0.88));
    if active {
        stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius, 1.4, with_alpha_value(pal.primary(), 0.85));
    } else if hover {
        stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius, 1.2, with_alpha_value(pal.primary(), 0.45));
    } else {
        stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius, 1.0, pal.border());
    }
}

/// Flat tonal Material 3 / DMS-style card (no heavy shadow).
pub fn draw_tonal_card(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    hover: bool,
) {
    let base = if hover {
        mix(pal.container_high(), pal.primary(), 0.06)
    } else {
        pal.container_high()
    };
    fill_round_rect(pm, x, y, w, h, radius, with_alpha_value(base, 0.88));
    stroke_round_rect(
        pm,
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        radius,
        1.0,
        pal.border(),
    );
}

pub fn draw_panel_bg(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    opacity: f32,
) {
    // Single soft elevation layer: cheap enough to keep the panel redraws light.
    fill_round_rect(pm, x, y + 1.5, w, h, radius, Color::from_rgba8(0, 0, 0, 18));
    let top = with_alpha(pal.bg_strong(), opacity);
    let bottom = with_alpha(pal.bg(), opacity);
    gradient_round_rect(pm, x, y, w, h, radius, top, bottom);
    stroke_round_rect(pm, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius, 1.0, pal.border_strong());
}

pub fn draw_pill(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    active: bool,
    hover: bool,
) {
    let r = h / 2.0;
    let bg = if active {
        with_alpha_value(pal.primary(), 0.95)
    } else if hover {
        mix(pal.soft(), pal.primary(), 0.20)
    } else {
        with_alpha_value(pal.container_highest(), 0.72)
    };
    fill_round_rect(pm, x, y, w, h, r, bg);
    if !active {
        stroke_round_rect(
            pm,
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            r,
            1.0,
            if hover { with_alpha_value(pal.primary(), 0.45) } else { pal.border() },
        );
    }
}

pub fn pill_text_color(pal: &ShellPalette, active: bool) -> Color {
    if active {
        pal.color("onPrimary", 0xff101418)
    } else {
        pal.fg()
    }
}

/// Material 3 switch with an interpolated thumb position (`t` in 0..=1).
pub fn draw_toggle_anim(pm: &mut Pixmap, pal: &ShellPalette, x: f32, y: f32, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let w = 44.0;
    let h = 24.0;
    let off = with_alpha_value(pal.fg(), 0.18);
    let on = with_alpha_value(pal.primary(), 0.95);
    let bg = mix(off, on, t);
    fill_round_rect(pm, x, y, w, h, h / 2.0, bg);
    if t < 0.98 {
        stroke_round_rect(
            pm,
            x + 0.5,
            y + 0.5,
            w - 1.0,
            h - 1.0,
            h / 2.0,
            1.0,
            with_alpha_value(pal.border_strong(), 0.55 * (1.0 - t)),
        );
    }
    let knob = 18.0;
    let kx = x + 3.0 + (w - knob - 6.0) * t;
    let knob_color = mix(
        with_alpha_value(pal.fg(), 0.90),
        pal.color("onPrimary", 0xff101418),
        t,
    );
    fill_round_rect(pm, kx, y + 3.0, knob, knob, knob / 2.0, knob_color);
}

pub fn draw_toggle(pm: &mut Pixmap, pal: &ShellPalette, x: f32, y: f32, on: bool) {
    draw_toggle_anim(pm, pal, x, y, if on { 1.0 } else { 0.0 });
}

pub fn draw_slider(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    frac: f32,
    hover: bool,
) {
    let frac = frac.clamp(0.0, 1.0);
    let track_h = 7.0;
    fill_round_rect(pm, x, y - track_h / 2.0, w, track_h, track_h / 2.0, with_alpha_value(pal.fg(), 0.16));
    let fill_w = (w * frac).max(if frac > 0.0 { 7.0 } else { 0.0 });
    if fill_w > 0.0 {
        fill_round_rect(pm, x, y - track_h / 2.0, fill_w, track_h, track_h / 2.0, with_alpha_value(pal.primary(), 0.95));
    }
    let knob_x = x + w * frac;
    let r = if hover { 9.0 } else { 7.5 };
    fill_round_rect(pm, knob_x - r, y - r, r * 2.0, r * 2.0, r, pal.fg());
    stroke_round_rect(pm, knob_x - r, y - r, r * 2.0, r * 2.0, r, 2.0, with_alpha_value(pal.primary(), 0.9));
}

pub fn draw_progress(
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    frac: f32,
    accent: Color,
) {
    let frac = frac.clamp(0.0, 1.0);
    fill_round_rect(pm, x, y, w, h, h / 2.0, with_alpha_value(pal.fg(), 0.14));
    if frac > 0.0 {
        let fw = (w * frac).max(h);
        fill_round_rect(pm, x, y, fw, h, h / 2.0, accent);
    }
}

pub fn fit_text(painter: &mut Painter, text: &str, size: f32, max_w: f32) -> String {
    if max_w <= 0.0 {
        return String::new();
    }
    if painter.text_width(text, size) <= max_w {
        return text.to_string();
    }
    let ell = "…";
    let ell_w = painter.text_width(ell, size);
    if ell_w > max_w {
        return String::new();
    }
    let mut out = String::new();
    let mut w = 0.0;
    for ch in text.chars() {
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        let cw = painter.text_width(s, size);
        if w + cw + ell_w > max_w {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

pub fn text_wrapped(
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    text: &str,
    size: f32,
    color: Color,
    max_w: f32,
    max_lines: usize,
    line_h: f32,
) -> f32 {
    let mut cy = y;
    let mut count = 0;
    let mut line = String::new();
    let mut line_w = 0.0f32;
    let space_w = painter.text_width(" ", size);
    for word in text.split_whitespace() {
        let ww = painter.text_width(word, size);
        if !line.is_empty() && line_w + space_w + ww > max_w {
            painter.text_top(pm, x, cy, &line, size, color);
            cy += line_h;
            count += 1;
            line.clear();
            line_w = 0.0;
            if count >= max_lines {
                return cy;
            }
        }
        if !line.is_empty() {
            line.push(' ');
            line_w += space_w;
        }
        line.push_str(word);
        line_w += ww;
    }
    if !line.is_empty() && count < max_lines {
        painter.text_top(pm, x, cy, &line, size, color);
        cy += line_h;
    }
    cy
}

pub fn draw_text(
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    top: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    painter.text_top(pm, x, top, text, size, color)
}

pub fn draw_text_right(
    painter: &mut Painter,
    pm: &mut Pixmap,
    right: f32,
    top: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    let w = painter.text_width(text, size);
    painter.text_top(pm, right - w, top, text, size, color);
    w
}

pub fn draw_text_center(
    painter: &mut Painter,
    pm: &mut Pixmap,
    center: f32,
    top: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    let w = painter.text_width(text, size);
    painter.text_top(pm, center - w / 2.0, top, text, size, color);
    w
}

/// Draws an icon centered in a square box.
pub fn draw_icon_box(
    painter: &mut Painter,
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    glyph: &str,
    size: f32,
    color: Color,
) {
    let w = painter.text_width(glyph, size);
    let asc = painter.ascent(size);
    // Approximate vertical centering using the glyph ascent.
    let baseline = cy + asc * 0.32;
    painter.text(pm, cx - w / 2.0, baseline, glyph, size, color);
}

pub fn draw_icon_button(
    painter: &mut Painter,
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    size: f32,
    glyph: &str,
    active: bool,
    hover: bool,
) -> f32 {
    let bg = if active {
        with_alpha_value(pal.primary(), 0.95)
    } else if hover {
        mix(pal.soft(), pal.primary(), 0.20)
    } else {
        with_alpha_value(pal.soft(), 0.85)
    };
    fill_round_rect(pm, x, y, size, size, size / 2.0, bg);
    if active {
        stroke_round_rect(pm, x + 0.5, y + 0.5, size - 1.0, size - 1.0, size / 2.0, 1.0, with_alpha_value(pal.primary(), 0.6));
    } else if hover {
        stroke_round_rect(pm, x + 0.5, y + 0.5, size - 1.0, size - 1.0, size / 2.0, 1.0, with_alpha_value(pal.primary(), 0.45));
    } else {
        stroke_round_rect(pm, x + 0.5, y + 0.5, size - 1.0, size - 1.0, size / 2.0, 1.0, pal.border());
    }
    let fg = pill_text_color(pal, active);
    draw_icon_box(painter, pm, x + size / 2.0, y + size / 2.0, glyph, size * 0.42, fg);
    size
}

/// Fills a rounded rectangle with a simple vertical gradient.
pub fn gradient_round_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    top: Color,
    bottom: Color,
) {
    let Some(path) = round_rect_path(x, y, w, h, r) else {
        return;
    };
    let Some(shader) = tiny_skia::LinearGradient::new(
        tiny_skia::Point::from_xy(x, y),
        tiny_skia::Point::from_xy(x, y + h),
        vec![tiny_skia::GradientStop::new(0.0, top), tiny_skia::GradientStop::new(1.0, bottom)],
        tiny_skia::SpreadMode::Pad,
        Transform::identity(),
    ) else {
        fill_round_rect(pm, x, y, w, h, r, top);
        return;
    };
    let mut paint = Paint::default();
    paint.shader = shader;
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn weather_glyph(code: u16) -> &'static str {
    match code {
        0 | 1 => ICON_SUN,
        2 => ICON_CLOUD,
        3 => ICON_CLOUD,
        45 | 48 => ICON_CLOUD,
        51 | 53 | 55 | 56 | 57 | 61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ICON_UMBRELLA,
        71 | 73 | 75 | 77 | 85 | 86 => ICON_SNOW,
        95 | 96 | 99 => ICON_BOLT,
        _ => ICON_CLOUD,
    }
}

pub fn battery_glyph(capacity: u8, charging: bool) -> &'static str {
    if charging {
        ICON_BOLT
    } else if capacity >= 85 {
        ICON_BATTERY
    } else if capacity >= 35 {
        ICON_BATTERY_HALF
    } else {
        ICON_BATTERY_EMPTY
    }
}

/// Draws a dim full-window scrim used behind modal panels.
pub fn draw_scrim(pm: &mut Pixmap, alpha: f32) {
    let w = pm.width() as f32;
    let h = pm.height() as f32;
    fill_round_rect(pm, 0.0, 0.0, w, h, 0.0, Color::from_rgba8(0, 0, 0, (alpha.clamp(0.0, 1.0) * 255.0) as u8));
}
