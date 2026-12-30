#!/usr/bin/env bash
# Aktualisiert Hamstero auf dem Server. Aufruf im Ubuntu-Fenster:
#   bash server-update.sh [root@ADRESSE [CT-ID]]
# Mit CT-ID ist ADRESSE der Proxmox-Server, und alles läuft über dessen Befehl pct im Container mit dieser Nummer.
# Ohne Angabe gilt die Zeile aus der Datei server-ziel.txt neben diesem Skript, zum Beispiel: root@192.168.1.50 107
# Das Passwort des Servers fragt ssh selbst ab, höchstens einmal. Es wird nirgends gespeichert.
set -euo pipefail
ordner=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
paket=$ordner/hamstero-server.tar.gz
# Bis 0.27.0 hieß das Paket samt Ordner darin eve-handelstool-server.
[ -f "$paket" ] || [ ! -f "$ordner/eve-handelstool-server.tar.gz" ] || paket=$ordner/eve-handelstool-server.tar.gz

fehler() { echo "Abgebrochen: $1" >&2; exit 1; }
if [ $# = 0 ] && [ -f "$ordner/server-ziel.txt" ]; then
  read -r -a angabe < <(tr -d '\r' < "$ordner/server-ziel.txt"; echo) || true
  set -- "${angabe[@]}"
fi
[ $# -le 2 ] || fehler "Gib nur die Adresse und bei Proxmox die Nummer des Containers an, zum Beispiel root@192.168.1.50 107."
ziel=${1:-}; ct=${2:-}
[ -n "$ziel" ] || fehler "Gib die Adresse deines Servers an, zum Beispiel root@192.168.1.50, oder schreib sie in die Datei server-ziel.txt."
[[ $ziel =~ ^[A-Za-z0-9._-]+@[A-Za-z0-9][A-Za-z0-9.-]*$ ]] || fehler "Die Adresse muss so aussehen: root@192.168.1.50"
[ -z "$ct" ] || [[ $ct =~ ^[1-9][0-9]{2,8}$ ]] || fehler "Die Nummer des Containers (CT-ID) besteht nur aus Ziffern, zum Beispiel 107."
for b in ssh scp tar sha256sum; do command -v $b >/dev/null || fehler "In diesem Ubuntu fehlt das Programm $b."; done

echo "1. Paket prüfen"
[ -f "$paket" ] || fehler "Neben dem Skript fehlt hamstero-server.tar.gz."
[ -f "$paket.sha256" ] || fehler "Neben dem Skript fehlt ${paket##*/}.sha256."
soll=$(tr -d '\r' < "$paket.sha256" | awk 'NR==1{print tolower($1)}')
ist=$(sha256sum < "$paket" | awk '{print $1}')
[[ $soll =~ ^[0-9a-f]{64}$ ]] || fehler "Die Prüfsummendatei ist unvollständig."
[ "$soll" = "$ist" ] || fehler "Das Paket ist beschädigt, die Prüfsumme passt nicht. Auf dem Server wurde nichts geändert."
neu=$({ tar -xzOf "$paket" hamstero-server/VERSION || tar -xzOf "$paket" eve-handelstool-server/VERSION; } 2>/dev/null | tr -cd '0-9.') || true
[ -n "$neu" ] || fehler "Im Paket steht keine Versionsnummer."
echo "   In Ordnung, Version $neu."

# Eine gemeinsame Verbindung in einem privaten Ordner, damit ssh nur einmal nach dem Passwort fragt
tmp=$(mktemp -d "${TMPDIR:-/tmp}/eve-update.XXXXXX"); chmod 700 "$tmp"
teil=(-o "ControlPath=$tmp/s")
wer="des Servers"; [ -z "$ct" ] || wer="des Proxmox-Servers"
pfad='export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin'
lager=; ablage=; gestartet=
# BatchMode: Ohne die gemeinsame Verbindung wird nicht noch einmal nach dem Passwort gefragt
host() { ssh "${teil[@]}" -o ControlMaster=no -o BatchMode=yes "$ziel" "$1"; }
# Ein Befehl dort, wo das Tool läuft: direkt oder über den Proxmox-Server im Container
fern() {
  if [ -z "$ct" ]; then host "$1"; else host "$pfad; pct exec $ct -- bash -c $(printf %q "$pfad HOME=/root; cd /root || exit 1; $1")"; fi
}
# Läuft das Update schon, räumt der Server seinen Ordner selbst weg.
ende() {
  [ -z "$lager" ] || [ -n "$gestartet" ] || fern "rm -rf $lager" >/dev/null 2>&1 < /dev/null || true
  [ -z "$ablage" ] || host "rm -rf $ablage" >/dev/null 2>&1 < /dev/null || true
  ssh "${teil[@]}" -O exit "$ziel" >/dev/null 2>&1 || true; rm -rf "${tmp:?}"
}
trap ende EXIT
trap 'exit 130' INT TERM

echo "2. Mit $ziel verbinden (falls gefragt, das Passwort $wer eingeben, beim Tippen siehst du nichts)"
ssh "${teil[@]}" -o ControlMaster=yes -o ControlPersist=600 -o ConnectTimeout=15 "$ziel" true ||
  fehler "Keine Verbindung zu $ziel. Ist der Server an, stimmen Adresse und Passwort und erlaubt er die Anmeldung per ssh?"
if [ -n "$ct" ]; then
  lage=$(host "$pfad; command -v pct >/dev/null || { echo kein-pct; exit 0; }; pct status $ct 2>/dev/null || echo fehlt") || fehler "Der Proxmox-Server antwortet nicht. Es wurde nichts geändert."
  case $lage in
    "status: running") echo "   Container $ct läuft.";;
    kein-pct) fehler "$ziel ist kein Proxmox-Server. Lass die Nummer $ct weg, wenn das die Adresse des Containers ist. Es wurde nichts geändert.";;
    fehlt) fehler "Einen Container mit der Nummer $ct gibt es auf diesem Proxmox-Server nicht. Es wurde nichts geändert.";;
    *) fehler "Der Container $ct läuft nicht. Starte ihn in Proxmox und versuche es dann noch einmal. Es wurde nichts geändert.";;
  esac
