#!/bin/sh
# Prüft server-update.sh mit echten Paketen, abgeschottet und ohne Netz. ssh, scp, systemd und useradd sind Attrappen:
#   unshare -rm sh tests/update.sh ALTES-PAKET NEUES-PAKET
set -eu
q=$(cd "$(dirname "$0")/.." && pwd); k=$(mktemp -d); cp "$1" "$k/alt"; cp "$2" "$k/neu"; alt=$k/alt; neu=$k/neu
mount -t tmpfs t /mnt; mkdir -p /mnt/etc/systemd/system /mnt/local/bin /mnt/lib /mnt/stub /mnt/root /mnt/lock /mnt/backups /mnt/p /mnt/hier /mnt/tmp
for f in passwd group hosts resolv.conf nsswitch.conf; do cp -L /etc/$f /mnt/etc/ 2>/dev/null || true; done; cp -r /etc/alternatives /mnt/etc/
mount --bind /mnt/etc /etc; mount --bind /mnt/local /usr/local; mount --bind /mnt/lib /var/lib; mount --bind /mnt/root /root; mount --bind /mnt/lock /run/lock; mount --bind /mnt/backups /var/backups
s() { printf '#!/bin/bash\n%s\n' "$2" > /mnt/stub/$1; chmod 755 /mnt/stub/$1; }
s systemctl 'halt() { [ ! -e /mnt/pid ] || { kill "$(cat /mnt/pid)" 2>/dev/null; for i in 1 2 3 4 5 6 7 8 9; do kill -0 "$(cat /mnt/pid)" 2>/dev/null || break; sleep .1; done; rm -f /mnt/pid; }; }
echo "$1" >> /mnt/ruf
case "$1" in stop|disable) halt;; is-active) [ -e /mnt/pid ] && kill -0 "$(cat /mnt/pid)" 2>/dev/null;; restart|start) halt; umask 077; sed -i "s/^PORT=.*/PORT=18636/" /etc/eve-handelstool.conf
setsid /usr/local/bin/eve-handelstool --server > /mnt/log 2>&1 9>&- < /dev/null & echo $! > /mnt/pid;; esac; exit $?'
s useradd 'echo "eve-handelstool:x:999:999::/var/lib/eve-handelstool:/usr/sbin/nologin" >> /etc/passwd'
s systemd-run 'exit 0'; s journalctl 'cat /mnt/log; echo "Einrichtungscode: ABCD-EFGH-JKLM"'
# ssh führt den Befehl hier aus und zählt, wie oft eine neue Verbindung mit Passwort nötig wäre
s ssh 'm=; while [ $# -gt 0 ]; do case "$1" in -o) case "$2" in ControlMaster=yes) m=neu;; ControlPath=*) p=${2#*=};; esac; shift 2;; -O) rm -f "$p"; echo zu >> /mnt/ssh; exit;; *) break;; esac; done
shift; if [ "$m" = neu ]; then echo passwort >> /mnt/ssh; : > "$p"; [ "$(stat -c %a "$(dirname "$p")")" = 700 ] || exit 9; elif [ ! -e "$p" ]; then echo passwort >> /mnt/ssh; fi
[ ! -e /mnt/kein-netz ] || exit 255; exec bash -c "$*"'
s scp 'while [ "$1" = -q ] || [ "$1" = -o ]; do [ "$1" = -q ] || shift; shift; done; [ ! -e /mnt/voll ] || exit 1; a=("$@"); z=${a[-1]#*:}; unset "a[-1]"; cp "${a[@]}" "$z"'
# pct: Container 107 läuft, 108 steht, andere gibt es nicht. Befehle laufen wie bei lxc-attach ohne die Umgebung des Hosts
pct() { s pct 'echo "$*" >> /mnt/pct; id=$2; case $id in 107) l=running;; 108) l=stopped;; *) echo "Configuration file does not exist" >&2; exit 2;; esac
case $1 in status) echo "status: $l";; push) [ $l = running ] && [ ! -e /mnt/voll-ct ] && cp "$3" "$4";; exec) [ $l = running ] && [ "$3" = -- ] || exit 1; shift 3; exec env -i IMCT=1 TERM=dumb "$@";; *) echo "unerlaubt: $*" >> /mnt/pct-fremd; exit 1;; esac'; }
s hostname 'echo "fd00::5 192.168.1.68 10.0.0.1 "'
export PATH=/mnt/stub:/usr/local/bin:$PATH TMPDIR=/mnt/tmp
trap "systemctl stop; rm -rf $k" EXIT
ok() { if eval "$2"; then echo "ok: $1"; else echo "FEHLER: $1"; cat /mnt/aus /mnt/log; exit 1; fi; }
U=http://127.0.0.1:18636; j() { p=$1; shift; curl -s --noproxy '*' -H "Origin: $U" "$@" "$U$p"; }
D=/var/lib/eve-handelstool; stand() { (cd $D; find . -type f ! -name 'markt.db*' | sort | xargs sha256sum); }
lauf() { rm -f /mnt/ssh /mnt/ruf /mnt/pct; bash /mnt/hier/server-update.sh "$@" > /mnt/aus 2>&1; }
lege() { cp "$1" /mnt/hier/hamstero-server.tar.gz; (cd /mnt/hier; sha256sum hamstero-server.tar.gz > hamstero-server.tar.gz.sha256); }
cp "$q/server-update.sh" /mnt/hier/; cp "$neu" /mnt/hier/hamstero-server.tar.gz
ok "ohne Adresse eine klare Meldung" '! lauf && grep -q "Gib die Adresse" /mnt/aus'; printf "root@192.168.1.50\r\n" > /mnt/hier/server-ziel.txt
ok "nur LF-Zeilenenden" '! grep -q "$(printf "\r")" /mnt/hier/server-update.sh'

