# rust-panels

Substitui as duas instâncias do Quickshell (seletor de wallpapers e painel de
controle) por binários leves em Rust.

## Binários

- `wallpaper-picker` - grade de wallpapers em layer-shell Overlay (900x580).
  Abre com `SUPER+W`; setas navegam, Enter/clique aplica, Esc fecha.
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

- Mango: `exec_once=/caminho/para/.local/bin/control-panel` e
  `bind=SUPER,w,spawn,/caminho/para/.local/bin/wallpaper-picker`.
- Waybar: `"on-click": "/caminho/para/.local/bin/control-panel --toggle"`.
- Caminhos (wallpapers, estado, favoritos, script de aplicar e cores) são
  resolvidos a partir de `$HOME` em tempo de execução:
  - wallpapers: `~/Imagens/wallpapers`
  - script: `~/.config/mango/scripts/wallpaper.sh`
  - estado/favoritos: `~/.config/wallpaper/{current,favorites}`
  - cores: `~/.config/rust-panels/colors.conf`, gerado pelo matugen a partir
    de `~/.config/matugen/templates/rust-panels.conf`.

## Notas

- A transição em fade do wallpaper antigo (do seletor antigo) não foi
  portada; o wallpaper é aplicado direto.
- O brilho é lido/escrito direto em `/sys/class/backlight`; sem regra udev o
  sistema não deixa escrever e o painel mostra o erro.
