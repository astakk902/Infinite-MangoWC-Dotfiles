#!/usr/bin/env bash
# Nebula Alt-Tab visual effect for Pulsar/Mango shell.
# - Distorts the wallpaper (gravity-lens / implode) and overlays a nebula glow.
# - Delegates actual window switching to Mango's native overcircle.
# - Restores the wallpaper after the switcher goes idle.
#
# Usage: nebula-switcher.sh [next|prev]
# Bind (mango config): bind=ALT,Tab,spawn_shell,~/.config/mango/scripts/nebula-switcher.sh next

set -u

DIR="${XDG_RUNTIME_DIR:-/tmp}/pulsar-nebula"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/pulsar-nebula"
mkdir -p "$DIR" "$CACHE"

ACTION="${1:-next}"
LOCK="$DIR/active.lock"
PIDFILE="$DIR/restore.pid"
ORIG="$DIR/original-wallpaper"
CUR_WALL="$(cat "$HOME/.config/wallpaper/current" 2>/dev/null || true)"

set_wall() {
    local img="$1"
    [ -f "$img" ] || return 0
    if command -v awww >/dev/null 2>&1; then
        awww img "$img" --transition-type none >/dev/null 2>&1 || true
    elif command -v swww >/dev/null 2>&1; then
        swww img "$img" --transition-type none >/dev/null 2>&1 || true
    fi
}

restore_wall() {
    local orig
    orig="$(cat "$ORIG" 2>/dev/null || true)"
    if [ -n "$orig" ] && [ -f "$orig" ]; then
        set_wall "$orig"
    fi
    rm -f "$LOCK" "$PIDFILE" "$DIR/last" "$DIR/distorted.jpg"
}

# If a restore timer is running, cancel it (we're still switching).
if [ -f "$PIDFILE" ]; then
    oldpid="$(cat "$PIDFILE" 2>/dev/null || true)"
    [ -n "$oldpid" ] && kill "$oldpid" 2>/dev/null || true
    rm -f "$PIDFILE"
fi

# First activation: capture original wallpaper and build effect.
if [ ! -f "$LOCK" ]; then
    printf '%s' "$CUR_WALL" > "$ORIG"
    : > "$LOCK"
    SRC="$CUR_WALL"
    [ -f "$SRC" ] || SRC=""
    OUT="$DIR/distorted.jpg"
    if [ -n "$SRC" ] && command -v magick >/dev/null 2>&1; then
        # Gravity-lens distortion (implode) + nebula glow at center.
        # Read size to build a centered glow that matches the image.
        size=$(magick identify -format '%wx%h' "$SRC[0]" 2>/dev/null || echo "1920x1080")
        W=${size%x*}; H=${size#*x}
        # Fallback if parsing failed
        [[ "$W" =~ ^[0-9]+$ ]] || W=1920
        [[ "$H" =~ ^[0-9]+$ ]] || H=1080
        magick "$SRC[0]" \
            \( +clone -implode 0.18 -blur 0x1.5 \) \
            -compose blend -define compose:args=40,60 -composite \
            \( -size "${W}x${H}" radial-gradient:'rgba(90,40,180,0.0)-rgba(90,40,180,0.0)' -fill 'rgba(140,70,255,0.75)' -draw "circle $((W/2)),$((H/2)) $((W/2)),$((H/2 - H/5))" -blur 0x60 \) \
            -compose screen -composite \
            \( -size "${W}x${H}" xc:none -fill 'rgba(255,200,140,0.85)' -draw "circle $((W/2)),$((H/2)) $((W/2)),$((H/2 - H/10))" -blur 0x30 \) \
            -compose screen -composite \
            -modulate 85,140,100 \
            "$OUT" 2>/dev/null || cp -f "$SRC" "$OUT" 2>/dev/null || true
    elif [ -n "$SRC" ]; then
        cp -f "$SRC" "$OUT" 2>/dev/null || true
    fi
    if [ -f "$OUT" ]; then
        set_wall "$OUT"
    fi
fi

# Mark activity time.
date +%s > "$DIR/last"

# Delegate the actual window switching to Mango (keeps native behavior).
if command -v mmsg >/dev/null 2>&1; then
    case "$ACTION" in
        prev|back) mmsg -d overcircle,prev >/dev/null 2>&1 || true ;;
        *)         mmsg -d overcircle,next >/dev/null 2>&1 || true ;;
    esac
fi

# Background restore watcher: restore when idle for ~1.2s.
(
    sleep 1.2
    last="$(cat "$DIR/last" 2>/dev/null || echo 0)"
    now="$(date +%s)"
    if [ "$now" -ge "$((last + 1))" ] && [ -f "$LOCK" ]; then
        # only restore if no newer watcher took over
        curpid="$(cat "$PIDFILE" 2>/dev/null || true)"
        if [ -z "$curpid" ] || [ "$curpid" = "$BASHPID" ] || [ "$curpid" = "$$" ]; then
            restore_wall
        fi
    fi
) &
echo $! > "$PIDFILE"
exit 0
