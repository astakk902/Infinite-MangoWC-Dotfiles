//! Profile tab: avatar, display name, system users and password change.

use super::{Act, Focus, OverlayApp};
use crate::draw::{draw_pixmap_scaled, fill_round_rect, stroke_round_rect, Painter};
use crate::profile;
use crate::ui::*;
use tiny_skia::Pixmap;

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32) {
    if !app.candidates_loaded {
        app.ensure_candidates(false);
    }
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[27];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut layout_y = 8.0f32;
    let name = profile::display_name(&cfg.profile.name);
    let init = profile::initial_of(&name);

    /* ----------------------------- profile ------------------------------ */
    let y = layout_y + oy;
    let card_h = 186.0f32;
    app.section(pm, card_x, y, card_w, card_h, Some("Perfil"), painter);
    let avatar_path = profile::configured_avatar(&cfg.profile.avatar);
    let ax = card_x + 22.0;
    let ay = y + 40.0;
    let asz = 124.0f32;
    if let Some(path) = &avatar_path {
        if let Some(av) = app.load_avatar_cached(path, asz as u32) {
            draw_pixmap_scaled(pm, &av, ax, ay, asz, asz, 1.0);
        } else {
            fill_round_rect(pm, ax, ay, asz, asz, asz / 2.0, pal.primary());
            draw_text_center(painter, pm, ax + asz / 2.0, ay + asz / 2.0 - 24.0, &init, 40.0, pal.color("onPrimary", 0xff101418));
        }
    } else {
        fill_round_rect(pm, ax, ay, asz, asz, asz / 2.0, with_alpha_value(pal.primary(), 0.9));
        draw_text_center(painter, pm, ax + asz / 2.0, ay + asz / 2.0 - 24.0, &init, 40.0, pal.color("onPrimary", 0xff101418));
    }
    // Small edit indicator ring.
    stroke_round_rect(pm, ax + 0.5, ay + 0.5, asz - 1.0, asz - 1.0, asz / 2.0, 1.5, pal.border_strong());

    let fx = ax + asz + 24.0;
    painter.text_top(pm, fx, y + 38.0, "Nome de exibição", 9.0, pal.dim());
    let name_val = app.name_input.clone();
    app.field(painter, pm, fx, y + 54.0, 270.0, 34.0, &name_val, "Seu nome", Focus::ProfileName, false);
    app.button(painter, pm, fx + 280.0, y + 54.0, 82.0, 34.0, "Salvar", None, false, Some(Act::SaveName), 10.0);
    painter.text_top(pm, fx, y + 98.0, &format!("@{}", profile::current_username()), 10.5, pal.primary());
    let user_info = app
        .users
        .iter()
        .find(|u| u.name == profile::current_username())
        .map(|u| {
            format!(
                "UID {} · {}",
                u.uid,
                if u.gecos.is_empty() { "Sem descrição" } else { &u.gecos }
            )
        })
        .unwrap_or_default();
    if !user_info.is_empty() {
        painter.text_top(pm, fx + 110.0, y + 99.0, &user_info, 9.0, pal.dim());
    }
    painter.text_top(
        pm,
        fx,
        y + 124.0,
        "Enter salva o nome · clique no avatar abaixo para trocar",
        8.8,
        pal.dim(),
    );
    painter.text_top(
        pm,
        fx,
        y + 144.0,
        "O avatar e o nome são usados na barra, no painel e na lockscreen.",
        8.8,
        pal.dim(),
    );
    layout_y += card_h + 12.0;

    /* ------------------------- avatar candidates ------------------------ */
    let y = layout_y + oy;
    let candidates = app.candidates.clone();
    let per_row = ((inner_w + 8.0) / 58.0).floor().max(1.0) as usize;
    let rows = ((candidates.len() + per_row - 1) / per_row).max(1);
    let av_h = 42.0 + rows as f32 * 58.0 + 6.0;
    app.section(pm, card_x, y, card_w, av_h, Some("Foto de perfil"), painter);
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
        Some(Act::RefreshAvatars),
        9.0,
    );
    if candidates.is_empty() {
        painter.text_top(
            pm,
            inner_x,
            y + 48.0,
            "Coloque uma imagem em ~/.face ou ~/Imagens/avatars e clique em Atualizar.",
            9.5,
            pal.dim(),
        );
    }
    for (i, path) in candidates.iter().enumerate() {
        let col = i % per_row;
        let row = i / per_row;
        let sx = inner_x + col as f32 * 58.0;
        let sy = y + 40.0 + row as f32 * 58.0;
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        let path_str = path.to_string_lossy().to_string();
        let selected = cfg.profile.avatar == path_str
            || (cfg.profile.avatar.trim().is_empty() && avatar_path.as_deref() == Some(path.as_path()));
        let thumb = app.candidate_thumb(path);
        if let Some(t) = thumb {
            draw_pixmap_scaled(pm, &t, sx + 4.0, sy + 4.0, 46.0, 46.0, 1.0);
        } else {
            fill_round_rect(pm, sx + 4.0, sy + 4.0, 46.0, 46.0, 23.0, pal.soft());
            draw_icon_box(painter, pm, sx + 27.0, sy + 27.0, ICON_USER, 16.0, pal.dim());
        }
        if selected {
            stroke_round_rect(pm, sx + 1.5, sy + 1.5, 51.0, 51.0, 25.5, 2.0, pal.primary());
        } else if hover {
            stroke_round_rect(pm, sx + 2.0, sy + 2.0, 50.0, 50.0, 25.0, 1.5, with_alpha_value(pal.fg(), 0.55));
        }
        app.hit(sx + 2.0, sy + 2.0, 50.0, 50.0, Act::Avatar(path.clone()));
    }
    layout_y += av_h + 12.0;

    /* ------------------------------ users ------------------------------- */
    let y = layout_y + oy;
    let users = app.users.clone();
    let urows = users.len().max(1);
    let us_h = 42.0 + urows as f32 * 42.0 + 6.0;
    app.section(pm, card_x, y, card_w, us_h, Some("Usuários do sistema"), painter);
    let current_user = profile::current_username();
    if users.is_empty() {
        painter.text_top(pm, inner_x, y + 46.0, "Nenhum usuário encontrado", 9.5, pal.dim());
    }
    for (i, u) in users.iter().enumerate() {
        let uy = y + 38.0 + i as f32 * 42.0;
        let is_me = u.name == current_user;
        if is_me {
            fill_round_rect(pm, inner_x - 4.0, uy - 2.0, inner_w + 8.0, 38.0, 10.0, with_alpha_value(pal.primary(), 0.10));
        }
        let av = profile::avatar_for_user(u);
        let mut drew = false;
        if let Some(p) = av {
            if let Some(pm_av) = profile::load_avatar(&p, 30) {
                draw_pixmap_scaled(pm, &pm_av, inner_x, uy + 2.0, 30.0, 30.0, 1.0);
                drew = true;
            }
        }
        if !drew {
            fill_round_rect(pm, inner_x, uy + 2.0, 30.0, 30.0, 15.0, if is_me { pal.primary() } else { pal.soft() });
            let ini = profile::initial_of(if u.gecos.is_empty() { &u.name } else { &u.gecos });
            draw_text_center(
                painter,
                pm,
                inner_x + 15.0,
                uy + 8.0,
                &ini,
                11.0,
                if is_me { pal.color("onPrimary", 0xff101418) } else { pal.fg() },
            );
        }
        let label = if u.gecos.is_empty() { u.name.clone() } else { format!("{} (@{})", u.gecos, u.name) };
        let shown = fit_text(painter, &label, 10.5, inner_w - 180.0);
        painter.text_top(pm, inner_x + 42.0, uy + 7.0, &shown, 10.5, pal.fg());
        let sub = format!("UID {} · {}", u.uid, u.shell);
        let sub = fit_text(painter, &sub, 8.5, inner_w - 180.0);
        painter.text_top(pm, inner_x + 42.0, uy + 21.0, &sub, 8.5, pal.dim());
        if is_me {
            let bw = 48.0;
            fill_round_rect(pm, inner_x + inner_w - bw - 6.0, uy + 8.0, bw, 20.0, 10.0, with_alpha_value(pal.primary(), 0.9));
            draw_text_center(painter, pm, inner_x + inner_w - bw / 2.0 - 6.0, uy + 12.0, "Você", 8.5, pal.color("onPrimary", 0xff101418));
        }
    }
    layout_y += us_h + 12.0;

    /* -------------------------- change password ------------------------- */
    let y = layout_y + oy;
    let pw_h = 224.0f32;
    app.section(pm, card_x, y, card_w, pw_h, Some("Alterar senha"), painter);
    let fgap = 10.0f32;
    let fw = ((inner_w - fgap * 2.0) / 3.0).floor();
    let fy = y + 64.0;
    painter.text_top(pm, inner_x, y + 42.0, "Senha atual", 9.0, pal.dim());
    painter.text_top(pm, inner_x + fw + fgap, y + 42.0, "Nova senha", 9.0, pal.dim());
    painter.text_top(pm, inner_x + (fw + fgap) * 2.0, y + 42.0, "Confirmar nova senha", 9.0, pal.dim());
    let v_old = app.pw_old.clone();
    let v_new = app.pw_new.clone();
    let v_conf = app.pw_confirm.clone();
    app.field(painter, pm, inner_x, fy, fw, 34.0, &v_old, "Senha atual", Focus::PwOld, true);
    app.field(painter, pm, inner_x + fw + fgap, fy, fw, 34.0, &v_new, "Nova senha", Focus::PwNew, true);
    app.field(painter, pm, inner_x + (fw + fgap) * 2.0, fy, fw, 34.0, &v_conf, "Repita a nova senha", Focus::PwConfirm, true);
    let btn_label = if app.pw_pending { "Alterando…" } else { "Alterar senha" };
    app.button(
        painter,
        pm,
        inner_x,
        y + 112.0,
        150.0,
        36.0,
        btn_label,
        Some(ICON_LOCK),
        false,
        Some(Act::ChangePassword),
        10.5,
    );
    painter.text_top(
        pm,
        inner_x + 166.0,
        y + 122.0,
        "Autenticação via PAM do sistema · Enter avança entre os campos",
        8.8,
        pal.dim(),
    );
    if let Some((ok, msg)) = &app.pw_msg {
        let col = if *ok { pal.primary() } else { pal.error() };
        painter.text_top(pm, inner_x, y + 164.0, msg, 10.0, col);
    }
    painter.text_top(
        pm,
        inner_x,
        y + 190.0,
        "A senha é alterada diretamente na conta do usuário; o nome e o avatar valem para o shell e a lockscreen.",
        8.5,
        pal.dim(),
    );
    layout_y += pw_h + 12.0;

    app.max_scroll[27] = (layout_y - h).max(0.0);
}
