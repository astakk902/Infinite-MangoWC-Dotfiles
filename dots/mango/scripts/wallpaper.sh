#!/usr/bin/env bash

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
        matugen image "$WALL" -m light --source-color-index 0 >/dev/null 2>&1 || true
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

# Verifica se o daemon está ativo pelo próprio socket do awww
if ! awww query >/dev/null 2>&1; then
    awww-daemon >/dev/null 2>&1 &
    for _ in $(seq 1 50); do
        awww query >/dev/null 2>&1 && break
        sleep 0.1
    done
fi

if ! awww query >/dev/null 2>&1; then
    echo "wallpaper.sh: awww-daemon não respondeu" >&2
    exit 1
fi

# Restaurar no login não anima: o desktop ainda está montando. Nas trocas
# (picker, atalhos) usa um fade suave para o papel de parede novo.
if [ "$RESTORE" = 1 ]; then
    if ! awww img "$TARGET" --transition-type none; then
        echo "wallpaper.sh: awww não conseguiu aplicar $WALL" >&2
        exit 1
    fi
else
    if ! awww img "$TARGET" \
        --transition-type fade \
        --transition-duration 0.8 \
        --transition-fps 60 \
        --transition-bezier 0.4,0,0.2,1; then
        echo "wallpaper.sh: awww não conseguiu aplicar $WALL" >&2
        exit 1
    fi
fi

# A paleta do Matugen roda em segundo plano (serializada por flock) para o
# script retornar logo: o picker fecha e a transição do wallpaper aparece.
# Os descritores são redirecionados para o processo em background não segurar
# os pipes de quem chamou o script.
cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}"
mkdir -p "$cache_dir"
(
    flock 9
    if ! matugen image "$TARGET" -m light --source-color-index 0 >/dev/null 2>&1; then
        printf 'wallpaper.sh: matugen falhou para %s\n' "$WALL" >&2
    fi
) 9>"$cache_dir/wallpaper-matugen.lock" >/dev/null 2>>"$cache_dir/wallpaper-matugen.log" &
exit 0
