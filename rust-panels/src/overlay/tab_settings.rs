//! Generic settings-session pages for the 25-session spec, restyled as
//! DankMaterialShell-inspired grouped cards with descriptions, segmented
//! choices and animated Material 3 switches.

use super::{Act, OverlayApp};
use crate::draw::{fill_round_rect, Painter};
use crate::ui::*;
use tiny_skia::Pixmap;

pub struct Row {
    pub key: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub glyph: &'static str,
    pub kind: Kind,
}

pub enum Kind {
    Toggle(bool),
    Choice {
        options: &'static [(&'static str, &'static str)],
        default: &'static str,
    },
    Info(String),
}

pub struct Group {
    pub title: &'static str,
    pub desc: &'static str,
    pub rows: Vec<Row>,
}

fn t(
    key: &'static str,
    label: &'static str,
    desc: &'static str,
    glyph: &'static str,
    default: bool,
) -> Row {
    Row {
        key,
        label,
        desc,
        glyph,
        kind: Kind::Toggle(default),
    }
}

fn c(
    key: &'static str,
    label: &'static str,
    desc: &'static str,
    glyph: &'static str,
    options: &'static [(&'static str, &'static str)],
    default: &'static str,
) -> Row {
    Row {
        key,
        label,
        desc,
        glyph,
        kind: Kind::Choice { options, default },
    }
}

fn i(
    key: &'static str,
    label: &'static str,
    desc: &'static str,
    glyph: &'static str,
    value: &'static str,
) -> Row {
    Row {
        key,
        label,
        desc,
        glyph,
        kind: Kind::Info(value.to_string()),
    }
}