lege "$neu"; ok "ohne Installation wird nichts geändert" '! lauf && grep -q "noch nicht installiert" /mnt/aus && [ ! -e /usr/local/bin/eve-handelstool ]'
tar -xzf "$alt" -C /mnt/p; [ -d /mnt/p/hamstero-server ] || mv /mnt/p/eve-handelstool-server /mnt/p/hamstero-server; code=$(sh /mnt/p/hamstero-server/install.sh | sed -n 's/^Einrichtungscode: //p' | head -n 1)
code=$(sed -n 's/^Einrichtungscode: //p' /mnt/log); pw=$(head -c 12 /dev/urandom | base64)
j /api/setup -c /mnt/ck -d "{\"code\":\"$code\",\"password\":\"$pw\"}" >/dev/null; sleep 1
echo '{"plant":0,"share":10.0,"source":0,"system":null,"system_id":null,"tax":0.25}' > $D/settings.json; echo '[]' > $D/plan.json
ok "alte Version angemeldet" 'j /api/status -b /mnt/ck | grep -q "\"server\":true"'
vorher=$(stand); altsumme=$(sha256sum < /usr/local/bin/eve-handelstool)

echo "0000" > /mnt/hier/hamstero-server.tar.gz.sha256; ok "Prüfsumme unvollständig" '! lauf && grep -q "unvollständig" /mnt/aus && [ ! -e /mnt/ssh ]'
lege "$neu"; echo x >> /mnt/hier/hamstero-server.tar.gz; ok "falsche Prüfsumme: Abbruch vor jeder Verbindung" '! lauf && grep -q "beschädigt" /mnt/aus && [ ! -e /mnt/ssh ]'
lege "$neu"; ok "unsinnige Adresse" '! lauf "root@x;reboot" && ! lauf "-oProxyCommand=x@y" && ! lauf a@b c && ! lauf a@b 10 && ! lauf a@b "107;reboot" && ! lauf a@b 107 x && [ ! -e /mnt/ssh ]'
: > /mnt/kein-netz; ok "keine Verbindung" '! lauf && grep -q "Keine Verbindung" /mnt/aus'; rm /mnt/kein-netz

