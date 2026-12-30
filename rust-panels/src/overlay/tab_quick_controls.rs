//! Quick Controls tab: compact panel for Bluetooth, WiFi, volume, power.

use super::{Act, OverlayApp};
use crate::draw::{fill_round_rect, Painter};
use crate::ui::*;
use tiny_skia::Pixmap;

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[26];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 18.0;
    let inner_w = card_w - 36.0;
    let mut y = 8.0f32;

    // System state
    let sys = app.core.system.lock().map(|s| s.clone()).unwrap_or_default();

    /* ------------------------ Conectividade ------------------------ */
    let gy = y + oy;
    let gh = 180.0;
    app.section(pm, card_x, gy, card_w, gh, None, painter);
    painter.text_top(pm, inner_x, gy + 14.0, "Conectividade", 12.0, pal.fg());
    painter.text_top(pm, inner_x, gy + 32.0, "Bluetooth, Wi-Fi e rede", 9.0, pal.dim());
    fill_round_rect(pm, inner_x, gy + 50.0, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.07));

    let mut ry = gy + 58.0;

    // Bluetooth
    let icon_cx = inner_x + 18.0;
    let icon_cy = ry + 28.0;
    fill_round_rect(pm, inner_x, ry + 9.0, 36.0, 36.0, 12.0, pal.container_highest());
    draw_icon_box(painter, pm, icon_cx, icon_cy, ICON_BLUETOOTH, 13.0, pal.primary());
    let text_x = inner_x + 48.0;
    painter.text_top(pm, text_x, ry + 12.0, "Bluetooth", 10.5, pal.fg());
    painter.text_top(pm, text_x, ry + 30.0, sys.bt_powered.then_some("Ligado").unwrap_or("Desligado"), 9.0, pal.dim());
    let bt_on = sys.bt_powered;
    app.toggle_control(pm, inner_x + inner_w - 46.0, ry + 16.0, "net.bt", bt_on);
    app.hit(inner_x - 8.0, ry + 2.0, inner_w + 16.0, 54.0, Act::ToggleSetting("net.bt".into()));
    ry += 62.0;

    // Wi-Fi
    let icon_cy = ry + 28.0;
    fill_round_rect(pm, inner_x, ry + 9.0, 36.0, 36.0, 12.0, pal.container_highest());
    draw_icon_box(painter, pm, icon_cx, icon_cy, ICON_WIFI, 13.0, pal.primary());
    painter.text_top(pm, text_x, ry + 12.0, "Wi-Fi", 10.5, pal.fg());
    painter.text_top(pm, text_x, ry + 30.0, sys.wifi.connected.then_some("Conectado").unwrap_or("Desligado"), 9.0, pal.dim());
    let wifi_on = sys.wifi.connected || sys.ethernet;
    app.toggle_control(pm, inner_x + inner_w - 46.0, ry + 16.0, "net.wifi", wifi_on);
    app.hit(inner_x - 8.0, ry + 2.0, inner_w + 16.0, 54.0, Act::ToggleSetting("net.wifi".into()));
    ry += 62.0;

    y += gh + 12.0;

    /* --------------------------- Áudio ---------------------------- */
    let gy = y + oy;
    let gh = 120.0;
    app.section(pm, card_x, gy, card_w, gh, None, painter);
    painter.text_top(pm, inner_x, gy + 14.0, "Áudio", 12.0, pal.fg());
    painter.text_top(pm, inner_x, gy + 32.0, "Volume e saída", 9.0, pal.dim());
    fill_round_rect(pm, inner_x, gy + 50.0, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.07));

    ry = gy + 58.0;
    let icon_cy = ry + 28.0;
    fill_round_rect(pm, inner_x, ry + 9.0, 36.0, 36.0, 12.0, pal.container_highest());
    let vol_glyph = if sys.muted { ICON_MUTE } else if sys.volume == 0 { ICON_MUTE } else { ICON_VOLUME };
    draw_icon_box(painter, pm, icon_cx, icon_cy, vol_glyph, 13.0, pal.primary());
    painter.text_top(pm, text_x, ry + 12.0, "Volume", 10.5, pal.fg());
    painter.text_top(pm, text_x, ry + 30.0, &format!("{}%", sys.volume), 9.0, pal.dim());
    app.toggle_control(pm, inner_x + inner_w - 46.0, ry + 16.0, "audio.mute", !sys.muted);
    app.hit(inner_x - 8.0, ry + 2.0, inner_w + 16.0, 54.0, Act::ToggleSetting("audio.mute".into()));
    ry += 62.0;

    y += gh + 12.0;

    /* -------------------------- Energia --------------------------- */
    let gy = y + oy;
    let gh = 120.0;
    app.section(pm, card_x, gy, card_w, gh, None, painter);
    painter.text_top(pm, inner_x, gy + 14.0, "Energia", 12.0, pal.fg());
    painter.text_top(pm, inner_x, gy + 32.0, "Perfil e bateria", 9.0, pal.dim());
    fill_round_rect(pm, inner_x, gy + 50.0, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.07));

    ry = gy + 58.0;
    let icon_cy = ry + 28.0;
    fill_round_rect(pm, inner_x, ry + 9.0, 36.0, 36.0, 12.0, pal.container_highest());
    let pwr_glyph = match sys.power_mode.as_str() {
        "economy" => ICON_LEAF,
        "performance" => ICON_ROCKET,
        _ => ICON_BOLT,
    };
    draw_icon_box(painter, pm, icon_cx, icon_cy, pwr_glyph, 13.0, pal.primary());
    painter.text_top(pm, text_x, ry + 12.0, "Perfil de energia", 10.5, pal.fg());
    painter.text_top(pm, text_x, ry + 30.0, &sys.power_mode, 9.0, pal.dim());
    // Power mode is a choice, show as segmented buttons
    let modes = [("economy", "Economia"), ("balanced", "Equilibrado"), ("performance", "Desempenho")];
    let n = modes.len() as f32;
    let gap = 6.0f32;
    let avail = inner_w - 48.0;
    let bw = ((avail - gap * (n - 1.0)) / n).floor().max(60.0);
    let by = ry + 48.0;
    for (oi, (id, label)) in modes.iter().enumerate() {
        let on = sys.power_mode.eq_ignore_ascii_case(id);
        app.button(painter, pm, text_x + oi as f32 * (bw + gap), by, bw, 28.0, label, None, on, Some(Act::SetPowerMode((*id).into())), 9.0);
    }
    ry += 62.0;

    y += gh + 12.0;

    /* ------------------------ Bateria ---------------------------- */
    if let Some(bat) = &sys.battery {
        let gy = y + oy;
        let gh = 90.0;
        app.section(pm, card_x, gy, card_w, gh, None, painter);
        painter.text_top(pm, inner_x, gy + 14.0, "Bateria", 12.0, pal.fg());
        fill_round_rect(pm, inner_x, gy + 50.0, inner_w, 1.0, 0.0, with_alpha_value(pal.fg(), 0.07));

        ry = gy + 58.0;
        let icon_cy = ry + 28.0;
        fill_round_rect(pm, inner_x, ry + 9.0, 36.0, 36.0, 12.0, pal.container_highest());
        let bat_glyph = if bat.status.to_lowercase().contains("charg") { ICON_BOLT } else { ICON_BATTERY };
        draw_icon_box(painter, pm, icon_cx, icon_cy, bat_glyph, 13.0, pal.primary());
        painter.text_top(pm, text_x, ry + 12.0, "Bateria", 10.5, pal.fg());
        painter.text_top(pm, text_x, ry + 30.0, &format!("{}% · {}", bat.capacity, bat.status), 9.0, pal.dim());
        y += gh + 12.0;
    }

    app.max_scroll[26] = (y - h + 8.0).max(0.0);
}