pub fn groups_for(session: &str) -> Vec<Group> {
    match session {
        "wallpaper" => vec![
            Group {
                title: "Fundo do ambiente de trabalho",
                desc: "Imagem, ajuste e organização dos wallpapers",
                rows: vec![
                    i("wp.select", "Selecionar imagem", "Abre o seletor visual de wallpapers", ICON_IMAGE, "Super+W"),
                    i("wp.dir", "Diretório de wallpapers", "Pasta monitorada pelo Pulsar", ICON_FOLDER, "~/.config/wallpaper"),
                    c(
                        "wp.fit",
                        "Ajuste da imagem",
                        "Como a imagem preenche cada monitor",
                        ICON_DESKTOP,
                        &[("fill", "Preencher"), ("fit", "Ajustar"), ("center", "Centralizar"), ("stretch", "Esticar")],
                        "fill",
                    ),
                    t("wp.slideshow", "Apresentação de slides", "Troca automática no intervalo definido", ICON_CLOCK, false),
                    i("wp.interval", "Intervalo de troca automática", "Tempo entre trocas de slides", ICON_CLOCK, "5 min"),
                    t("wp.per_monitor", "Wallpaper por monitor", "Imagens diferentes em cada tela", ICON_DESKTOP, true),
                    t("wp.per_workspace", "Wallpaper por workspace", "Cada área de trabalho com seu fundo", ICON_WIDGETS, false),
                ],
            },
            Group {
                title: "Efeitos e biblioteca",
                desc: "Transições, filtros e histórico de imagens",
                rows: vec![
                    t("wp.history", "Histórico de wallpapers", "Mantém os últimos fundos aplicados", ICON_CLOCK, true),
                    t("wp.blur", "Desfoque do wallpaper", "Aplica desfoque suave no fundo", ICON_IMAGE, false),
                    t("wp.parallax", "Efeito parallax", "Movimento sutil ao alternar workspaces", ICON_FORWARD, false),
                    t("wp.gradient", "Gradientes", "Permite fundos gerados por gradiente", ICON_PALETTE, true),
                    t("wp.solid", "Cor sólida", "Permite fundos em cor única", ICON_PALETTE, true),
                ],
            },
        ],
        "cursor" => vec![
            Group {
                title: "Ponteiro",
                desc: "Tema, tamanho e efeitos do cursor",
                rows: vec![
                    i("cursor.theme", "Tema do cursor", "Herdado do ambiente Wayland", ICON_FORWARD, "Padrão do sistema"),
                    c(
                        "cursor.size",
                        "Tamanho do cursor",
                        "Escala do ponteiro na sessão",
                        ICON_SLIDERS,
                        &[("24", "24 px"), ("32", "32 px"), ("48", "48 px")],
                        "24",
                    ),
                    t("cursor.natural_scroll", "Rolagem natural", "Inverte a direção da rolagem", ICON_SLIDERS, false),
                    t("cursor.highlight", "Destaque ao localizar", "Realça o cursor ao pressionar a tecla de busca", ICON_SEARCH, false),
                    t("cursor.click_anim", "Animação de clique", "Pulso visual ao clicar", ICON_BOLT, false),
                    t("cursor.trails", "Rastros do cursor", "Cometa suave ao mover o ponteiro", ICON_FORWARD, false),
                ],
            },
            Group {
                title: "Movimento",
                desc: "Velocidade e aceleração",
                rows: vec![
                    c(
                        "cursor.speed",
                        "Velocidade",
                        "Sensibilidade do ponteiro",
                        ICON_ROCKET,
                        &[("slow", "Lenta"), ("normal", "Média"), ("fast", "Rápida")],
                        "normal",
                    ),
                    c(
                        "cursor.accel",
                        "Aceleração",
                        "Curva de aceleração do ponteiro",
                        ICON_BOLT,
                        &[("off", "Desligada"), ("flat", "Padrão"), ("high", "Alta")],
                        "flat",
                    ),
                ],
            },
        ],
        "desktop" => vec![
            Group {
                title: "Ícones e grade",
                desc: "Organização visual da área de trabalho",
                rows: vec![
                    t("desk.icons", "Ícones na área de trabalho", "Exibe atalhos e arquivos no desktop", ICON_DESKTOP, true),
                    c(
                        "desk.icon_size",
                        "Tamanho dos ícones",
                        "Escala dos ícones do desktop",
                        ICON_SLIDERS,
                        &[("small", "Pequeno"), ("medium", "Médio"), ("large", "Grande")],
                        "medium",
                    ),
                    t("desk.grid", "Grade e alinhamento", "Encara ícones em uma grade limpa", ICON_WIDGETS, true),
                    t("desk.files", "Pastas e arquivos", "Mostra arquivos locais", ICON_FOLDER, true),
                    t("desk.mounted", "Dispositivos montados", "Exibe unidades externas", ICON_FOLDER, true),
                ],
            },
            Group {
                title: "Interação",
                desc: "Cliques, menus e gestos",
                rows: vec![
                    t("desk.context_menu", "Menu de contexto", "Menu ao clicar com o botão direito", ICON_COGS, true),
                    t("desk.single_click", "Clique simples", "Abrir itens com um clique", ICON_FORWARD, false),
                    t("desk.gestures", "Gestos", "Gestos de touchpad na área de trabalho", ICON_SLIDERS, true),
                    t("desk.hotcorners", "Hot corners", "Ações ao encostar o ponteiro nos cantos", ICON_DESKTOP, false),
                    t("desk.overview", "Visão geral do ambiente", "Atalho para o overview de janelas", ICON_WIDGETS, true),
                ],
            },
        ],
        "workspaces" => vec![
            Group {
                title: "Organização",
                desc: "Quantidade e disposição dos workspaces",
                rows: vec![
                    c(
                        "ws.count",
                        "Quantidade de workspaces",
                        "Número fixo ou dinâmico conforme o uso",
                        ICON_WIDGETS,
                        &[("3", "3"), ("4", "4"), ("6", "6"), ("8", "8"), ("dynamic", "Dinâmico")],
                        "dynamic",
                    ),
                    c(
                        "ws.layout",
                        "Organização",
                        "Direção da navegação entre workspaces",
                        ICON_SLIDERS,
                        &[("horizontal", "Horizontal"), ("vertical", "Vertical"), ("grid", "Grade")],
                        "horizontal",
                    ),
                    t("ws.dynamic", "Workspaces dinâmicos", "Cria e remove áreas conforme necessário", ICON_PLUS, true),
                    t("ws.fixed", "Workspaces fixos", "Mantém posições fixas sempre visíveis", ICON_LOCK, false),
                    t("ws.wrap", "Navegação circular", "Volta do último ao primeiro workspace", ICON_SHUFFLE, true),
                    t("ws.named", "Nomes personalizados", "Permite nomear cada workspace", ICON_PEN, false),
                ],
            },
            Group {
                title: "Transições e regras",
                desc: "Animações e comportamento por monitor",
                rows: vec![
                    t("ws.anim", "Animações de transição", "Desliza janelas ao trocar de workspace", ICON_BOLT, true),
                    t("ws.thumbs", "Miniaturas", "Mostra prévia das janelas no overview", ICON_IMAGE, true),
                    t("ws.per_monitor_wall", "Wallpapers independentes", "Um fundo por combinação monitor/workspace", ICON_DESKTOP, false),
                    t("ws.rules", "Regras para mover janelas", "Envia apps para workspaces específicos", ICON_COGS, false),
                ],
            },
        ],
        "windows" => vec![
            Group {
                title: "Foco e gerenciamento",
                desc: "Comportamento do gerenciador de janelas",
                rows: vec![
                    c(
                        "win.focus",
                        "Modo de foco",
                        "Quando uma janela recebe foco",
                        ICON_FORWARD,
                        &[("hover", "Hover"), ("click", "Clique"), ("auto", "Automático")],
                        "click",
                    ),
                    t("win.floating", "Janelas flutuantes", "Permite janelas fora do tiling", ICON_WIDGETS, true),
                    t("win.tiling", "Janelas lado a lado", "Ativa o layout em mosaico do MangoWC", ICON_DESKTOP, true),
                    t("win.center", "Centralização automática", "Centraliza diálogos e janelas flutuantes", ICON_DESKTOP, true),
                    t("win.modal", "Janelas modais", "Mantém diálogos acima da janela mãe", ICON_LOCK, true),
                    t("win.rules", "Regras por aplicativo", "Regras específicas de layout e foco", ICON_COGS, false),
                ],
            },
            Group {
                title: "Aparência das janelas",
                desc: "Bordas, espaçamento e animações",
                rows: vec![
                    i("win.gaps", "Espaçamento entre janelas", "Valor de gaps do layout", ICON_SLIDERS, "8 px"),
                    t("win.borders", "Bordas ativas", "Contorno colorido na janela focada", ICON_WIDGETS, true),
                    t("win.rounding", "Arredondamento", "Cantos arredondados nas janelas", ICON_WIDGETS, true),
                    t("win.opacity", "Transparência", "Transparência em janelas inativas", ICON_PALETTE, false),
                    t("win.anim", "Animações de janela", "Abrir, fechar e mover com transições", ICON_BOLT, true),
                ],
            },
            Group {
                title: "Troca de janelas",
                desc: "Alternador Alt+Tab do Pulsar",
                rows: vec![
                    i("win.switcher", "Alternador de janelas", "Script Nebulosa com prévia distorcida", ICON_WIDGETS, "Alt+Tab"),
                    t("win.switcher_preview", "Pré-visualização ao alternar", "Mostra o wallpaper trabalhado durante a troca", ICON_IMAGE, true),
                    t("win.switcher_overlay", "Indicador no overview", "Destaca a janela escolhida", ICON_DESKTOP, true),
                ],
            },
        ],
        "effects" => vec![
            Group {
                title: "Animações do shell",
                desc: "Movimento do painel, barra, dock e janelas",
                rows: vec![
                    t("fx.animations", "Animações globais", "Controla todas as animações do Pulsar Shell", ICON_BOLT, true),
                    t("fx.open", "Animação de abertura", "Desliza e revela o painel com fade", ICON_FORWARD, true),
                    t("fx.close", "Animação de fechamento", "Recolhe o painel suavemente", ICON_BACK, true),
                    t("fx.panel_anim", "Animações do painel", "Transições entre abas e cartões", ICON_WIDGETS, true),
                    t("fx.dock_anim", "Animações do dock", "Ampliação e realce de ícones", ICON_SLIDERS, true),
                    t("fx.minimize", "Minimizar", "Recolher janelas com animação", ICON_MINUS, true),
                    t("fx.maximize", "Maximizar", "Expandir janelas com animação", ICON_PLUS, true),
                    t("fx.workspace", "Transição entre workspaces", "Deslizamento entre áreas de trabalho", ICON_DESKTOP, true),
                ],
            },
            Group {
                title: "Movimento e transições",
                desc: "Duração, curva e efeitos visuais",
                rows: vec![
                    c(
                        "fx.duration",
                        "Duração das animações",
                        "Tempo total das transições do shell",
                        ICON_CLOCK,
                        &[("short", "Curta"), ("medium", "Média"), ("long", "Longa")],
                        "medium",
                    ),
                    c(
                        "fx.easing",
                        "Curva de animação",
                        "Suavização das transições",
                        ICON_SLIDERS,
                        &[("ease-out", "ease-out"), ("spring", "spring"), ("linear", "linear")],
                        "ease-out",
                    ),
                    t("fx.blur", "Desfoque de fundo", "Aplica blur atrás das superfícies", ICON_IMAGE, true),
                    t("fx.shadows", "Sombras", "Sombras suaves nos cartões e painéis", ICON_PALETTE, true),
                    t("fx.opacity", "Transparência", "Superfícies levemente translúcidas", ICON_PALETTE, true),
                    t("fx.reduce", "Reduzir animações", "Preferência auxiliar de movimento reduzido", ICON_MINUS, false),
                ],
            },
        ],
        "monitors" => vec![
            Group {
                title: "Monitor principal",
                desc: "Resolução, escala e orientação",
                rows: vec![
                    i("mon.resolution", "Resolução", "Detectada automaticamente pelo compositor", ICON_DESKTOP, "Automática"),
                    i("mon.refresh", "Taxa de atualização", "Maior taxa disponível", ICON_CLOCK, "Automática"),
                    c(
                        "mon.scale",
                        "Escala",
                        "Fator de escala da interface",
                        ICON_SLIDERS,
                        &[("1.0", "100%"), ("1.25", "125%"), ("1.5", "150%"), ("2.0", "200%")],
                        "1.0",
                    ),
                    c(
                        "mon.orientation",
                        "Orientação",
                        "Rotação da tela",
                        ICON_DESKTOP,
                        &[("normal", "Paisagem"), ("left", "Retrato esq."), ("right", "Retrato dir."), ("inverted", "Invertida")],
                        "normal",
                    ),
                    i("mon.primary", "Monitor principal", "Define onde a barra e o painel abrem", ICON_DESKTOP, "Automático"),
                ],
            },
            Group {
                title: "Recursos da tela",
                desc: "Espelhamento, conforto visual e cor",
                rows: vec![
                    t("mon.mirror", "Espelhamento", "Duplica a mesma imagem em todos os monitores", ICON_DESKTOP, false),
                    t("mon.night_light", "Luz noturna", "Reduz a luz azul em horários configurados", ICON_MOON, false),
                    t("mon.vrr", "VRR (quando suportado)", "Sincronização adaptativa de quadros", ICON_BOLT, false),
                    i("mon.color_profile", "Perfil de cores", "Perfil ICC do monitor", ICON_PALETTE, "Padrão"),
                ],
            },
        ],
        "keyboard" => vec![
            Group {
                title: "Teclado",
                desc: "Layout, idioma e repetição",
                rows: vec![
                    i("kb.layout", "Layout do teclado", "Configuração ativa do compositor", ICON_DESKTOP, "Sistema"),
                    i("kb.language", "Idioma", "Idioma de entrada atual", ICON_GLOBE, "pt-BR"),
                    c(
                        "kb.repeat_rate",
                        "Velocidade de repetição",
                        "Teclas seguradas repetem mais rápido ou devagar",
                        ICON_BOLT,
                        &[("slow", "Lenta"), ("normal", "Média"), ("fast", "Rápida")],
                        "normal",
                    ),
                    c(
                        "kb.repeat_delay",
                        "Atraso de repetição",
                        "Tempo antes de iniciar a repetição",
                        ICON_CLOCK,
                        &[("short", "Curto"), ("medium", "Médio"), ("long", "Longo")],
                        "medium",
                    ),
                ],
            },
            Group {
                title: "Atalhos",
                desc: "Atalhos globais do MangoWC",
                rows: vec![
                    i("kb.shortcuts", "Atalhos globais", "Configurados em ~/.config/mango/config.conf", ICON_WIDGETS, "Ver config do Mango"),
                    t("kb.custom_shortcuts", "Atalhos personalizados", "Permite atalhos extras do usuário", ICON_PLUS, true),
                    i("kb.launcher", "Abrir o launcher", "Atalho padrão do launcher externo", ICON_LAUNCHER, "Super+D"),
                    i("kb.panel", "Abrir o painel do shell", "Centro de controle e configurações", ICON_SLIDERS, "Super+S"),
                ],
            },
        ],
        "mouse" => vec![
            Group {
                title: "Ponteiro",
                desc: "Velocidade, aceleração e botões",
                rows: vec![
                    c(
                        "mouse.speed",
                        "Velocidade do ponteiro",
                        "Sensibilidade do mouse e touchpad",
                        ICON_ROCKET,
                        &[("slow", "Lenta"), ("normal", "Média"), ("fast", "Rápida")],
                        "normal",
                    ),
                    c(
                        "mouse.accel",
                        "Aceleração",
                        "Curva de aceleração do ponteiro",
                        ICON_BOLT,
                        &[("off", "Desligada"), ("flat", "Padrão"), ("high", "Alta")],
                        "flat",
                    ),
                    c(
                        "mouse.primary",
                        "Botão principal",
                        "Botão usado para clicar e arrastar",
                        ICON_SLIDERS,
                        &[("left", "Esquerdo"), ("right", "Direito")],
                        "left",
                    ),
                    c(
                        "mouse.dclick",
                        "Velocidade do duplo clique",
                        "Intervalo aceito para duplo clique",
                        ICON_CLOCK,
                        &[("slow", "Lenta"), ("normal", "Média"), ("fast", "Rápida")],
                        "normal",
                    ),
                ],
            },
            Group {
                title: "Touchpad e gestos",
                desc: "Rolagem e toques",
                rows: vec![
                    t("mouse.natural", "Rolagem natural", "Inverte a direção da rolagem", ICON_SLIDERS, false),
                    t("mouse.tap", "Clique com toque", "Toque no touchpad equivale a clicar", ICON_FORWARD, true),
                    t("mouse.two_finger", "Rolagem com dois dedos", "Rolagem suave com dois dedos", ICON_SLIDERS, true),
                    i("mouse.gestures", "Gestos 3/4 dedos", "Ações configuráveis no MangoWC", ICON_WIDGETS, "Padrão"),
                ],
            },
        ],
        "audio" => vec![
            Group {
                title: "Saída e entrada",
                desc: "Dispositivos e volumes do pipewire",
                rows: vec![
                    t("audio.mute", "Silenciar saída", "Muta ou restaura o áudio principal", ICON_VOLUME, false),
                    t("audio.mic_mute", "Silenciar microfone", "Muta ou restaura a captura de voz", ICON_MIC, false),
                    i("audio.output", "Dispositivo de saída", "Rota de áudio padrão", ICON_VOLUME, "Padrão (PipeWire)"),
                    i("audio.input", "Dispositivo de entrada", "Microfone padrão", ICON_MIC, "Padrão (PipeWire)"),
                    t("audio.per_app", "Volume por aplicativo", "Controle individual de cada app", ICON_SLIDERS, true),
                ],
            },
            Group {
                title: "Qualidade e sons",
                desc: "Perfil de áudio e feedback do sistema",
                rows: vec![
                    c(
                        "audio.profile",
                        "Perfil de áudio",
                        "Configuração de canais da saída",
                        ICON_SLIDERS,
                        &[("auto", "Automático"), ("stereo", "Estéreo"), ("surround", "Surround")],
                        "auto",
                    ),
                    t("audio.noise_cancel", "Cancelamento de ruído", "Redução de ruído na entrada (se suportado)", ICON_MIC, false),
                    t("audio.system_sounds", "Sons do sistema", "Feedback sonoro de ações e alertas", ICON_MUSIC, true),
                    t("audio.visualizer", "Visualizador de áudio", "Barras cava na aba de música", ICON_MUSIC, true),
                ],
            },
        ],
        "network" => vec![
            Group {
                title: "Conexões",
                desc: "Wi-Fi, Bluetooth e redes virtuais",
                rows: vec![
                    t("net.wifi", "Wi-Fi", "Ativa ou desativa o adaptador sem fio", ICON_WIFI, true),
                    t("net.bt", "Bluetooth", "Ativa ou desativa o rádio Bluetooth", ICON_BLUETOOTH, true),
                    t("net.ethernet", "Conexão Ethernet", "Preferir rede cabeada quando disponível", ICON_FORWARD, true),
                    t("net.vpn", "VPN", "Conectar via perfis configurados", ICON_LOCK, false),
                    t("net.proxy", "Proxy", "Usar proxy do sistema", ICON_GLOBE, false),
                ],
            },
            Group {
                title: "Rede",
                desc: "DNS, redes salvas e diagnóstico",
                rows: vec![
                    i("net.saved", "Redes salvas", "Gerenciadas via nmcli", ICON_WIFI, "Gerenciar via nmcli"),
                    c(
                        "net.dns",
                        "DNS",
                        "Servidor de nomes utilizado",
                        ICON_GLOBE,
                        &[("auto", "Automático"), ("cloudflare", "1.1.1.1"), ("google", "8.8.8.8")],
                        "auto",
                    ),
                    i("net.info", "Informações de conexão", "IP, gateway e estado em tempo real", ICON_INFO, "Ver aba Sistema/Centro"),
                ],
            },
        ],
        "notifications" => vec![
            Group {
                title: "Notificações",
                desc: "Como os alertas do sistema são exibidos",
                rows: vec![
                    t("notif.enabled", "Ativar notificações", "Exibe alertas de aplicativos e do sistema", ICON_BELL, true),
                    t("notif.dnd", "Modo Não Perturbe", "Silencia alertas temporariamente", ICON_MOON, false),
                    t("notif.history", "Histórico", "Mantém as notificações recentes", ICON_CLOCK, true),
                    t("notif.sounds", "Sons", "Toca um som ao receber notificações", ICON_VOLUME, true),
                    t("notif.preview", "Pré-visualizações", "Mostra o conteúdo na notificação", ICON_IMAGE, true),
                    t("notif.lock_screen", "Notificações na tela bloqueada", "Exibe alertas mesmo com a sessão bloqueada", ICON_LOCK, false),
                ],
            },
            Group {
                title: "Posicionamento e tempo",
                desc: "Onde e por quanto tempo aparecem",
                rows: vec![
                    c(
                        "notif.position",
                        "Posição na tela",
                        "Canto onde os popups são empilhados",
                        ICON_DESKTOP,
                        &[("top-right", "Sup. direito"), ("top-center", "Sup. centro"), ("bottom-right", "Inf. direito")],
                        "top-right",
                    ),
                    c(
                        "notif.duration",
                        "Duração",
                        "Tempo visível antes de recolher ao histórico",
                        ICON_CLOCK,
                        &[("3s", "3 s"), ("5s", "5 s"), ("8s", "8 s"), ("sticky", "Permanente")],
                        "5s",
                    ),
                ],
            },
        ],
        "power" => vec![
            Group {
                title: "Energia",
                desc: "Perfis e economia de bateria",
                rows: vec![
                    i("pwr.profile", "Perfil de energia", "Alternável no Centro de Controle", ICON_BOLT, "balanced / performance / economy"),
                    t("pwr.auto_suspend", "Suspensão automática", "Suspende a sessão após inatividade", ICON_MOON, false),
                    t("pwr.auto_brightness", "Brilho automático", "Ajusta o brilho conforme o ambiente (se suportado)", ICON_SUN, false),
                ],
            },
            Group {
                title: "Inatividade e botões",
                desc: "Ações padrão de energia",
                rows: vec![
                    i("pwr.idle", "Tempo de inatividade", "Antes de bloquear ou suspender", ICON_CLOCK, "Nunca"),
                    i("pwr.lid", "Ao fechar a tampa", "Ação em notebooks", ICON_LOCK, "Suspender"),
                    i("pwr.button", "Botão de energia", "Ação ao pressionar o botão físico", ICON_POWER, "Menu"),
                ],
            },
        ],
        "privacy" => vec![
            Group {
                title: "Bloqueio e sessão",
                desc: "Proteção da sessão gráfica",
                rows: vec![
                    t("priv.lock_screen", "Bloqueio de tela", "Usa o Pulsar Lock ao bloquear", ICON_LOCK, true),
                    c(
                        "priv.lock_timeout",
                        "Tempo para bloqueio automático",
                        "Inatividade antes de trancar a sessão",
                        ICON_CLOCK,
                        &[("1m", "1 min"), ("5m", "5 min"), ("10m", "10 min"), ("15m", "15 min")],
                        "5m",
                    ),
                    i("priv.lock_delay", "Backend de bloqueio", "Tela de bloqueio integrada", ICON_LOCK, "Pulsar Lock"),
                ],
            },
            Group {
                title: "Privacidade",
                desc: "Dados locais e permissões",
                rows: vec![
                    t("priv.activity_history", "Histórico de atividades", "Registra aplicativos recentes", ICON_CLOCK, false),
                    t("priv.location", "Acesso à localização", "Permite consultas de clima por localização", ICON_GLOBE, true),
                    t("priv.clipboard_history", "Limpeza de dados temporários", "Remove histórico da área de transferência ao sair", ICON_FOLDER, false),
                ],
            },
        ],
        "accessibility" => vec![
            Group {
                title: "Visão",
                desc: "Contraste, texto e foco",
                rows: vec![
                    t("a11y.high_contrast", "Alto contraste", "Reforça contraste de textos e bordas", ICON_PALETTE, false),
                    t("a11y.large_text", "Texto grande", "Aumenta o tamanho padrão dos textos", ICON_SLIDERS, false),
                    t("a11y.magnifier", "Ampliação", "Lupa de tela do compositor", ICON_SEARCH, false),
                    t("a11y.focus_highlight", "Destaque de foco", "Contorno visível no elemento focado", ICON_WIDGETS, true),
                ],
            },
            Group {
                title: "Movimento e áudio",
                desc: "Redução de estímulos e leitores",
                rows: vec![
                    t("a11y.reduce_motion", "Reduzir animações", "Desativa animações do Pulsar Shell", ICON_MINUS, false),
                    t("a11y.screen_reader", "Leitor de tela", "Suporte a leitores externos", ICON_VOLUME, false),
                    t("a11y.visual_alerts", "Indicadores visuais de áudio", "Pisca a tela em alertas sonoros", ICON_BELL, false),
                ],
            },
        ],
        "language" => vec![Group {
            title: "Idioma e região",
            desc: "Localização, formatos e fuso horário",
            rows: vec![
                i("lang.ui", "Idioma da interface", "Idioma dos textos do shell", ICON_GLOBE, "pt-BR (padrão)"),
                c(
                    "lang.date",
                    "Formato de data",
                    "Ordem de dia, mês e ano",
                    ICON_CLOCK,
                    &[("auto", "Automático"), ("dmy", "DD/MM/AAAA"), ("mdy", "MM/DD/AAAA")],
                    "auto",
                ),
                c(
                    "lang.time",
                    "Formato de hora",
                    "Relógio de 24 ou 12 horas",
                    ICON_CLOCK,
                    &[("24h", "24 horas"), ("12h", "12 horas")],
                    "24h",
                ),
                i("lang.tz", "Fuso horário", "Herdado do sistema", ICON_GLOBE, "Sistema"),
                c(
                    "lang.number",
                    "Formato numérico",
                    "Separadores decimais e de milhar",
                    ICON_SLIDERS,
                    &[("auto", "Automático"), ("br", "1.234,56"), ("us", "1,234.56")],
                    "auto",
                ),
                i("lang.currency", "Moeda", "Símbolo monetário regional", ICON_INFO, "Regional"),
            ],
        }],
        "extensions" => vec![Group {
            title: "Extensões e plugins",
            desc: "Capacidades adicionais do shell e da loja",
            rows: vec![
                i("ext.installed", "Extensões instaladas", "Módulos extras carregados", ICON_WIDGETS, "Nenhuma"),
                t("ext.enable", "Ativar extensões", "Permite carregar extensões instaladas", ICON_BOLT, true),
                i("ext.plugins", "Plugins", "Widgets e integrações adicionais", ICON_FOLDER, "Gerenciar via Loja/Widgets"),
                i("ext.repos", "Repositórios", "Índice usado pela loja de widgets", ICON_GLOBE, "store.index_url"),
            ],
        }],
        "apps" => vec![
            Group {
                title: "Aplicativos padrão",
                desc: "Handlers usados pelo sistema e launcher",
                rows: vec![
                    i("apps.default_browser", "Navegador padrão", "Handler de HTTP/HTTPS", ICON_GLOBE, "Sistema"),
                    i("apps.default_files", "Gerenciador de arquivos", "Handler de diretórios", ICON_FOLDER, "Sistema"),
                    i("apps.default_terminal", "Terminal padrão", "Definido nas configurações do launcher", ICON_TERMINAL, "foot"),
                    i("apps.associations", "Associações de arquivos", "Tipo MIME para cada aplicativo", ICON_COGS, "Sistema"),
                ],
            },
            Group {
                title: "Execução",
                desc: "Inicialização e segundo plano",
                rows: vec![
                    t("apps.autostart", "Aplicativos de inicialização", "Abre apps definidos no login", ICON_ROCKET, true),
                    t("apps.background", "Aplicativos em segundo plano", "Permite serviços persistentes", ICON_SLIDERS, true),
                ],
            },
        ],
        "session" => vec![
            Group {
                title: "Login e sessão",
                desc: "Inicialização do Pulsar Shell no MangoWC",
                rows: vec![
                    t("sess.autostart_shell", "Iniciar shell no login", "Sobe o daemon infinite-shell junto da sessão", ICON_ROCKET, true),
                    t("sess.restore", "Restaurar sessão anterior", "Reabre janelas e workspaces ao entrar", ICON_CLOCK, false),
                    t("sess.autostart_lock", "Bloquear ao iniciar", "Abre o Pulsar Lock logo após o login", ICON_LOCK, false),
                    t("sess.remember_windows", "Lembrar janelas abertas", "Salva a disposição das janelas", ICON_WIDGETS, false),
                    i("sess.lock", "Tela de bloqueio", "Bloqueio gráfico integrado", ICON_LOCK, "Pulsar Lock"),
                    i("sess.default", "Sessão padrão", "Compositor utilizado", ICON_DESKTOP, "MangoWC"),
                    i("sess.restart", "Reinicialização do shell", "Recarrega daemon e configurações", ICON_SHUFFLE, "infinite-shell reload"),
                ],
            },
        ],
        "advanced" => vec![Group {
            title: "Desenvolvimento e diagnóstico",
            desc: "Opções avançadas, logs e redefinição",
            rows: vec![
                t("adv.experimental", "Configurações experimentais", "Habilita recursos ainda em teste", ICON_BOLT, false),
                t("adv.debug", "Depuração", "Logs mais detalhados do shell", ICON_COGS, false),
                t("adv.reduce_resources", "Modo de economia de recursos", "Reduz efeitos e taxa de atualização", ICON_LEAF, false),
                i("adv.logs", "Logs", "Saída do daemon e surfaces", ICON_FOLDER, "~/.cache/infinite-shell/daemon.log"),
                i("adv.render", "Backend gráfico", "Renderização por software (tiny-skia) sobre Wayland layer-shell", ICON_DESKTOP, "Wayland layer-shell (wlr)"),
                i("adv.config", "Arquivo de configuração", "Local do config.toml", ICON_FOLDER, "~/.config/infinite-shell/config.toml"),
                i("adv.reset", "Restaurar padrões", "Remova o config.toml e reinicie o daemon", ICON_SHUFFLE, "config.toml"),
            ],
        }],
        "about" => vec![
            Group {
                title: "Sobre o Pulsar Shell",
                desc: "Informações da versão instalada",
                rows: vec![
                    i("about.name", "Nome", "Ambiente de desktop em Rust para MangoWC", ICON_LAUNCHER, "Pulsar Shell"),
                    i("about.version", "Versão", "Edição atual", ICON_INFO, "Nebulosa V1.0"),
                    i("about.license", "Licença", "Definida no repositório", ICON_INFO, "Open source"),
                    i("about.repo", "Repositório", "Dotfiles e código-fonte", ICON_GLOBE, "Infinite-MangoWC-Dotfiles"),
                    i("about.shell", "Shell", "Binário principal do ambiente", ICON_TERMINAL, "infinite-shell (Rust)"),
                    i("about.compositor", "Compositor alvo", "Gerenciador de janelas Wayland", ICON_DESKTOP, "MangoWC (wlroots)"),
                ],
            },
            Group {
                title: "Design e inspiração",
                desc: "Estilo Material 3 e ecossistema",
                rows: vec![
                    i("about.inspiration", "Inspiração visual", "Painel, opções e componentes", ICON_PALETTE, "DankMaterialShell / Dux"),
                    i("about.palette", "Paleta", "Cores dinâmicas por Matugen", ICON_PALETTE, "Material 3 · Matugen"),
                    i("about.widgets", "Widgets", "Barra, dock e módulos modulares", ICON_WIDGETS, "Modulares e externos"),
                ],
            },
        ],
        // Sessão de gerenciamento: última da lista.
        "gerenciamento" => vec![
            Group {
                title: "Gerenciamento",
                desc: "Bluetooth, rede e energia",
                rows: vec![
                    t("net.bt", "Bluetooth", "Ativa ou desativa o rádio Bluetooth", ICON_BLUETOOTH, true),
                    t("net.wifi", "Wi-Fi", "Ativa ou desativa o adaptador sem fio", ICON_WIFI, true),
                    t("audio.mute", "Silenciar saída", "Muta ou restaura o áudio principal", ICON_VOLUME, false),
                    t("pwr.auto_suspend", "Suspensão automática", "Suspende a sessão após inatividade", ICON_MOON, false),
                    c(
                        "pwr.profile",
                        "Perfil de energia",
                        "Alternável no Centro de Controle",
                        ICON_BOLT,
                        &[("balanced", "Equilibrado"), ("performance", "Desempenho"), ("economy", "Economia")],
                        "balanced",
                    ),
                    i("pwr.idle", "Tempo de inatividade", "Antes de bloquear ou suspender", ICON_CLOCK, "Nunca"),
                ],
            },
        ],
        // Sessão de personalização do painel do shell.
        "painel" => vec![
            Group {
                title: "Painel do shell",
                desc: "Tamanho, opacidade e posicionamento do painel",
                rows: vec![
                    c(
                        "panel.size",
                        "Tamanho do painel",
                        "Ajusta a largura e altura do painel",
                        ICON_SLIDERS,
                        &[("comfort", "Conforto"), ("medio", "Médio"), ("larg", "Largo")],
                        "medio",
                    ),
                    t("panel.opacity", "Opacidade do painel", "Reduz a transparência do fundo do painel", ICON_PALETTE, false),
                    c(
                        "panel.position",
                        "Posição do painel",
                        "Onde o painel abre na tela",
                        ICON_DESKTOP,
                        &[("auto", "Automática"), ("top", "Topo"), ("bottom", "Base")],
                        "auto",
                    ),
                    i("panel.bar_pos", "Barra", "Posição da barra (baixo, cima, esquerda, direita)", ICON_DESKTOP, "Canto superior"),
                ],
            },
        ],
        _ => vec![Group {
            title: "Sessão",
            desc: "Sem opções disponíveis",
            rows: vec![i("na", "Sessão sem opções", "Nada para configurar aqui", ICON_INFO, "—")],
        }],
    }
}

