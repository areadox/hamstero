#!/bin/sh
# Packt das fertige Linux-Programm mit den Skripten: packen.sh <Programmdatei>
set -eu
prog=$(realpath "$1"); cd "$(dirname "$0")/.."
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
o="$tmp/eve-handelstool-server"; mkdir "$o"
install -m 0755 "$prog" "$o/eve-handelstool"
for f in install.sh deinstallieren.sh eve-handelstool-code; do tr -d '\r' < server/$f > "$o/$f"; chmod 0755 "$o/$f"; done
for f in eve-handelstool.service eve-handelstool.conf ohne-namensraeume.conf; do tr -d '\r' < server/$f > "$o/$f"; chmod 0644 "$o/$f"; done
tr -d '\r' < ANLEITUNG-PROXMOX.md > "$o/ANLEITUNG-PROXMOX.md"; chmod 0644 "$o/ANLEITUNG-PROXMOX.md"
# Damit prüft server-update.sh, ob nach dem Update wirklich die neue Version antwortet
sed -n 's/^version = "\(.*\)"\r*$/\1/p' Cargo.toml | head -n 1 > "$o/VERSION"; chmod 0644 "$o/VERSION"
tar --owner=0 --group=0 --numeric-owner -C "$tmp" -czf eve-handelstool-server.tar.gz eve-handelstool-server
sha256sum eve-handelstool-server.tar.gz > eve-handelstool-server.tar.gz.sha256
echo "Fertig: eve-handelstool-server.tar.gz"
