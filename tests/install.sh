#!/bin/sh
# Prüft install.sh und deinstallieren.sh in einem abgeschotteten Bereich, ohne root und ohne Spuren im System:
#   unshare -rm sh tests/install.sh
# systemd und useradd sind dabei Attrappen, das Programm ebenfalls.
set -eu
q=$(cd "$(dirname "$0")/.." && pwd)
mount -t tmpfs t /mnt; mkdir -p /mnt/etc /mnt/local/bin /mnt/lib /mnt/stub /mnt/p
cp -r /etc/passwd /etc/group /etc/hosts /etc/hostname /mnt/etc/ 2>/dev/null || true; mkdir -p /mnt/etc/systemd/system
mount --bind /mnt/etc /etc; mount --bind /mnt/local /usr/local; mount --bind /mnt/lib /var/lib
P=/mnt/p; for f in "$q"/server/*; do tr -d '\r' < "$f" > "$P/$(basename "$f")"; done; chmod 755 $P/*.sh $P/eve-handelstool-code
printf '#!/bin/sh\necho v1\n' > $P/eve-handelstool
s() { printf '#!/bin/sh\n%s\n' "$2" > /mnt/stub/$1; chmod 755 /mnt/stub/$1; }
s systemctl 'echo "$@" >> /mnt/ruf; case "$1" in is-active) [ ! -e /mnt/tot ];; esac'
s useradd 'echo "eve-handelstool:x:999:999::/var/lib/eve-handelstool:/usr/sbin/nologin" >> /etc/passwd; echo useradd >> /mnt/ruf'
s userdel 'sed -i /^eve-handelstool:/d /etc/passwd'
s systemd-run '[ ! -e /mnt/ohne ]'
s journalctl 'echo "Hamstero läuft"; echo "Einrichtungscode: ALTA-LTAL-TALT"; echo "Einrichtungscode: ABCD-EFGH-JKLM"'
s hostname 'case "${1:-}" in -I) echo "192.168.1.50 fd00::1";; *) echo Eve-Tool;; esac'
s sleep 'exit 0'
export PATH=/mnt/stub:/usr/local/bin:$PATH
ok() { if eval "$2"; then echo "ok: $1"; else echo "FEHLER: $1"; exit 1; fi; }

out=$($P/install.sh)
ok "Adresse und neuester Code" 'echo "$out" | grep -q "http://192.168.1.50:8635" && echo "$out" | grep -q "ABCD-EFGH-JKLM" && ! echo "$out" | grep -q ALTA'
ok "Namen eingetragen" 'grep -q "^NAMEN=eve-tool,eve-tool.local,eve-tool.fritz.box,eve-tool.lan$" /etc/eve-handelstool.conf'
ok "Programm und Dienst" '[ "$(eve-handelstool)" = v1 ] && [ -e /etc/systemd/system/eve-handelstool.service ] && grep -q "enable --quiet eve-handelstool" /mnt/ruf'
ok "mit Nesting keine Ausnahme" '[ ! -e /etc/systemd/system/eve-handelstool.service.d/ohne-namensraeume.conf ]'
if command -v systemd-analyze >/dev/null; then ok "Dienstdatei gültig" '[ -z "$(systemd-analyze verify /etc/systemd/system/eve-handelstool.service 2>&1 | grep eve-handelstool)" ]'; fi
# Aktualisieren
mkdir -p /var/lib/eve-handelstool; echo daten > /var/lib/eve-handelstool/zugang.json; sed -i 's/^PORT=.*/PORT=9000/' /etc/eve-handelstool.conf; printf '#!/bin/sh\necho v2\n' > $P/eve-handelstool; : > /mnt/ohne
out=$($P/install.sh)
ok "Update behält Daten und Einstellungen" '[ "$(cat /var/lib/eve-handelstool/zugang.json)" = daten ] && grep -q "^PORT=9000" /etc/eve-handelstool.conf && echo "$out" | grep -q ":9000" && echo "$out" | grep -q aktualisiert'
ok "neue Version, alte liegt daneben" '[ "$(eve-handelstool)" = v2 ] && [ "$(sh /usr/local/bin/eve-handelstool.alt)" = v1 ] && [ "$(grep -c useradd /mnt/ruf)" = 1 ]'
ok "ohne Nesting mit Ausnahme und Hinweis" '[ -e /etc/systemd/system/eve-handelstool.service.d/ohne-namensraeume.conf ] && echo "$out" | grep -q Nesting'
: > /mnt/tot; ok "Fehlstart wird gemeldet" '! $P/install.sh >/mnt/o 2>&1 && grep -q "Der Dienst startet nicht" /mnt/o'; rm /mnt/tot
rm $P/eve-handelstool.service; ok "unvollständiges Paket" '! $P/install.sh >/mnt/o 2>&1 && grep -q "fehlt die Datei" /mnt/o'
$P/deinstallieren.sh >/dev/null
ok "Entfernen behält Daten" '[ ! -e /usr/local/bin/eve-handelstool ] && [ ! -e /etc/systemd/system/eve-handelstool.service ] && [ -e /var/lib/eve-handelstool/zugang.json ] && [ -e /etc/eve-handelstool.conf ]'
$P/deinstallieren.sh --mit-daten >/dev/null
ok "Entfernen mit Daten" '[ ! -e /var/lib/eve-handelstool ] && [ ! -e /etc/eve-handelstool.conf ] && ! grep -q ^eve-handelstool: /etc/passwd'
echo "INSTALLATION OK"
