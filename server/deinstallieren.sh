#!/bin/sh
# Entfernt Hamstero. Die Daten bleiben, außer du rufst das Skript mit --mit-daten auf.
set -eu
[ "$(id -u)" = 0 ] || { echo "Bitte als root ausführen." >&2; exit 1; }
systemctl disable --now eve-handelstool 2>/dev/null || true
rm -f /etc/systemd/system/eve-handelstool.service /etc/systemd/system/eve-handelstool.service.d/ohne-namensraeume.conf
rmdir /etc/systemd/system/eve-handelstool.service.d 2>/dev/null || true
rm -f /usr/local/bin/eve-handelstool /usr/local/bin/eve-handelstool.alt /usr/local/bin/eve-handelstool-code
systemctl daemon-reload
if [ "${1:-}" = --mit-daten ]; then
  rm -rf /var/lib/eve-handelstool
  rm -f /etc/eve-handelstool.conf
  userdel eve-handelstool 2>/dev/null || true
  echo "Hamstero und alle seine Daten sind entfernt."
else
  echo "Hamstero ist entfernt. Deine Daten liegen noch in /var/lib/eve-handelstool."
fi
