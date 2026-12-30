#!/usr/bin/env bash
# Nebula Alt+Tab visual effect for Pulsar/Mango shell.
#
# - Dispatches Mango's native overcircle switcher immediately.
# - Shows a cached nebula-distorted copy of the current wallpaper while the
#   switcher is active; the cache is keyed by wallpaper path + mtime/size and
#   built in the background on first use.
# - Restores the real wallpaper only if the user has not changed it meanwhile.
# - Uses a timestamp + token watcher loop (no kill/subshell races).
#
# Usage: nebula-switcher.sh [next|prev]
# Bind (mango config):
#   bind=ALT,Tab,spawn_shell,~/.config/mango/scripts/nebula-switcher.sh next
#   bind=ALT+SHIFT,Tab,spawn_shell,~/.config/mango/scripts/nebula-switcher.sh prev

set -u

ACTION="${1:-next}"
DIR="${XDG_RUNTIME_DIR:-/tmp}/pulsar-nebula"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/pulsar-nebula"
mkdir -p "$DIR" "$CACHE"

WALL_FILE="$HOME/.config/wallpaper/current"
ACTIVE="$DIR/active"
ORIG="$DIR/original-wallpaper"
LAST="$DIR/last_ms"
TOKEN="$DIR/token"
PIDFILE="$DIR/watcher.pid"
APPLIED="$DIR/applied_effect"

set_wall() {
    local img="$1"
    [ -n "$img" ] && [ -f "$img" ] || return 0
    if command -v awww >/dev/null 2>&1; then
        awww img "$img" --transition-type none >/dev/null 2>&1 || true
    elif command -v swww >/dev/null 2>&1; then
        swww img "$img" --transition-type none >/dev/null 2>&1 || true
    fi
}

cleanup_state() {
    rm -f "$ACTIVE" "$ORIG" "$LAST" "$TOKEN" "$PIDFILE" "$APPLIED"
    # Legacy state files from older versions of this script.
    rm -f "$DIR/active.lock" "$DIR/restore.pid" "$DIR/last" "$DIR/distorted.jpg"
}

restore_wall() {
    local orig current
    orig="$(cat "$ORIG" 2>/dev/null || true)"
    current="$(cat "$WALL_FILE" 2>/dev/null || true)"
    if [ -n "$orig" ] && [ -f "$orig" ]; then
        # Only restore when the user did not pick another wallpaper while
        # switching; otherwise respect the new wallpaper.
        if [ -z "$current" ] || [ "$current" = "$orig" ]; then
            set_wall "$orig"
        fi
    fi
    cleanup_state
}

make_effect() {
    local src="$1" out="$2" tmp
    tmp="${out}.tmp.$$"
    if command -v magick >/dev/null 2>&1; then
        # Work at 960x540 and build the nebula glows at low resolution so the
        # one-time background cache build stays around ~1.5 s even on CPU.
        magick "${src}[0]" \
            -resize '960x540^' -gravity center -extent 960x540 \
            \( +clone -implode 0.18 -blur 0x1.2 \) \
            -compose blend -define compose:args=40,60 -composite \
            \( -size 120x68 radial-gradient:'rgba(140,70,255,0.55)-rgba(140,70,255,0)' -resize '960x540!' \) \
            -compose screen -composite \
            \( -size 120x68 radial-gradient:'rgba(255,200,140,0.6)-rgba(255,200,140,0)' -resize '960x540!' \) \
            -compose screen -composite \
            -modulate 86,138,100 -quality 88 "$tmp" 2>/dev/null
        if [ -s "$tmp" ]; then
            mv -f "$tmp" "$out"
            return 0
        fi
        rm -f "$tmp"
    fi
    cp -f "$src" "${out}.tmp.$$" 2>/dev/null && mv -f "${out}.tmp.$$" "$out" 2>/dev/null
}

