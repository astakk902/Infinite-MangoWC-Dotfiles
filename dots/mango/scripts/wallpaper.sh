#!/usr/bin/env bash
# Infinite Desktop wallpaper applier.
# Keeps the documented contract: no args / --restore restores the saved
# wallpaper instantly; a path applies it with the configured transition and
# regenerates the Matugen palette in the background when adaptive mode is on.

WALL="${1:-}"
RESTORE=0
if [ -z "$WALL" ] || [ "$WALL" = "--restore" ]; then
    RESTORE=1
    WALL="$(cat "$HOME/.config/wallpaper/current" 2>/dev/null)"
    [ -n "$WALL" ] && [ -f "$WALL" ] || exit 0
else
    mkdir -p "$HOME/.config/wallpaper"
    printf '%s\n' "$WALL" > "$HOME/.config/wallpaper/current"
fi

if [ ! -f "$WALL" ]; then
    echo "wallpaper.sh: arquivo não encontrado: $WALL" >&2
    exit 1
fi

# Read the key=value mirrors written by infinite-shell.
CONF_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/infinite-shell"
anim="fade"
dur="0.8"
fps="60"
adaptive="1"
pal_source="wallpaper"
pal_mode="dark"
pal_scheme="scheme-tonal-spot"
pal_contrast="0.00"
if [ -f "$CONF_DIR/wallpaper.conf" ]; then
    while IFS='=' read -r k v; do
        case "$k" in
            animation) [ -n "$v" ] && anim="$v" ;;
            duration) [ -n "$v" ] && dur="$v" ;;
            fps) [ -n "$v" ] && fps="$v" ;;
        esac
    done < "$CONF_DIR/wallpaper.conf"
fi
if [ -f "$CONF_DIR/palette.conf" ]; then
    while IFS='=' read -r k v; do
        case "$k" in
            adaptive) [ -n "$v" ] && adaptive="$v" ;;
            source) [ -n "$v" ] && pal_source="$v" ;;
            mode) [ -n "$v" ] && pal_mode="$v" ;;
            scheme) [ -n "$v" ] && pal_scheme="$v" ;;
            contrast) [ -n "$v" ] && pal_contrast="$v" ;;
        esac
    done < "$CONF_DIR/palette.conf"
fi
case "$anim" in
    none|simple|fade|left|right|top|bottom|wipe|wave|grow|center|any|outer|random) ;;
    *) anim="fade" ;;
esac
case "$dur" in
    ''|*[!0-9.]*) dur="0.8" ;;
esac
case "$fps" in
    ''|*[!0-9]*) fps="60" ;;
esac
case "$pal_mode" in
    dark|light|smart) ;;
    *) pal_mode="dark" ;;
esac
case "$pal_contrast" in
    ''|*[!0-9.-]*) pal_contrast="0.00" ;;
esac

# O awww exibe imagens estáticas; para vídeos extraímos um quadro (cache por
# caminho/mtime) e o usamos como imagem de fundo. Se o mpvpaper existir,
# preferimos o vídeo real.
TARGET="$WALL"
ext="${WALL##*.}"
ext="${ext,,}"
if [ "$ext" = "mp4" ] || [ "$ext" = "webm" ] || [ "$ext" = "mkv" ] || [ "$ext" = "mov" ]; then
    if command -v mpvpaper >/dev/null 2>&1; then
        awww clear >/dev/null 2>&1 || true
        pkill -x mpvpaper >/dev/null 2>&1 || true
        mpvpaper -o "loop no-audio" '*' "$WALL" >/dev/null 2>&1 &
        if [ "$adaptive" = "1" ] && [ "$pal_source" = "wallpaper" ] && command -v matugen >/dev/null 2>&1; then
            cache_root="${XDG_CACHE_HOME:-$HOME/.cache}"
            mkdir -p "$cache_root" "$HOME/.config/matugen"
            (
                flock 9
                matugen -q -c "$HOME/.config/matugen/config.toml" \
                    -t "$pal_scheme" -m "$pal_mode" --contrast "$pal_contrast" \
                    image "$WALL" --source-color-index 0 >/dev/null 2>&1 ||
                    printf 'wallpaper.sh: matugen falhou para %s\n' "$WALL" >&2
            ) 9>"$cache_root/wallpaper-matugen.lock" >/dev/null 2>>"$cache_root/wallpaper-matugen.log" &
        fi
        exit 0
    fi
    cache_dir="$HOME/.cache/wallpaper-video"
    mkdir -p "$cache_dir"
    key="$(printf '%s|%s' "$WALL" "$(stat -c '%Y:%s' "$WALL" 2>/dev/null)" | md5sum | cut -d' ' -f1)"
    frame="$cache_dir/$key.png"
    if [ ! -s "$frame" ]; then
        ffmpeg -v error -y -ss 1 -i "$WALL" -frames:v 1 "$frame" >/dev/null 2>&1 ||
            ffmpeg -v error -y -i "$WALL" -frames:v 1 "$frame" >/dev/null 2>&1
    fi
    if [ ! -s "$frame" ]; then
        echo "wallpaper.sh: não foi possível extrair quadro de $WALL" >&2
        exit 1
    fi
    TARGET="$frame"
