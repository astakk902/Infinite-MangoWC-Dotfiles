//! Dock tab: dock customization (enabled, auto-hide mode, pinned apps,
//! opacity and icon size).

use super::{Act, OverlayApp, SliderKind};
use crate::draw::Painter;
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
    let oy = -app.scroll[4];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let half_w = (inner_w - 24.0) / 2.0;
    let mut layout_y = 8.0f32;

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

    let fixed_top = 136.0f32; // header + toggles + sliders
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
    painter.text_top(pm, inner_x, y_box + 78.0, "Modo de auto-hide", 9.5, pal.dim());
    let modes = ["off", "hover", "fullscreen", "overlay", "below"];
    for (i, m) in modes.iter().enumerate() {
        let on = cfg.dock.auto_hide.eq_ignore_ascii_case(m);
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (bw + bgap),
            y_box + 96.0,
            bw,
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
        y_box + 110.0,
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
        y_box + 110.0,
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
    app.max_scroll[4] = (layout_y - h).max(0.0);
}
