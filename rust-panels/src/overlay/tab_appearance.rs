//! Appearance tab: palette, per-app palette, wallpaper animation, bar, dock.

use super::{Act, Focus, OverlayApp, SliderKind};
use crate::config::PALETTE_APPS;
use crate::draw::{fill_round_rect, stroke_round_rect, Painter};
use crate::palette::{self, SCHEMES, SWATCHES};
use crate::ui::*;
use tiny_skia::Pixmap;

fn flow_layout(widths: &[f32], max_w: f32, gap: f32, row_h: f32) -> (Vec<(f32, f32)>, f32) {
    let mut out = Vec::with_capacity(widths.len());
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    for &w in widths {
        if x > 0.0 && x + w > max_w {
            x = 0.0;
            y += row_h + 6.0;
        }
        out.push((x, y));
        x += w + gap;
    }
    let total = if widths.is_empty() { 0.0 } else { y + row_h };
    (out, total)
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    if !app.apps_loaded {
        app.ensure_apps();
    }
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[1];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut layout_y = 8.0f32;

    /* ------------------------------ palette ----------------------------- */
    let y = layout_y + oy;
    let pal_h = 296.0f32;
    app.section(pm, card_x, y, card_w, pal_h, Some("Paleta de cores"), painter);

    // Adaptive toggle.
    let tog_x = card_x + card_w - 14.0 - 44.0;
    let tog_y = y + 12.0;
    let tidx = app.hits.len();
    let thover = app.hover == Some(tidx);
    if thover {
        fill_round_rect(pm, tog_x - 178.0, tog_y - 3.0, 224.0, 30.0, 15.0, pal.hover());
    }
    draw_text_right(
        painter,
        pm,
        tog_x - 8.0,
        tog_y + 5.0,
        "Adaptativo ao wallpaper",
        9.5,
        if cfg.palette.adaptive { pal.primary() } else { pal.dim() },
    );
    app.toggle_control(pm, tog_x, tog_y, "appearance.adaptive", cfg.palette.adaptive);
    app.hit(tog_x - 178.0, tog_y - 3.0, 224.0, 30.0, Act::SetAdaptive(!cfg.palette.adaptive));

    // Mode + source.
    let row1 = y + 42.0;
    painter.text_top(pm, inner_x, row1 + 7.0, "Modo", 9.5, pal.dim());
    app.button(painter, pm, inner_x + 48.0, row1, 78.0, 28.0, "Escuro", Some(ICON_MOON), cfg.palette.mode == "dark", Some(Act::SetPaletteMode("dark".into())), 9.5);
    app.button(painter, pm, inner_x + 132.0, row1, 78.0, 28.0, "Claro", Some(ICON_SUN), cfg.palette.mode == "light", Some(Act::SetPaletteMode("light".into())), 9.5);
    painter.text_top(pm, inner_x + 236.0, row1 + 7.0, "Fonte", 9.5, pal.dim());
    app.button(painter, pm, inner_x + 282.0, row1, 92.0, 28.0, "Wallpaper", None, cfg.palette.source == "wallpaper", Some(Act::SetSource("wallpaper".into())), 9.5);
    app.button(painter, pm, inner_x + 380.0, row1, 74.0, 28.0, "Cor", None, cfg.palette.source == "color" && !cfg.palette.adaptive, Some(Act::SetSource("color".into())), 9.5);

    // Color schemes (5 x 2).
    painter.text_top(pm, inner_x, y + 82.0, "Esquema de cores", 9.5, pal.dim());
    let cols = 5usize;
    let sgap = 8.0f32;
    let sw = ((inner_w - sgap * (cols as f32 - 1.0)) / cols as f32).floor();
    for (i, (id, label)) in SCHEMES.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        app.button(
            painter,
            pm,
            inner_x + col as f32 * (sw + sgap),
            y + 100.0 + row as f32 * 34.0,
            sw,
            28.0,
            label,
            None,
            cfg.palette.scheme == *id,
            Some(Act::SetScheme((*id).to_string())),
            9.0,
        );
    }

    // Swatches + custom hex.
    painter.text_top(pm, inner_x, y + 172.0, "Cor personalizada", 9.5, pal.dim());
    let sw_y = y + 192.0;
    for (i, (hex, name)) in SWATCHES.iter().enumerate() {
        let sx = inner_x + i as f32 * 36.0;
        let selected = cfg.palette.source == "color" && cfg.palette.color.eq_ignore_ascii_case(hex);
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        fill_round_rect(pm, sx, sw_y, 28.0, 28.0, 14.0, palette::swatch_color(hex));
        if selected || hover {
            stroke_round_rect(pm, sx - 1.5, sw_y - 1.5, 31.0, 31.0, 15.5, if selected { 2.0 } else { 1.0 }, if selected { pal.fg() } else { pal.border_strong() });
        } else {
            stroke_round_rect(pm, sx + 0.5, sw_y + 0.5, 27.0, 27.0, 13.5, 1.0, pal.border());
        }
        app.hit(sx, sw_y, 28.0, 28.0, Act::SetSwatch((*hex).to_string()));
        let _ = name;
    }
    let field_x = inner_x + 8.0 * 36.0 + 8.0;
    let field_w = 126.0f32;
    let hex_text = if app.focus == Focus::PaletteHex {
        app.search.clone()
    } else {
        cfg.palette.color.clone()
    };
    app.field(painter, pm, field_x, sw_y - 1.0, field_w, 30.0, &hex_text, "#RRGGBB", Focus::PaletteHex, false);
    app.button(painter, pm, field_x + field_w + 8.0, sw_y - 1.0, 74.0, 30.0, "Usar", None, false, Some(Act::ApplyHex), 9.5);

    // Contrast.
    app.slider(
        painter,
        pm,
        inner_x,
        y + 264.0,
        inner_w,
        SliderKind::Contrast,
        cfg.palette.contrast.clamp(0.0, 1.0),
        "Contraste",
        &format!("{:.2}", cfg.palette.contrast),
    );
    layout_y += pal_h + 12.0;

    /* --------------------------- palette apps --------------------------- */
    let y = layout_y + oy;
    let rows = (PALETTE_APPS.len() + 1) / 2;
    let row_h = 34.0f32;
    let apps_h = 44.0 + rows as f32 * row_h + 8.0;
    app.section(pm, card_x, y, card_w, apps_h, Some("Aplicativos que recebem a paleta"), painter);
    let col_gap = 12.0f32;
    let col_w = (inner_w - col_gap) / 2.0;
    for (i, (id, name, desc, _templates)) in PALETTE_APPS.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let cx = inner_x + col as f32 * (col_w + col_gap);
        let cy = y + 38.0 + row as f32 * row_h;
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        if hover {
            fill_round_rect(pm, cx - 4.0, cy - 2.0, col_w + 8.0, row_h - 2.0, 8.0, pal.hover());
        }
        let on = cfg.palette.enabled_apps.iter().any(|x| x == id);
        let shown = fit_text(painter, name, 10.0, col_w - 58.0);
        painter.text_top(pm, cx, cy + 3.0, &shown, 10.0, pal.fg());
        let dshown = fit_text(painter, desc, 8.5, col_w - 58.0);
        painter.text_top(pm, cx, cy + 17.0, &dshown, 8.5, pal.dim());
        app.toggle_control(pm, cx + col_w - 48.0, cy + 4.0, &format!("pal.{}", id), on);
        app.hit(cx - 4.0, cy - 2.0, col_w + 8.0, row_h - 2.0, Act::TogglePaletteApp((*id).to_string()));
    }
    layout_y += apps_h + 12.0;

    /* ------------------------ wallpaper animation ----------------------- */
    let y = layout_y + oy;
    let anim_h = 188.0f32;
    app.section(pm, card_x, y, card_w, anim_h, Some("Animação de troca de wallpaper"), painter);
    let anims: [(&str, &str); 12] = [
        ("fade", "Fade"),
        ("left", "Esquerda"),
        ("right", "Direita"),
        ("top", "Topo"),
        ("bottom", "Base"),
        ("wipe", "Wipe"),
        ("wave", "Onda"),
        ("grow", "Crescer"),
        ("center", "Centro"),
        ("outer", "Externo"),
        ("random", "Aleatório"),
        ("none", "Sem animação"),
    ];
    let acols = 6usize;
    let agap = 8.0f32;
    let aw = ((inner_w - agap * (acols as f32 - 1.0)) / acols as f32).floor();
    for (i, (id, label)) in anims.iter().enumerate() {
        let col = i % acols;
        let row = i / acols;
        app.button(
            painter,
            pm,
            inner_x + col as f32 * (aw + agap),
            y + 38.0 + row as f32 * 34.0,
            aw,
            28.0,
            label,
            None,
            cfg.wallpaper.animation == *id,
            Some(Act::SetAnimation((*id).to_string())),
            9.0,
        );
    }
    let half_w = (inner_w - 24.0) / 2.0;
    app.slider(
        painter,
        pm,
        inner_x,
        y + 144.0,
        half_w,
        SliderKind::WallDur,
        ((cfg.wallpaper.duration - 0.1) / 2.9).clamp(0.0, 1.0),
        "Duração",
        &format!("{:.2}s", cfg.wallpaper.duration),
    );
    app.slider(
        painter,
        pm,
        inner_x + half_w + 24.0,
        y + 144.0,
        half_w,
        SliderKind::WallFps,
        ((cfg.wallpaper.fps as f32 - 15.0) / 105.0).clamp(0.0, 1.0),
        "FPS",
        &format!("{}", cfg.wallpaper.fps),
    );
    layout_y += anim_h + 12.0;

    /* -------------------------------- bar ------------------------------- */
    let y = layout_y + oy;
    let bar_h = 148.0f32;
    app.section(pm, card_x, y, card_w, bar_h, Some("Barra superior"), painter);
    let modes: [(&str, &str); 4] = [
        ("floating", "Flutuante"),
        ("frame", "Moldura"),
        ("attached", "Fixa"),
        ("compact", "Compacta"),
    ];
    let mcw = ((inner_w - 3.0 * 8.0) / 4.0).floor();
    for (i, (id, label)) in modes.iter().enumerate() {
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (mcw + 8.0),
            y + 38.0,
            mcw,
            28.0,
            label,
            None,
            cfg.bar.mode == *id,
            Some(Act::SetBarMode((*id).to_string())),
            9.5,
        );
    }
    app.slider(
        painter,
        pm,
        inner_x,
        y + 108.0,
        half_w,
        SliderKind::BarOpacity,
        ((cfg.bar.opacity - 0.3) / 0.7).clamp(0.0, 1.0),
        "Opacidade",
        &format!("{:.0}%", cfg.bar.opacity * 100.0),
    );
    app.slider(
        painter,
        pm,
        inner_x + half_w + 24.0,
        y + 108.0,
        half_w,
        SliderKind::BarRadius,
        (cfg.bar.radius / 24.0).clamp(0.0, 1.0),
        "Arredondamento",
        &format!("{:.0}px", cfg.bar.radius),
    );
    layout_y += bar_h + 12.0;

    /* -------------------------------- dock ------------------------------ */
    let y_box = layout_y + oy;
    // Precompute pinned/add flow positions for sizing.
    let pinned_items: Vec<(String, String)> = cfg
        .dock
        .pinned
        .iter()
        .map(|id| {
            let name = app
                .apps
                .iter()
                .find(|a| &a.id == id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| id.clone());
            (id.clone(), name)
        })
        .collect();
    let apps_list = app.apps.clone();
    let pinned_ids: Vec<String> = pinned_items
        .iter()
        .map(|(id, _)| {
            apps_list
                .iter()
                .find(|a| &a.id == id)
                .or_else(|| crate::apps::find_app(&apps_list, id))
                .or_else(|| crate::apps::find_for_appid(&apps_list, id))
                .map(|a| a.id.clone())
                .unwrap_or_else(|| id.clone())
        })
        .collect();
    let add_items: Vec<(String, String)> = apps_list
        .iter()
        .filter(|a| !pinned_ids.iter().any(|p| p == &a.id))
        .take(14)
        .map(|a| (a.id.clone(), a.name.clone()))
        .collect();

    let chip_h = 26.0f32;
    let chip_gap = 6.0f32;
    let pin_widths: Vec<f32> = pinned_items
        .iter()
        .map(|(_, name)| painter.text_width(name, 9.0) + 24.0)
        .collect();
    let (pin_pos, pin_h) = flow_layout(&pin_widths, inner_w, chip_gap, chip_h);
    let add_widths: Vec<f32> = add_items
        .iter()
        .map(|(_, name)| painter.text_width(name, 9.0) + 24.0)
        .collect();
    let (add_pos, add_h) = flow_layout(&add_widths, inner_w, chip_gap, chip_h);

    let fixed_top = 196.0f32; // header + toggles + auto-hide + sliders
    let pinned_label_y = fixed_top;
    let pinned_y = pinned_label_y + 18.0;
    let add_label_y = pinned_y + pin_h.max(chip_h) + 14.0;
    let add_y = add_label_y + 18.0;
    let dock_h = add_y + add_h.max(chip_h) + 14.0;
    app.section(pm, card_x, y_box, card_w, dock_h, Some("Dock"), painter);

    let bgap = 8.0f32;
    let bw = (inner_w - 3.0 * bgap) / 4.0;
    let toggles: [(&str, bool, Act); 3] = [
        ("Ativado", cfg.dock.enabled, Act::ToggleDock),
        ("Ampliar", cfg.dock.magnify, Act::DockMagnify),
        ("Apps abertos", cfg.dock.show_running, Act::DockShowRunning),
    ];
    for (i, (label, on, action)) in toggles.into_iter().enumerate() {
        if i < 3 {
            app.button(
                painter,
                pm,
                inner_x + i as f32 * (bw + bgap),
                y_box + 36.0,
                bw,
                34.0,
                label,
                None,
                on,
                Some(action),
                9.5,
            );
        }
    }
    // Dock auto-hide mode selector (5 options).
    painter.text_top(pm, inner_x, y_box + 82.0, "Modo de auto-hide", 9.5, pal.dim());
    let modes = ["off", "hover", "fullscreen", "overlay", "below"];
    let mw = (inner_w - 4.0 * 6.0) / 5.0;
    for (i, m) in modes.iter().enumerate() {
        let on = cfg.dock.auto_hide.eq_ignore_ascii_case(m);
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (mw + 6.0),
            y_box + 100.0,
            mw,
            28.0,
            m,
            None,
            on,
            Some(Act::SetDockAutoHide((*m).to_string())),
            9.0,
        );
    }
    app.slider(
        painter,
        pm,
        inner_x,
        y_box + 164.0,
        half_w,
        SliderKind::DockOpacity,
        ((cfg.dock.opacity - 0.3) / 0.7).clamp(0.0, 1.0),
        "Opacidade",
        &format!("{:.0}%", cfg.dock.opacity * 100.0),
    );
    app.slider(
        painter,
        pm,
        inner_x + half_w + 24.0,
        y_box + 164.0,
        half_w,
        SliderKind::DockSize,
        ((cfg.dock.icon_size as f32 - 28.0) / 36.0).clamp(0.0, 1.0),
        "Tamanho dos ícones",
        &format!("{}px", cfg.dock.icon_size),
    );

    painter.text_top(
        pm,
        inner_x,
        y_box + pinned_label_y,
        "Fixados no dock (clique para remover)",
        9.0,
        pal.dim(),
    );
    for (i, (id, name)) in pinned_items.iter().enumerate() {
        let (px, py) = pin_pos[i];
        app.button(
            painter,
            pm,
            inner_x + px,
            y_box + pinned_y + py,
            pin_widths[i],
            chip_h,
            name,
            None,
            true,
            Some(Act::TogglePin(id.clone())),
            9.0,
        );
    }
    painter.text_top(pm, inner_x, y_box + add_label_y, "Adicionar aplicativos ao dock", 9.0, pal.dim());
    for (i, (id, name)) in add_items.iter().enumerate() {
        let (px, py) = add_pos[i];
        app.button(
            painter,
            pm,
            inner_x + px,
            y_box + add_y + py,
            add_widths[i],
            chip_h,
            name,
            None,
            false,
            Some(Act::TogglePin(id.clone())),
            9.0,
        );
    }
    layout_y += dock_h + 12.0;

    /* ------------------------------- ícones ---------------------------- */
    let y_ico = layout_y + oy;
    let ico_h = 162.0f32;
    app.section(pm, card_x, y_ico, card_w, ico_h, Some("Ícones"), painter);
    let icon_opts: [(&str, &str); 5] = [
        ("padrão", "Padrão"),
        ("material", "Material"),
        ("feather", "Feather"),
        ("octicons", "Octicons"),
        ("liquid glass", "Liquid Glass"),
    ];
    let iw = (inner_w - 4.0 * 8.0) / 5.0;
    for (i, (id, label)) in icon_opts.iter().enumerate() {
        let on = app.icon_theme == *id;
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (iw + 8.0),
            y_ico + 38.0,
            iw,
            28.0,
            label,
            None,
            on,
            Some(Act::SetIconTheme((*id).to_string())),
            9.0,
        );
    }
    if app.icon_theme == "liquid glass" {
        // Liquid glass preview: frosted translucent rounded surface.
        let gx = inner_x + 8.0;
        let gy = y_ico + 96.0;
        gradient_round_rect(
            pm,
            gx,
            gy,
            56.0,
            56.0,
            16.0,
            with_alpha_value(pal.primary(), 0.35),
            with_alpha_value(pal.border_strong(), 0.7),
        );
        fill_round_rect(
            pm,
            gx,
            gy,
            56.0,
            56.0,
            16.0,
            with_alpha_value(pal.primary(), 0.10),
        );
        stroke_round_rect(
            pm,
            gx,
            gy,
            56.0,
            56.0,
            16.0,
            1.5,
            with_alpha_value(pal.border_strong(), 0.5),
        );
    }
    layout_y += ico_h + 12.0;

    app.max_scroll[1] = (layout_y - h).max(0.0);
}