fi

echo "3. Paket übertragen"
cp "$paket" "$tmp/paket.tar.gz"

# Läuft komplett auf dem Server. Bricht die Verbindung ab, macht er trotzdem zu Ende.
cat > "$tmp/los.sh" <<'FERN'
#!/bin/bash
set -u
lager=$1; soll=$2; neu=$3
prog=/usr/local/bin/eve-handelstool; daten=/var/lib/eve-handelstool; sicher=/var/backups/eve-handelstool
dienst=/etc/systemd/system/eve-handelstool.service; ausnahme=$dienst.d/ohne-namensraeume.conf
stand=$lager/stand
# Holt niemand das Ergebnis ab, weil die Verbindung abbrach, verschwindet der Ordner nach zwei Minuten von selbst.
schluss() { echo "$1" > "$stand"; (sleep 120; rm -rf "${lager:?}") >/dev/null 2>&1 9>&- < /dev/null & exit "$1"; }
nein() { echo "Abgebrochen: $1"; schluss 1; }
trap '' HUP PIPE

exec 9>/run/lock/eve-handelstool-update.lock
flock -n 9 || nein "Es läuft schon ein anderes Update."
[ "$(id -u)" = 0 ] || nein "Bitte als root anmelden."
[ "$(sha256sum < "$lager/paket.tar.gz" | cut -d ' ' -f 1)" = "$soll" ] || nein "Das Paket kam beschädigt an. Es wurde nichts geändert."
tar -xzf "$lager/paket.tar.gz" -C "$lager" --no-same-owner || nein "Das Paket ließ sich nicht entpacken. Es wurde nichts geändert."
[ -d "$lager/hamstero-server" ] || mv "$lager/eve-handelstool-server" "$lager/hamstero-server" || nein "Im Paket fehlt das Programm. Es wurde nichts geändert."
if ! { [ -x "$prog" ] && [ -e "$dienst" ]; } && command -v pct >/dev/null; then
  nein "Das ist der Proxmox-Server selbst, das Tool läuft in einem Container darauf. Gib die Nummer des Containers (CT-ID) mit an, zum Beispiel: bash server-update.sh root@ADRESSE 107"
fi
[ -x "$prog" ] && [ -e "$dienst" ] || nein "Hier ist Hamstero noch nicht installiert. Die erste Installation steht in der Anleitung."

