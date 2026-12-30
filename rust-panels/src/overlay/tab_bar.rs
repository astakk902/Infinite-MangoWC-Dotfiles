//! Bar tab: bar modes, opacity, radius and exclusive zone configuration.

use super::{Act, OverlayApp, SliderKind};
use crate::draw::Painter;
use tiny_skia::Pixmap;

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    if !app.apps_loaded {
        app.ensure_apps();
    }
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[3];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let half_w = (inner_w - 24.0) / 2.0;
    let mut layout_y = 8.0f32;

    /* bar section */
    let y = layout_y + oy;
    let bar_h = 242.0f32;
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
    // Exclusive zone: toggle + percentage buttons.
    painter.text_top(pm, inner_x, y + 150.0, "Zona exclusiva", 9.5, pal.dim());
    app.button(
        painter,
        pm,
        inner_x,
        y + 166.0,
        inner_w,
        28.0,
        if cfg.bar.zone_enabled { "Desativar zona" } else { "Ativar zona" },
        None,
        cfg.bar.zone_enabled,
        Some(Act::SetBarZone(!cfg.bar.zone_enabled)),
        9.0,
    );
    let pw = ((inner_w - 24.0) / 4.0).floor();
    for (i, &p) in [25.0f32, 50.0, 75.0, 100.0].iter().enumerate() {
        let on = (cfg.bar.zone_pct - p).abs() < 0.01;
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (pw + 6.0),
            y + 202.0,
            pw,
            28.0,
            &format!("{}%", p as u32),
            None,
            on,
            Some(Act::SetBarZonePct(p)),
            9.0,
        );
    }
    layout_y += bar_h + 12.0;
    app.max_scroll[3] = (layout_y - h).max(0.0);
}
