//! System tab: information, power modes, light modes and system actions.

use super::{Act, OverlayApp};
use crate::draw::Painter;
use crate::system::{self, LIGHT_MODES, POWER_MODES};
use crate::ui::*;
use tiny_skia::Pixmap;

fn shell_rss_mb() -> f32 {
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("VmRSS:") {
                let kb: f32 = v
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(0.0);
                return kb / 1024.0;
            }
        }
    }
    0.0
}

#[allow(clippy::too_many_arguments)]
fn modes_section(
    app: &mut OverlayApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    modes: &[(&str, &str, &str)],
    current: &str,
    light: bool,
) -> f32 {
    let pal = app.pal.clone();
    let card_h = 146.0f32;
    app.section(pm, x, y, w, card_h, Some(title), painter);
    let gap = 10.0f32;
    let mw = (w - 28.0 - gap * (modes.len() as f32 - 1.0)) / modes.len() as f32;
    let mh = 88.0f32;
    for (i, (id, name, desc)) in modes.iter().enumerate() {
        let mx = x + 14.0 + i as f32 * (mw + gap);
        let my = y + 42.0;
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        let active = current == *id;
        draw_card(pm, &pal, mx, my, mw, mh, 14.0, active, hover && !active);
        let glyph = if light {
            match *id {
                "normal" => ICON_SUN,
                "light" => ICON_LEAF,
                _ => ICON_ROCKET,
            }
        } else {
            match *id {
                "economy" => ICON_LEAF,
                "performance" => ICON_ROCKET,
                _ => ICON_BOLT,
            }
        };
        draw_icon_box(painter, pm, mx + 24.0, my + 26.0, glyph, 18.0, if active { pal.primary() } else { pal.dim() });
        painter.text_top(pm, mx + 44.0, my + 18.0, name, 12.0, pal.fg());
        if active {
            draw_icon_box(painter, pm, mx + mw - 20.0, my + 25.0, ICON_CHECK, 11.0, pal.primary());
        }
        text_wrapped(painter, pm, mx + 14.0, my + 44.0, desc, 8.8, pal.dim(), mw - 28.0, 2, 13.0);
        let action = if light {
            Act::LightMode((*id).to_string())
        } else {
            Act::PowerMode((*id).to_string())
        };
        app.hit(mx, my, mw, mh, action);
    }
    card_h
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let sys = app.core.system.lock().map(|s| s.clone()).unwrap_or_default();
    let oy = -app.scroll[29];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut layout_y = 8.0f32;

    /* ------------------------------- info ------------------------------- */
    let y = layout_y + oy;
    let power_now = if sys.power_mode.is_empty() { cfg.power.mode.clone() } else { sys.power_mode.clone() };
    let light_now = if sys.light_mode.is_empty() { cfg.power.light_mode.clone() } else { sys.light_mode.clone() };
    let power_name = POWER_MODES
        .iter()
        .find(|(id, _, _)| *id == power_now)
        .map(|(_, n, _)| *n)
        .unwrap_or("Balanceado");
    let light_name = LIGHT_MODES
        .iter()
        .find(|(id, _, _)| *id == light_now)
        .map(|(_, n, _)| *n)
        .unwrap_or("Normal");
    let bat_txt = match &sys.battery {
        Some(b) => format!("{}% · {}", b.capacity, if b.status.is_empty() { "—" } else { &b.status }),
        None => "Sem bateria".to_string(),
    };
    let info: Vec<(&str, String)> = vec![
        ("Host", sys.hostname.clone()),
        ("Usuário", sys.user.clone()),
        ("Sistema", sys.os_name.clone()),
        ("Kernel", sys.kernel.clone()),
        ("Processador", sys.cpu_model.clone()),
        ("Uptime", system::latest_uptime_string(sys.uptime_secs)),
        ("Carga (1m)", format!("{:.2}", sys.load1)),
        (
            "Memória",
            format!(
                "{:.1} / {:.1} GB ({:.0}%)",
                sys.mem_used_mb as f32 / 1024.0,
                sys.mem_total_mb.max(1) as f32 / 1024.0,
                sys.memory_percent
            ),
        ),
        ("Swap", format!("{} MB", sys.swap_used_mb)),
        ("Bateria", bat_txt),
        ("Modo de energia", power_name.to_string()),
        ("Modo leve", light_name.to_string()),
        ("RAM do shell", format!("{:.1} MB", shell_rss_mb())),
    ];
    let cols = 2usize;
    let rows = (info.len() + cols - 1) / cols;
    let info_h = 42.0 + rows as f32 * 27.0 + 8.0;
    app.section(pm, card_x, y, card_w, info_h, Some("Informações do sistema"), painter);
    let col_gap = 16.0f32;
    let col_w = (inner_w - col_gap) / 2.0;
    for (i, (label, value)) in info.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let cx = inner_x + col as f32 * (col_w + col_gap);
        let cy = y + 38.0 + row as f32 * 27.0;
        if row % 2 == 0 && i < cols {
            let _ = cy;
        }
        painter.text_top(pm, cx, cy, label, 9.0, pal.dim());
        let shown = fit_text(painter, value, 9.8, col_w - 104.0);
        draw_text_right(painter, pm, cx + col_w, cy - 0.5, &shown, 9.8, pal.fg());
    }
    layout_y += info_h + 12.0;

    /* ---------------------------- power modes --------------------------- */
    let y = layout_y + oy;
    let mh = modes_section(app, painter, pm, card_x, y, card_w, "Modo de energia", POWER_MODES, &power_now, false);
    layout_y += mh + 12.0;

    /* ---------------------------- light modes --------------------------- */
    let y = layout_y + oy;
    let mh = modes_section(app, painter, pm, card_x, y, card_w, "Modo leve e ultra leve", LIGHT_MODES, &light_now, true);
    layout_y += mh + 12.0;

    /* ------------------------------ actions ----------------------------- */
    let y = layout_y + oy;
    let act_h = 142.0f32;
    app.section(pm, card_x, y, card_w, act_h, Some("Ações do sistema"), painter);
    let gap = 8.0f32;
    let bw = (inner_w - 2.0 * gap) / 3.0;
    let row1: [(&str, &str, Act); 3] = [
        ("Recarregar config", ICON_COG, Act::ReloadConfig),
        ("Instalar / atualizar", ICON_TERMINAL, Act::OpenInstaller),
        ("Bloquear tela", ICON_LOCK, Act::Lock),
    ];
    for (i, (label, icon, action)) in row1.into_iter().enumerate() {
        app.button(painter, pm, inner_x + i as f32 * (bw + gap), y + 40.0, bw, 38.0, label, Some(icon), false, Some(action), 10.0);
    }
    let row2: [(&str, &str, &str, &str, &str); 3] = [
        ("suspend", "Suspender", ICON_MOON, "suspend", ""),
        ("reboot", "Reiniciar", ICON_FORWARD, "reboot", ""),
        ("poweroff", "Desligar", ICON_POWER, "poweroff", ""),
    ];
    for (i, (id, label, icon, act, _)) in row2.into_iter().enumerate() {
        let confirm = matches!(id, "reboot" | "poweroff") && app.confirm_power.as_deref() == Some(id);
        app.button(
            painter,
            pm,
            inner_x + i as f32 * (bw + gap),
            y + 88.0,
            bw,
            38.0,
            if confirm { "Confirmar?" } else { label },
            Some(icon),
            confirm,
            Some(Act::PowerAction(act.to_string())),
            10.0,
        );
    }
    layout_y += act_h + 12.0;

    app.max_scroll[29] = (layout_y - h).max(0.0);
}