port=$(sed -n 's/^PORT=\([0-9]*\).*/\1/p' /etc/eve-handelstool.conf 2>/dev/null | tail -n 1); port=${port:-8635}
wo=$(sed -n 's/^ADRESSE=\([0-9.]*\).*/\1/p' /etc/eve-handelstool.conf 2>/dev/null | tail -n 1); case $wo in ''|0.0.0.0) wo=127.0.0.1;; esac
# Die Seite nennt ihre Version in einer Kopfzeile. Bis 0.9.0 gab es die noch nicht.
version() { (
  exec 3<>"/dev/tcp/$wo/$port" || exit 1
  printf 'GET / HTTP/1.1\r\nHost: %s:%s\r\nConnection: close\r\n\r\n' "$wo" "$port" >&3
  timeout 10 cat <&3 | tr -d '\r' | awk 'NR==1&&$2!=200{exit 1} NR==1{ok=1} tolower($1)=="x-version:"{v=$2} $0==""{exit} END{if(ok)print v?v:"alt"}'
) 2>/dev/null; }
alt=$(version || true); alt=${alt:-alt}
[ "$alt" = alt ] && alt="0.9.0 oder älter"
echo "   Installiert: $alt. Neu: $neu."
if [ "$alt" = "$neu" ] && cmp -s "$prog" "$lager/hamstero-server/eve-handelstool"; then
  echo "   Diese Version läuft schon, es ist nichts zu tun."; echo "$port" > "$lager/port"; schluss 0
fi
# Reste eigener Übertragungen, bei denen die Verbindung abbrach
find /root -maxdepth 1 -type d -name 'eve-update.??????' -mmin +60 -exec rm -rf {} +

belegt=$(du -sk "$daten" "$prog" 2>/dev/null | awk '{s+=$1}END{print s+0}')
mkdir -p "$sicher"; chmod 700 "$sicher"
frei=$(df -Pk "$sicher" | awk 'NR==2{print $4}')
# Einmal für die Sicherung, einmal fürs Zurückholen, dazu 100 MB Luft
[ "$frei" -gt $((belegt * 2 + 102400)) ] || nein "Auf dem Server ist zu wenig Platz: $((frei/1024)) MB frei, gebraucht werden $((belegt*2/1024 + 100)) MB. Es wurde nichts geändert."

echo "4. Dienst anhalten und sichern"
systemctl stop eve-handelstool || nein "Der Dienst lässt sich nicht anhalten. Es wurde nichts geändert."
name=sicherung-$(date +%Y%m%d-%H%M%S); kopie=$sicher/$name.tar.gz
dateien=(usr/local/bin/eve-handelstool etc/systemd/system/eve-handelstool.service var/lib/eve-handelstool)
for f in usr/local/bin/eve-handelstool-code etc/eve-handelstool.conf "${ausnahme#/}"; do [ -e "/$f" ] && dateien+=("$f"); done
if ! (umask 077; tar -czf "$kopie.halb" -C / "${dateien[@]}" && tar -tzf "$kopie.halb" >/dev/null && mv "$kopie.halb" "$kopie"); then
  rm -f "$kopie.halb"; systemctl start eve-handelstool; nein "Die Sicherung ist fehlgeschlagen. Der Dienst läuft wieder wie vorher."
fi
echo "   $kopie"

laeuft() {
  for _ in $(seq 20); do
    if systemctl is-active --quiet eve-handelstool && v=$(version) && [ -n "$v" ] && { [ -z "$1" ] || [ "$v" = "$1" ]; }; then return 0; fi
    sleep 1
  done; return 1
}
echo "5. Neue Version installieren"
if sh "$lager/hamstero-server/install.sh" > "$lager/ausgabe" 2>&1 && laeuft "$neu"; then
  # Nur eigene Sicherungen, die letzten zwei bleiben
  ls -1 "$sicher" | grep -E '^sicherung-[0-9]{8}-[0-9]{6}\.tar\.gz$' | sort -r | tail -n +3 | while read -r f; do rm -f "${sicher:?}/$f"; done
  echo "   Der Dienst läuft, die Seite antwortet mit Version $neu."
  echo "$port" > "$lager/port"; schluss 0
fi

