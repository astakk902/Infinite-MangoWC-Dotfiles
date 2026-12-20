#!/usr/bin/env bash

WALL="$1"
[ -z "$WALL" ] && exit 1

mkdir -p "$HOME/.config/wallpaper"
echo "$WALL" > "$HOME/.config/wallpaper/current"

# Verifica se o daemon está ativo pelo próprio socket do awww
if ! awww query >/dev/null 2>&1; then
    awww-daemon >/dev/null 2>&1 &
    sleep 0.3
fi

awww img "$WALL" --transition-type none
matugen image "$WALL" -m light --source-color-index 0
