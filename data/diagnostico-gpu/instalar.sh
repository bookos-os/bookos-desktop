#!/usr/bin/env bash
# Instala o quita (--quitar) el diagnóstico de cuelgues de GPU. No reinicia nada
# ni toca parámetros de xe. Las capturas de /var/lib/bookos-gpu no se borran.
set -eu
[ "$(id -u)" -eq 0 ] || { echo "Hace falta root: sudo $0" >&2; exit 1; }
cd "$(dirname "$0")"

if [ "${1:-}" = --quitar ]; then
    systemctl disable --now bookos-gpu-metricas.service
    rm -f /etc/udev/rules.d/90-bookos-gpu.rules /usr/local/libexec/bookos-gpu-diag.py \
        /etc/systemd/system/bookos-gpu-volcado@.service /etc/systemd/system/bookos-gpu-metricas.service
    systemctl daemon-reload
    udevadm control --reload
    exit 0
fi

install -Dm755 bookos-gpu-diag.py /usr/local/libexec/bookos-gpu-diag.py
install -m644 bookos-gpu-volcado@.service bookos-gpu-metricas.service /etc/systemd/system/
install -m644 90-bookos-gpu.rules /etc/udev/rules.d/
systemctl daemon-reload
udevadm control --reload
systemctl enable --now bookos-gpu-metricas.service

# Los volcados que ya estaban no generan evento de udev, y ocupan el hueco.
for d in /sys/class/devcoredump/devcd*; do
    [ -e "$d" ] || continue
    systemctl start "bookos-gpu-volcado@$(basename "$d").service"
done

echo "== Capturas"; ls -l /var/lib/bookos-gpu 2>/dev/null || echo "ninguna"
echo "== Arranque (solo lectura)"
grub2-editenv list
echo "por defecto: $(grubby --default-kernel)"
ls -l /boot/loader/entries