fn toggle_state(app: &OverlayApp, key: &str, default: bool) -> bool {
    let cfg = &app.cfg;
    match key {
        "fx.animations" | "a11y.reduce_motion" => cfg.general.animations,
        "notif.enabled" => cfg.settings.get(key).copied().unwrap_or(true),
        "audio.mute" => app
            .core
            .system
            .lock()
            .map(|s| !s.muted)
            .unwrap_or(!default),
        "audio.mic_mute" => app
            .core
            .system
            .lock()
            .map(|s| !s.mic_muted)
            .unwrap_or(!default),
        "net.wifi" => app
            .core
            .system
            .lock()
            .map(|s| s.wifi.connected || s.ethernet)
            .unwrap_or(true),
        "net.bt" => app
            .core
            .system
            .lock()
            .map(|s| s.bt_powered)
            .unwrap_or(false),
        _ => cfg.settings.get(key).copied().unwrap_or(default),
    }
}

pub(crate) fn draw(
    app: &mut OverlayApp,
    painter: &mut Painter,
    pm: &mut Pixmap,
    w: f32,
    h: f32,
    session: &str,
    tab_idx: usize,
) {
    let pal = app.pal.clone();
    let cfg = app.cfg.clone();
    let oy = -app.scroll[tab_idx];
    let pad = 16.0f32;
    let card_x = pad;
    let card_w = w - pad * 2.0;
    let inner_x = card_x + 18.0;
    let inner_w = card_w - 36.0;
    let groups = groups_for(session);

    let mut y = 8.0f32;
    let mut total_h = 8.0f32;
    for group in &groups {
        let gy = y + oy;
        let mut gh = 62.0f32;
        for row in &group.rows {
            gh += match row.kind {
                Kind::Choice { .. } => 86.0,
                Kind::Toggle(_) | Kind::Info(_) => 58.0,
            } + 4.0; // mais espaçamento vertical entre linhas
        }
        gh += 8.0;

        app.section(pm, card_x, gy, card_w, gh, None, painter);
        // Group heading (DMS-style card header).
        painter.text_top(pm, inner_x, gy + 14.0, group.title, 12.0, pal.fg());
        painter.text_top(pm, inner_x, gy + 32.0, group.desc, 9.0, pal.dim());
        fill_round_rect(
            pm,
            inner_x,
            gy + 50.0,
            inner_w,
            1.0,
            0.0,
            with_alpha_value(pal.fg(), 0.07),
        );

        let mut ry = gy + 58.0;
        for (ri, row) in group.rows.iter().enumerate() {
            let row_h = match row.kind {
                Kind::Choice { .. } => 86.0,
                Kind::Toggle(_) | Kind::Info(_) => 58.0,
            };
            let idx = app.hits.len();
            let hover = app.hover == Some(idx);
            // Row icon in a tonal circle.
            let icon_cx = inner_x + 18.0;
            let icon_cy = ry + 28.0;
            fill_round_rect(
                pm,
                inner_x,
                ry + 9.0,
                36.0,
                36.0,
                12.0,
                if hover {
                    mix(pal.container_highest(), pal.primary(), 0.14)
                } else {
                    pal.container_highest()
                },
            );
            draw_icon_box(painter, pm, icon_cx, icon_cy, row.glyph, 13.0, pal.primary());

            let text_x = inner_x + 48.0;
            match &row.kind {
                Kind::Toggle(default) => {
                    if hover {
                        fill_round_rect(pm, inner_x - 8.0, ry + 2.0, inner_w + 16.0, row_h - 4.0, 14.0, pal.hover());
                        // Redraw icon tile over the hover fill.
                        fill_round_rect(
                            pm,
                            inner_x,
                            ry + 9.0,
                            36.0,
                            36.0,
                            12.0,
                            mix(pal.container_highest(), pal.primary(), 0.14),
                        );
                        draw_icon_box(painter, pm, icon_cx, icon_cy, row.glyph, 13.0, pal.primary());
                    }
                    painter.text_top(pm, text_x, ry + 12.0, row.label, 10.5, pal.fg());
                    let d = fit_text(painter, row.desc, 9.0, inner_w - 160.0);
                    painter.text_top(pm, text_x, ry + 30.0, &d, 9.0, pal.dim());
                    let on = toggle_state(app, row.key, *default);
                    let tx = inner_x + inner_w - 46.0;
                    let key_s = row.key.to_string();
                    app.toggle_control(pm, tx, ry + 16.0, &key_s, on);
                    app.hit(
                        inner_x - 8.0,
                        ry + 2.0,
                        inner_w + 16.0,
                        row_h - 4.0,
                        Act::ToggleSetting(row.key.to_string()),
                    );
                }
                Kind::Choice { options, default } => {
                    painter.text_top(pm, text_x, ry + 8.0, row.label, 10.5, pal.fg());
                    let d = fit_text(painter, row.desc, 9.0, inner_w - 56.0);
                    painter.text_top(pm, text_x, ry + 25.0, &d, 9.0, pal.dim());
                    let selected = cfg
                        .choices
                        .get(row.key)
                        .map(|s| s.as_str())
                        .unwrap_or(*default);
                    let n = options.len().max(1) as f32;
                    let gap = 6.0f32;
                    let avail = inner_w - 48.0;
                    let bw = ((avail - gap * (n - 1.0)) / n).floor().max(48.0);
                    let by = ry + 48.0;
                    for (oi, (id, label)) in options.iter().enumerate() {
                        let on = selected.eq_ignore_ascii_case(id);
                        app.button(
                            painter,
                            pm,
                            text_x + oi as f32 * (bw + gap),
                            by,
                            bw,
                            28.0,
                            label,
                            None,
                            on,
                            Some(Act::SetChoice(row.key.to_string(), (*id).to_string())),
                            9.0,
                        );
                    }
                }
                Kind::Info(value) => {
                    if hover {
                        fill_round_rect(pm, inner_x - 8.0, ry + 2.0, inner_w + 16.0, row_h - 4.0, 14.0, pal.hover());
                        fill_round_rect(
                            pm,
                            inner_x,
                            ry + 9.0,
                            36.0,
                            36.0,
                            12.0,
                            mix(pal.container_highest(), pal.primary(), 0.14),
                        );
                        draw_icon_box(painter, pm, icon_cx, icon_cy, row.glyph, 13.0, pal.primary());
                    }
                    let vw_max = (inner_w * 0.42).max(80.0);
                    let (shown_val, vw) = {
                        let fitted = fit_text(painter, value, 9.0, vw_max);
                        let wv = painter.text_width(&fitted, 9.0);
                        (fitted, wv)
                    };
                    let label_max = (inner_w - 48.0 - vw - 24.0).max(60.0);
                    let lbl = fit_text(painter, row.label, 10.5, label_max);
                    painter.text_top(pm, text_x, ry + 12.0, &lbl, 10.5, pal.fg());
                    let d = fit_text(painter, row.desc, 9.0, label_max);
                    painter.text_top(pm, text_x, ry + 30.0, &d, 9.0, pal.dim());
                    let pill_w = vw + 18.0;
                    let pill_x = inner_x + inner_w - pill_w;
                    fill_round_rect(
                        pm,
                        pill_x,
                        ry + 17.0,
                        pill_w,
                        24.0,
                        12.0,
                        with_alpha_value(pal.secondary_container(), 0.72),
                    );
                    painter.text(
                        pm,
                        pill_x + 9.0,
                        ry + 17.0 + 16.5,
                        &shown_val,
                        9.0,
                        pal.on_secondary_container(),
                    );
                    app.hit(
                        inner_x - 8.0,
                        ry + 2.0,
                        inner_w + 16.0,
                        row_h - 4.0,
                        Act::Tab(tab_idx),
                    );
                }
            }
            // Subtle divider between rows.
            if ri + 1 < group.rows.len() {
                fill_round_rect(
                    pm,
                    inner_x + 44.0,
                    ry + row_h - 1.0,
                    inner_w - 44.0,
                    1.0,
                    0.0,
                    with_alpha_value(pal.fg(), 0.05),
                );
            }
            ry += row_h + 4.0;
        }
        y += gh + 12.0;
        total_h = y;
    }
    app.max_scroll[tab_idx] = (total_h - h + 8.0).max(0.0);
}
