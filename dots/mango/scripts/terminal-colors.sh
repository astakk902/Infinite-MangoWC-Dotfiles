#!/bin/sh
# Reaplica a paleta do matugen no terminal ABERTO via OSC.
# Motivo: o foot só lê ~/.config/foot/*.ini no startup (SIGUSR1 apenas alterna
# [colors-dark]/[colors-light] já carregados), mas aceita trocar cores
# dinâmicas em tempo real:
#   OSC 4  ; índice ; cor   -> paleta ANSI (0-15)
#   OSC 10 ; cor           -> foreground
#   OSC 11 ; cor           -> background
#   OSC 12 ; cor           -> cursor
# Chamado pelo hook de prompt do fish.
case "$TERM" in
foot*) ;;
*) exit 0 ;;
esac

f="$HOME/.config/foot/matugen-colors.ini"
[ -r "$f" ] || exit 0

read_color() { sed -n "s/^$1=\([0-9a-fA-F]\{6\}\).*/\1/p" "$f" | head -n 1; }

# paleta ANSI: regular0-7 = 0-7, bright0-7 = 8-15
i=0
for key in regular0 regular1 regular2 regular3 regular4 regular5 regular6 regular7 \
	bright0 bright1 bright2 bright3 bright4 bright5 bright6 bright7; do
	v=$(read_color "$key")
	[ -n "$v" ] && printf '\033]4;%d;#%s\007' "$i" "$v"
	i=$((i + 1))
done

fg=$(read_color foreground)
bg=$(read_color background)
cur=$(read_color cursor)
[ -n "$bg" ] && printf '\033]11;#%s\007' "$bg"
[ -n "$fg" ] && printf '\033]10;#%s\007' "$fg"
[ -n "$cur" ] && printf '\033]12;#%s\007' "$cur"
exit 0
