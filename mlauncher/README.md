# mlauncher

Launcher de aplicativos em Rust para a Waybar, desenhado com `wl_shm` +
`tiny-skia` sobre `smithay-client-toolkit` (layer-shell).

## Recursos

- Lista todos os `.desktop` de `$XDG_DATA_HOME`/`$XDG_DATA_DIRS` (com `NoDisplay`,
  `Hidden`, `OnlyShowIn`/`NotShowIn` respeitados e nomes localizados).
- Busca com pontuação: prefixo > início de palavra > substring > subsequência >
  keywords/generic name.
- Navegação por teclado (↑/↓, PgUp/PgDn, Home/End, Enter, Esc, Backspace) e mouse
  (hover, clique, scroll).
- Instância única por display: uma segunda execução fecha a que está aberta
  (toggle), que é o comportamento usado pelo botão da Waybar.
- Janela layer-shell overlay ancorada no topo (420x380), sem tomar área
  exclusiva.

## Uso

```sh
mlauncher              # abre (ou fecha, se já aberto)
mlauncher -q firefox   # abre já com a busca preenchida
mlauncher --list       # lista os aplicativos encontrados
mlauncher --dump x.png # renderiza um frame para PNG (debug, sem Wayland)
```

Integração com a Waybar: no módulo desejado, use `"on-click": "mlauncher"`.

## Build e instalação

```sh
cargo build --release
install -Dm755 target/release/mlauncher ~/.local/bin/mlauncher
```

Requer um compositor com `zwlr_layer_shell_v1` (Mango, Sway, Hyprland, ...).
