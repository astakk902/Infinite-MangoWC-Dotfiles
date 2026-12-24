#!/usr/bin/env bash
# Recarrega a configuração do Mango na instância em execução, mesmo quando
# MANGO_INSTANCE_SIGNATURE estiver ausente ou desatualizado.
set -u
sock=""
if [ -n "${MANGO_INSTANCE_SIGNATURE:-}" ] && [ -S "$MANGO_INSTANCE_SIGNATURE" ]; then
    sock="$MANGO_INSTANCE_SIGNATURE"
else
    uid="$(id -u)"
    for s in "/run/user/$uid"/mango-*.sock; do
        [ -S "$s" ] || continue
        sock="$s"
        break
    done
fi
[ -n "$sock" ] || exit 0
# A config com os novos atalhos (togglecanvas/focuscycle) só carrega limpa no
# binário novo. Se a sessão ainda roda o antigo, não recarregue: a cor fica no
# arquivo e entra no próximo reload/relogin.
pid="${sock##*-}"; pid="${pid%.sock}"
if [ -r "/proc/$pid/exe" ] && { ! grep -aq togglecanvas "/proc/$pid/exe" 2>/dev/null || ! grep -aq canvaswheel "/proc/$pid/exe" 2>/dev/null; }; then
    exit 0
fi
MANGO_INSTANCE_SIGNATURE="$sock" mmsg dispatch reload_config >/dev/null 2>&1 || true