fi

# Aplica via awww (Mango/wlroots), com fallback para outros compositores.
# Restaurar no login não anima: o desktop ainda está montando. Nas trocas
# (picker, atalhos) usa a transição configurada, com fade 0.8s/60fps e
# ease-in-out como padrão.
apply_wallpaper() {
    local target="$1"
    if command -v awww >/dev/null 2>&1; then
        if ! awww query >/dev/null 2>&1; then
            if command -v awww-daemon >/dev/null 2>&1; then
                awww-daemon >/dev/null 2>&1 &
            fi
            for _ in $(seq 1 50); do
                awww query >/dev/null 2>&1 && break
                sleep 0.1
            done
        fi
        if awww query >/dev/null 2>&1; then
            if [ "$RESTORE" = 1 ]; then
                awww img "$target" --transition-type none
            else
                local -a transition_args=(--transition-type "$anim" --transition-duration "$dur" --transition-fps "$fps")
                if [ "$anim" = "fade" ] || [ "$anim" = "simple" ]; then
                    transition_args+=(--transition-bezier 0.4,0,0.2,1)
                fi
                awww img "$target" "${transition_args[@]}"
            fi
            return $?
        fi
    fi
    if command -v swaybg >/dev/null 2>&1; then
        pkill -x swaybg >/dev/null 2>&1 || true
        swaybg -i "$target" -m fill >/dev/null 2>&1 &
        return 0
    fi
    if command -v hyprctl >/dev/null 2>&1 && command -v hyprpaper >/dev/null 2>&1; then
        hyprctl hyprpaper unload all >/dev/null 2>&1 || true
        hyprctl hyprpaper preload "$target" >/dev/null 2>&1 || true
        hyprctl hyprpaper wallpaper ",$target" >/dev/null 2>&1 && return 0
    fi
    if [ -n "${DISPLAY:-}" ] && command -v feh >/dev/null 2>&1; then
        feh --no-fehbg --bg-fill "$target" >/dev/null 2>&1 && return 0
    fi
    if [ -n "${DISPLAY:-}" ] && command -v xwallpaper >/dev/null 2>&1; then
        xwallpaper --zoom "$target" >/dev/null 2>&1 && return 0
    fi
    return 1
}

if ! apply_wallpaper "$TARGET"; then
    echo "wallpaper.sh: não foi possível aplicar $WALL (instale awww, swaybg, hyprpaper, feh ou xwallpaper)" >&2
    exit 1
fi

# A paleta do Matugen roda em segundo plano (serializada por flock) para o
# script retornar logo: o picker fecha e a transição do wallpaper aparece.
# Com o modo adaptativo desligado (adaptive=0) o wallpaper não altera a
# paleta; cores fixas são aplicadas pelo daemon.
cache_root="${XDG_CACHE_HOME:-$HOME/.cache}"
mkdir -p "$cache_root" "$HOME/.config/matugen"
if [ "$adaptive" = "1" ] && [ "$pal_source" = "wallpaper" ] && command -v matugen >/dev/null 2>&1; then
    (
        flock 9
        if ! matugen -q -c "$HOME/.config/matugen/config.toml" \
            -t "$pal_scheme" -m "$pal_mode" --contrast "$pal_contrast" \
            image "$TARGET" --source-color-index 0 >/dev/null 2>&1; then
            printf 'wallpaper.sh: matugen falhou para %s\n' "$WALL" >&2
        fi
    ) 9>"$cache_root/wallpaper-matugen.lock" >/dev/null 2>>"$cache_root/wallpaper-matugen.log" &
fi
exit 0
