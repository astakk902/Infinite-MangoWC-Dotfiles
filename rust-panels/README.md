# Infinite Shell (`rust-panels`)

Shell completo e leve para Wayland (wlr-layer-shell), em Rust, inspirado em
Noctalia, Caelestia e DMS (Dux Material Shell). Reúne barra, dock, moldura,
painéis, launcher, lockscreen, seletor de wallpapers, instalador e store de
widgets em um único conjunto de binários pequenos que compartilham o mesmo
código e a mesma paleta Matugen.

Em uso normal (barra + dock + daemon) consome cerca de **12–20 MB de RAM** e
praticamente 0% de CPU em ocioso, muito abaixo da meta de 900 MB com o sistema
inteiro aberto.

## Binários

| Binário | Função |
| --- | --- |
| `infinite-shell` | CLI + daemon multi-superfície (barra, dock, moldura e overlay com 9 abas) |
| `infinite-lock` | Lockscreen estilo Caelestia e modo greeter (`--greeter`) |
| `infinite-installer` | Instalador TUI universal (distro, init, libc, pacotes, integração) |
| `wallpaper-picker` | Seletor de wallpapers transparente (`SUPER+W`) |
| `control-panel` | Painel legado em Rust (mantido para compatibilidade) |

## Compilar e instalar

Requer Rust edition 2024 (toolchain estável atual). As dependências são
declaradas no `Cargo.toml`; com o cache do Cargo presente dá para compilar
offline.

```bash
cargo build --release --offline --bins
install -Dm755 target/release/{infinite-shell,infinite-lock,infinite-installer,wallpaper-picker} ~/.local/bin/
```

Ou use o instalador, que copia os binários, configura o Matugen, instala
pacotes ausentes, cria o helper de sudoers, regra udev de brilho, autostart e
integração com o Mango:

```bash
infinite-shell install            # alias para infinite-installer
infinite-installer                # TUI interativa
infinite-installer --list         # mostra ambiente, apps e pacotes detectados
infinite-installer --dry-run      # mostra todo o plano sem executar nada
infinite-installer --yes --apps foot,firefox-esr
```

O instalador detecta distro/família/gerenciador (`pacman`+AUR, `apt`, `dnf`,
`zypper`, `apk`, `xbps`, `emerge`, `eopkg`, `nix`), init (systemd, OpenRC,
runit, s6, SysVinit), libc (glibc/musl), compiladores C (`gcc`, `clang`, `cc`,
`musl-gcc`, `tcc`), compositor, GPU, bateria, backlight e grupos. Antes de
começar mostra o resumo completo (apps padrão, o que será instalado, o que
está indisponível e todas as ações) e pede a senha do `sudo` **uma única vez**,
reutilizando-a durante toda a instalação.

### Configuração inicial

```bash
infinite-shell setup
```

Cria/atualiza `~/.config/infinite-shell/`:

- `config.toml` — todas as preferências (barra, dock, paleta, wallpaper,
  clima, música, launcher, energia, perfil, widgets, lock, store);
- `palette.conf` e `wallpaper.conf` — espelhos `key=value` lidos pelo
  `wallpaper.sh`;
- `wallpaper.sh` — script de aplicação com transição e Matugen;
- `matugen-base.toml`, `~/.config/matugen/config.toml` e o template
  `~/.config/matugen/templates/infinite-shell.conf`;
- `colors.conf` — paleta gerada pelo Matugen a partir do wallpaper atual.

Callbacks de paleta por aplicativo são filtrados em
`~/.config/matugen/config.toml` conforme `palette.enabled_apps` (shell, foot,
alacritty, firefox, zen, mango, quickshell, ascii_eye, btop, gtk, waybar).

## Uso diário

```text
infinite-shell daemon                  inicia barra, dock, moldura e IPC
infinite-shell toggle [aba]            alterna o painel (ou uma aba específica)
infinite-shell open|close [aba]        controla o overlay
infinite-shell status                  estado do daemon/aba/modos
infinite-shell reload                  recarrega config e paleta
infinite-shell lock                    bloqueia a tela (infinite-lock)
infinite-shell picker                  abre/fecha o seletor de wallpapers
infinite-shell wallpaper [caminho]     aplica um wallpaper
infinite-shell brightness up|down|N    ajusta brilho
infinite-shell volume up|down|mute|N   ajusta volume
infinite-shell power economy|balanced|performance
infinite-shell light normal|light|ultra
infinite-shell eq on|off|<preset>      equalizador (flat, bass, voice, rock, ...)
infinite-shell palette [adaptive on|off]
infinite-shell notify <mensagem>
infinite-shell setup
infinite-shell lock|--version|--help
```