# Ein neues Programm, das Daten verändert und dann abstürzt
mkdir /mnt/b; tar -xzf "$neu" -C /mnt/b; printf '#!/bin/sh\necho kaputt > /var/lib/eve-handelstool/plan.json; echo neu > /var/lib/eve-handelstool/fremd; echo "Fehler im Test"; echo "Einrichtungscode: WXYZ-WXYZ-WXYZ"; exit 1\n' > /mnt/b/hamstero-server/eve-handelstool
tar -C /mnt/b -czf /mnt/kaputt.tar.gz hamstero-server; cp /mnt/kaputt.tar.gz /mnt/kaputt2.tar.gz; lege /mnt/kaputt.tar.gz
ok "Absturz: zurück auf Programm und Daten von vorher" '! lauf && grep -q "läuft wieder wie vor dem Update" /mnt/aus && [ "$(sha256sum < /usr/local/bin/eve-handelstool)" = "$altsumme" ] && [ "$(stand)" = "$vorher" ] && [ ! -e $D.fehlgeschlagen ]'
ok "Meldungen ohne Code" 'grep -q "Fehler im Test" /mnt/aus && ! grep -Eq "WXYZ|ABCD-EFGH" /mnt/aus'
ok "alte Version läuft, Anmeldung gilt noch" 'j /api/session -b /mnt/ck | grep -q "\"ok\":true"'
# Startet, ist aber nicht die erwartete Version
cp /mnt/p/hamstero-server/eve-handelstool /mnt/b/hamstero-server/; tar -C /mnt/b -czf /mnt/kaputt.tar.gz hamstero-server; lege /mnt/kaputt.tar.gz
ok "falsche Version antwortet: zurück" '! lauf && grep -q "läuft wieder wie vor dem Update" /mnt/aus && [ "$(stand)" = "$vorher" ]'

lege "$neu"; v=$(tar -xzOf "$neu" hamstero-server/VERSION)
ok "Update klappt" 'lauf && grep -q "ist auf Version $v" /mnt/aus && grep -q "http://192.168.1.50:18636" /mnt/aus && j / -D - -o /dev/null | grep -qi "x-version: $v"'
ok "Passwort nur einmal, Verbindung geschlossen, nichts liegen geblieben" '[ "$(cat /mnt/ssh)" = "$(printf "passwort\nzu")" ] && [ -z "$(ls /mnt/tmp)" ] && [ -z "$(ls /root)" ]'
ok "Daten, Einstellungen und Sitzung bleiben" '[ "$(stand)" = "$vorher" ] && j /api/session -b /mnt/ck | grep -q "\"ok\":true"'
ok "noch einmal: nichts zu tun" 'lauf root@192.168.1.51 && grep -q "läuft schon" /mnt/aus && grep -q "192.168.1.51" /mnt/aus && ! grep -Eq "stop|restart" /mnt/ruf 2>/dev/null'
anders() { cp /usr/local/bin/eve-handelstool /usr/local/bin/x; printf x >> /usr/local/bin/x; mv /usr/local/bin/x /usr/local/bin/eve-handelstool; }
S=/var/backups/eve-handelstool; : > $S/eigenes.tar.gz; mkdir -p $S
for i in 1 2; do anders; lauf; sleep 1; done
ok "zwei Sicherungen bleiben, Fremdes auch" '[ "$(ls $S | grep -c ^sicherung-)" = 2 ] && [ -e $S/eigenes.tar.gz ] && [ "$(stat -c %a $S)" = 700 ] && [ -z "$(find $S -name "sicherung-*" -perm /077)" ]'
s df 'printf "x\nx 1 1 5 1 /\n"'; anders; ok "zu wenig Platz: nichts angefasst" '! lauf && grep -q "zu wenig Platz" /mnt/aus && ! grep -q stop /mnt/ruf 2>/dev/null'
rm /mnt/stub/df

