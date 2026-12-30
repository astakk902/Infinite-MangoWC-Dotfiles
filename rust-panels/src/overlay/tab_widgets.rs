//! Widgets tab: bar slots, built-in catalog, installed custom and store.

use super::{Act, OverlayApp};
use crate::draw::{fill_round_rect, Painter};
use crate::ui::*;
use crate::widgets::{self, CustomWidget, WidgetDef};
use tiny_skia::Pixmap;

fn widget_glyph(id: &str, builtins: &[WidgetDef], custom: &[CustomWidget]) -> String {
    if let Some(w) = builtins.iter().find(|w| w.id == id) {
        return w.glyph.to_string();
    }
    if let Some(w) = custom.iter().find(|w| w.id == id) {
        return w.glyph_char().to_string();
    }
    ICON_WIDGETS.to_string()
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let custom = app.core.custom_widgets();
    let builtins = widgets::builtin_catalog();
    let oy = -app.scroll[28];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut layout_y = 8.0f32;

    /* --------------------------- current slots -------------------------- */
    let y = layout_y + oy;
    let slots: [(&str, &str, Vec<String>); 3] = [
        ("Esquerda", "left", cfg.bar.left.clone()),
        ("Centro", "center", cfg.bar.center.clone()),
        ("Direita", "right", cfg.bar.right.clone()),
    ];
    let max_rows = slots.iter().map(|(_, _, v)| v.len()).max().unwrap_or(0).max(1);
    let row_h = 32.0f32;
    let row_gap = 4.0f32;
    let slots_h = 48.0 + max_rows as f32 * (row_h + row_gap) + 8.0;
    app.section(pm, card_x, y, card_w, slots_h, Some("Widgets na barra"), painter);
    let col_gap = 10.0f32;
    let col_w = (inner_w - 2.0 * col_gap) / 3.0;
    for (ci, (label, _slot_id, list)) in slots.iter().enumerate() {
        let cx = inner_x + ci as f32 * (col_w + col_gap);
        painter.text_top(pm, cx + 2.0, y + 34.0, label, 9.0, pal.dim());
        for (ri, id) in list.iter().enumerate() {
            let ry = y + 50.0 + ri as f32 * (row_h + row_gap);
            let idx = app.hits.len();
            let hover = app.hover == Some(idx);
            fill_round_rect(
                pm,
                cx,
                ry,
                col_w,
                row_h,
                9.0,
                if hover { pal.hover() } else { with_alpha_value(pal.surface(), 0.75) },
            );
            let glyph = widget_glyph(id, &builtins, &custom);
            draw_icon_box(painter, pm, cx + 15.0, ry + row_h / 2.0, &glyph, 11.5, pal.primary());
            let name = widgets::widget_display_name(id);
            let shown = fit_text(painter, &name, 9.5, col_w - 52.0);
            painter.text_top(pm, cx + 28.0, ry + 9.0, &shown, 9.5, pal.fg());
            // Whole row cycles the slot.
            app.hit(cx, ry, col_w, row_h, Act::WidgetCycle(id.clone()));
            // Remove button sits above the row hit.
            let xr = cx + col_w - 24.0;
            let xidx = app.hits.len();
            let xhover = app.hover == Some(xidx);
            if xhover {
                fill_round_rect(pm, xr, ry + 5.0, 20.0, 22.0, 6.0, with_alpha_value(pal.error(), 0.25));
            }
            draw_icon_box(painter, pm, xr + 10.0, ry + row_h / 2.0, ICON_CLOSE, 9.5, pal.dim());
            app.hit(xr, ry + 5.0, 20.0, 22.0, Act::WidgetRemove(id.clone()));
        }
        if list.is_empty() {
            painter.text_top(pm, cx + 2.0, y + 54.0, "— vazio —", 8.8, pal.dim());
        }
    }
    painter.text_top(
        pm,
        inner_x,
        y + 34.0 + max_rows as f32 * (row_h + row_gap) - 2.0,
        "Clique em um widget para movê-lo entre esquerda → centro → direita; use ✕ para remover.",
        8.3,
        with_alpha_value(pal.dim(), 0.8),
    );
    layout_y += slots_h + 12.0;

    /* ------------------------------ catalog ----------------------------- */
    let y = layout_y + oy;
    let ccols = 3usize;
    let cgap = 8.0f32;
    let cw = ((inner_w - cgap * (ccols as f32 - 1.0)) / ccols as f32).floor();
    let card_h = 94.0f32;
    let crows = (builtins.len() + ccols - 1) / ccols;
    let cat_h = 42.0 + crows as f32 * (card_h + cgap) + 8.0;
    app.section(pm, card_x, y, card_w, cat_h, Some("Catálogo de widgets prontos"), painter);
    let all_slots = [cfg.bar.left.clone(), cfg.bar.center.clone(), cfg.bar.right.clone()];
    for (i, def) in builtins.iter().enumerate() {
        let col = i % ccols;
        let row = i / ccols;
        let x = inner_x + col as f32 * (cw + cgap);
        let cy = y + 40.0 + row as f32 * (card_h + cgap);
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        draw_card(pm, &pal, x, cy, cw, card_h, 12.0, false, hover);
        fill_round_rect(pm, x + 10.0, cy + 10.0, 28.0, 28.0, 8.0, with_alpha_value(pal.primary(), 0.16));
        let glyph = def.glyph.to_string();
        draw_icon_box(painter, pm, x + 24.0, cy + 24.0, &glyph, 13.0, pal.primary());
        let name = fit_text(painter, &def.name, 10.0, cw - 54.0);
        painter.text_top(pm, x + 44.0, cy + 11.0, &name, 10.0, pal.fg());
        let cat = fit_text(painter, &def.category, 8.0, cw - 54.0);
        painter.text_top(pm, x + 44.0, cy + 25.0, &cat, 8.0, pal.primary());
        text_wrapped(painter, pm, x + 10.0, cy + 44.0, &def.description, 8.2, pal.dim(), cw - 20.0, 2, 11.0);
        let installed = def.installed_in(&all_slots);
        app.button(
            painter,
            pm,
            x + cw - 10.0 - 70.0,
            cy + card_h - 27.0,
            70.0,
            21.0,
            if installed { "Mover" } else { "Adicionar" },
            None,
            installed,
            Some(Act::WidgetAdd(def.id.clone(), def.default_slot.clone())),
            8.2,
        );
    }
    layout_y += cat_h + 12.0;

    /* -------------------------- custom widgets -------------------------- */
    let y = layout_y + oy;
    let crows2 = custom.len().max(1);
    let cust_h = 42.0 + crows2 as f32 * 44.0 + 8.0;
    app.section(pm, card_x, y, card_w, cust_h, Some("Widgets personalizados instalados"), painter);
    if custom.is_empty() {
        painter.text_top(
            pm,
            inner_x,
            y + 48.0,
            "Nenhum widget personalizado instalado ainda. Instale um da loja abaixo.",
            9.5,
            pal.dim(),
        );
    }
    for (i, cwgt) in custom.iter().enumerate() {
        let cy = y + 40.0 + i as f32 * 44.0;
        fill_round_rect(pm, inner_x - 4.0, cy, inner_w + 8.0, 38.0, 9.0, with_alpha_value(pal.surface(), 0.55));
        let glyph = cwgt.glyph_char().to_string();
        draw_icon_box(painter, pm, inner_x + 14.0, cy + 19.0, &glyph, 12.0, pal.primary());
        let name = fit_text(painter, &cwgt.name, 10.0, 240.0);
        painter.text_top(pm, inner_x + 32.0, cy + 5.0, &name, 10.0, pal.fg());
        let desc = fit_text(
            painter,
            &format!("{} · a cada {}s · {}", cwgt.description, cwgt.interval.max(2), cwgt.command),
            8.5,
            inner_w - 140.0,
        );
        painter.text_top(pm, inner_x + 32.0, cy + 20.0, &desc, 8.5, pal.dim());
        app.button(
            painter,
            pm,
            inner_x + inner_w - 80.0,
            cy + 8.0,
            76.0,
            23.0,
            "Remover",
            None,
            false,
            Some(Act::CustomRemove(cwgt.id.clone())),
            8.8,
        );
    }
    layout_y += cust_h + 12.0;

    /* -------------------------------- store ----------------------------- */
    let y = layout_y + oy;
    let store_items = app.store_items.clone();
    let srows = if store_items.is_empty() { 1 } else { (store_items.len() + 1) / 2 };
    let scard_h = 92.0f32;
    let store_h = 44.0 + srows as f32 * (scard_h + 8.0) + 8.0;
    app.section(pm, card_x, y, card_w, store_h, Some("Loja de widgets"), painter);
    app.button(
        painter,
        pm,
        card_x + card_w - 14.0 - 86.0,
        y + 9.0,
        86.0,
        26.0,
        "Atualizar",
        None,
        false,
        Some(Act::StoreRefresh),
        9.0,
    );
    if app.store_loading {
        painter.text_top(pm, inner_x, y + 48.0, "Carregando loja de widgets…", 9.5, pal.dim());
    } else if store_items.is_empty() {
        let msg = if app.store_status.is_empty() {
            "Nenhum widget disponível na loja no momento.".to_string()
        } else {
            app.store_status.clone()
        };
        let shown = fit_text(painter, &msg, 9.5, inner_w - 100.0);
        painter.text_top(pm, inner_x, y + 48.0, &shown, 9.5, pal.dim());
    }
    let sgap = 10.0f32;
    let sw2 = (inner_w - sgap) / 2.0;
    for (i, item) in store_items.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let x = inner_x + col as f32 * (sw2 + sgap);
        let sy = y + 42.0 + row as f32 * (scard_h + 8.0);
        fill_round_rect(pm, x, sy, sw2, scard_h, 12.0, with_alpha_value(pal.surface(), 0.62));
        fill_round_rect(pm, x + 8.0, sy + 8.0, 26.0, 26.0, 7.0, with_alpha_value(pal.primary(), 0.16));
        let glyph = item.glyph_char().to_string();
        draw_icon_box(painter, pm, x + 21.0, sy + 21.0, &glyph, 12.0, pal.primary());
        let name = fit_text(painter, &item.name, 10.5, sw2 - 52.0);
        painter.text_top(pm, x + 40.0, sy + 9.0, &name, 10.5, pal.fg());
        let slot_label = match item.slot.as_str() {
            "left" => "esquerda",
            "center" => "centro",
            _ => "direita",
        };
        painter.text_top(pm, x + 40.0, sy + 24.0, &format!("posição padrão: {slot_label}"), 8.0, pal.dim());
        text_wrapped(painter, pm, x + 10.0, sy + 40.0, &item.description, 8.3, pal.dim(), sw2 - 96.0, 2, 11.0);
        app.button(
            painter,
            pm,
            x + sw2 - 10.0 - 78.0,
            sy + scard_h - 30.0,
            78.0,
            22.0,
            "Instalar",
            None,
            false,
            Some(Act::StoreInstall(item.id.clone(), item.slot.clone())),
            8.8,
        );
    }
    layout_y += store_h + 12.0;

    app.max_scroll[28] = (layout_y - h).max(0.0);
}