O daemon fala por um socket Unix em `$XDG_RUNTIME_DIR/infinite-shell.sock`
(pid em `infinite-shell.pid`). Ele supervisiona cada superfície em sua própria
thread e recria barra/dock/moldura quando a configuração muda; o overlay só é
criado enquanto está aberto. O loop principal usa `poll()` com 250 ms em
ocioso e 80 ms com o painel aberto.

### Barra

Modos em `[bar] mode`:

- `floating` — ilhas arredondadas separadas (esquerda, centro, direita);
- `frame` — barra em largura total com cantos arredondados concisos e
  faixas de moldura sutis nas quatro bordas (cantos cortados, estilo Noctalia);
- `bar.zone_enabled` + `bar.zone_pct` (0-100): quando ativado, parte da
  altura da barra é usada como zona exclusiva (padrão: desativado).
- `attached` — barra anexada à borda superior;
- `compact` — versão reduzida.

Widgets configuráveis em `bar.left`, `bar.center` e `bar.right`: launcher,
áreas de trabalho (Mango), janela ativa, música + letra (centro), sistema
(CPU/RAM), volume, rede/Wi-Fi, bateria, relógio, clima e widgets personalizados.
O widget de música no centro mostra a faixa e a letra sincronizada; clicar abre
o painel de música. Cliques na barra usam o mesmo `Core` do daemon.

### Dock, launcher e overlay

- Dock inferior configurável (`dock.enabled`, `auto_hide` com modos
  `off`, `hover`, `fullscreen`, `overlay`, `below` — padrão `hover`,
  `icon_size`, `magnify`, `show_running`, `opacity`, `pinned`) com apps
  fixados e em execução. Em modo `overlay`/`below` o dock usa layer acima/
  abaixo das janelas; em `fullscreen` fica escondido enquanto existir janela
  em tela cheia.
- Launcher com layouts `grid`, `list`, `compact`, `spotlight`, `lateral`,
  `docked` (Windows: fileira horizontal), `rofi` (lista centralizada compacta)
  e `mint` (categorias + lista, estilo Linux Mint), busca, cálculo simples e
  terminal configurável (`launcher.terminal`).
- Overlay único com 9 abas:
  1. **Centro** — CPU/RAM/uptime/bateria, toggles de Wi-Fi, Bluetooth,
     microfone e som, modo de energia, modo leve, sliders de volume/brilho,
     agora tocando, clima atual e previsão semanal com sensação térmica,
     ações de bloquear/suspender/reiniciar/desligar;
  2. **Música** — capa, título/artista, letras, controles
     anterior/play/próxima, equalizador com 8 presets (`flat`, `bass`,
     `voice`, `treble`, `rock`, `pop`, `eletrônico`, `clássico`) e Cava em
     tempo real, grade de wallpapers com thumbnails e troca por clique;
  3. **Aparência** — paleta Matugen (modo claro/escuro, esquema, fonte
     wallpaper/cor fixa, cor personalizada, contraste, modo adaptativo,
     seleção de apps que recebem a paleta), animação/duração/FPS da troca de
     wallpaper, modo da barra, opções do dock e opções de ícones
     (Padrão, Material, Feather, Octicons e Liquid Glass);
  4. **Launcher** — escolha do layout e busca/teste do launcher;
  5. **Sistema** — informações do hardware/sistema/RAM do shell, modos de
     energia (`economy`/`balanced`/`performance`), modos leves
     (`normal`/`light`/`ultra`), recarregar config, abrir instalador, bloquear,
     suspender, reiniciar e desligar;
  6. **Perfil** — nome de exibição, avatar (arquivo ou `~/.face`), lista de
     usuários do sistema e troca de senha via PAM;
  7. **Widgets** — organizar widgets da barra (esquerda/centro/direita) e
     loja de widgets com catálogo pronto + índice remoto configurável em
     `store.index_url`;
  8. **Dock** — customização dedicada do dock: ativar, ampliar, apps abertos,
     modo de auto-hide, opacidade, tamanho dos ícones, fixados e adicionar
     aplicativos;
  9. **Bar** — barra superior: modos, opacidade, arredondamento, zona
     exclusiva (`zone_enabled`) e percentual da zona (`zone_pct`).

