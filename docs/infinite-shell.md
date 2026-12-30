# Infinite Shell — shell Wayland completo em Rust

O Infinite Shell substitui Waybar, `control-panel`, rofi/mlauncher e lockscreen
por um conjunto de binários Rust leves que compartilham o mesmo `Core` e a
mesma paleta Matugen. A inspiração visual vem de Noctalia, Caelestia e DMS
(Dux Material Shell), com foco em baixo consumo: **12–20 MB de RSS** para o
daemon completo (barra + dock + painéis), muito abaixo da meta de 900 MB com o
sistema todo aberto.

O código completo e a referência de todas as opções ficam em
[`../rust-panels/README.md`](../rust-panels/README.md).

## Componentes

| Binário | Função |
| --- | --- |
| `infinite-shell` | CLI + daemon: barra, dock, moldura e overlay com 30 abas |
| `infinite-launcher` | Launcher de aplicativos independente (8 layouts, toggle próprio) |
| `infinite-lock` | Lockscreen Caelestia (`--greeter` para seletor de usuários) |
| `infinite-installer` | Instalador TUI universal com sudo único |
| `wallpaper-picker` | Seletor de wallpapers transparente (`SUPER+W`) |
| `control-panel` | Painel legado mantido por compatibilidade |

### Barra, dock e moldura

- Modos da barra: `floating` (ilhas), `frame` (barra em largura total com
  cantos arredondados concisos e faixas de moldura sutis nas bordas),
  `attached` (fixa no topo) e `compact`.
- Zona exclusiva da barra: `bar.zone_enabled` + `bar.zone_pct` (0-100).
- Widgets à esquerda/centro/direita: launcher, áreas de trabalho, janela
  ativa, música + letra (centro), CPU/RAM, volume, rede/Wi-Fi, bateria,
  relógio, clima e widgets personalizados.

### Launcher independente

O `infinite-launcher` é um binário/app separado do painel de configuração,
com processo e layer-shell próprios. Abre pelo primeiro ícone da barra, por
`SUPER+D` ou `infinite-shell toggle launcher`; o toggle single-instance usa
`$XDG_RUNTIME_DIR/infinite-launcher.sock`. Layouts: `grid`, `list`, `compact`,
`spotlight`, `sidebar`, `docked`, `rofi` e `mint`; busca instantânea,
categorias, teclado (setas/Enter/Esc/Tab/PgUp/PgDn/Home/End/Backspace), mouse
(hover, clique, scroll, clique fora fecha) e recarga de config em tempo real.
A aba **Launcher** do painel só ajusta comportamento, layout, ícones, terminal
e atalhos do app externo.
- Primeiro ícone da barra (grid): abre/fecha o `infinite-launcher` independente.
- Centro da barra: música com letra sincronizada; clicar abre a aba Música.
- Dock inferior com ícones fixados/em execução, tamanho, opacidade, auto-hide
  e efeito de ampliação configuráveis. Modos de auto-hide: `off`, `hover`
  (padrão), `fullscreen`, `overlay` e `below`. Em `overlay`/`below` o dock
  usa layer acima/abaixo das janelas; em `fullscreen` fica escondido enquanto
  existir janela em tela cheia.
- Moldura (`bar.mode = "frame"`) desenha faixas de gradiente sutis nas
  bordas, com cantos cortados (estilo Noctalia); a barra ocupa a largura
  total com cantos arredondados concisos.

### Overlay (9 abas)

`SUPER+P` ou clique no widget de sistema abre o panel; `SUPER+D` abre direto
no Launcher. Abas:

1. **Centro** — CPU/RAM/uptime/bateria, Wi-Fi/Bluetooth/microfone/som, modos
   de energia e leve, volume/brilho, reproduzindo agora, clima atual + previsão
   semanal com sensação térmica, bloquear/suspender/reiniciar/desligar.
2. **Música** — capa, título/artista, letras, play/próxima/anterior,
   equalizador (8 presets + Cava) e grade de wallpapers com thumbnails.
3. **Aparência** — paleta Matugen (claro/escuro, esquema, fonte wallpaper/cor,
   cor personalizada, contraste, modo adaptativo, apps que recebem a paleta),
   animação/duração/FPS do wallpaper, modo da barra, dock e opções de ícones
   (Padrão, Material, Feather, Octicons e Liquid Glass).
4. **Launcher** — layouts `grid`, `list`, `compact`, `spotlight` e `lateral`,
   busca e terminal configurável.
5. **Sistema** — informações do sistema, RAM do shell, modos de energia
   (`economy`/`balanced`/`performance`), modos (`normal`/`light`/`ultra`),
   reload, instalador, bloqueio, suspender, reiniciar e desligar.
6. **Perfil** — nome, avatar (`~/.face` ou arquivo), usuários do sistema e
   troca de senha via PAM.
7. **Widgets** — organizar widgets da barra e loja de widgets (catálogo local +
   índice remoto em `store.index_url`).
8. **Dock** — customização dedicada do dock: ativar, ampliar, apps abertos,
   modo de auto-hide, opacidade, tamanho dos ícones, fixados e adicionar apps.
9. **Bar** — barra superior: modos, opacidade, arredondamento, zona exclusiva
   (`zone_enabled`) e percentual da zona (`zone_pct`).

