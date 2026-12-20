#!/usr/bin/env bash
for tty in /dev/pts/[0-9]*; do
    if [ -w "$tty" ]; then
        printf "\033]10;#{{colors.on_surface.dark.hex_stripped}}\007" > "$tty"
        printf "\033]11;#{{colors.surface.dark.hex_stripped}}\007" > "$tty"
        printf "\033]12;#{{colors.primary.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;0;#{{colors.surface_container_lowest.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;1;#{{colors.error.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;2;#{{colors.tertiary.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;3;#{{colors.secondary.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;4;#{{colors.primary.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;5;#{{colors.tertiary_container.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;6;#{{colors.secondary_container.dark.hex_stripped}}\007" > "$tty"
        printf "\033]4;7;#{{colors.on_surface.dark.hex_stripped}}\007" > "$tty"
    fi
done
