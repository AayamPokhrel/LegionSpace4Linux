#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-/usr/local}"
BIN_DEST="${PREFIX}/bin"
APP_DEST="${PREFIX}/share/applications"
ICON_DEST="${PREFIX}/share/icons/hicolor/scalable/apps"

if [ "$(id -u)" -eq 0 ]; then
    if command -v systemctl &>/dev/null; then
        systemctl disable --now legiond.service 2>/dev/null || true
    fi
    rm -f "${BIN_DEST}/legion-cli" "${BIN_DEST}/legionctl" "${BIN_DEST}/legionspace" \
          "${BIN_DEST}/legion-gui" "${BIN_DEST}/.legionspace-unwrapped" "${BIN_DEST}/legiond"
    rm -f "${APP_DEST}/legion-space.desktop" "${ICON_DEST}/legion-space.svg"
    rm -f /usr/lib/systemd/system/legiond.service \
          /usr/share/dbus-1/system.d/org.legionspace.Legion1.conf \
          /usr/share/dbus-1/system-services/org.legionspace.Legion1.service \
          /usr/share/polkit-1/actions/org.legionspace.legion.policy \
          /etc/udev/rules.d/99-lenovo-legion.rules
    if command -v systemctl &>/dev/null; then
        systemctl daemon-reload 2>/dev/null || true
        systemctl reload dbus.service 2>/dev/null || systemctl reload dbus-broker.service 2>/dev/null || true
    fi
    command -v update-desktop-database &>/dev/null && update-desktop-database "$APP_DEST" 2>/dev/null || true
    command -v gtk-update-icon-cache &>/dev/null && gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" 2>/dev/null || true
    echo "Removed LegionSpace4Linux from ${PREFIX} and disabled legiond.service."
    echo "Persistent state (if any) left at /var/lib/legiond/state.json (remove manually if desired)."
else
    rm -f "${HOME}/.local/bin/legion-cli" "${HOME}/.local/bin/legionctl" "${HOME}/.local/bin/legionspace" \
          "${HOME}/.local/bin/legion-gui" "${HOME}/.local/bin/.legionspace-unwrapped" \
          "${HOME}/.local/share/applications/legion-space.desktop" \
          "${HOME}/.local/share/icons/hicolor/scalable/apps/legion-space.svg"
    command -v update-desktop-database &>/dev/null && update-desktop-database "${HOME}/.local/share/applications" 2>/dev/null || true
    command -v gtk-update-icon-cache &>/dev/null && gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" 2>/dev/null || true
    echo "Removed user LegionSpace4Linux files from ~/.local."
fi
