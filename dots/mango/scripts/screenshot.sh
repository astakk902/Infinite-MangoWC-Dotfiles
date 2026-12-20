#!/usr/bin/env bash
DEST="$HOME/Imagens/Screenshots"
mkdir -p "$DEST"
ARQUIVO="$DEST/print_$(date +%F_%H-%M-%S).png"

if [ "$1" = "area" ]; then
  SEL=$(slurp) || exit 1
  grim -g "$SEL" "$ARQUIVO"
else
  grim "$ARQUIVO"
fi

wl-copy < "$ARQUIVO"