apply_effect() {
    local img="$1" current orig
    [ -f "$img" ] || return 0
    (
        flock -x 9
        [ -f "$ACTIVE" ] || exit 0
        orig="$(cat "$ORIG" 2>/dev/null || true)"
        current="$(cat "$WALL_FILE" 2>/dev/null || true)"
        if [ -z "$current" ] || [ -z "$orig" ] || [ "$current" = "$orig" ]; then
            set_wall "$img"
            printf '%s' "$img" > "$APPLIED"
        fi
    ) 9>"$DIR/state.lock"
}

start_watcher() {
    local old
    if [ -f "$PIDFILE" ]; then
        old="$(cat "$PIDFILE" 2>/dev/null || true)"
        if [ -n "$old" ] && kill -0 "$old" 2>/dev/null; then
            return 0
        fi
    fi
    (
        # Loop until the switcher has been idle for 1200 ms. A newer invocation
        # refreshes $LAST and $TOKEN, so there is no need to kill this process.
        while [ -f "$ACTIVE" ]; do
            last="$(cat "$LAST" 2>/dev/null || echo 0)"
            now="$(date +%s%3N)"
            if [ "$((now - last))" -ge 1200 ]; then
                (
                    flock -x 9
                    last="$(cat "$LAST" 2>/dev/null || echo 0)"
                    now="$(date +%s%3N)"
                    if [ -f "$ACTIVE" ] && [ "$((now - last))" -ge 1200 ]; then
                        restore_wall
                    fi
                ) 9>"$DIR/state.lock"
            else
                sleep 0.06
            fi
        done
    ) >/dev/null 2>&1 &
    echo $! > "$PIDFILE"
}

# 1) Switch windows immediately so the compositor never waits on effects.
if command -v mmsg >/dev/null 2>&1; then
    case "$ACTION" in
        prev|back) mmsg dispatch overcircle,prev >/dev/null 2>&1 || true ;;
        *)         mmsg dispatch overcircle,next >/dev/null 2>&1 || true ;;
    esac
fi

# 2) Touch activity timestamp + generation token atomically.
CUR_WALL="$(cat "$WALL_FILE" 2>/dev/null || true)"
(
    flock -x 9
    NOW_MS="$(date +%s%3N)"
    printf '%s' "$NOW_MS-$$" > "$TOKEN"
    printf '%s' "$NOW_MS" > "$LAST"
    if [ -n "$CUR_WALL" ] && [ -f "$CUR_WALL" ] && [ ! -f "$ACTIVE" ]; then
        printf '%s' "$CUR_WALL" > "$ORIG"
        printf '%s' "$CUR_WALL" > "$ACTIVE"
        rm -f "$APPLIED"
    fi
) 9>"$DIR/state.lock"

if [ -z "$CUR_WALL" ] || [ ! -f "$CUR_WALL" ]; then
    # Nothing to distort; just let any active session restore and exit.
    if [ -f "$ACTIVE" ]; then
        start_watcher
    fi
    exit 0
fi

# 3) Resolve cache path for this wallpaper version.
KEY="$(printf '%s' "$CUR_WALL" | sha1sum | cut -c1-12)"
META="$(stat -c '%Y-%s' "$CUR_WALL" 2>/dev/null | tr -c '0-9-' '_')"
[ -n "$META" ] || META="unknown"
EFFECT="$CACHE/${KEY}-${META}.jpg"

if [ -s "$EFFECT" ]; then
    apply_effect "$EFFECT"
else
    # Build the distorted wallpaper once in the background. If the switcher is
    # still open when it finishes, apply it right away.
    BUILDING="${EFFECT}.building"
    if [ ! -e "$BUILDING" ]; then
        : > "$BUILDING"
        (
            make_effect "$CUR_WALL" "$EFFECT"
            rm -f "$BUILDING"
            apply_effect "$EFFECT"
        ) >/dev/null 2>&1 &
    fi
fi

start_watcher
exit 0
