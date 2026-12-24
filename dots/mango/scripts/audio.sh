#!/usr/bin/env bash
# Garante o servidor de áudio da sessão (PipeWire + WirePlumber + camada Pulse).
# Se a pilha não responde (instância antiga de outra sessão, soquete removido no
# relogin), reinicia tudo. Se já responde, não faz nada.
set -u

if pactl info >/dev/null 2>&1; then
    exit 0
fi

pkill -x pipewire-pulse 2>/dev/null
pkill -x wireplumber 2>/dev/null
pkill -x pipewire 2>/dev/null
sleep 0.8

setsid -f pipewire >/dev/null 2>&1
sleep 0.4
setsid -f pipewire-pulse >/dev/null 2>&1
setsid -f wireplumber >/dev/null 2>&1

for _ in $(seq 1 20); do
    pactl info >/dev/null 2>&1 && exit 0
    sleep 0.1
done
exit 0
