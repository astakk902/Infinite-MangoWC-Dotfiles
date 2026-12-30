//! Pulsar Shell — standalone application launcher (Noctalia inspired).
//!
//! Runs in its own process and layer-shell surface, independent from the
//! settings panel.  Reads `launcher.layout`, `launcher.icon_theme`,
//! `launcher.terminal`, `launcher.close_on_launch` and
//! `launcher.show_descriptions` from the shell configuration.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use rust_panels::apps::{self, AppEntry};
use rust_panels::config::{self, Config};
use rust_panels::draw::{fill_round_rect, stroke_round_rect, Painter};
use rust_panels::palette::ShellPalette;
use rust_panels::shell::{App, LayerOptions, run};
use rust_panels::ui::*;
use sctk::seat::keyboard::Keysym;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

const CATEGORIES: [&str; 8] = [
    "Todos",
    "Internet",
    "Multimídia",
    "Jogos",
    "Escritório",
    "Desenvolvimento",
    "Sistema",
    "Outros",
];

fn category_of(app: &AppEntry) -> usize {
    let text = format!(
        "{} {} {}",
        app.categories.join(" ").to_lowercase(),
        app.id.to_lowercase(),
        app.name.to_lowercase()
    );
    let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
    if has(&["game", "jogo"]) {
        3
    } else if has(&["network", "internet", "webbrowser", "browser", "mail", "chat", "messaging"]) {
        1
    } else if has(&["audio", "video", "player", "music", "image", "photo", "graphics", "multimedia"]) {
        2
    } else if has(&["office", "spreadsheet", "word", "presentation", "pdf", "texteditor"]) {
        4
    } else if has(&["development", "ide", "code", "programming", "debugger"]) {
        5
    } else if has(&["system", "settings", "utility", "filemanager", "terminal", "monitor"]) {
        6
    } else {
        7
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitKind {
    App(usize),
    Category(usize),
}

struct Launcher {
    cfg: Config,
    pal: ShellPalette,
    apps: Vec<AppEntry>,
    query: String,
    category: usize,
    selected: usize,
    hover_app: Option<usize>,
    hover_cat: Option<usize>,
    scroll: f32,
    max_scroll: f32,
    hits: Vec<(HitKind, Rect)>,
    card: Rect,
    content: Rect,
    bg_pm: Option<Pixmap>,
    bg_key: Option<(u32, u32, u64)>,
    content_pm: Option<Pixmap>,
    notice: Option<String>,
    notice_at: Option<Instant>,
    exit: bool,
    listener: Option<UnixListener>,
    last_cfg_check: Instant,
    cfg_mtime: Option<SystemTime>,
    reveal: bool,
    nav_cols: usize,
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(config::config_path())
        .and_then(|m| m.modified())
        .ok()
}

impl Launcher {
    fn new(listener: Option<UnixListener>) -> Self {
        let cfg = Config::load();
        let pal = ShellPalette::load();
        let apps = apps::load_apps();
        Self {
            cfg,
            pal,
            apps,
            query: String::new(),
            category: 0,
            selected: 0,
            hover_app: None,
            hover_cat: None,
            scroll: 0.0,
            max_scroll: 0.0,
            hits: Vec::new(),
            card: Rect::default(),
            content: Rect::default(),
            bg_pm: None,
            bg_key: None,
            content_pm: None,
            notice: None,
            notice_at: None,
            exit: false,
            listener,
            last_cfg_check: Instant::now(),
            cfg_mtime: config_mtime(),
            reveal: false,
            nav_cols: 1,
        }
    }

    fn filtered(&self) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        let tokens: Vec<&str> = query.split_whitespace().collect();
        self.apps
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                if self.category > 0 && category_of(a) != self.category {
                    return false;
                }
                if tokens.is_empty() {
                    return true;
                }
                let hay = a.search_text();
                tokens.iter().all(|t| hay.contains(t))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn reset_selection(&mut self) {
        self.selected = 0;
        self.scroll = 0.0;
        self.reveal = false;
        self.hover_app = None;
    }

    fn move_selection(&mut self, delta: i32) {
        let n = self.filtered().len();
        if n == 0 {
            return;
        }
        let cur = self.selected.min(n - 1) as i32;
        let next = (cur + delta).clamp(0, n as i32 - 1);
        if next as usize != self.selected {
            self.selected = next as usize;
            self.reveal = true;
        }
    }

    fn find_hit(&self, x: f32, y: f32) -> Option<HitKind> {
        for (kind, r) in self.hits.iter().rev() {
            if r.contains(x, y) {
                return Some(*kind);
            }
        }
        None
    }

    fn launch_selected(&mut self) {
        let filtered = self.filtered();
        let Some(&app_idx) = filtered.get(self.selected) else {
            return;
        };
        let app = self.apps[app_idx].clone();
        match apps::launch_app(&app, &self.cfg.launcher.terminal) {
            Ok(()) => {
                if self.cfg.launcher.close_on_launch {
                    self.exit = true;
                } else {
                    self.notice = Some(format!("Aberto: {}", app.name));
                    self.notice_at = Some(Instant::now());
                    self.query.clear();
                    self.reset_selection();
                }
            }
            Err(e) => {
                self.notice = Some(format!("Falha ao abrir: {e}"));
                self.notice_at = Some(Instant::now());
            }
        }
    }
}

fn text_mid(
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    cy: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    painter.text(pm, x, cy + painter.ascent(size) * 0.35, text, size, color)
}

fn text_mid_center(
    painter: &mut Painter,
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    let tw = painter.text_width(text, size);
    painter.text(pm, cx - tw / 2.0, cy + painter.ascent(size) * 0.35, text, size, color)
}

fn text_mid_right(
    painter: &mut Painter,
    pm: &mut Pixmap,
    right: f32,
    cy: f32,
    text: &str,
    size: f32,
    color: Color,
) -> f32 {
    let tw = painter.text_width(text, size);
    painter.text(pm, right - tw, cy + painter.ascent(size) * 0.35, text, size, color)
}

fn app_icon(
    painter: &mut Painter,
    pm: &mut Pixmap,
    pal: &ShellPalette,
    x: f32,
    y: f32,
    size: f32,
    app: &AppEntry,
) {
    fill_round_rect(pm, x, y, size, size, size * 0.28, with_alpha_value(pal.primary(), 0.16));
    stroke_round_rect(
        pm,
        x + 0.5,
        y + 0.5,
        size - 1.0,
        size - 1.0,
        size * 0.28,
        1.0,
        with_alpha_value(pal.border(), 0.75),
    );
    let glyph = apps::app_glyph(app).to_string();
    draw_icon_box(
        painter,
        pm,
        x + size / 2.0,
        y + size / 2.0,
        &glyph,
        size * 0.48,
        pal.primary(),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_item(
    painter: &mut Painter,
    pm: &mut Pixmap,
    pal: &ShellPalette,
    layout: &str,
    app: &AppEntry,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    selected: bool,
    hover: bool,
    show_desc: bool,
) {
    let cat = CATEGORIES[category_of(app)];
    let desc = if app.comment.trim().is_empty() {
        app.generic.clone()
    } else {
        app.comment.clone()
    };
    match layout {
        "list" => {
            draw_card(pm, pal, x, y, w, h, 12.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 10.0, y + 11.0, 30.0, app);
            let name = fit_text(painter, &app.name, 11.0, w - 50.0 - 110.0);
            painter.text_top(pm, x + 50.0, y + 9.0, &name, 11.0, pal.fg());
            if show_desc && !desc.trim().is_empty() {
                let sub = fit_text(painter, &desc, 8.5, w - 50.0 - 110.0);
                painter.text_top(pm, x + 50.0, y + 27.0, &sub, 8.5, pal.dim());
            } else {
                let sub = fit_text(painter, cat, 8.5, w - 50.0 - 110.0);
                painter.text_top(pm, x + 50.0, y + 27.0, &sub, 8.5, pal.dim());
            }
            let cat_txt = fit_text(painter, cat, 8.5, 96.0);
            text_mid_right(painter, pm, x + w - 14.0, y + h / 2.0, &cat_txt, 8.5, with_alpha_value(pal.primary(), 0.9));
        }
        "compact" => {
            draw_card(pm, pal, x, y, w, h, 10.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 8.0, y + 7.0, 24.0, app);
            let name = fit_text(painter, &app.name, 10.0, w - 44.0);
            text_mid(painter, pm, x + 40.0, y + h / 2.0, &name, 10.0, pal.fg());
        }
        "spotlight" => {
            draw_card(pm, pal, x, y, w, h, 18.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 14.0, y + 15.0, 42.0, app);
            let name = fit_text(painter, &app.name, 12.5, w - 68.0 - 96.0);
            painter.text_top(pm, x + 68.0, y + 12.0, &name, 12.5, pal.fg());
            if show_desc && !desc.trim().is_empty() {
                let sub = fit_text(painter, &desc, 9.0, w - 68.0 - 40.0);
                painter.text_top(pm, x + 68.0, y + 33.0, &sub, 9.0, pal.dim());
            }
            let c = fit_text(painter, cat, 8.5, w - 68.0 - 40.0);
            painter.text_top(pm, x + 68.0, y + 51.0, &c, 8.5, with_alpha_value(pal.primary(), 0.9));
            if selected {
                text_mid_right(painter, pm, x + w - 16.0, y + h / 2.0, "Enter ↵", 8.5, pal.dim());
            }
        }
        "docked" => {
            draw_card(pm, pal, x, y, w, h, 14.0, selected, hover && !selected);
            let isz = 44.0f32;
            app_icon(painter, pm, pal, x + (w - isz) / 2.0, y + 14.0, isz, app);
            let name = fit_text(painter, &app.name, 10.0, w - 16.0);
            text_mid_center(painter, pm, x + w / 2.0, y + 74.0, &name, 10.0, pal.fg());
            if show_desc {
                let c = fit_text(painter, cat, 8.0, w - 16.0);
                text_mid_center(painter, pm, x + w / 2.0, y + 92.0, &c, 8.0, with_alpha_value(pal.primary(), 0.85));
            }
        }
        "sidebar" => {
            draw_card(pm, pal, x, y, w, h, 12.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 10.0, y + 10.0, 36.0, app);
            let name = fit_text(painter, &app.name, 10.5, w - 62.0);
            painter.text_top(pm, x + 54.0, y + 10.0, &name, 10.5, pal.fg());
            if show_desc && !desc.trim().is_empty() {
                let sub = fit_text(painter, &desc, 8.5, w - 62.0);
                painter.text_top(pm, x + 54.0, y + 27.0, &sub, 8.5, pal.dim());
            }
            let c = fit_text(painter, cat, 8.5, w - 62.0);
            let cy = if show_desc && !desc.trim().is_empty() { y + 47.0 } else { y + 31.0 };
            painter.text_top(pm, x + 54.0, cy, &c, 8.5, with_alpha_value(pal.primary(), 0.9));
        }
        "rofi" => {
            draw_card(pm, pal, x, y, w, h, 8.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 6.0, y + 6.0, 20.0, app);
            let name = fit_text(painter, &app.name, 9.5, w - 36.0);
            text_mid(painter, pm, x + 32.0, y + h / 2.0, &name, 9.5, pal.fg());
        }
        "mint" => {
            draw_card(pm, pal, x, y, w, h, 10.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 7.0, y + 7.0, 24.0, app);
            let name = fit_text(painter, &app.name, 10.0, w - 38.0 - 96.0);
            text_mid(painter, pm, x + 38.0, y + h / 2.0, &name, 10.0, pal.fg());
            let c = fit_text(painter, cat, 8.0, 84.0);
            text_mid_right(painter, pm, x + w - 10.0, y + h / 2.0, &c, 8.0, with_alpha_value(pal.primary(), 0.85));
        }
        _ => {
            // Grid.
            draw_card(pm, pal, x, y, w, h, 14.0, selected, hover && !selected);
            app_icon(painter, pm, pal, x + 12.0, y + 12.0, 40.0, app);
            let name = fit_text(painter, &app.name, 11.0, w - 66.0);
            painter.text_top(pm, x + 60.0, y + 12.0, &name, 11.0, pal.fg());
            let c = fit_text(painter, cat, 8.5, w - 66.0);
            painter.text_top(pm, x + 60.0, y + 30.0, &c, 8.5, with_alpha_value(pal.primary(), 0.9));
            if show_desc && !desc.trim().is_empty() {
                let sub = fit_text(painter, &desc, 8.5, w - 24.0);
                painter.text_top(pm, x + 12.0, y + 63.0, &sub, 8.5, pal.dim());
            }
        }
    }
}

impl App for Launcher {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        self.hits.clear();
        let pal = self.pal.clone();
        let cfg = self.cfg.clone();
        let layout = cfg.launcher.layout.clone();
        let show_desc = cfg.launcher.show_descriptions;

        let filtered = self.filtered();
        let count = filtered.len();
        if count == 0 {
            self.selected = 0;
        } else if self.selected >= count {
            self.selected = count - 1;
        }

        let margin = if w < 1000.0 || h < 650.0 { 12.0 } else { 24.0 };
        let card_w = (w - margin * 2.0).min(880.0);
        let card_h = (h - margin * 2.0).min(610.0);
        let cx = (w - card_w) / 2.0;
        let cy = (h - card_h) / 2.0;
        let card = Rect {
            x: cx,
            y: cy,
            w: card_w,
            h: card_h,
        };
        self.card = card;

        // Cached full-screen backdrop + card.  Copied as whole pixels so the
        // surface is treated as opaque (no clear needed).
        let key = (pm.width(), pm.height(), pal.fingerprint());
        let needs_bg = self.bg_key != Some(key)
            || self
                .bg_pm
                .as_ref()
                .map(|p| p.width() != pm.width() || p.height() != pm.height())
                .unwrap_or(true);
        if needs_bg {
            if let Some(mut bg) = Pixmap::new(pm.width(), pm.height()) {
                bg.fill(Color::from_rgba8(0, 0, 0, 128));
                draw_panel_bg(&mut bg, &pal, cx, cy, card_w, card_h, 24.0, 0.90);
                self.bg_pm = Some(bg);
                self.bg_key = Some(key);
            }
        }
        if let Some(bg) = &self.bg_pm {
            if bg.width() == pm.width() && bg.height() == pm.height() {
                pm.data_mut().copy_from_slice(bg.data());
            }
        }

        // Search field.
        let sx = cx + 16.0;
        let sy = cy + 14.0;
        let sw = card_w - 32.0;
        let sh = 44.0;
        fill_round_rect(pm, sx, sy, sw, sh, 14.0, with_alpha_value(pal.surface(), 0.88));
        stroke_round_rect(
            pm,
            sx + 0.5,
            sy + 0.5,
            sw - 1.0,
            sh - 1.0,
            14.0,
            1.5,
            with_alpha_value(pal.primary(), 0.82),
        );
        draw_icon_box(painter, pm, sx + 22.0, sy + sh / 2.0, ICON_SEARCH, 13.0, pal.primary());
        let text_x = sx + 42.0;
        let text_cy = sy + sh / 2.0;
        if self.query.is_empty() {
            text_mid(
                painter,
                pm,
                text_x,
                text_cy,
                "Buscar aplicativos…",
                12.5,
                with_alpha_value(pal.dim(), 0.85),
            );
        } else {
            let shown = fit_text(painter, &self.query, 12.5, sw - 210.0);
            let tw = text_mid(painter, pm, text_x, text_cy, &shown, 12.5, pal.fg());
            fill_round_rect(pm, text_x + tw + 2.0, sy + 13.0, 1.6, 18.0, 0.8, pal.primary());
        }
        let esc_w = 34.0;
        let esc_x = sx + sw - 12.0 - esc_w;
        let esc_y = sy + 10.0;
        draw_pill(pm, &pal, esc_x, esc_y, esc_w, 24.0, false, false);
        text_mid_center(painter, pm, esc_x + esc_w / 2.0, esc_y + 12.0, "Esc", 8.5, pal.dim());
        let count_txt = format!("{} app{}", count, if count == 1 { "" } else { "s" });
        text_mid_right(painter, pm, esc_x - 12.0, text_cy, &count_txt, 9.5, pal.dim());

        // Categories + content viewport.
        let side_cats = matches!(layout.as_str(), "sidebar" | "mint");
        let content: Rect;
        if side_cats {
            let side_w = if layout == "mint" { 150.0 } else { 146.0 };
            let cat_x = cx + 14.0;
            let cat_y = cy + 70.0;
            let bottom = cy + card_h - 38.0;
            fill_round_rect(
                pm,
                cat_x + side_w + 5.0,
                cat_y,
                1.0,
                (bottom - cat_y).max(10.0),
                0.0,
                pal.border(),
            );
            let cat_h = 32.0f32;
            for (ci, label) in CATEGORIES.iter().enumerate() {
                let r = Rect {
                    x: cat_x,
                    y: cat_y + ci as f32 * (cat_h + 4.0),
                    w: side_w,
                    h: cat_h,
                };
                let active = ci == self.category;
                let hover = self.hover_cat == Some(ci);
                if active || hover {
                    fill_round_rect(
                        pm,
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        9.0,
                        if active {
                            with_alpha_value(pal.primary(), 0.92)
                        } else {
                            pal.hover()
                        },
                    );
                }
                let col = if active { pal.color("onPrimary", 0xff101418) } else { pal.fg() };
                let lbl = fit_text(painter, label, 10.0, side_w - 22.0);
                text_mid(painter, pm, r.x + 12.0, r.y + cat_h / 2.0, &lbl, 10.0, col);
                self.hits.push((HitKind::Category(ci), r));
            }
            let content_x = cat_x + side_w + 12.0;
            let content_w = card_w - (content_x - cx) - 14.0 - 8.0;
            content = Rect {
                x: content_x,
                y: cat_y,
                w: content_w.max(40.0),
                h: (bottom - cat_y).max(40.0),
            };
        } else {
            let chips_y = cy + 68.0;
            let chip_h = 28.0f32;
            let mut chip_x = cx + 16.0;
            for (ci, label) in CATEGORIES.iter().enumerate() {
                let tw = painter.text_width(label, 9.5);
                let chip_w = (tw + 22.0).max(44.0);
                let r = Rect {
                    x: chip_x,
                    y: chips_y,
                    w: chip_w,
                    h: chip_h,
                };
                let active = ci == self.category;
                let hover = self.hover_cat == Some(ci);
                let bg = if active {
                    with_alpha_value(pal.primary(), 0.92)
                } else if hover {
                    pal.hover()
                } else {
                    pal.soft()
                };
                fill_round_rect(pm, r.x, r.y, r.w, r.h, 14.0, bg);
                if !active {
                    stroke_round_rect(
                        pm,
                        r.x + 0.5,
                        r.y + 0.5,
                        r.w - 1.0,
                        r.h - 1.0,
                        14.0,
                        1.0,
                        pal.border(),
                    );
                }
                let col = if active { pal.color("onPrimary", 0xff101418) } else { pal.fg() };
                text_mid_center(painter, pm, r.x + r.w / 2.0, r.y + chip_h / 2.0, label, 9.5, col);
                self.hits.push((HitKind::Category(ci), r));
                chip_x += chip_w + 6.0;
            }
            let content_y = chips_y + chip_h + 10.0;
            let content_bottom = cy + card_h - 38.0;
            content = Rect {
                x: cx + 16.0,
                y: content_y,
                w: (card_w - 42.0).max(40.0),
                h: (content_bottom - content_y).max(40.0),
            };
        }
        self.content = content;

        // Flow geometry per layout.
        let cw = content.w;
        let ch = content.h;
        let (cols, cell_w, cell_h, gap_x, gap_y, inset_x, inset_y): (
            usize,
            f32,
            f32,
            f32,
            f32,
            f32,
            f32,
        ) = match layout.as_str() {
            "list" => (1, cw, 52.0, 0.0, 6.0, 0.0, 0.0),
            "compact" => (2, ((cw - 8.0) / 2.0).floor(), 38.0, 8.0, 6.0, 0.0, 0.0),
            "spotlight" => {
                let mw = cw.min(580.0);
                (1, mw, 72.0, 0.0, 8.0, ((cw - mw) / 2.0).max(0.0), 0.0)
            }
            "sidebar" => (2, ((cw - 10.0) / 2.0).floor(), 74.0, 10.0, 8.0, 0.0, 0.0),
            "docked" => {
                let c = if cw >= 640.0 {
                    4
                } else if cw >= 420.0 {
                    3
                } else {
                    2
                };
                let wcell = ((cw - 10.0 * (c as f32 - 1.0)) / c as f32).floor();
                (c, wcell, 108.0, 10.0, 10.0, 0.0, 0.0)
            }
            "rofi" => (2, ((cw - 6.0) / 2.0).floor(), 32.0, 6.0, 5.0, 0.0, 0.0),
            "mint" => (1, cw, 38.0, 0.0, 4.0, 0.0, 0.0),
            _ => {
                let c = if cw >= 700.0 {
                    4
                } else if cw >= 480.0 {
                    3
                } else {
                    2
                };
                let wcell = ((cw - 10.0 * (c as f32 - 1.0)) / c as f32).floor();
                (c, wcell, 92.0, 10.0, 10.0, 0.0, 0.0)
            }
        };
        let rows = (count + cols - 1) / cols;
        let total_h = if count == 0 {
            0.0
        } else {
            inset_y + rows as f32 * cell_h + (rows.saturating_sub(1)) as f32 * gap_y
        };
        self.max_scroll = if total_h > ch {
            (total_h + 8.0 - ch).max(0.0)
        } else {
            0.0
        };
        if self.reveal && count > 0 {
            let row = self.selected / cols;
            let top = inset_y + row as f32 * (cell_h + gap_y);
            let bot = top + cell_h;
            if top - 4.0 < self.scroll {
                self.scroll = (top - 4.0).max(0.0);
            } else if bot + 4.0 > self.scroll + ch {
                self.scroll = (bot + 4.0 - ch).min(self.max_scroll);
            }
            self.reveal = false;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll);
        self.nav_cols = cols;
        let scroll = self.scroll;

        // Clipped content pixmap.
        let cw_i = content.w.round().max(1.0) as u32;
        let ch_i = content.h.round().max(1.0) as u32;
        let recreate = self
            .content_pm
            .as_ref()
            .map(|p| p.width() != cw_i || p.height() != ch_i)
            .unwrap_or(true);
        if recreate {
            self.content_pm = Pixmap::new(cw_i, ch_i);
        }
        let hover_app = self.hover_app;
        let selected = self.selected;
        let mut item_hits: Vec<(HitKind, Rect)> = Vec::new();
        if let Some(mut cpm) = self.content_pm.take() {
            cpm.fill(Color::TRANSPARENT);
            if count == 0 {
                draw_icon_box(
                    painter,
                    &mut cpm,
                    cw / 2.0,
                    ch / 2.0 - 24.0,
                    ICON_SEARCH,
                    26.0,
                    with_alpha_value(pal.dim(), 0.7),
                );
                text_mid_center(
                    painter,
                    &mut cpm,
                    cw / 2.0,
                    ch / 2.0 + 12.0,
                    "Nenhum aplicativo encontrado",
                    11.0,
                    pal.dim(),
                );
                text_mid_center(
                    painter,
                    &mut cpm,
                    cw / 2.0,
                    ch / 2.0 + 32.0,
                    "Tente outro termo ou categoria",
                    9.0,
                    with_alpha_value(pal.dim(), 0.75),
                );
            } else {
                for (pos, &app_idx) in filtered.iter().enumerate() {
                    let col = pos % cols;
                    let row = pos / cols;
                    let lx = inset_x + col as f32 * (cell_w + gap_x);
                    let ly = inset_y + row as f32 * (cell_h + gap_y) - scroll;
                    if ly + cell_h < 0.0 || ly > ch {
                        continue;
                    }
                    let app = &self.apps[app_idx];
                    draw_item(
                        painter,
                        &mut cpm,
                        &pal,
                        &layout,
                        app,
                        lx,
                        ly,
                        cell_w,
                        cell_h,
                        pos == selected,
                        hover_app == Some(pos),
                        show_desc,
                    );
                    let sx0 = content.x + lx;
                    let sy0 = content.y + ly;
                    let x0 = sx0.max(content.x);
                    let x1 = (sx0 + cell_w).min(content.x + content.w);
                    let y0 = sy0.max(content.y);
                    let y1 = (sy0 + cell_h).min(content.y + content.h);
                    if x1 > x0 && y1 > y0 {
                        item_hits.push((
                            HitKind::App(pos),
                            Rect {
                                x: x0,
                                y: y0,
                                w: x1 - x0,
                                h: y1 - y0,
                            },
                        ));
                    }
                }
            }
            pm.draw_pixmap(
                content.x.round() as i32,
                content.y.round() as i32,
                cpm.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            self.content_pm = Some(cpm);
        }
        self.hits.extend(item_hits);

        // Scroll indicator.
        if self.max_scroll > 1.0 {
            let track_x = content.x + content.w + 4.0;
            let track_y = content.y + 2.0;
            let track_h = content.h - 4.0;
            fill_round_rect(
                pm,
                track_x,
                track_y,
                3.0,
                track_h,
                1.5,
                with_alpha_value(pal.fg(), 0.08),
            );
            let view_frac = (ch / (total_h + 8.0)).clamp(0.08, 1.0);
            let thumb_h = (track_h * view_frac).max(20.0);
            let progress = if self.max_scroll > 0.0 {
                (scroll / self.max_scroll).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let thumb_y = track_y + (track_h - thumb_h) * progress;
            fill_round_rect(
                pm,
                track_x,
                thumb_y,
                3.0,
                thumb_h,
                1.5,
                with_alpha_value(pal.primary(), 0.7),
            );
        }

        // Footer hints.
        let fy = cy + card_h - 30.0;
        fill_round_rect(pm, cx + 16.0, fy, card_w - 32.0, 1.0, 0.0, pal.border());
        let hints = fit_text(
            painter,
            "↑ ↓ Navegar  •  Enter Abrir  •  Tab Categoria  •  PgUp/PgDn Rolar  •  Esc Fechar",
            8.5,
            card_w - 44.0,
        );
        text_mid_center(painter, pm, cx + card_w / 2.0, fy + 15.0, &hints, 8.5, pal.dim());

        // Transient notice.
        if let Some(msg) = self.notice.clone() {
            let tw = painter.text_width(&msg, 10.0) + 24.0;
            let nx = cx + (card_w - tw) / 2.0;
            let ny = cy + card_h - 68.0;
            draw_pill(pm, &pal, nx, ny, tw, 26.0, false, false);
            text_mid(painter, pm, nx + 12.0, ny + 13.0, &msg, 10.0, pal.fg());
        }
    }

    fn opaque(&self) -> bool {
        // The cached backdrop covers every pixel of the surface.
        true
    }

    fn pointer_motion_dirty(&mut self, x: f64, y: f64) -> bool {
        let (x, y) = (x as f32, y as f32);
        if !self.card.contains(x, y) {
            if self.hover_app.is_none() && self.hover_cat.is_none() {
                return false;
            }
            self.hover_app = None;
            self.hover_cat = None;
            return true;
        }
        let hit = self.find_hit(x, y);
        let (app, cat) = match hit {
            Some(HitKind::App(i)) => (Some(i), None),
            Some(HitKind::Category(i)) => (None, Some(i)),
            None => (None, None),
        };
        if app == self.hover_app && cat == self.hover_cat {
            return false;
        }
        self.hover_app = app;
        self.hover_cat = cat;
        true
    }

    fn pointer_button(&mut self, x: f64, y: f64, button: u32, pressed: bool) {
        if !pressed {
            return;
        }
        if button == 0x111 {
            self.exit = true;
            return;
        }
        if button != 0x110 {
            return;
        }
        let (x, y) = (x as f32, y as f32);
        if !self.card.contains(x, y) {
            self.exit = true;
            return;
        }
        match self.find_hit(x, y) {
            Some(HitKind::Category(ci)) => {
                if self.category != ci {
                    self.category = ci;
                    self.reset_selection();
                }
            }
            Some(HitKind::App(i)) => {
                self.selected = i;
                self.launch_selected();
            }
            None => {}
        }
    }

    fn pointer_axis_dirty(&mut self, dx: f64, dy: f64) -> bool {
        let delta = if dy.abs() > dx.abs() { dy } else { dx };
        if delta == 0.0 || self.max_scroll <= 0.0 {
            return false;
        }
        let next = (self.scroll + delta as f32 * 0.6).clamp(0.0, self.max_scroll);
        if (next - self.scroll).abs() > 0.01 {
            self.scroll = next;
            true
        } else {
            false
        }
    }

    fn key(&mut self, sym: Keysym, utf8: Option<&str>, pressed: bool) {
        if !pressed {
            return;
        }
        match sym {
            Keysym::Escape => self.exit = true,
            Keysym::Return | Keysym::KP_Enter => self.launch_selected(),
            Keysym::BackSpace => {
                if self.query.pop().is_some() {
                    self.reset_selection();
                }
            }
            Keysym::Tab => {
                self.category = (self.category + 1) % CATEGORIES.len();
                self.reset_selection();
            }
            Keysym::Up => self.move_selection(-(self.nav_cols as i32)),
            Keysym::Down => self.move_selection(self.nav_cols as i32),
            Keysym::Left => self.move_selection(-1),
            Keysym::Right => self.move_selection(1),
            Keysym::Page_Up => self.move_selection(-((self.nav_cols * 3) as i32)),
            Keysym::Page_Down => self.move_selection((self.nav_cols * 3) as i32),
            Keysym::Home => {
                if !self.filtered().is_empty() {
                    self.selected = 0;
                    self.reveal = true;
                }
            }
            Keysym::End => {
                let n = self.filtered().len();
                if n > 0 {
                    self.selected = n - 1;
                    self.reveal = true;
                }
            }
            _ => {
                if let Some(text) = utf8 {
                    let mut changed = false;
                    for ch in text.chars() {
                        if !ch.is_control() && self.query.chars().count() < 80 {
                            self.query.push(ch);
                            changed = true;
                        }
                    }
                    if changed {
                        self.reset_selection();
                    }
                }
            }
        }
    }

    fn poll(&mut self) -> bool {
        let mut dirty = false;
        if let Some(listener) = &self.listener {
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(true);
                        let mut buf = [0u8; 32];
                        let _ = stream.read(&mut buf);
                        self.exit = true;
                        dirty = true;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        if self.last_cfg_check.elapsed() >= Duration::from_millis(800) {
            self.last_cfg_check = Instant::now();
            let m = config_mtime();
            if m != self.cfg_mtime {
                self.cfg_mtime = m;
                self.cfg = Config::load();
                self.pal = ShellPalette::load();
                self.bg_key = None;
                dirty = true;
            }
        }
        if let Some(t) = self.notice_at {
            if self.notice.is_some() && t.elapsed() > Duration::from_secs(3) {
                self.notice = None;
                self.notice_at = None;
                dirty = true;
            }
        }
        dirty
    }

    fn idle_ms(&self) -> u64 {
        120
    }

    fn wants_exit(&self) -> bool {
        self.exit
    }
}

fn socket_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join("infinite-launcher.sock")
}

fn toggle_running_instance(path: &std::path::Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.write_all(b"close");
    true
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--dump") {
        let path = args
            .get(pos + 1)
            .cloned()
            .unwrap_or_else(|| "/tmp/infinite-launcher.png".to_string());
        let mut app = Launcher::new(None);
        if let Some(qpos) = args.iter().position(|a| a == "--query") {
            if let Some(q) = args.get(qpos + 1) {
                app.query = q.clone();
            }
        }
        if let Some(cpos) = args.iter().position(|a| a == "--category") {
            if let Some(c) = args.get(cpos + 1).and_then(|v| v.parse::<usize>().ok()) {
                app.category = c.min(CATEGORIES.len() - 1);
            }
        }
        if let Some(lpos) = args.iter().position(|a| a == "--layout") {
            if let Some(l) = args.get(lpos + 1) {
                app.cfg.launcher.layout = l.clone();
            }
        }
        let (dw, dh) = if let Some(pos) = args.iter().position(|a| a == "--size") {
            let mut it = args.get(pos + 1).map(|s| s.split('x'));
            let w = it.as_mut().and_then(|i| i.next()).and_then(|v| v.parse().ok()).unwrap_or(1366);
            let h = it.as_mut().and_then(|i| i.next()).and_then(|v| v.parse().ok()).unwrap_or(768);
            (w, h)
        } else {
            (1366, 768)
        };
        let mut pm = Pixmap::new(dw, dh).expect("pixmap");
        let mut painter = Painter::new(&rust_panels::draw::default_font_path());
        app.draw(&mut painter, &mut pm);
        pm.save_png(&path).expect("save png");
        println!("{path}");
        return;
    }

    // Single instance with toggle: invoking again closes the running launcher.
    let sock = socket_path();
    if toggle_running_instance(&sock) {
        return;
    }
    let _ = std::fs::remove_file(&sock);
    let listener = match UnixListener::bind(&sock) {
        Ok(l) => l,
        Err(err) => {
            eprintln!(
                "infinite-launcher: não foi possível criar o socket {}: {err}",
                sock.display()
            );
            return;
        }
    };
    let _ = listener.set_nonblocking(true);

    let app = Box::new(Launcher::new(Some(listener)));
    let opts = LayerOptions {
        namespace: "infinite-launcher",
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
    let result = run(app, opts);
    let _ = std::fs::remove_file(&sock);
    if let Err(err) = result {
        eprintln!("infinite-launcher: {err}");
        std::process::exit(1);
    }
}
