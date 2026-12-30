#!/bin/sh
# Prüft das fertige Paket mit dem echten Programm, abgeschottet wie install.sh:
#   unshare -rm sh tests/paket.sh eve-handelstool-server.tar.gz
# Nur systemd und useradd sind Attrappen. Das Programm läuft mit den installierten Einstellungen auf Port 18635.
set -eu
paket=$(realpath "$1")
mount -t tmpfs t /mnt; mkdir -p /mnt/etc/systemd/system /mnt/local/bin /mnt/lib /mnt/stub /mnt/p
for f in passwd group hosts resolv.conf nsswitch.conf; do cp -L /etc/$f /mnt/etc/ 2>/dev/null || true; done
mount --bind /mnt/etc /etc; mount --bind /mnt/local /usr/local; mount --bind /mnt/lib /var/lib
tar -xzf "$paket" -C /mnt/p; P=/mnt/p/eve-handelstool-server
s() { printf '#!/bin/sh\n%s\n' "$2" > /mnt/stub/$1; chmod 755 /mnt/stub/$1; }
# Startet und stoppt das Programm wie der Dienst: mit umask 077 und dem Befehl aus der Dienstdatei
s systemctl 'halt() { [ ! -e /mnt/pid ] || { kill "$(cat /mnt/pid)" 2>/dev/null || true; rm -f /mnt/pid; }; }
case "$1" in stop|disable) halt;; is-active) kill -0 "$(cat /mnt/pid)";; restart) halt; umask 077; sed -i "s/^PORT=.*/PORT=18635/" /etc/eve-handelstool.conf
$(sed -n "s/^ExecStart=//p" /etc/systemd/system/eve-handelstool.service) > /mnt/log 2>&1 & echo $! > /mnt/pid;; esac'
s useradd 'echo "eve-handelstool:x:999:999::/var/lib/eve-handelstool:/usr/sbin/nologin" >> /etc/passwd'
s userdel 'sed -i /^eve-handelstool:/d /etc/passwd'
s systemd-run 'exit 0'; s journalctl 'cat /mnt/log'
export PATH=/mnt/stub:/usr/local/bin:$PATH
trap 'systemctl stop' EXIT
ok() { if eval "$2"; then echo "ok: $1"; else echo "FEHLER: $1"; cat /mnt/log; exit 1; fi; }
U=http://127.0.0.1:18635; j() { p=$1; shift; curl -s --noproxy '*' -H "Origin: $U" "$@" "$U$p"; }

out=$(sh $P/install.sh); code=$(echo "$out" | sed -n 's/^Einrichtungscode: //p')
ok "Programm läuft, Code wird gezeigt" '[ ${#code} = 14 ] && echo "$out" | grep -q "Fertig, Hamstero läuft"'
ok "Seite verlangt Einrichtung" 'j /api/session | grep -q "\"setup\":true" && j / | grep -q Einrichtungscode'
pw=$(head -c 12 /dev/urandom | base64)
j /api/setup -c /mnt/ck -d "{\"code\":\"$code\",\"password\":\"$pw\"}" >/dev/null
ok "angemeldet, ohne Anmeldung gesperrt" 'j /api/status -b /mnt/ck | grep -q "\"server\":true" && [ "$(j /api/status -o /dev/null -w "%{http_code}")" = 419 ]'
ok "Dateien nur für den Dienst lesbar" '[ -z "$(find /var/lib/eve-handelstool -type f -perm /077)" ] && [ "$(stat -c %a /var/lib/eve-handelstool/zugang.json)" = 600 ]'
out=$(sh $P/install.sh)
ok "Update: Sitzung und Passwort bleiben" 'echo "$out" | grep -q aktualisiert && echo "$out" | grep -q "schon ein Passwort" && j /api/session -b /mnt/ck | grep -q "\"ok\":true"'
rm /var/lib/eve-handelstool/zugang.json; systemctl restart; sleep 1
ok "Passwort vergessen: neuer Code" '[ -n "$(eve-handelstool-code | sed -n "s/^Einrichtungscode: //p")" ] && j /api/session -b /mnt/ck | grep -q "\"ok\":false"'
sh $P/deinstallieren.sh >/dev/null; ok "Entfernen behält Daten" '[ ! -e /usr/local/bin/eve-handelstool ] && [ -d /var/lib/eve-handelstool ]'
sh $P/deinstallieren.sh --mit-daten >/dev/null; ok "Entfernen mit Daten" '[ ! -e /var/lib/eve-handelstool ] && [ ! -e /etc/eve-handelstool.conf ]'
echo "PAKET OK"
