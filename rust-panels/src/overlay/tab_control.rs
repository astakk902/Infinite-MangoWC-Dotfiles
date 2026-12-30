//! Control center tab: quick toggles, sliders, media, weather and power.

use super::{Act, OverlayApp, SliderKind};
use crate::draw::{draw_pixmap_scaled, fill_round_rect, stroke_round_rect, Painter};
use crate::mpris::{self, MprisCmd};
use crate::system;
use crate::ui::*;
use tiny_skia::Pixmap;

struct Tile {
    label: &'static str,
    value: String,
    glyph: &'static str,
    on: bool,
    toggle: bool,
    action: Act,
}

fn icon_btn(
    app: &mut OverlayApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    size: f32,
    glyph: &str,
    active: bool,
    action: Act,
) {
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    let pal = app.pal.clone();
    draw_icon_button(painter, pm, &pal, x, y, size, glyph, active, hover);
    app.hit(x, y, size, size, action);
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let sys = app.core.system.lock().map(|s| s.clone()).unwrap_or_default();
    let track = app.core.mpris.lock().map(|m| m.clone()).unwrap_or_default();
    let weather = app.core.weather.snapshot();
    let oy = -app.scroll[0];
    let pad = 16.0f32;
    let gap = 10.0f32;

    /* ----------------------------- stats row ----------------------------- */
    let stat_w = (w - pad * 2.0 - gap * 3.0) / 4.0;
    let stat_h = 72.0f32;
    let y = 8.0 + oy;

    let bat_frac = sys.battery.as_ref().map(|b| b.capacity as f32 / 100.0);
    let stats: [(&str, String, &str, f32, Act); 4] = [
        (
            "CPU",
            format!("{:.0}%", sys.cpu),
            ICON_COG,
            (sys.cpu / 100.0).clamp(0.0, 1.0),
            Act::Tab(4),
        ),
        (
            "Memória",
            format!(
                "{:.1} / {:.1} GB",
                sys.mem_used_mb as f32 / 1024.0,
                sys.mem_total_mb.max(1) as f32 / 1024.0
            ),
            ICON_SLIDERS,
            (sys.memory_percent / 100.0).clamp(0.0, 1.0),
            Act::Tab(4),
        ),
        (
            "Uptime",
            system::latest_uptime_string(sys.uptime_secs),
            ICON_CLOCK,
            (sys.uptime_secs as f32 / 86400.0).clamp(0.0, 1.0),
            Act::Tab(4),
        ),
        if let Some(b) = &sys.battery {
            (
                "Bateria",
                format!("{}%", b.capacity),
                battery_glyph(b.capacity, b.status.to_lowercase().contains("charg")),
                bat_frac.unwrap_or(0.0),
                Act::Tab(4),
            )
        } else {
            (
                "Energia",
                match cfg.power.mode.as_str() {
                    "economy" => "Economia".to_string(),
                    "performance" => "Performance".to_string(),
                    _ => "Balanceado".to_string(),
                },
                ICON_BOLT,
                0.5,
                Act::Tab(4),
            )
        },
    ];
    for (i, (label, value, glyph, frac, action)) in stats.into_iter().enumerate() {
        let x = pad + i as f32 * (stat_w + gap);
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        draw_card(pm, &pal, x, y, stat_w, stat_h, 20.0, false, hover);
        draw_icon_box(painter, pm, x + 25.0, y + 30.0, glyph, 17.0, pal.primary());
        let shown = fit_text(painter, &value, 14.0, stat_w - 58.0);
        painter.text_top(pm, x + 42.0, y + 13.0, &shown, 14.0, pal.fg());
        painter.text_top(pm, x + 42.0, y + 35.0, label, 9.5, pal.dim());
        draw_progress(pm, &pal, x + 12.0, y + stat_h - 13.0, stat_w - 24.0, 3.0, frac, pal.primary());
        app.hit(x, y, stat_w, stat_h, action);
    }
    let mut layout_y = 8.0 + stat_h + 14.0;

    /* -------------------------- quick toggles ---------------------------- */
    let ctrl_y = layout_y + oy;
    let ctrl_h = 188.0f32;
    app.section(pm, pad, ctrl_y, w - pad * 2.0, ctrl_h, Some("Controles rápidos"), painter);

    let power_now = if sys.power_mode.is_empty() {
        cfg.power.mode.clone()
    } else {
        sys.power_mode.clone()
    };
    let light_now = if sys.light_mode.is_empty() {
        cfg.power.light_mode.clone()
    } else {
        sys.light_mode.clone()
    };
    let power_label = match power_now.as_str() {
        "economy" => "Economia",
        "performance" => "Performance",
        _ => "Balanceado",
    };
    let light_label = match light_now.as_str() {
        "light" => "Leve",
        "ultra" => "Ultra leve",
        _ => "Normal",
    };
    let tiles: Vec<Tile> = vec![
        Tile {
            label: "Wi-Fi",
            value: if sys.wifi.connected {
                sys.wifi.ssid.clone().unwrap_or_else(|| "Conectado".into())
            } else if sys.ethernet {
                "Ethernet".into()
            } else {
                "Desconectado".into()
            },
            glyph: ICON_WIFI,
            on: sys.wifi.connected || sys.ethernet,
            toggle: true,
            action: Act::ToggleWifi,
        },
        Tile {
            label: "Bluetooth",
            value: if sys.bt_powered {
                if sys.bt_connected > 0 {
                    format!("{} conectado(s)", sys.bt_connected)
                } else {
                    "Ligado".into()
                }
            } else {
                "Desligado".into()
            },
            glyph: ICON_BLUETOOTH,
            on: sys.bt_powered,
            toggle: true,
            action: Act::ToggleBt,
        },
        Tile {
            label: "Microfone",
            value: if sys.mic_muted { "Mudo".into() } else { "Ativo".into() },
            glyph: if sys.mic_muted { ICON_MIC_OFF } else { ICON_MIC },
            on: !sys.mic_muted,
            toggle: true,
            action: Act::ToggleMic,
        },
        Tile {
            label: "Som",
            value: if sys.muted { "Mudo".into() } else { format!("{}%", sys.volume) },
            glyph: if sys.muted || sys.volume == 0 { ICON_MUTE } else { ICON_VOLUME },
            on: !sys.muted && sys.volume > 0,
            toggle: true,
            action: Act::ToggleMute,
        },
        Tile {
            label: "Modo de energia",
            value: format!("{power_label} · alternar"),
            glyph: ICON_BOLT,
            on: power_now == "performance",
            toggle: false,
            action: Act::CyclePower,
        },
        Tile {
            label: "Modo leve",
            value: format!("{light_label} · alternar"),
            glyph: ICON_LEAF,
            on: light_now == "ultra",
            toggle: false,
            action: Act::CycleLight,
        },
    ];
    let inner_x = pad + 14.0;
    let inner_w = w - pad * 2.0 - 28.0;
    let tile_gap = 10.0f32;
    let tile_w = (inner_w - tile_gap * 2.0) / 3.0;
    let tile_h = 62.0f32;
    for (i, tile) in tiles.iter().enumerate() {
        let row = i / 3;
        let col = i % 3;
        let tx = inner_x + col as f32 * (tile_w + tile_gap);
        let ty = ctrl_y + 36.0 + row as f32 * (tile_h + 10.0);
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        draw_card(pm, &pal, tx, ty, tile_w, tile_h, 20.0, false, hover);
        let icon_col = if tile.on { pal.primary() } else { pal.dim() };
        draw_icon_box(painter, pm, tx + 26.0, ty + tile_h / 2.0, tile.glyph, 16.0, icon_col);
        let max_tw = tile_w - 48.0 - if tile.toggle { 54.0 } else { 26.0 };
        let shown = fit_text(painter, &tile.value, 9.5, max_tw.max(20.0));
        painter.text_top(pm, tx + 46.0, ty + 14.0, tile.label, 10.5, pal.fg());
        painter.text_top(pm, tx + 46.0, ty + 32.0, &shown, 9.0, if tile.on { pal.primary() } else { pal.dim() });
        if tile.toggle {
            app.toggle_control(pm, tx + tile_w - 56.0, ty + tile_h / 2.0 - 12.0, tile.label, tile.on);
        } else {
            draw_icon_box(painter, pm, tx + tile_w - 22.0, ty + tile_h / 2.0, ICON_FORWARD, 11.0, pal.dim());
        }
        app.hit(tx, ty, tile_w, tile_h, tile.action.clone());
    }
    layout_y += ctrl_h + 14.0;

    /* ------------------------ sliders + now playing ---------------------- */
    let row_h = 162.0f32;
    let row_y = layout_y + oy;
    let avail = w - pad * 2.0;
    let lw = ((avail - 14.0) * 0.54).floor();
    let rw = avail - 14.0 - lw;

    // Sliders card.
    app.section(pm, pad, row_y, lw, row_h, Some("Áudio e brilho"), painter);
    let sx = pad + 16.0;
    let sw = lw - 32.0;
    let vol_text = if sys.muted { "Mudo".to_string() } else { format!("{}%", sys.volume) };
    app.slider(
        painter,
        pm,
        sx,
        row_y + 58.0,
        sw,
        SliderKind::Volume,
        sys.volume as f32 / 100.0,
        "Volume",
        &vol_text,
    );
    let bright = sys.brightness.or_else(system::read_brightness);
    let (b_frac, b_text) = match bright {
        Some(v) => (v as f32 / 100.0, format!("{v}%")),
        None => (0.0, "N/D".to_string()),
    };
    app.slider(
        painter,
        pm,
        sx,
        row_y + 122.0,
        sw,
        SliderKind::Brightness,
        b_frac,
        "Brilho",
        &b_text,
    );

    // Media card.
    let mx = pad + lw + 14.0;
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_card(pm, &pal, mx, row_y, rw, row_h, 20.0, false, hover);
    app.hit(mx, row_y, rw, row_h, Act::Tab(1));
    painter.text_top(pm, mx + 14.0, row_y + 14.0, "Reproduzindo agora", 11.0, pal.dim());
    if track.has_track() {
        let cov = app.core.cover(76);
        let cx = mx + 14.0;
        let cy = row_y + 40.0;
        if let Some(c) = cov {
            draw_pixmap_scaled(pm, &c, cx, cy, 76.0, 76.0, 1.0);
        } else {
            fill_round_rect(pm, cx, cy, 76.0, 76.0, 12.0, pal.soft());
            draw_icon_box(painter, pm, cx + 38.0, cy + 38.0, ICON_MUSIC, 22.0, pal.primary());
        }
        let tx = mx + 102.0;
        let tw = rw - 116.0;
        let title = fit_text(
            painter,
            if track.title.is_empty() { "Desconhecido" } else { &track.title },
            12.0,
            tw,
        );
        painter.text_top(pm, tx, row_y + 38.0, &title, 12.0, pal.fg());
        let artist_src = if track.artist.is_empty() { track.player_name() } else { track.artist.clone() };
        let artist = fit_text(painter, &artist_src, 10.0, tw);
        painter.text_top(pm, tx, row_y + 56.0, &artist, 10.0, pal.dim());
        let album = fit_text(painter, &track.album, 9.0, tw);
        if !album.is_empty() {
            painter.text_top(pm, tx, row_y + 72.0, &album, 9.0, pal.dim());
        }
        // Small progress slider.
        app.slider(
            painter,
            pm,
            tx,
            row_y + 94.0,
            tw,
            SliderKind::Progress,
            track.progress(),
            "",
            "",
        );
        let by = row_y + 112.0;
        icon_btn(app, painter, pm, tx, by, 30.0, ICON_PREV, false, Act::PrevTrack);
        icon_btn(
            app,
            painter,
            pm,
            tx + 36.0,
            by,
            30.0,
            if track.is_playing() { ICON_PAUSE } else { ICON_PLAY },
            true,
            Act::PlayPause,
        );
        icon_btn(app, painter, pm, tx + 72.0, by, 30.0, ICON_NEXT, false, Act::NextTrack);
        let _ = mpris::format_time(track.position_now_us());
        let _ = MprisCmd::PlayPause;
    } else {
        draw_icon_box(painter, pm, mx + 46.0, row_y + 94.0, ICON_MUSIC, 28.0, pal.dim());
        painter.text_top(pm, mx + 76.0, row_y + 72.0, "Nada tocando", 12.0, pal.fg());
        painter.text_top(pm, mx + 76.0, row_y + 92.0, "Abra o player para ver letras e EQ", 9.0, pal.dim());
    }
    layout_y += row_h + 14.0;

    /* ------------------------------ weather ------------------------------ */
    let wy = layout_y + oy;
    let wh = 116.0f32;
    let idx = app.hits.len();
    let hover = app.hover == Some(idx);
    draw_card(pm, &pal, pad, wy, w - pad * 2.0, wh, 20.0, false, hover);
    draw_icon_box(painter, pm, pad + 36.0, wy + 48.0, weather_glyph(weather.code), 34.0, pal.primary());
    painter.text_top(
        pm,
        pad + 74.0,
        wy + 18.0,
        &format!("{:.0}°C", weather.temp_c),
        26.0,
        pal.fg(),
    );
    let desc = if weather.description.is_empty() {
        if weather.fetched_epoch == 0 {
            "Clima carregando…"
        } else {
            "—"
        }
    } else {
        &weather.description
    };
    painter.text_top(pm, pad + 74.0, wy + 54.0, desc, 11.0, pal.fg());
    painter.text_top(
        pm,
        pad + 74.0,
        wy + 73.0,
        &format!(
            "Sensação {:.0}°C · Umidade {}% · Vento {:.0} km/h",
            weather.feels_c, weather.humidity, weather.wind_kmh
        ),
        9.0,
        pal.dim(),
    );
    let city = if weather.city.is_empty() {
        if weather.fetched_epoch == 0 {
            "Detectando localização…"
        } else {
            "Localização atual"
        }
    } else {
        &weather.city
    };
    painter.text_top(pm, pad + 74.0, wy + 90.0, city, 9.0, pal.primary());

    // Next 3 days preview on the right.
    let day_x0 = pad + (w - pad * 2.0) * 0.48;
    let day_w = (w - pad * 2.0 - (day_x0 - pad) - 14.0) / 3.0;
    for (i, d) in weather.days.iter().take(3).enumerate() {
        let dx = day_x0 + i as f32 * day_w;
        let wd = crate::weather::weekday_pt(&d.date);
        let short: String = wd.chars().take(3).collect();
        draw_text_center(painter, pm, dx + day_w / 2.0 - 4.0, wy + 24.0, &short, 9.5, pal.dim());
        draw_icon_box(
            painter,
            pm,
            dx + day_w / 2.0 - 4.0,
            wy + 48.0,
            weather_glyph(d.code),
            17.0,
            pal.primary(),
        );
        draw_text_center(
            painter,
            pm,
            dx + day_w / 2.0 - 4.0,
            wy + 68.0,
            &format!("{:.0}° / {:.0}°", d.max_c, d.min_c),
            10.0,
            pal.fg(),
        );
        draw_text_center(
            painter,
            pm,
            dx + day_w / 2.0 - 4.0,
            wy + 86.0,
            &format!("sens {:.0}°", d.feels_max_c),
            8.5,
            pal.dim(),
        );
    }
    if weather.days.is_empty() {
        draw_text_right(
            painter,
            pm,
            w - pad - 16.0,
            wy + 46.0,
            "Previsão semanal na aba Música →",
            9.5,
            pal.dim(),
        );
    }
    app.hit(pad, wy, w - pad * 2.0, wh, Act::Tab(1));
    layout_y += wh + 14.0;

    /* ------------------------------- power ------------------------------- */
    let py = layout_y + oy;
    let bw = (avail - 3.0 * gap) / 4.0;
    let actions: [(&str, &str, &str, &str); 4] = [
        ("lock", "Bloquear", ICON_LOCK, "lock"),
        ("suspend", "Suspender", ICON_MOON, "suspend"),
        ("reboot", "Reiniciar", ICON_FORWARD, "reboot"),
        ("poweroff", "Desligar", ICON_POWER, "poweroff"),
    ];
    for (i, (id, label, glyph, act)) in actions.iter().enumerate() {
        let mut text = label.to_string();
        let mut active = false;
        if id != &"lock" && id != &"suspend" && app.confirm_power.as_deref() == Some(*id) {
            text = "Confirmar?".to_string();
            active = true;
        }
        app.button(
            painter,
            pm,
            pad + i as f32 * (bw + gap),
            py,
            bw,
            40.0,
            &text,
            Some(glyph),
            active,
            Some(Act::PowerAction(act.to_string())),
            11.0,
        );
    }
    layout_y += 40.0 + 10.0;

    app.max_scroll[0] = (layout_y - h).max(0.0);
    let _ = stroke_round_rect;
}