# Über den Proxmox-Server mit pct
rein() { [ -z "$(ls /mnt/tmp)" ] && [ -z "$(ls /root)" ] && [ ! -e /mnt/pct-fremd ]; }
ok "CT-ID, aber kein Proxmox-Server" '! lauf root@192.168.1.50 107 && grep -q "kein Proxmox-Server" /mnt/aus && rein'
pct; mkdir -p /usr/local/sbin; ln -s /mnt/stub/* /usr/local/sbin/ # dort sucht das Skript zuerst
ok "Container steht: nichts geändert, nicht gestartet" '! lauf root@192.168.1.50 108 && grep -q "108 läuft nicht" /mnt/aus && [ "$(cat /mnt/pct)" = "status 108" ] && rein'
ok "Container gibt es nicht" '! lauf root@192.168.1.50 999 && grep -q "999 gibt es" /mnt/aus && [ "$(cat /mnt/pct)" = "status 999" ] && rein'
printf "root@192.168.1.50 107\r\n" > /mnt/hier/server-ziel.txt
for f in voll voll-ct; do : > /mnt/$f; ok "Übertragung scheitert ($f): beide Ordner weg" '! lauf && grep -q "nicht übertragen" /mnt/aus && ! grep -q stop /mnt/ruf 2>/dev/null && rein'; rm /mnt/$f; done
sh /mnt/p/hamstero-server/install.sh > /dev/null; sleep 1; vorher=$(stand); lege /mnt/kaputt2.tar.gz
ok "pct: Absturz, zurück auf den Stand von vorher" '! lauf && grep -q "läuft wieder wie vor dem Update" /mnt/aus && [ "$(sha256sum < /usr/local/bin/eve-handelstool)" = "$altsumme" ] && [ "$(stand)" = "$vorher" ] && ! grep -Eq "WXYZ|ABCD-EFGH" /mnt/aus && rein'
lege "$neu"; ok "pct: Update klappt, Adresse des Containers" 'lauf && grep -q "Passwort des Proxmox-Servers" /mnt/aus && grep -q "ist auf Version $v" /mnt/aus && grep -q "http://192.168.1.68:18636" /mnt/aus && j / -D - -o /dev/null | grep -qi "x-version: $v" && rein'
ok "pct: Passwort nur einmal, Daten bleiben" '[ "$(cat /mnt/ssh)" = "$(printf "passwort\nzu")" ] && [ "$(stand)" = "$vorher" ] && j /api/session -b /mnt/ck | grep -q "\"ok\":true"'
ok "pct: noch einmal, nichts zu tun" 'lauf root@192.168.1.50 107 && grep -q "läuft schon" /mnt/aus && rein'
rm /mnt/hier/hamstero-server.tar.gz*; mkdir /mnt/a; tar -xzf "$alt" -C /mnt/a; [ -d /mnt/a/eve-handelstool-server ] || mv /mnt/a/hamstero-server /mnt/a/eve-handelstool-server
tar -C /mnt/a -czf /mnt/hier/eve-handelstool-server.tar.gz eve-handelstool-server; (cd /mnt/hier; sha256sum eve-handelstool-server.tar.gz > eve-handelstool-server.tar.gz.sha256)
ok "Paket mit dem alten Namen geht noch" 'lauf && grep -q "ist auf Version $(cat /mnt/a/eve-handelstool-server/VERSION)" /mnt/aus && rein'
rm /usr/local/bin/eve-handelstool; ok "Proxmox-Server ohne CT-ID: Hinweis" '! lauf root@192.168.1.50 && grep -q "Das ist der Proxmox-Server selbst" /mnt/aus && rein'
echo "UPDATE OK"
