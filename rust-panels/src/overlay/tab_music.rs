//! Music tab: player, lyrics, equalizer, wallpapers and weekly forecast.

use super::{Act, Focus, OverlayApp, SliderKind};
use crate::draw::{draw_pixmap_scaled, fill_round_rect, stroke_round_rect, Painter};
use crate::equalizer::{preset_by_id, EQ_PRESETS};
use crate::mpris;
use crate::ui::*;
use tiny_skia::{Color, Pixmap};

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
    let track = app.core.mpris.lock().map(|m| m.clone()).unwrap_or_default();
    let lyrics = app.core.lyrics();
    let weather = app.core.weather.snapshot();
    let oy = -app.scroll[26];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;

    /* --------------------------- now playing ---------------------------- */
    let now_y = 8.0 + oy;
    let now_h = 256.0f32;
    draw_card(pm, &pal, card_x, now_y, card_w, now_h, 20.0, false, false);

    let cover_size = 158.0f32;
    let cx = card_x + 16.0;
    let cy = now_y + 16.0;
    if track.has_track() {
        if let Some(c) = app.core.cover(cover_size as u32) {
            draw_pixmap_scaled(pm, &c, cx, cy, cover_size, cover_size, 1.0);
        } else {
            fill_round_rect(pm, cx, cy, cover_size, cover_size, 14.0, pal.soft());
            draw_icon_box(painter, pm, cx + cover_size / 2.0, cy + cover_size / 2.0, ICON_MUSIC, 44.0, pal.primary());
        }
    } else {
        fill_round_rect(pm, cx, cy, cover_size, cover_size, 14.0, pal.soft());
        draw_icon_box(painter, pm, cx + cover_size / 2.0, cy + cover_size / 2.0, ICON_MUSIC, 44.0, pal.dim());
    }

    let lyrics_w = if card_w > 700.0 { 286.0 } else { 222.0 };
    let lyrics_x = card_x + card_w - 16.0 - lyrics_w;
    let ix = cx + cover_size + 16.0;
    let info_w = (lyrics_x - 14.0 - ix).max(150.0);

    if track.has_track() {
        let title = if track.title.is_empty() { "Desconhecido" } else { &track.title };
        let shown_title = fit_text(painter, title, 17.0, info_w);
        painter.text_top(pm, ix, now_y + 20.0, &shown_title, 17.0, pal.fg());
        let artist = if track.artist.is_empty() { track.player_name() } else { track.artist.clone() };
        let shown_artist = fit_text(painter, &artist, 11.5, info_w);
        painter.text_top(pm, ix, now_y + 46.0, &shown_artist, 11.5, pal.primary());
        let album = fit_text(painter, &track.album, 9.5, info_w);
        if !album.is_empty() {
            painter.text_top(pm, ix, now_y + 65.0, &album, 9.5, pal.dim());
        }
        let pos = track.position_now_us();
        draw_text_right(
            painter,
            pm,
            ix + info_w,
            now_y + 84.0,
            &format!("{} / {}", mpris::format_time(pos), mpris::format_time(track.length_us)),
            9.0,
            pal.dim(),
        );
        app.slider(
            painter,
            pm,
            ix,
            now_y + 106.0,
            info_w,
            SliderKind::Progress,
            track.progress(),
            "",
            "",
        );
        let info_cx = ix + info_w / 2.0;
        let ctrl_y = now_y + 142.0;
        icon_btn(app, painter, pm, info_cx - 68.0, ctrl_y, 40.0, ICON_PREV, false, Act::PrevTrack);
        icon_btn(
            app,
            painter,
            pm,
            info_cx - 23.0,
            ctrl_y - 3.0,
            46.0,
            if track.is_playing() { ICON_PAUSE } else { ICON_PLAY },
            true,
            Act::PlayPause,
        );
        icon_btn(app, painter, pm, info_cx + 28.0, ctrl_y, 40.0, ICON_NEXT, false, Act::NextTrack);
        // Volume row.
        let vol = track.volume.clamp(0.0, 1.0);
        let vol_glyph = if vol <= 0.01 { ICON_MUTE } else { ICON_VOLUME };
        draw_icon_box(painter, pm, ix + 8.0, now_y + 224.0, vol_glyph, 12.5, pal.dim());
        app.slider(
            painter,
            pm,
            ix + 26.0,
            now_y + 216.0,
            (info_w - 26.0).max(20.0),
            SliderKind::MusicVolume,
            vol,
            "",
            "",
        );
    } else {
        painter.text_top(pm, ix, now_y + 46.0, "Nenhuma música tocando", 16.0, pal.fg());
        painter.text_top(pm, ix, now_y + 74.0, "Abra um player compatível com MPRIS", 10.5, pal.dim());
        painter.text_top(pm, ix, now_y + 96.0, "Spotify, Lollypop, Rhythmbox, mpv…", 9.5, pal.dim());
    }

    // Lyrics box.
    let lb_y = now_y + 16.0;
    let lb_h = now_h - 32.0;
    fill_round_rect(pm, lyrics_x, lb_y, lyrics_w, lb_h, 12.0, with_alpha_value(pal.surface(), 0.72));
    stroke_round_rect(pm, lyrics_x + 0.5, lb_y + 0.5, lyrics_w - 1.0, lb_h - 1.0, 12.0, 1.0, pal.border());
    painter.text_top(pm, lyrics_x + 14.0, lb_y + 12.0, "LETRA", 8.5, pal.dim());
    let max_lw = lyrics_w - 28.0;
    let pos = track.position_now_us();
    if !track.has_track() {
        draw_icon_box(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0 - 10.0, ICON_MUSIC, 22.0, with_alpha_value(pal.dim(), 0.6));
        draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0 + 12.0, "Sem letra", 10.0, pal.dim());
    } else if lyrics.loading {
        draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0, "Carregando letra…", 10.5, pal.dim());
    } else if lyrics.instrumental {
        draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0, "♪ Instrumental ♪", 12.0, pal.primary());
    } else if lyrics.synced && !lyrics.lines.is_empty() {
        match lyrics.current(pos) {
            Some((idx, _, _)) => {
                if let Some(prev) = idx.checked_sub(1).and_then(|i| lyrics.lines.get(i)) {
                    let t = fit_text(painter, prev.text.trim(), 10.0, max_lw);
                    painter.text_top(pm, lyrics_x + 14.0, lb_y + 42.0, &t, 10.0, with_alpha_value(pal.dim(), 0.85));
                }
                let cur_text = lyrics.lines[idx].text.trim();
                let end = text_wrapped(
                    painter,
                    pm,
                    lyrics_x + 14.0,
                    lb_y + 70.0,
                    cur_text,
                    13.0,
                    pal.primary(),
                    max_lw,
                    3,
                    18.0,
                );
                let mut ny = end + 8.0;
                for j in 1..=2 {
                    if let Some(next) = lyrics.lines.get(idx + j) {
                        let inner_alpha = if j == 1 { 0.85 } else { 0.55 };
                        let t = fit_text(painter, next.text.trim(), if j == 1 { 10.5 } else { 9.5 }, max_lw);
                        painter.text_top(
                            pm,
                            lyrics_x + 14.0,
                            ny,
                            &t,
                            if j == 1 { 10.5 } else { 9.5 },
                            with_alpha_value(pal.dim(), inner_alpha),
                        );
                        ny += if j == 1 { 24.0 } else { 20.0 };
                    }
                }
            }
            None => {
                if let Some(first) = lyrics.lines.first() {
                    let t = fit_text(painter, first.text.trim(), 11.0, max_lw);
                    draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0, &t, 11.0, pal.dim());
                }
            }
        }
    } else if !lyrics.plain.is_empty() {
        let mut ly = lb_y + 42.0;
        for line in lyrics.plain.iter().take(6) {
            if ly > lb_y + lb_h - 22.0 {
                break;
            }
            let t = fit_text(painter, line.trim(), 10.0, max_lw);
            painter.text_top(pm, lyrics_x + 14.0, ly, &t, 10.0, pal.fg());
            ly += 21.0;
        }
    } else if lyrics.error.is_some() {
        draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0, "Letra não encontrada", 10.0, pal.dim());
    } else {
        draw_text_center(painter, pm, lyrics_x + lyrics_w / 2.0, lb_y + lb_h / 2.0, "Sem letra", 10.0, pal.dim());
    }

    let mut layout_y = 8.0 + now_h + 12.0;

    /* ----------------------------- equalizer ---------------------------- */
    let eq_y = layout_y + oy;
    let eq_h = 204.0f32;
    app.section(pm, card_x, eq_y, card_w, eq_h, Some("Equalizador"), painter);
    let eq_on = cfg.music.eq_enabled;
    let tog_x = card_x + card_w - 14.0 - 44.0;
    let tog_y = eq_y + 13.0;
    let tidx = app.hits.len();
    let thover = app.hover == Some(tidx);
    if thover {
        fill_round_rect(pm, tog_x - 82.0, tog_y - 3.0, 126.0, 30.0, 15.0, pal.hover());
    }
    draw_text_right(painter, pm, tog_x - 8.0, tog_y + 5.0, if eq_on { "Ativo" } else { "Desligado" }, 9.5, if eq_on { pal.primary() } else { pal.dim() });
    app.toggle_control(pm, tog_x, tog_y, "music.eq", eq_on);
    app.hit(tog_x - 82.0, tog_y - 3.0, 126.0, 30.0, Act::EqToggle(!eq_on));

    let inner_w = card_w - 28.0;
    let left_w = (inner_w * 0.57).floor();
    let pgrid_x = card_x + 14.0;
    let pgrid_y = eq_y + 40.0;
    let chip_gap = 8.0f32;
    let chip_w = (left_w - chip_gap * 3.0) / 4.0;
    let chip_h = 32.0f32;
    for (i, p) in EQ_PRESETS.iter().enumerate() {
        let col = i % 4;
        let row = i / 4;
        let bx = pgrid_x + col as f32 * (chip_w + chip_gap);
        let by = pgrid_y + row as f32 * (chip_h + 8.0);
        let selected = cfg.music.equalizer_preset == p.id && eq_on;
        app.button(
            painter,
            pm,
            bx,
            by,
            chip_w,
            chip_h,
            p.name,
            None,
            selected,
            Some(Act::EqPreset(p.id.to_string())),
            10.0,
        );
    }
    let cur_preset = preset_by_id(&cfg.music.equalizer_preset);
    painter.text_top(pm, pgrid_x, eq_y + eq_h - 48.0, &format!("{} — {}", cur_preset.name, cur_preset.desc), 9.5, pal.fg());
    painter.text_top(
        pm,
        pgrid_x,
        eq_y + eq_h - 30.0,
        "Ganhos aplicados via filtro PipeWire (10 bandas)",
        8.5,
        pal.dim(),
    );

    // Cava visualizer box.
    let vis_x = pgrid_x + left_w + 14.0;
    let vis_w = card_x + card_w - 14.0 - vis_x;
    let vis_y = eq_y + 40.0;
    let vis_h = eq_h - 54.0;
    fill_round_rect(pm, vis_x, vis_y, vis_w, vis_h, 12.0, with_alpha_value(pal.bg(), 0.75));
    stroke_round_rect(pm, vis_x + 0.5, vis_y + 0.5, vis_w - 1.0, vis_h - 1.0, 12.0, 1.0, pal.border());
    let bars = app.core.cava.bars();
    let cava_on = app.core.cava.active() && !bars.is_empty();
    let bar_area_x = vis_x + 10.0;
    let bar_area_w = vis_w - 20.0;
    let bar_area_y = vis_y + 18.0;
    let bar_area_h = vis_h - 28.0;
    let nbars = 24usize;
    let bgap = 2.0f32;
    let bw = ((bar_area_w - (nbars as f32 - 1.0) * bgap) / nbars as f32).max(2.0);
    for i in 0..nbars {
        let start = i * bars.len().max(1) / nbars;
        let end = ((i + 1) * bars.len().max(1) / nbars).max(start + 1).min(bars.len());
        let v = if cava_on && start < bars.len() {
            bars[start..end].iter().copied().fold(0.0f32, f32::max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bh = (2.0 + v * (bar_area_h - 4.0)).max(2.0);
        let bx = bar_area_x + i as f32 * (bw + bgap);
        let col = if cava_on {
            mix(pal.primary(), pal.tertiary(), (i as f32 / nbars as f32) * 0.7)
        } else {
            with_alpha_value(pal.fg(), 0.14)
        };
        fill_round_rect(pm, bx, bar_area_y + bar_area_h - bh, bw, bh, bw / 2.0, col);
    }
    if !cava_on {
        draw_text_center(
            painter,
            pm,
            vis_x + vis_w / 2.0,
            vis_y + 22.0,
            if track.is_playing() { "Visualizador Cava" } else { "Toque algo para animar o Cava" },
            8.5,
            pal.dim(),
        );
    }
    layout_y += eq_h + 12.0;

    /* ----------------------------- wallpapers --------------------------- */
    let wp_y = layout_y + oy;
    let core = app.core.clone();
    let mut wm = core.wallpapers();
    let total = wm.items.len();
    let pages = if total == 0 { 1 } else { (total + 7) / 8 };
    let page = app.wallpage.min(pages - 1);
    app.wallpage = page;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let cols = 4usize;
    let wgap = 10.0f32;
    let thumb_w = ((inner_w - wgap * (cols as f32 - 1.0)) / cols as f32).floor();
    let thumb_h = (thumb_w * 9.0 / 16.0).round();
    let caption_h = 20.0f32;
    let row_step = thumb_h + caption_h + 10.0;
    let rows = if total == 0 { 1 } else { ((total.min(8) as f32) / cols as f32).ceil() as usize }.max(1);
    let wp_h = 44.0 + rows as f32 * row_step + 2.0;
    app.section(pm, card_x, wp_y, card_w, wp_h, Some("Wallpapers"), painter);

    // Header actions: rescan + paging.
    let rescan_w = 82.0f32;
    let rescan_x = card_x + card_w - 14.0 - rescan_w;
    app.button(
        painter,
        pm,
        rescan_x,
        wp_y + 9.0,
        rescan_w,
        26.0,
        "Atualizar",
        None,
        false,
        Some(Act::RescanWalls),
        9.0,
    );
    if pages > 1 {
        let next_x = rescan_x - 8.0 - 26.0;
        let prev_x = next_x - 42.0 - 26.0;
        icon_btn(app, painter, pm, prev_x, wp_y + 9.0, 26.0, ICON_BACK, false, Act::WallPage(-1));
        draw_text_center(painter, pm, prev_x + 26.0 + 21.0, wp_y + 16.0, &format!("{}/{}", page + 1, pages), 9.0, pal.dim());
        icon_btn(app, painter, pm, next_x, wp_y + 9.0, 26.0, ICON_FORWARD, false, Act::WallPage(1));
    }
    let cur_name = wm.current_name();
    let cur_x = inner_x + 94.0;
    let cur_line = fit_text(painter, &format!("Atual: {cur_name}"), 9.0, (rescan_x - cur_x - 96.0).max(80.0));
    painter.text_top(pm, cur_x, wp_y + 14.0, &cur_line, 9.0, pal.dim());

    let grid_y = wp_y + 42.0;
    if total == 0 {
        draw_icon_box(painter, pm, card_x + card_w / 2.0, grid_y + 38.0, ICON_IMAGE, 26.0, pal.dim());
        draw_text_center(
            painter,
            pm,
            card_x + card_w / 2.0,
            grid_y + 62.0,
            "Nenhum wallpaper encontrado na pasta configurada",
            10.0,
            pal.dim(),
        );
        draw_text_center(
            painter,
            pm,
            card_x + card_w / 2.0,
            grid_y + 80.0,
            &crate::config::wallpaper_dir(&cfg).to_string_lossy(),
            9.0,
            pal.dim(),
        );
    }
    for i in 0..(rows * cols) {
        let idx = page * 8 + i;
        if idx >= total {
            break;
        }
        let col = i % cols;
        let row = i / cols;
        let (path, name) = {
            let it = &wm.items[idx];
            (it.path.clone(), it.name.clone())
        };
        wm.request(&path);
        let is_cur = wm.current.as_deref() == Some(path.as_path());
        let tx = inner_x + col as f32 * (thumb_w + wgap);
        let ty = grid_y + row as f32 * row_step;
        let hidx = app.hits.len();
        let hover = app.hover == Some(hidx);
        if let Some(t) = wm.thumbs.get(&path) {
            draw_pixmap_scaled(pm, t, tx, ty, thumb_w, thumb_h, 1.0);
        } else {
            let ph = mix(pal.surface(), pal.fg(), if hover { 0.08 } else { 0.03 });
            fill_round_rect(pm, tx, ty, thumb_w, thumb_h, 10.0, ph);
            draw_icon_box(painter, pm, tx + thumb_w / 2.0, ty + thumb_h / 2.0, ICON_IMAGE, 18.0, with_alpha_value(pal.dim(), 0.6));
        }
        if is_cur {
            stroke_round_rect(pm, tx + 1.0, ty + 1.0, thumb_w - 2.0, thumb_h - 2.0, 10.0, 2.0, pal.primary());
        } else if hover {
            stroke_round_rect(pm, tx + 0.5, ty + 0.5, thumb_w - 1.0, thumb_h - 1.0, 10.0, 1.5, with_alpha_value(pal.primary(), 0.6));
        }
        let cap = fit_text(painter, &name, 8.8, thumb_w - 4.0);
        let cap_col = if is_cur { pal.primary() } else if hover { pal.fg() } else { pal.dim() };
        painter.text_top(pm, tx + 2.0, ty + thumb_h + 4.0, &cap, 8.8, cap_col);
        app.hit(tx, ty, thumb_w, thumb_h + caption_h, Act::Wallpaper(path));
    }
    drop(wm);
    layout_y += wp_h + 12.0;

    /* ------------------------------ weather ----------------------------- */
    let wy = layout_y + oy;
    let days_h = if weather.days.is_empty() { 44.0 } else { 136.0 };
    let wh = 108.0 + days_h + 12.0;
    app.section(pm, card_x, wy, card_w, wh, Some("Previsão semanal"), painter);

    let field_w = 196.0f32;
    let fx = card_x + card_w - 14.0 - field_w;
    if app.focus == Focus::WeatherCity {
        let val = app.search.clone();
        app.field(painter, pm, fx, wy + 9.0, field_w, 28.0, &val, "Cidade (ex.: São Paulo)", Focus::WeatherCity, false);
    } else {
        let edit_w = 64.0f32;
        app.button(
            painter,
            pm,
            card_x + card_w - 14.0 - edit_w,
            wy + 10.0,
            edit_w,
            26.0,
            "Trocar",
            None,
            false,
            Some(Act::Focus(Focus::WeatherCity)),
            9.0,
        );
        let city_txt = if weather.city.is_empty() { "Localização automática" } else { weather.city.as_str() };
        let city_shown = fit_text(painter, city_txt, 9.5, 190.0);
        draw_text_right(
            painter,
            pm,
            card_x + card_w - 14.0 - edit_w - 8.0,
            wy + 16.0,
            &city_shown,
            9.5,
            pal.dim(),
        );
    }

    // Current conditions.
    let cur_y = wy + 44.0;
    let glyph = weather_glyph(weather.code);
    draw_icon_box(painter, pm, card_x + 42.0, cur_y + 26.0, glyph, 30.0, pal.primary());
    painter.text_top(pm, card_x + 70.0, cur_y + 2.0, &format!("{:.0}°C", weather.temp_c), 24.0, pal.fg());
    painter.text_top(
        pm,
        card_x + 70.0,
        cur_y + 32.0,
        &format!("Sensação {:.0}°C", weather.feels_c),
        9.5,
        pal.primary(),
    );
    let desc = if weather.description.is_empty() {
        if weather.fetched_epoch == 0 { "Carregando clima…" } else { "—" }
    } else {
        weather.description.as_str()
    };
    painter.text_top(pm, card_x + 170.0, cur_y + 10.0, desc, 12.0, pal.fg());
    painter.text_top(
        pm,
        card_x + 170.0,
        cur_y + 32.0,
        &format!("Umidade {}% · Vento {:.0} km/h", weather.humidity, weather.wind_kmh),
        9.5,
        pal.dim(),
    );
    if weather.fetched_epoch > 0 {
        draw_text_right(
            painter,
            pm,
            card_x + card_w - 14.0,
            cur_y + 10.0,
            &format!("Atualizado {}", crate::weather::updated_ago(weather.fetched_epoch)),
            8.5,
            pal.dim(),
        );
    }

    let days_y = wy + 104.0;
    if weather.days.is_empty() {
        let msg = weather
            .error
            .clone()
            .unwrap_or_else(|| "Previsão semanal será exibida quando o clima carregar".to_string());
        let msg_shown = fit_text(painter, &msg, 9.5, inner_w);
        painter.text_top(pm, card_x + 16.0, days_y + 8.0, &msg_shown, 9.5, pal.dim());
    } else {
        let dgap = 8.0f32;
        let day_w = ((inner_w - dgap * 6.0) / 7.0).floor();
        for (i, d) in weather.days.iter().take(7).enumerate() {
            let dx = inner_x + i as f32 * (day_w + dgap);
            let dy = days_y;
            fill_round_rect(pm, dx, dy, day_w, days_h, 12.0, with_alpha_value(pal.surface(), 0.62));
            stroke_round_rect(pm, dx + 0.5, dy + 0.5, day_w - 1.0, days_h - 1.0, 12.0, 1.0, pal.border());
            let dname = if d.weekday.is_empty() {
                crate::weather::weekday_pt(&d.date)
            } else {
                d.weekday.clone()
            };
            let short: String = dname.chars().take(3).collect();
            draw_text_center(painter, pm, dx + day_w / 2.0, dy + 9.0, &short, 9.5, pal.fg());
            let date_short: String = if d.date.len() >= 10 { d.date[8..10].to_string() } else { String::new() };
            if !date_short.is_empty() {
                draw_text_center(painter, pm, dx + day_w / 2.0, dy + 24.0, &format!("dia {date_short}"), 8.0, pal.dim());
            }
            draw_icon_box(painter, pm, dx + day_w / 2.0, dy + 50.0, weather_glyph(d.code), 19.0, pal.primary());
            draw_text_center(
                painter,
                pm,
                dx + day_w / 2.0,
                dy + 68.0,
                &format!("{:.0}° / {:.0}°", d.max_c, d.min_c),
                10.0,
                pal.fg(),
            );
            draw_text_center(
                painter,
                pm,
                dx + day_w / 2.0,
                dy + 86.0,
                &format!("sens {:.0}° / {:.0}°", d.feels_max_c, d.feels_min_c),
                8.0,
                pal.dim(),
            );
            if day_w > 100.0 {
                draw_text_center(
                    painter,
                    pm,
                    dx + day_w / 2.0,
                    dy + 104.0,
                    &format!("chuva {}%", d.rain_chance),
                    8.0,
                    with_alpha_value(pal.tertiary(), 0.9),
                );
            }
            let dd = fit_text(painter, &d.description, 8.0, day_w - 10.0);
            draw_text_center(painter, pm, dx + day_w / 2.0, dy + 119.0, &dd, 8.0, pal.dim());
        }
    }
    layout_y += wh + 10.0;

    app.max_scroll[26] = (layout_y - h).max(0.0);
    let _ = Color::TRANSPARENT;
}
