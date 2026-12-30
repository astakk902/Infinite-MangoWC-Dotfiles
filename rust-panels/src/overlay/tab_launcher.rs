//! Launcher tab: configuration for the standalone `infinite-launcher` app.
//!
//! The launcher itself lives in its own binary (and layer surface) so it can
//! open instantly from the bar/shortcut without touching the settings panel.

use super::{Act, Focus, OverlayApp};
use crate::draw::Painter;
use crate::ui::*;
use tiny_skia::Pixmap;

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[10];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut layout_y = 8.0f32;

    /* --------------------------- open launcher -------------------------- */
    let y_open = layout_y + oy;
    let open_h = 92.0f32;
    app.section(pm, card_x, y_open, card_w, open_h, Some("Launcher externo"), painter);
    painter.text_top(
        pm,
        inner_x,
        y_open + 32.0,
        "Aplicativo independente, aberto pelo primeiro ícone da barra ou por Super+D.",
        9.5,
        pal.dim(),
    );
    app.button(
        painter,
        pm,
        inner_x,
        y_open + 50.0,
        176.0,
        30.0,
        "Abrir launcher",
        Some(ICON_LAUNCHER),
        true,
        Some(Act::OpenLauncher),
        10.0,
    );
    draw_text_right(
        painter,
        pm,
        inner_x + inner_w,
        y_open + 60.0,
        "infinite-launcher",
        9.0,
        pal.dim(),
    );
    layout_y += open_h + 12.0;

    /* ------------------------------ layouts ----------------------------- */
    let y_lay = layout_y + oy;
    let lay_h = 88.0f32;
    app.section(pm, card_x, y_lay, card_w, lay_h, Some("Layout"), painter);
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
            inner_x + i as f32 * (lw + lgap),
            y_lay + 40.0,
            lw,
            34.0,
            label,
            Some(icon),
            cfg.launcher.layout == *id,
            Some(Act::SetLayout((*id).to_string())),
            9.5,
        );
    }
    layout_y += lay_h + 12.0;

    /* ------------------------------- icons ------------------------------ */
    let y_ico = layout_y + oy;
    let ico_h = 82.0f32;
    app.section(pm, card_x, y_ico, card_w, ico_h, Some("Ícones do launcher"), painter);
    let icon_opts: [(&str, &str); 5] = [
        ("padrão", "Padrão"),
        ("material", "Material"),
        ("feather", "Feather"),
        ("octicons", "Octicons"),
        ("liquid glass", "Liquid Glass"),
    ];
    let iw = ((inner_w - 4.0 * 8.0) / 5.0).floor();
    for (i, (id, label)) in icon_opts.iter().enumerate() {
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (iw + 8.0),
            y_ico + 38.0,
            iw,
            30.0,
            label,
            None,
            cfg.launcher.icon_theme == *id,
            Some(Act::SetIconTheme((*id).to_string())),
            9.0,
        );
    }
    layout_y += ico_h + 12.0;

    /* ---------------------------- behavior ------------------------------ */
    let y_beh = layout_y + oy;
    let beh_h = 132.0f32;
    app.section(pm, card_x, y_beh, card_w, beh_h, Some("Comportamento"), painter);
    let bgap = 10.0f32;
    let bw = (inner_w - bgap) / 2.0;
    app.button(
        painter,
        pm,
        inner_x,
        y_beh + 38.0,
        bw,
        32.0,
        "Fechar ao abrir um aplicativo",
        None,
        cfg.launcher.close_on_launch,
        Some(Act::SetLauncherOpt(
            "close_on_launch".into(),
            !cfg.launcher.close_on_launch,
        )),
        9.5,
    );
    app.button(
        painter,
        pm,
        inner_x + bw + bgap,
        y_beh + 38.0,
        bw,
        32.0,
        "Mostrar descrições",
        None,
        cfg.launcher.show_descriptions,
        Some(Act::SetLauncherOpt(
            "show_descriptions".into(),
            !cfg.launcher.show_descriptions,
        )),
        9.5,
    );
    painter.text_top(
        pm,
        inner_x,
        y_beh + 86.0,
        "Terminal padrão (pressione Enter para salvar)",
        9.0,
        pal.dim(),
    );
    let term_text = if app.focus == Focus::LauncherTerminal {
        app.search.clone()
    } else {
        cfg.launcher.terminal.clone()
    };
    app.field(
        painter,
        pm,
        inner_x,
        y_beh + 102.0,
        260.0,
        26.0,
        &term_text,
        "foot",
        Focus::LauncherTerminal,
        false,
    );
    layout_y += beh_h + 12.0;

    /* ----------------------------- shortcuts ---------------------------- */
    let y_kb = layout_y + oy;
    let kb_h = 68.0f32;
    app.section(pm, card_x, y_kb, card_w, kb_h, Some("Atalhos do launcher"), painter);
    painter.text_top(
        pm,
        inner_x,
        y_kb + 32.0,
        "Setas: navegar  •  Enter: abrir  •  Esc: fechar  •  Tab: categoria  •  PageUp/PageDown: rolar",
        9.5,
        pal.dim(),
    );
    layout_y += kb_h + 12.0;

    app.max_scroll[10] = (layout_y - h).max(0.0);
}
