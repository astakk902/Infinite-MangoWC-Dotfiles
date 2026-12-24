# ascii-eye

Olho em ASCII desenhado atrás das janelas (layer-shell, camada `bottom`) cujo
olhar acompanha o cursor em tempo real.

## Como funciona

- Fica numa superfície layer-shell `bottom` por monitor, centralizada,
  transparente e com região de input vazia (cliques atravessam).
- Lê a posição global do cursor via IPC do Mango (`get cursorpos`), descobrindo
  o socket ativo em `$XDG_RUNTIME_DIR/mango-*.sock`.
- Desenha o olho com uma grade monoespaçada usando `fontdue` + `tiny-skia`.
- As cores vêm de `~/.config/ascii-eye/colors.conf`, gerado pelo template
  `~/.config/matugen/templates/ascii-eye.conf` a cada troca de wallpaper
  (matugen), e são recarregadas a cada 0,5 s. As teclas usadas são `primary`,
  `secondary`, `tertiary`, `on_surface`, `outline`, `dark`, `error` e
  `inverse_primary`.
- Pisca de forma aleatória e só redesenha quando o olhar/piscada muda.

## Uso

```sh
ascii-eye                       # roda o widget
ascii-eye --dump olho.png       # gera um PNG pré-visualização (sem Wayland)
ascii-eye --dump olho.png --gaze 0.8,0.2 --open 1
```

Opções: `--font-size <px>` (18), `--cols <n>` (86), `--rows <n>` (27),
`--gaze <x,y>` e `--open <0..1>` (apenas para `--dump`).

## Build

```sh
cargo build --release --offline
install -m 755 target/release/ascii-eye ~/.local/bin/ascii-eye
```

## Autostart (Mango)

Em `~/.config/mango/config.conf`:

```
exec_once=/home/qprisma/.local/bin/ascii-eye
layer_rule=layer_name:ascii-eye,no_animation:1
```

## Cores sincronizadas com o matugen

Em `~/.config/matugen/config.toml`:

```toml
[templates.ascii_eye]
input_path = "~/.config/matugen/templates/ascii-eye.conf"
output_path = "~/.config/ascii-eye/colors.conf"
```

Sempre que o `wallpaper.sh` roda `matugen image ...`, o arquivo
`colors.conf` é reescrito e o widget atualiza a paleta automaticamente.
