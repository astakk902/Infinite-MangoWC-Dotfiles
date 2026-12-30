//! Application launcher tab with five configurable layouts.

use super::{Act, Focus, OverlayApp};
use crate::apps::{self, AppEntry};
use crate::draw::{fill_round_rect, Painter};
use crate::ui::*;
use tiny_skia::Pixmap;

pub(crate) const CATEGORIES: [&str; 8] = [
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

/// Filtered applications for the launcher (borrowed; used by keyboard enter).
pub(crate) fn filtered_apps(app: &OverlayApp) -> Vec<&AppEntry> {
    let query = app.search.trim().to_lowercase();
    let tokens: Vec<&str> = query.split_whitespace().collect();
    app.apps
        .iter()
        .filter(|a| {
            if app.launcher_cat > 0 && category_of(a) != app.launcher_cat {
                return false;
            }
            if tokens.is_empty() {
                return true;
            }
            let hay = a.search_text();
            tokens.iter().all(|t| hay.contains(t))
        })
        .collect()
}

fn draw_pin(
    app: &mut OverlayApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    id: &str,
) {
    let pal = app.pal.clone();
    draw_icon_box(painter, pm, x + 11.0, y + 11.0, "\u{f08d}", 10.0, with_alpha_value(pal.dim(), 0.85));
    app.hit(x, y, 22.0, 22.0, Act::TogglePin(id.to_string()));
}

fn app_icon(
    painter: &mut Painter,
    pm: &mut Pixmap,
    pal: &crate::palette::ShellPalette,
    x: f32,
    y: f32,
    size: f32,
    app: &AppEntry,
) {
    fill_round_rect(pm, x, y, size, size, size * 0.28, with_alpha_value(pal.primary(), 0.16));
    let glyph = apps::app_glyph(app).to_string();
    draw_icon_box(painter, pm, x + size / 2.0, y + size / 2.0, &glyph, size * 0.48, pal.primary());
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    if !app.apps_loaded {
        app.ensure_apps();
    }
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[10];
    let pad = 16.0f32;
    let inner_w = w - pad * 2.0;
    let mut layout_y = 8.0f32;

    /* --------------------------- layout picker --------------------------- */
    let layouts: [(&str, &str, &str); 8] = [
        ("grid", "Grade", ICON_DESKTOP),
        ("list", "Lista", ICON_SLIDERS),
        ("compact", "Compacto", ICON_MINUS),
        ("spotlight", "Spotlight", ICON_SEARCH),
        ("sidebar", "Lateral", ICON_FOLDER),
        ("docked", "Windows", ICON_DESKTOP),
        ("rofi", "Rofi", ICON_SEARCH),
        ("mint", "Mint", ICON_FOLDER),
    ];
    let lgap = 6.0f32;
    let lw = ((inner_w - lgap * 7.0) / 8.0).floor();
    for (i, (id, label, icon)) in layouts.iter().enumerate() {
        app.button(
            painter,
            pm,
            pad + i as f32 * (lw + lgap),
            layout_y + oy,
            lw,
            32.0,
            label,
            Some(icon),
            cfg.launcher.layout == *id,
            Some(Act::SetLayout((*id).to_string())),
            9.5,
        );
    }
    layout_y += 42.0;

    /* ------------------------------ search ------------------------------- */
    let sy = layout_y + oy;
    let query = app.search.clone();
    app.field(painter, pm, pad, sy, inner_w, 40.0, &query, "Buscar aplicativos…", Focus::Search, false);
    layout_y += 48.0;

    let list: Vec<AppEntry> = filtered_apps(app).into_iter().cloned().collect();
    if app.launcher_sel >= list.len() {
        app.launcher_sel = list.len().saturating_sub(1);
    }

    let results_top = layout_y + 18.0;
    let res_y = results_top + oy;
    // Count label.
    let count_txt = format!("{} aplicativo(s)", list.len());
    painter.text_top(pm, pad + 2.0, layout_y + oy, &count_txt, 8.5, pal.dim());
    let layout = cfg.launcher.layout.as_str();

    let content_bottom;
    if list.is_empty() {
        draw_icon_box(painter, pm, w / 2.0, res_y + 52.0, ICON_SEARCH, 26.0, with_alpha_value(pal.dim(), 0.7));
        draw_text_center(painter, pm, w / 2.0, res_y + 80.0, "Nenhum aplicativo encontrado", 11.0, pal.dim());
        content_bottom = results_top + 120.0;
    } else {
        match layout {
            "list" => {
                let row_h = 44.0f32;
                let row_gap = 6.0f32;
                for (i, a) in list.iter().enumerate() {
                    let y = res_y + i as f32 * (row_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, pad, y, inner_w, row_h, 12.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, pad + 10.0, y + 8.0, 28.0, a);
                    let name = fit_text(painter, &a.name, 11.0, inner_w - 260.0);
                    painter.text_top(pm, pad + 48.0, y + 7.0, &name, 11.0, pal.fg());
                    let sub = if a.comment.is_empty() { a.generic.clone() } else { a.comment.clone() };
                    let sub = fit_text(painter, &sub, 8.5, inner_w - 260.0);
                    painter.text_top(pm, pad + 48.0, y + 24.0, &sub, 8.5, pal.dim());
                    let cat = CATEGORIES[category_of(a)];
                    draw_text_right(painter, pm, pad + inner_w - 36.0, y + 15.0, cat, 8.5, pal.dim());
                    app.hit(pad, y, inner_w, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, pad + inner_w - 28.0, y + 11.0, &a.id);
                }
                content_bottom = results_top + list.len() as f32 * (row_h + row_gap);
            }
            "compact" => {
                let gap = 8.0f32;
                let col_w = (inner_w - gap) / 2.0;
                let row_h = 36.0f32;
                let row_gap = 5.0f32;
                for (i, a) in list.iter().enumerate() {
                    let col = i % 2;
                    let row = i / 2;
                    let x = pad + col as f32 * (col_w + gap);
                    let y = res_y + row as f32 * (row_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x, y, col_w, row_h, 10.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x + 8.0, y + 6.0, 24.0, a);
                    let name = fit_text(painter, &a.name, 10.0, col_w - 64.0);
                    painter.text_top(pm, x + 40.0, y + 11.0, &name, 10.0, pal.fg());
                    app.hit(x, y, col_w, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x + col_w - 24.0, y + 7.0, &a.id);
                }
                let rows = (list.len() + 1) / 2;
                content_bottom = results_top + rows as f32 * (row_h + row_gap);
            }
            "rofi" => {
                // Rofi-like: compact centered columns.
                let gap = 6.0f32;
                let col_w = (inner_w - gap) / 2.0;
                let row_h = 30.0f32;
                let row_gap = 5.0f32;
                let x0 = pad + (inner_w - col_w * 2.0 - gap) / 2.0;
                for (i, a) in list.iter().enumerate() {
                    let col = i % 2;
                    let row = i / 2;
                    let x = x0 + col as f32 * (col_w + gap);
                    let y = res_y + row as f32 * (row_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x, y, col_w, row_h, 8.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x + 8.0, y + 6.0, 20.0, a);
                    let name = fit_text(painter, &a.name, 9.5, col_w - 56.0);
                    painter.text_top(pm, x + 34.0, y + 11.0, &name, 9.5, pal.fg());
                    app.hit(x, y, col_w, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x + col_w - 24.0, y + 7.0, &a.id);
                }
                let rows = (list.len() + 1) / 2;
                content_bottom = results_top + rows as f32 * (row_h + row_gap);
            }
            "docked" => {
                // Windows-like: results in a single horizontal strip.
                let row_h = 34.0f32;
                let n = list.len() as f32;
                let cw = ((inner_w - pad * 2.0 - 8.0 * (n - 1.0).max(0.0)) / n.max(1.0)).max(90.0);
                for (i, a) in list.iter().enumerate() {
                    let x = pad + i as f32 * (cw + 8.0);
                    let y = res_y;
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x, y, cw, row_h, 10.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x + 8.0, y + 6.0, 22.0, a);
                    let name = fit_text(painter, &a.name, 9.5, cw - 48.0);
                    painter.text_top(pm, x + 34.0, y + 11.0, &name, 9.5, pal.fg());
                    app.hit(x, y, cw, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x + cw - 24.0, y + 7.0, &a.id);
                }
                content_bottom = results_top + row_h + 12.0;
            }
            "mint" => {
                // Linux Mint-like: categories on left, app list on right.
                let left_w = 150.0f32;
                let cat_h = 30.0f32;
                let cat_gap = 4.0f32;
                for (ci, cname) in CATEGORIES.iter().enumerate() {
                    let y = res_y + ci as f32 * (cat_h + cat_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = ci == app.launcher_cat;
                    draw_card(pm, &pal, pad, y, left_w, cat_h, 8.0, selected, hover && !selected);
                    let name = fit_text(painter, cname, 9.0, left_w - 24.0);
                    painter.text_top(pm, pad + 10.0, y + 8.0, &name, 9.0, if selected { pal.fg() } else { pal.dim() });
                    app.hit(pad, y, left_w, cat_h, Act::LauncherCat(ci));
                }
                let list_x = pad + left_w + 14.0;
                let list_w = inner_w - left_w - 14.0;
                let row_h = 34.0f32;
                let row_gap = 4.0f32;
                for (i, a) in list.iter().enumerate() {
                    let y = res_y + i as f32 * (row_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, list_x, y, list_w, row_h, 10.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, list_x + 10.0, y + 5.0, 24.0, a);
                    let name = fit_text(painter, &a.name, 10.0, list_w - 72.0);
                    painter.text_top(pm, list_x + 42.0, y + 10.0, &name, 10.0, pal.fg());
                    app.hit(list_x, y, list_w, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, list_x + list_w - 24.0, y + 6.0, &a.id);
                }
                let cats_bottom = results_top + CATEGORIES.len() as f32 * (cat_h + cat_gap);
                let list_bottom = results_top + list.len() as f32 * (row_h + row_gap);
                content_bottom = cats_bottom.max(list_bottom);
            }
            "spotlight" => {
                let max_w = inner_w.min(580.0);
                let x0 = pad + (inner_w - max_w) / 2.0;
                let row_h = 68.0f32;
                let row_gap = 8.0f32;
                for (i, a) in list.iter().enumerate() {
                    let y = res_y + i as f32 * (row_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x0, y, max_w, row_h, 16.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x0 + 16.0, y + 14.0, 40.0, a);
                    let name = fit_text(painter, &a.name, 13.0, max_w - 120.0);
                    painter.text_top(pm, x0 + 70.0, y + 14.0, &name, 13.0, pal.fg());
                    let sub = if a.comment.is_empty() { a.generic.clone() } else { a.comment.clone() };
                    let sub = fit_text(painter, &sub, 9.5, max_w - 120.0);
                    painter.text_top(pm, x0 + 70.0, y + 36.0, &sub, 9.5, pal.dim());
                    draw_text_right(painter, pm, x0 + max_w - 16.0, y + 26.0, "Enter ↵", 8.5, pal.dim());
                    app.hit(x0, y, max_w, row_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x0 + max_w - 48.0, y + 23.0, &a.id);
                }
                content_bottom = results_top + list.len() as f32 * (row_h + row_gap);
            }
            "sidebar" => {
                let cat_w = 146.0f32;
                let cat_h = 34.0f32;
                let cat_gap = 5.0f32;
                for (ci, label) in CATEGORIES.iter().enumerate() {
                    let y = res_y + ci as f32 * (cat_h + cat_gap);
                    app.button(
                        painter,
                        pm,
                        pad,
                        y,
                        cat_w,
                        cat_h,
                        label,
                        None,
                        app.launcher_cat == ci,
                        Some(Act::LauncherCat(ci)),
                        10.0,
                    );
                }
                let gx = pad + cat_w + 12.0;
                let gw = inner_w - cat_w - 12.0;
                let cgap = 10.0f32;
                let cw = (gw - cgap) / 2.0;
                let card_h = 74.0f32;
                let row_gap = 8.0f32;
                for (i, a) in list.iter().enumerate() {
                    let col = i % 2;
                    let row = i / 2;
                    let x = gx + col as f32 * (cw + cgap);
                    let y = res_y + row as f32 * (card_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x, y, cw, card_h, 12.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x + 12.0, y + 14.0, 34.0, a);
                    let name = fit_text(painter, &a.name, 10.5, cw - 72.0);
                    painter.text_top(pm, x + 54.0, y + 16.0, &name, 10.5, pal.fg());
                    let sub = if a.comment.is_empty() { a.generic.clone() } else { a.comment.clone() };
                    let sub = fit_text(painter, &sub, 8.5, cw - 72.0);
                    painter.text_top(pm, x + 54.0, y + 34.0, &sub, 8.5, pal.dim());
                    let cat = CATEGORIES[category_of(a)];
                    painter.text_top(pm, x + 54.0, y + 52.0, cat, 8.0, with_alpha_value(pal.primary(), 0.85));
                    app.hit(x, y, cw, card_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x + cw - 24.0, y + 6.0, &a.id);
                }
                let cats_bottom = results_top + CATEGORIES.len() as f32 * (cat_h + cat_gap);
                let grid_rows = (list.len() + 1) / 2;
                let grid_bottom = results_top + grid_rows as f32 * (card_h + row_gap);
                content_bottom = cats_bottom.max(grid_bottom);
            }
            _ => {
                // Grid (default).
                let cols = if inner_w > 620.0 { 4usize } else { 3usize };
                let gap = 10.0f32;
                let cw = ((inner_w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                let card_h = 86.0f32;
                let row_gap = 10.0f32;
                for (i, a) in list.iter().enumerate() {
                    let col = i % cols;
                    let row = i / cols;
                    let x = pad + col as f32 * (cw + gap);
                    let y = res_y + row as f32 * (card_h + row_gap);
                    let idx = app.hits.len();
                    let hover = app.hover == Some(idx);
                    let selected = i == app.launcher_sel;
                    draw_card(pm, &pal, x, y, cw, card_h, 14.0, selected, hover && !selected);
                    app_icon(painter, pm, &pal, x + 12.0, y + 14.0, 38.0, a);
                    let name = fit_text(painter, &a.name, 11.0, cw - 72.0);
                    painter.text_top(pm, x + 58.0, y + 16.0, &name, 11.0, pal.fg());
                    let cat = CATEGORIES[category_of(a)];
                    painter.text_top(pm, x + 58.0, y + 34.0, cat, 8.5, with_alpha_value(pal.primary(), 0.85));
                    let sub = if a.comment.is_empty() { a.generic.clone() } else { a.comment.clone() };
                    let sub = fit_text(painter, &sub, 8.5, cw - 24.0);
                    painter.text_top(pm, x + 12.0, y + 60.0, &sub, 8.5, pal.dim());
                    app.hit(x, y, cw, card_h, Act::Launch(a.id.clone()));
                    draw_pin(app, painter, pm, x + cw - 26.0, y + 6.0, &a.id);
                }
                let rows = (list.len() + cols - 1) / cols;
                content_bottom = results_top + rows as f32 * (card_h + row_gap);
            }
        }
    }

    app.max_scroll[10] = (content_bottom + 12.0 - h).max(0.0);
}
