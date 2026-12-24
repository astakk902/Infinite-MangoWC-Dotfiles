# rust-panels

Substitui as duas instâncias do Quickshell (seletor de wallpapers e painel de
controle) por binários leves em Rust.

## Binários

- `wallpaper-picker` - seletor de wallpapers em layer-shell Overlay cobrindo a
  tela, com fundo transparente (o desktop aparece atrás). Abre e fecha com
  `SUPER+W` (a segunda invocação fecha a instância em execução via socket
  `$XDG_RUNTIME_DIR/wallpaper-picker.sock`). Scroll do mouse (dois notches por
  wallpaper, com cooldown) ou setas navegam; clique esquerdo em um wallpaper
  aplica na hora; `f` favorita, `/` busca, `1`-`4` filtros; Esc, botão direito
  ou clique fora fecham.
- `control-panel` - painel no canto superior direito (340x400) com Wi-Fi,
  brilho, volume e Bluetooth. Roda como daemon e é alternado por
  `control-panel --toggle` (waybar) ou pelo socket
  `$XDG_RUNTIME_DIR/rust-control-panel.sock`.

## Build

```bash
cargo build --release --offline
cp target/release/wallpaper-picker target/release/control-panel ~/.local/bin/
```

## Integração

- Mango: `exec_once=/home/qprisma/.local/bin/control-panel` e
  `bind=SUPER,w,spawn,/home/qprisma/.local/bin/wallpaper-picker`.
- Waybar: `"on-click": "/home/qprisma/.local/bin/control-panel --toggle"`.
- Cores: `~/.config/rust-panels/colors.conf`, gerado pelo matugen a partir de
  `~/.config/matugen/templates/rust-panels.conf`.

## Notas

- A transição em fade do wallpaper antigo (do seletor antigo) não foi
  portada; o wallpaper é aplicado direto.
- O brilho é lido/escrito direto em `/sys/class/backlight`; sem regra udev o
  sistema não deixa escrever e o painel mostra o erro.
