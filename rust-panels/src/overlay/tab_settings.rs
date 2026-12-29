//! Generic settings-session pages for the 25-session spec.
//! Each session renders a list of options; toggles are persisted in config.settings.

use super::{Act, OverlayApp};
use crate::draw::{fill_round_rect, Painter};
use crate::ui::*;
use tiny_skia::Pixmap;

pub struct Opt {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}
pub enum Kind {
    Toggle(bool), // default
    Info(&'static str),
}

fn opt(key: &'static str, label: &'static str) -> Opt { Opt { key, label, kind: Kind::Toggle(false) } }
fn info(key: &'static str, label: &'static str, v: &'static str) -> Opt { Opt { key, label, kind: Kind::Info(v) } }

pub fn options_for(session: &str) -> Vec<Opt> {
    match session {
        "wallpaper" => vec![
            info("wp.select","Selecionar imagem","Usar seletor (SUPER+W)"),
            info("wp.dir","Diretório de wallpapers","~/.config/wallpaper"),
            opt("wp.slideshow","Apresentação de slides"),
            opt("wp.interval","Intervalo de troca automática"),
            info("wp.fit","Ajuste da imagem","Fill / Fit / Center / Stretch"),
            opt("wp.per_monitor","Wallpapers diferentes por monitor"),
            opt("wp.per_workspace","Wallpapers diferentes por workspace"),
            opt("wp.solid","Cor sólida"),
            opt("wp.gradient","Gradientes"),
            opt("wp.history","Histórico de wallpapers"),
            opt("wp.blur","Desfoque do wallpaper"),
            opt("wp.parallax","Efeitos de parallax"),
        ],
        "cursor" => vec![
            info("cursor.theme","Tema do cursor","Padrão do sistema"),
            info("cursor.size","Tamanho do cursor","24"),
            opt("cursor.natural_scroll","Rolagem natural"),
            opt("cursor.trails","Rastros do cursor"),
            opt("cursor.highlight","Destaque ao localizar o cursor"),
            opt("cursor.click_anim","Animação de clique"),
            info("cursor.speed","Velocidade","Média"),
            info("cursor.accel","Aceleração","Padrão"),
        ],
        "desktop" => vec![
            opt("desk.icons","Ícones na área de trabalho"),
            info("desk.icon_size","Tamanho dos ícones","Médio"),
            opt("desk.grid","Grade e alinhamento"),
            opt("desk.files","Pastas e arquivos"),
            opt("desk.context_menu","Menu de contexto"),
            opt("desk.single_click","Clique simples (desativado = duplo)"),
            opt("desk.gestures","Gestos"),
            opt("desk.hotcorners","Hot corners"),
            opt("desk.overview","Visão geral do ambiente"),
            opt("desk.mounted","Mostrar dispositivos montados"),
        ],
        "workspaces" => vec![
            info("ws.count","Quantidade de workspaces","Dinâmico"),
            opt("ws.dynamic","Workspaces dinâmicos"),
            opt("ws.fixed","Workspaces fixos"),
            info("ws.layout","Organização","Horizontal"),
            opt("ws.wrap","Navegação circular"),
            opt("ws.anim","Animações de transição"),
            opt("ws.thumbs","Miniaturas"),
            opt("ws.named","Nomes personalizados"),
            opt("ws.per_monitor_wall","Papéis de parede independentes"),
            opt("ws.rules","Regras para mover janelas"),
        ],
        "windows" => vec![
            opt("win.focus_hover","Foco ao passar o cursor"),
            opt("win.focus_click","Foco ao clicar"),
            opt("win.focus_auto","Foco automático"),
            opt("win.floating","Janelas flutuantes"),
            opt("win.tiling","Janelas lado a lado (Tiling)"),
            info("win.gaps","Espaçamento entre janelas (Gaps)","8"),
            opt("win.borders","Bordas ativas"),
            opt("win.rounding","Arredondamento"),
            opt("win.opacity","Transparência"),
            opt("win.anim","Animações"),
            opt("win.center","Centralização automática"),
            opt("win.modal","Comportamento de janelas modais"),
            info("win.switcher","Alternador de janelas","Alt+Tab (nebulosa)"),
            opt("win.rules","Regras específicas por aplicativo"),
        ],
        "effects" => vec![
            opt("fx.animations","Animações globais"),
            info("fx.duration","Duração das animações","Média"),
            info("fx.easing","Curva de animação (Easing)","ease-out"),
            opt("fx.open","Animação de abertura"),
            opt("fx.close","Animação de fechamento"),
            opt("fx.minimize","Minimização"),
            opt("fx.maximize","Maximização"),
            opt("fx.workspace","Transição entre workspaces"),
            opt("fx.blur","Desfoque de fundo"),
            opt("fx.shadows","Sombras"),
            opt("fx.opacity","Transparência"),
            opt("fx.panel_anim","Animações do painel"),
            opt("fx.dock_anim","Animações do dock"),
            opt("fx.reduce","Reduzir animações"),
        ],
        "monitors" => vec![
            info("mon.resolution","Resolução","Automática"),
            info("mon.refresh","Taxa de atualização","Automática"),
            info("mon.scale","Escala","100%"),
            info("mon.orientation","Orientação","Paisagem"),
            info("mon.primary","Monitor principal","Automático"),
            opt("mon.mirror","Espelhamento"),
            opt("mon.night_light","Luz noturna"),
            opt("mon.vrr","VRR (quando suportado)"),
            info("mon.color_profile","Perfil de cores","Padrão"),
        ],
        "keyboard" => vec![
            info("kb.layout","Layout do teclado","Sistema"),
            info("kb.language","Idioma","pt-BR"),
            info("kb.repeat_rate","Velocidade de repetição","Padrão"),
            info("kb.repeat_delay","Atraso de repetição","Padrão"),
            info("kb.shortcuts","Atalhos globais","Ver config do Mango"),
            opt("kb.custom_shortcuts","Atalhos personalizados"),
        ],
        "mouse" => vec![
            info("mouse.speed","Velocidade do ponteiro","Média"),
            info("mouse.accel","Aceleração","Padrão"),
            opt("mouse.natural","Rolagem natural"),
            info("mouse.primary","Botão principal","Esquerdo"),
            info("mouse.dclick","Velocidade do duplo clique","Média"),
            opt("mouse.tap","Clique com toque (touchpad)"),
            opt("mouse.two_finger","Rolagem com dois dedos"),
            info("mouse.gestures","Gestos 3/4 dedos","Padrão"),
        ],
        "audio" => vec![
            info("audio.output","Dispositivo de saída","Padrão (PipeWire)"),
            info("audio.input","Dispositivo de entrada","Padrão (PipeWire)"),
            opt("audio.mute","Silenciar saída"),
            opt("audio.mic_mute","Silenciar microfone"),
            opt("audio.per_app","Volume por aplicativo"),
            opt("audio.noise_cancel","Cancelamento de ruído (se suportado)"),
            info("audio.profile","Perfil de áudio","Padrão"),
            opt("audio.system_sounds","Sons do sistema"),
        ],
        "network" => vec![
            opt("net.wifi","Wi-Fi"),
            opt("net.bt","Bluetooth"),
            info("net.saved","Redes salvas","Gerenciar via nmcli"),
            opt("net.ethernet","Conexão Ethernet"),
            opt("net.vpn","VPN"),
            info("net.dns","DNS","Automático"),
            opt("net.proxy","Proxy"),
            info("net.info","Informações de conexão","Ver aba Sistema/Centro"),
        ],
        "notifications" => vec![
            opt("notif.enabled","Ativar notificações"),
            opt("notif.dnd","Modo Não Perturbe"),
            info("notif.position","Posição na tela","Superior direito"),
            info("notif.duration","Duração","5s"),
            opt("notif.history","Histórico"),
            opt("notif.sounds","Sons"),
            opt("notif.preview","Pré-visualizações"),
            opt("notif.lock_screen","Notificações na tela bloqueada"),
        ],
        "power" => vec![
            info("pwr.profile","Perfil de energia","balanced/performance/economy"),
            opt("pwr.auto_suspend","Suspensão automática"),
            info("pwr.idle","Tempo de inatividade","Nunca"),
            info("pwr.lid","Ao fechar a tampa","Suspender"),
            info("pwr.button","Botão de energia","Menu"),
            opt("pwr.auto_brightness","Brilho automático (se suportado)"),
        ],
        "privacy" => vec![
            opt("priv.lock_screen","Bloqueio de tela"),
            info("priv.lock_delay","Tempo para bloqueio automático","5 min"),
            opt("priv.activity_history","Histórico de atividades"),
            opt("priv.location","Acesso à localização"),
            opt("priv.clipboard_history","Limpeza de dados temporários"),
        ],
        "accessibility" => vec![
            opt("a11y.high_contrast","Alto contraste"),
            opt("a11y.large_text","Texto grande"),
            opt("a11y.reduce_motion","Reduzir animações"),
            opt("a11y.screen_reader","Leitor de tela"),
            opt("a11y.magnifier","Ampliação"),
            opt("a11y.focus_highlight","Destaque de foco"),
            opt("a11y.visual_alerts","Indicadores visuais de áudio"),
        ],
        "language" => vec![
            info("lang.ui","Idioma da interface","pt-BR (padrão)"),
            info("lang.date","Formato de data","Automático"),
            info("lang.time","Formato de hora","24h"),
            info("lang.tz","Fuso horário","Sistema"),
            info("lang.number","Formato numérico","Regional"),
            info("lang.currency","Moeda","Regional"),
        ],
        "extensions" => vec![
            info("ext.installed","Extensões instaladas","Nenhuma"),
            opt("ext.enable","Ativar extensões"),
            info("ext.plugins","Plugins","Gerenciar via Loja/Widgets"),
            info("ext.repos","Repositórios","store.index_url"),
        ],
        "apps" => vec![
            info("apps.default_browser","Navegador padrão","Sistema"),
            info("apps.default_files","Gerenciador de arquivos","Sistema"),
            info("apps.default_terminal","Terminal padrão","foot"),
            opt("apps.autostart","Aplicativos de inicialização"),
            opt("apps.background","Aplicativos em segundo plano"),
            info("apps.associations","Associações de arquivos","Sistema"),
        ],
        "session" => vec![
            opt("sess.autostart_shell","Iniciar shell no login"),
            opt("sess.restore","Restaurar sessão anterior"),
            info("sess.lock","Tela de bloqueio","Pulsar Lock"),
            info("sess.default","Sessão padrão","MangoWC"),
            info("sess.restart","Reinicialização do shell","infinite-shell reload"),
        ],
        "advanced" => vec![
            opt("adv.experimental","Configurações experimentais"),
            opt("adv.debug","Depuração"),
            info("adv.logs","Logs","~/.cache/infinite-shell/daemon.log"),
            info("adv.render","Backend gráfico","Wayland layer-shell (wlr)"),
            opt("adv.reduce_resources","Modo de economia de recursos"),
            info("adv.config","Arquivo de configuração","~/.config/infinite-shell/config.toml"),
            info("adv.reset","Restaurar padrões","Remover config.toml e reiniciar"),
        ],
        "about" => vec![
            info("about.name","Nome","Pulsar Shell"),
            info("about.version","Versão","Nebulosa V1.0"),
            info("about.license","Licença","Definida no repositório"),
            info("about.repo","Repositório","Infinite-MangoWC-Dotfiles"),
            info("about.shell","Shell","infinite-shell (Rust)"),
            info("about.compositor","Compositor alvo","MangoWC (wlroots)"),
        ],
        _ => vec![info("na","Sessão","Sem opções disponíveis")],
    }
}

pub(crate) fn draw(app: &mut OverlayApp, painter: &mut Painter, pm: &mut Pixmap, w: f32, h: f32, session: &str, tab_idx: usize) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[tab_idx];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 14.0;
    let inner_w = card_w - 28.0;
    let mut y = 8.0f32 + oy;

    let opts = options_for(session);
    let title = match session {
        "wallpaper" => "Papel de parede",
        "cursor" => "Cursor e ponteiro",
        "desktop" => "Área de trabalho",
        "workspaces" => "Workspaces",
        "windows" => "Janelas",
        "effects" => "Efeitos e animações",
        "monitors" => "Monitores",
        "keyboard" => "Teclado e atalhos",
        "mouse" => "Mouse e touchpad",
        "audio" => "Áudio",
        "network" => "Bluetooth e rede",
        "notifications" => "Notificações",
        "power" => "Energia",
        "privacy" => "Privacidade e segurança",
        "accessibility" => "Acessibilidade",
        "language" => "Idioma e região",
        "extensions" => "Extensões e plugins",
        "apps" => "Aplicativos",
        "session" => "Inicialização e sessão",
        "advanced" => "Avançado",
        "about" => "Sobre o Pulsar Shell",
        _ => session,
    };

    let row_h = 34.0f32;
    let card_h = 52.0 + opts.len() as f32 * row_h + 16.0;
    app.section(pm, card_x, y, card_w, card_h, Some(title), painter);

    let mut ry = y + 44.0;
    for o in &opts {
        // row bg on hover
        let idx = app.hits.len();
        let hover = app.hover == Some(idx);
        if hover {
            fill_round_rect(pm, inner_x - 6.0, ry - 4.0, inner_w + 12.0, row_h - 2.0, 8.0, pal.hover());
        }
        painter.text_top(pm, inner_x, ry + 4.0, o.label, 10.0, pal.fg());
        match o.kind {
            Kind::Toggle(def) => {
                let on = cfg.settings.get(o.key).copied().unwrap_or(def);
                // special-case some real config-backed toggles
                let on = match o.key {
                    "fx.animations" => cfg.general.animations,
                    "notif.enabled" => !cfg.settings.get("notif.enabled").copied().unwrap_or(false) || true,
                    "win.tiling" => cfg.settings.get(o.key).copied().unwrap_or(false),
                    _ => on,
                };
                let bx = inner_x + inner_w - 40.0;
                draw_toggle(pm, &pal, bx, ry + 2.0, on);
                app.hit(inner_x - 6.0, ry - 4.0, inner_w + 12.0, row_h - 2.0, Act::ToggleSetting(o.key.to_string()));
            }
            Kind::Info(v) => {
                let tw = painter.text_width(v, 9.0);
                painter.text_top(pm, inner_x + inner_w - tw, ry + 5.0, v, 9.0, pal.dim());
            }
        }
        ry += row_h;
    }

    app.max_scroll[tab_idx] = (y + card_h - oy - h).max(0.0);
}