### Paleta adaptativa

- `palette.adaptive = true` e `source = "wallpaper"`: cada troca de wallpaper
  regenera a paleta Matugen (`mode`, `scheme`, `contrast`) em segundo plano,
  serializada por `flock`, com log em `~/.cache/wallpaper-matugen.log`.
- Desligar o adaptativo (ou escolher `Cor`) normaliza `source = "color"` e a
  paleta passa a vir da cor fixa; o wallpaper não a altera mais.
- `palette.enabled_apps` filtra os templates em
  `~/.config/matugen/config.toml` (shell, foot, alacritty, firefox, zen,
  mango, quickshell, ascii_eye, btop, gtk, waybar).
- O template `infinite-shell.conf` gera `~/.config/infinite-shell/colors.conf`,
  observado pelo daemon para recarregar a tema sem reiniciar.

### Wallpapers

`~/.config/infinite-shell/wallpaper.conf` guarda `animation`, `duration` e
`fps`; `~/.config/infinite-shell/palette.conf` guarda o estado da paleta. O
script `wallpaper.sh` (embutido no daemon e em
`~/.config/infinite-shell/wallpaper.sh`) aplica com `awww` usando a transição
escolhida, com fallback para `swaybg`, `hyprpaper`, `feh` ou `xwallpaper`.
`--restore` é sempre instantâneo (`--transition-type none`). Vídeos usam
`mpvpaper` quando presente ou um quadro extraído com `ffmpeg`.

O `wallpaper-picker` (`SUPER+W`) continua transparente, com clique esquerdo
aplicando na hora, scroll com cooldown de 120 ms, fechamento com Esc/botão
direito/clique fora e toggle via `$XDG_RUNTIME_DIR/wallpaper-picker.sock`.

### Lockscreen e substituição do SDDM

`infinite-lock` é um binário separado (não sobe o `Core`): superfície
wlr-layer-shell Overlay fullscreen, teclado exclusivo, PAM assíncrono, visual
Caelestia com wallpaper + scrim, relógio/data, cartão de autenticação com
avatar e cartões de música (MPRIS), sistema (CPU/RAM/uptime/bateria) e clima.

- `SUPER+L` ou `infinite-shell lock` bloqueiam a tela; `Esc` não fecha;
  `Enter` autentica.
- `[lock] idle_timeout_secs > 0` liga o bloqueio automático via
  `ext-idle-notify-v1`.
- `infinite-lock --greeter [--user NOME] --session "comando-da-sessão"` mostra
  o seletor de usuários e inicia a sessão após o login. Para substituir o
  SDDM, inicie um compositor Wayland mínimo (por exemplo, Mango com config
  dedicada) rodando `infinite-lock --greeter --session "$SESSION_CMD"` como
  serviço de display; o SDDM deixa de ser necessário.

### Instalador universal

```sh
infinite-shell install   # ou infinite-installer
infinite-installer --list | --dry-run | --yes --apps foot,firefox-esr
```

- Detecta distro/família/gerenciador (`pacman`+AUR, `apt`, `dnf`, `zypper`,
  `apk`, `xbps`, `emerge`, `eopkg`, `nix`), init (`systemd`, OpenRC, runit,
  s6, SysVinit), libc, compiladores C, GPU, bateria/backlight, compositor e
  grupos `video`/`sudo`.
- Catálogo por categoria (terminal, launcher, browser, arquivos, editor,
  música, vídeo, imagem, screenshot, base, ferramentas, rede, dev) com
  overrides por gerenciador/distro e escolha do app padrão por categoria.
- Mostra o **resumo completo** antes de começar (ambiente, apps padrão, novos
  apps, indisponíveis, ações e aviso de sudo) e pede a senha do `sudo` **uma
  única vez**, reutilizando-a em todas as etapas.
- Instala helper `/usr/local/lib/infinite-shell/helper` com regra de sudoers
  validada por `visudo`, regra udev de brilho, grupo `video`, autostart XDG e
  integração idempotente no `~/.config/mango/config.conf` (faz backup e
  comenta `exec_once=waybar` / `control-panel` legados).
- Gera `config.toml`, `defaults.conf`, `palette.conf`, `wallpaper.conf`,
  `wallpaper.sh`, `cava.conf`, config Matugen filtrada e `colors.conf`.

### Mango

`dots/mango/config.conf` inicia o daemon e usa:

```ini
exec_once=/home/qprisma/.local/bin/infinite-shell daemon
bind=SUPER,w,spawn,/home/qprisma/.local/bin/wallpaper-picker
bind=SUPER,d,spawn,/home/qprisma/.local/bin/infinite-shell toggle launcher
bind=SUPER,p,spawn,/home/qprisma/.local/bin/infinite-shell toggle
bind=SUPER,l,spawn,/home/qprisma/.local/bin/infinite-shell lock
```

Se você usa outro gerenciador de configuração, os mesmos comandos podem ser
chamados por atalhos do compositor ou pelo socket
`$XDG_RUNTIME_DIR/infinite-shell.sock` (`infinite-shell toggle`, `open music`,
`close`, `eq bass`, `power economy`, `light ultra`, `palette adaptive on/off`,
`lock`, `wallpaper <caminho>` etc.).