ohnecode() { grep -vi einrichtungscode | sed -E 's/[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}/(Code)/g' | tail -n "$1"; }
echo "   Das hat nicht geklappt. Letzte Meldungen:"
{ ohnecode 8 < "$lager/ausgabe"; journalctl -u eve-handelstool -n 40 --no-pager 2>/dev/null | ohnecode 15; } | sed 's/^/   | /'
echo "6. Programm und Daten von vorher zurückholen"
systemctl stop eve-handelstool 2>/dev/null
beiseite=$daten.fehlgeschlagen
rm -rf "$beiseite"
if mv "$daten" "$beiseite" && rm -f "$ausnahme" && rm -f "$prog" && tar -xzf "$kopie" -C / ; then
  rm -rf "$beiseite"; systemctl daemon-reload; systemctl start eve-handelstool
  if laeuft ""; then echo "   Alles läuft wieder wie vor dem Update. Deine Daten sind erhalten."; schluss 2; fi
  echo "   Programm und Daten von vorher sind zurück, aber der Dienst startet nicht."
else
  [ -e "$daten" ] || mv "$beiseite" "$daten" 2>/dev/null
  echo "   Das Zurückholen ist nicht ganz gelungen."
fi
echo "   Die Sicherung liegt auf dem Server unter $kopie."
schluss 3
FERN

neuer_ordner='umask 077; mktemp -d /root/eve-update.XXXXXX'
gut() { [[ $1 =~ ^/root/eve-update\.[A-Za-z0-9]+$ ]]; }
weg="Das Paket ließ sich nicht übertragen. Auf dem Server wurde nichts geändert."
antwort=$(fern "$neuer_ordner") || fehler "Auf dem Server ließ sich kein Ordner anlegen. Melde dich als root an."
gut "$antwort" || fehler "Der Server hat unerwartet geantwortet."
lager=$antwort
if [ -z "$ct" ]; then
  scp -q "${teil[@]}" -o ControlMaster=no -o BatchMode=yes "$tmp/paket.tar.gz" "$tmp/los.sh" "$ziel:$lager/" || fehler "$weg"
else
  antwort=$(host "$neuer_ordner") || fehler "Auf dem Proxmox-Server ließ sich kein Ordner anlegen. Melde dich als root an."
  gut "$antwort" || fehler "Der Proxmox-Server hat unerwartet geantwortet."
  ablage=$antwort
  scp -q "${teil[@]}" -o ControlMaster=no -o BatchMode=yes "$tmp/paket.tar.gz" "$tmp/los.sh" "$ziel:$ablage/" || fehler "$weg"
  host "$pfad; pct push $ct $ablage/paket.tar.gz $lager/paket.tar.gz && pct push $ct $ablage/los.sh $lager/los.sh" || fehler "$weg"
  host "rm -rf $ablage" && ablage=
fi

# wait gehört dazu: Ohne es würde tail auf den schon beendeten Prozess ewig warten.
# Mit setsid läuft das Update auf dem Server weiter, auch wenn die Verbindung mittendrin abbricht
gestartet=1
fern "cd $lager || exit 1; : > log; setsid bash los.sh $lager $soll $neu >> log 2>&1 < /dev/null & cd $lager; sleep 0.3; tail -n +1 -s 0.3 -f log --pid=\$!; wait" || true
stand=$(fern "cat $lager/stand 2>/dev/null" || true)
if [ -z "$stand" ]; then
  echo "Die Verbindung brach ab. Der Server macht das Update allein zu Ende. Starte dieses Skript in zwei Minuten noch einmal, dann siehst du den Stand." >&2
  exit 1
fi
port=$(fern "cat $lager/port 2>/dev/null" || true)
adresse=${ziel#*@}
if [ -n "$ct" ]; then
  adresse=$(fern "hostname -I" | tr ' ' '\n' | grep -m 1 -E '^[0-9]+(\.[0-9]+){3}$' || true); adresse=${adresse:-ADRESSE-DES-CONTAINERS}
fi
fern "rm -rf $lager" || true
case $stand in
  0) echo; echo "Fertig, Hamstero ist auf Version $neu. Deine Daten sind unverändert."; echo "Öffne im Browser: http://$adresse:${port:-8635}";;
  2) echo; fehler "Das Update hat nicht geklappt, die vorige Version läuft wieder. Die Meldungen oben zeigen den Grund.";;
  3) echo; fehler "Das Update hat nicht geklappt, und der Dienst läuft nicht. Die Meldungen oben zeigen den Grund.";;
  *) exit 1;;
esac
