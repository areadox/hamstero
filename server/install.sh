#!/bin/sh
# Installiert oder aktualisiert Hamstero auf Debian 12 oder 13. Deine Daten bleiben beim Aktualisieren erhalten.
set -eu
cd "$(dirname "$0")"

fehler() { echo "Abgebrochen: $1" >&2; exit 1; }
[ "$(id -u)" = 0 ] || fehler "Bitte als root ausführen."
[ "$(uname -m)" = x86_64 ] || fehler "Dieses Paket ist für 64-Bit-PCs (amd64)."
command -v systemctl >/dev/null || fehler "Hier fehlt systemd. Nimm bitte die Debian-Vorlage von Proxmox."
for f in eve-handelstool eve-handelstool.service eve-handelstool.conf eve-handelstool-code ohne-namensraeume.conf; do
  [ -f "$f" ] || fehler "Im Paket fehlt die Datei $f. Bitte entpacke es noch einmal."
done

neu=ja
if [ -e /etc/systemd/system/eve-handelstool.service ]; then
  neu=nein
  systemctl stop eve-handelstool || true
fi

id eve-handelstool >/dev/null 2>&1 ||
  useradd --system --user-group --home-dir /var/lib/eve-handelstool --no-create-home --shell /usr/sbin/nologin eve-handelstool

# Erst daneben ablegen, dann in einem Schritt austauschen. Die vorige Version bleibt als .alt liegen.
install -m 0755 eve-handelstool /usr/local/bin/eve-handelstool.neu
if [ -e /usr/local/bin/eve-handelstool ]; then cp -p /usr/local/bin/eve-handelstool /usr/local/bin/eve-handelstool.alt; fi
mv /usr/local/bin/eve-handelstool.neu /usr/local/bin/eve-handelstool
install -m 0755 eve-handelstool-code /usr/local/bin/eve-handelstool-code
install -m 0644 eve-handelstool.service /etc/systemd/system/eve-handelstool.service

# Eigene Einstellungen nie überschreiben.
if [ ! -e /etc/eve-handelstool.conf ]; then
  name=$(hostname | tr 'A-Z' 'a-z' | tr -cd 'a-z0-9.-')
  sed "s/@NAMEN@/$name,$name.local,$name.fritz.box,$name.lan/" eve-handelstool.conf > /etc/eve-handelstool.conf
  chmod 0644 /etc/eve-handelstool.conf
fi

mkdir -p /etc/systemd/system/eve-handelstool.service.d
if systemd-run --wait --quiet --collect -p ProtectSystem=strict -p PrivateTmp=yes -p PrivateDevices=yes true 2>/dev/null; then
  rm -f /etc/systemd/system/eve-handelstool.service.d/ohne-namensraeume.conf
else
  install -m 0644 ohne-namensraeume.conf /etc/systemd/system/eve-handelstool.service.d/ohne-namensraeume.conf
  echo "Hinweis: Im Container ist \"Nesting\" aus. Das Tool läuft trotzdem, nur mit etwas weniger Abschottung."
fi

systemctl daemon-reload
systemctl enable --quiet eve-handelstool
systemctl restart eve-handelstool
sleep 3
if ! systemctl is-active --quiet eve-handelstool; then
  journalctl -u eve-handelstool -n 20 --no-pager || true
  fehler "Der Dienst startet nicht. Die Meldungen darüber zeigen den Grund."
fi

port=$(sed -n 's/^PORT=\([0-9]*\).*/\1/p' /etc/eve-handelstool.conf | tail -n 1)
ip=$(hostname -I 2>/dev/null | cut -d ' ' -f 1)
echo
if [ $neu = ja ]; then echo "Fertig, Hamstero läuft."; else echo "Fertig, Hamstero ist aktualisiert. Deine Daten sind unverändert."; fi
echo "Öffne im Browser: http://${ip:-IP-DES-CONTAINERS}:${port:-8635}"
/usr/local/bin/eve-handelstool-code || true