O overlay fecha com `Esc`, botão direito, clique fora ou pelo IPC. O teclado
só é capturado exclusivamente enquanto ele está aberto.

### Paleta Matugen

- `[palette] adaptive = true` + `source = "wallpaper"`: cada troca de wallpaper
  regenera a paleta (respeitando `mode`, `scheme` e `contrast`).
- `adaptive = false` / `source = "color"`: a paleta é gerada a partir da cor
  fixa `palette.color` e o wallpaper não a altera.
- Desligar o modo adaptativo no painel normaliza `source = "color"`;
  religar volta para `source = "wallpaper"` e reaplica.
- A geração passa por `flock` (`~/.cache/wallpaper-matugen.lock`), com log de
  falhas em `~/.cache/wallpaper-matugen.log`, para que trocas rápidas de
  wallpaper nunca rodem dois Matugen ao mesmo tempo.
- O daemon observa `~/.config/infinite-shell/colors.conf` e recarrega a paleta
  assim que o Matugen termina.

### Wallpaper e animações

`[wallpaper]` define `dir`, `animation` (`none`, `simple`, `fade`, `left`,
`right`, `top`, `bottom`, `wipe`, `wave`, `grow`, `center`, `any`, `outer`,
`random`), `duration` (0.1–5 s) e `fps` (15–120). O `wallpaper.sh` embutido:

- `--restore` (ou sem argumento) aplica o wallpaper salvo com
  `--transition-type none` (instantâneo no login);
- trocas explicitas usam a animação configurada (padrão fade 0.8 s, 60 fps,
  bezier `0.4,0,0.2,1`);
- vídeos (`mp4/webm/mkv/mov`) usam `mpvpaper` quando presente ou extraem um
  quadro em cache via `ffmpeg`;
- aplica por `awww` e, se indisponível, cai para `swaybg`, `hyprpaper`,
  `feh` ou `xwallpaper`;
- regenera a paleta em segundo plano somente quando o modo adaptativo está
  ligado e `source = wallpaper`.

O `wallpaper-picker` (`SUPER+W`) continua com fundo transparente, clique
esquerdo aplica, scroll de dois notches com cooldown de 120 ms, Esc/botão
direito/clique fora fecham, toggle pelo socket
`$XDG_RUNTIME_DIR/wallpaper-picker.sock`, CPU ocioso ~0%, fade 0.8 s/60 fps e
restauração instantânea.

### Equalizador (Cava + PipeWire)

O equalizador combina o visualizador Cava com um filtro real de 10 bandas via
PipeWire filter-chain. Oito presets (`flat`, `bass`, `voice`, `treble`, `rock`,
`pop`, `eletrônico`, `clássico`) são aplicados por um processo `pw-cli`
mantido vivo enquanto o EQ está ligado; ao desligar ou sair o sink padrão é
restaurado.

Exige `cava` (visual) e `pw-cli`/PipeWire (filtro). Sem PipeWire o painel
mostra o aviso correspondente e o restante da música continua funcionando.

### Música, letras, clima e MPRIS

- MPRIS via D-Bus com FFI dinâmica em `libdbus-1.so.3` (fallback quando o
  player não expõe MPRIS).
- Letras sincronizadas carregadas sob demanda (LRCLIB + cache local).
- Clima via Open-Meteo (sem chave), com sensação térmica, umidade, vento e
  previsão semanal; cidade configurável em `weather.city`.
- Perfil usa as informações do sistema + PAM (`libpam.so.0`/`libpam.so`)
  para validar a senha atual e trocar a senha do usuário.

### Lockscreen e greeter (`infinite-lock`)

Binário separado e leve (não sobe o `Core`), com uma única superfície
wlr-layer-shell Overlay full-screen, teclado exclusivo e autenticação PAM
assíncrona. Visual Caelestia: wallpaper com blur/scrim, relógio e data grandes,
cartão de autenticação com avatar/inicial e campo mascarado, e cartões de
música (MPRIS), sistema (CPU/RAM/uptime/bateria) e clima.

- `infinite-shell lock` ou `SUPER+L` bloqueiam a sessão; `Esc` não fecha a tela;
  `Enter` autentica e, ao acertar, o lock encerra.
- `lock.idle_timeout_secs > 0` ativa o bloqueio automático por
  `ext-idle-notify-v1` (o monitor só é iniciado quando o timeout é positivo).
- `lock.show_music`, `show_stats`, `show_weather` controlam os cartões.
- `infinite-lock --greeter [--user NOME] [--session CMD]` oferece o seletor de
  usuários e inicia a sessão após autenticar (para uso como greeter de sessão
  Wayland; SDDM pode ser substituído por um compositor Wayland iniciando
  `infinite-lock --greeter --session <comando-da-sessão>`).
- `infinite-lock --dump saida.png [--greeter]` renderiza a tela em PNG sem
  abrir superfície (testes/headless).

### Modos de energia e modo leve

- `power.mode`: `economy`, `balanced`, `performance` — aplicados pelo helper
  privilegiado (`/usr/local/lib/infinite-shell/helper`, sudoers NOPASSWD) via
  `/usr/local/bin/infinite-shell helper power <modo>`; inclui governor/EPP
  quando disponíveis.
- `power.light_mode`: `normal`, `light`, `ultra` — reduz animações, polling,
  efeitos/blur e orçamento de redraw do shell (útil em máquinas fracas ou
  sessões remotas).

## Integração com Mango

Em `~/.config/mango/config.conf`:

```ini
exec_once=/home/qprisma/.local/bin/infinite-shell daemon
bind=SUPER,w,spawn,/home/qprisma/.local/bin/wallpaper-picker
bind=SUPER,d,spawn,/home/qprisma/.local/bin/infinite-shell toggle launcher
bind=SUPER,p,spawn,/home/qprisma/.local/bin/infinite-shell toggle
bind=SUPER,l,spawn,/home/qprisma/.local/bin/infinite-shell lock
```

O `wallpaper.sh --restore` continua no `exec_once` original. O instalador
comenta `exec_once=waybar` e `exec_once=...control-panel` (mantendo backup
`config.conf.pre-infinite-shell`) e adiciona o daemon de forma idempotente.
Waybar e o `control-panel` legado podem ser removidos quando não houver mais
outros painéis usando-os.

## Dependências de runtime (opcionais conforme o recurso)

- Wayland/wlroots: Mango (ou outro compositor com `wlr-layer-shell`);
- wallpapers: `awww`/`awww-daemon` (ou `swaybg`/`hyprpaper`/`feh`), `matugen`,
  `flock`, `ffmpeg` (vídeos), `mpvpaper` (vídeo animado);
- áudio/EQ: `wpctl` ou `pactl`/`pamixer`, `cava`, `pw-cli` (PipeWire);
- rede/bluetooth: `nmcli`, `bluetoothctl`;
- sistema: `jq`, `curl`, `sudo`, `visudo`, `udevadm`;
- fonte: JetBrainsMono Nerd Font em
  `~/.local/share/fonts/JetBrainsMonoNerd/` (ou `INFINITE_SHELL_FONT`);
- PAM: `libpam.so.0`/`libpam.so`; D-Bus: `libdbus-1.so.3` (apenas para MPRIS).

## Ambiente e testes

Variáveis úteis: `INFINITE_SHELL_CONFIG_DIR`, `XDG_CONFIG_HOME`,
`INFINITE_SHELL_CACHE_DIR`, `XDG_CACHE_HOME`, `INFINITE_SHELL_FONT`,
`INFINITE_SHELL_SESSION`.

- Testes unitários: `cargo test --offline --lib`.
- Render da lockscreen: `infinite-lock --dump /tmp/lock.png`.
- Daemon headless:

```bash
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=1 WLR_RENDERER=pixman
export XDG_RUNTIME_DIR=/tmp/xrd
mkdir -p "$XDG_RUNTIME_DIR"
mango -c minimal-mango.conf &
infinite-shell daemon &
infinite-shell open control
grim /tmp/panel.png
```

Notas:

- O brilho é escrito em `/sys/class/backlight`; sem a regra udev/helper o
  painel mostra a mensagem de permissão negada.
- O `control-panel` legado e o `wallpaper-picker` continuam disponíveis; o
  `wallpaper.sh` lê `~/.config/infinite-shell/{palette,wallpaper}.conf` e
  funciona também sem os painéis novos.
