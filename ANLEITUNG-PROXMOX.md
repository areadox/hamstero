# Hamstero auf einem Proxmox-Container

Am Ende läuft das Tool rund um die Uhr in einem eigenen Container, und du öffnest es im Browser von jedem Gerät im Heimnetz.

**Diese Wörter ersetzt du in den Befehlen immer durch deine Werte:**

| Im Befehl steht | Das setzt du ein | Beispiel |
|---|---|---|
| `PROXMOX-IP` | Adresse deines Proxmox-Servers, dieselbe wie im Browser vor `:8006` | `192.168.1.10` |
| `CT-ID` | Nummer des Containers, steht in Proxmox links vor dem Namen | `105` |
| `CONTAINER-IP` | Adresse des Containers, die findest du in Schritt 6 | `192.168.1.50` |
| `ORDNER` | Ordner des Tools auf deinem PC | `C:\Users\DEIN-NAME\eve-handelstool` |
| `ORDNER-UBUNTU` | derselbe Ordner im Ubuntu-Fenster (WSL): statt `C:\` steht dort `/mnt/c/`, und alle Schrägstriche zeigen nach vorn | `/mnt/c/Users/DEIN-NAME/eve-handelstool` |

**Wichtig:** Gib die Seite nicht im Router ins Internet frei (keine Portfreigabe). Die Verbindung ist nicht verschlüsselt und nur für dein Heimnetz gedacht. Von unterwegs kommst du sicher über ein VPN heran, zum Beispiel über WireGuard in der Fritzbox.

## Teil 1: Container anlegen

1. Öffne Proxmox im Browser. Klicke links auf den Speicher `local`, dann auf **CT-Vorlagen** und **Vorlagen**. Lade `debian-13-standard` herunter. `debian-12-standard` und Ubuntu ab 22.04 gehen auch.
2. Klicke oben rechts auf **Erstelle CT** und trage ein:
   - **Hostname:** `eve-tool`
   - **Passwort:** ein eigenes für den Container
   - **Unprivilegierter Container** und **Nesting:** beide Haken gesetzt lassen
   - **Template:** die Debian-Vorlage
   - **Disk:** 4 GB, **CPU:** 1 Kern, **Speicher:** 512 MB
   - **Netzwerk:** IPv4 auf **DHCP**
3. Setze am Ende den Haken bei **Nach Erstellung starten** und klicke auf **Abschließen**.

Du siehst links den neuen Container mit seiner Nummer. Das ist deine `CT-ID`.

## Teil 2: Tool installieren

Es gibt zwei Wege in den Container. Beide enden mit Schritt 6.

- **Weg A, direkt aus dem Ubuntu-Fenster (WSL):** Geht, wenn du dich im Container per SSH als root anmelden darfst.
- **Weg B, über die Proxmox-Shell:** Geht immer. Nur hier brauchst du `pct`. Diesen Befehl gibt es auf dem Proxmox-Server, nicht im Container.

### Weg A: direkt aus dem Ubuntu-Fenster

**Schritt 1: Paket in den Container kopieren.** Gib im Ubuntu-Fenster ein:

```sh
scp ORDNER-UBUNTU/hamstero-server.tar.gz root@CONTAINER-IP:/root/
```

Beim ersten Mal tippst du `yes`, danach das Passwort des Containers. Am Ende steht `100%`.

**Schritt 2: Entpacken und installieren.**

```sh
ssh root@CONTAINER-IP "tar -xzf /root/hamstero-server.tar.gz -C /root && sh /root/hamstero-server/install.sh"
```

Nach ein paar Sekunden steht dort die Adresse der Seite und der **Einrichtungscode**. Weiter geht es mit Schritt 6.

### Weg B: über die Proxmox-Shell

**Schritt 1: Paket auf den Proxmox-Server kopieren.** Das Paket liegt schon auf deinem PC. Öffne dort **PowerShell** und gib ein:

```powershell
scp "ORDNER\hamstero-server.tar.gz" root@PROXMOX-IP:/root/
```

Beim ersten Mal fragt Windows, ob du der Verbindung vertraust. Tippe `yes`. Danach gibst du das Passwort des Proxmox-Servers ein, beim Tippen siehst du nichts. Am Ende steht `100%`.

**Schritt 2: Paket in den Container legen.** Klicke in Proxmox links auf deinen Server (nicht auf den Container) und dann auf **Shell**. Gib dort ein:

```sh
pct push CT-ID /root/hamstero-server.tar.gz /root/hamstero-server.tar.gz
```

Wenn alles klappt, erscheint keine Meldung.

**Schritt 3: In den Container wechseln.**

```sh
pct enter CT-ID
```

Vorne in der Zeile steht jetzt `root@eve-tool`.

**Schritt 4: Paket entpacken.**

```sh
tar -xzf /root/hamstero-server.tar.gz -C /root
```

Auch hier erscheint keine Meldung.

**Schritt 5: Installieren.**

```sh
sh /root/hamstero-server/install.sh
```

Nach ein paar Sekunden steht dort `Fertig, Hamstero läuft.`, darunter die Adresse der Seite und der **Einrichtungscode**, zum Beispiel `ABCD-EFGH-JKLM`.

Den Code zeigt dir der Container bei Bedarf noch einmal:

```sh
eve-handelstool-code
```

### Für beide Wege

**Schritt 6: Adresse des Containers finden.** Sie steht schon in der Ausgabe von Schritt 5. Sonst zeigt sie dir dieser Befehl:

```sh
hostname -I
```

Der erste Wert ist deine `CONTAINER-IP`. Tipp: Stelle im Router ein, dass der Container immer dieselbe Adresse bekommt.

**Schritt 7: Passwort festlegen.** Öffne am PC im Browser `http://CONTAINER-IP:8635`. Trage den Einrichtungscode ein und wähle ein Passwort mit mindestens 10 Zeichen. Danach siehst du die Seite „Einmalige Einrichtung“.

## Teil 3: Mit EVE verbinden

1. Öffne [developers.eveonline.com/applications](https://developers.eveonline.com/applications) und dort deine vorhandene Anwendung für Hamstero. Kopiere die **Client ID**. Die Callback URL bleibt `http://localhost:8635/callback`. Den Secret Key brauchst du nicht.
2. Füge die Client ID auf der Seite deines Servers ein und klicke auf **Speichern**.
3. Klicke auf **Mit EVE anmelden**. In einem neuen Tab meldest du dich bei EVE an und wählst deinen Charakter.
4. Danach landet der Tab auf einer Adresse, die mit `http://localhost:8635/callback?code=` beginnt. Das ist richtig so:
   - Läuft das Tool auf deinem PC, steht dort „Diese Anmeldung gehört zu deinem Server“ mit einem Knopf zum Kopieren.
   - Läuft es nicht, meldet der Browser, dass die Seite nicht erreichbar ist. Klicke dann in die Adresszeile und kopiere die ganze Adresse.
5. Gehe zurück zum Tab mit deinem Server, füge die Adresse in das Feld ein und klicke auf **Übernehmen**. Mach das gleich, die Adresse gilt nur ein paar Minuten und nur einmal.

Du siehst jetzt die Übersicht. Willst du die Adresse künftig nicht mehr kopieren, richte die automatische Übernahme ein, siehe unten. Beim ersten Mal lädt der Server die Blueprint-Daten von CCP, das dauert etwas.

**Anmeldung automatisch übernehmen (ab Version 0.13.0):**

1. Öffne die Seite deines Servers so, wie du sie immer aufrufst, also `http://CONTAINER-IP:8635`, und dort **Einstellungen**, **EVE-Anmeldung**. Klicke auf **Adresse kopieren**. Sie sieht so aus: `http://CONTAINER-IP:8635/callback`.
2. Trage sie bei CCP in deiner Anwendung als **weitere** Callback URL ein und speichere. `http://localhost:8635/callback` bleibt stehen, das braucht der PC.
3. Setze auf der Seite des Servers den Haken **Anmeldung automatisch übernehmen**.
4. Melde dich mit EVE an. Danach landest du direkt wieder auf deinem Server, und oben steht, welcher Charakter angemeldet ist. Das gilt auch für weitere Charaktere.

Ob CCP eine Adresse im Heimnetz mit `http://` annimmt, steht nicht in deren Doku. Lehnt CCP sie ab, lass den Haken weg und kopiere wie oben. Der Container muss immer dieselbe Adresse behalten. Ändert sie sich, trage die neue bei CCP ein und setze den Haken neu.

## Teil 4: Daten vom PC mitnehmen

1. Öffne am PC `http://localhost:8635`, dann **Einstellungen**, und klicke auf **Daten sichern**. Im Ordner Downloads liegt danach `eve-handelstool-sicherung.evebackup`. Auf dem PC brauchst du dafür Version 0.9.0 oder neuer.
2. Öffne auf der Seite deines Servers die **Einstellungen**, klicke auf **Daten einspielen** und wähle die Datei aus.

Nach kurzer Zeit steht dort `Eingespielt.` Marktdaten, Prognosen, Einstellungen, Bauplan, Projekte und deine Container-Auswahl sind jetzt auf dem Server. Anmeldung und Passwort sind nie in der Datei.

3. Damit nicht beide Geräte sammeln, schalte am PC in den Einstellungen **Mit Windows starten und im Hintergrund sammeln** aus. Ab jetzt laufen die beiden unabhängig: Änderungen am Bauplan auf dem PC erscheinen nicht auf dem Server.

## Später

**Aktualisieren, am einfachsten mit einem Befehl.** Gib ihn im Ubuntu-Fenster (WSL) ein:

```sh
bash ORDNER-UBUNTU/server-update.sh root@PROXMOX-IP CT-ID
```

`PROXMOX-IP` ist die Adresse des Proxmox-Servers, `CT-ID` die Nummer des Containers aus der Liste links in Proxmox. Der Container muss laufen. Das Skript fragt einmal nach dem Passwort des Proxmox-Servers. Es prüft das Paket, hält das Tool kurz an, sichert Programm und Daten im Container und installiert die neue Version. Klappt etwas nicht, holt es den vorigen Stand zurück. Am Ende steht `Fertig` und die Adresse der Seite. Du kannst es gefahrlos mehrmals starten.

Erlaubt der Container selbst die Anmeldung per ssh, geht es auch ohne den Umweg: `bash ORDNER-UBUNTU/server-update.sh root@CONTAINER-IP`, dann mit dem Passwort des Containers.

Tipp: Schreib die Angaben in eine Datei `server-ziel.txt` neben dem Skript, zum Beispiel `root@192.168.1.50 107`. Dann reicht `bash ORDNER-UBUNTU/server-update.sh`.

Die letzten zwei Sicherungen liegen auf dem Server in `/var/backups/eve-handelstool`. Sie enthalten auch deine EVE-Anmeldung, gib sie nicht weiter.

**Planeten und Forschungsagenten (ab Version 0.11.0):**

1. Öffne https://developers.eveonline.com/applications, dann deine Anwendung, und wähle dort zusätzlich diese Scopes aus:

```
esi-planets.manage_planets.v1
esi-characters.read_agents_research.v1
esi-markets.read_character_orders.v1
esi-characters.read_standings.v1
```

2. Öffne auf der Seite deines Servers **Planeten**. Lass die Haken stehen, die du gerade ausgewählt hast, und klicke auf **Neu anmelden**.
3. Kopiere wie bei der ersten Anmeldung die ganze Adresse der letzten Seite, füge sie unter dem Knopf ein und klicke auf **Übernehmen**.

Steht dort, dass CCP die Anmeldung abgelehnt hat, fehlt ein angekreuzter Scope in deiner Anwendung.

**Weitere Charaktere fürs Station-Trading (ab Version 0.12.0):**

1. Wähle in deiner Anwendung auf https://developers.eveonline.com/applications diese Scopes aus, falls sie noch fehlen:

```
esi-markets.read_character_orders.v1
esi-characters.read_standings.v1
```

2. Öffne auf der Seite deines Servers **Einstellungen**, dann unter **Charaktere** den Punkt **Weiteren Charakter anmelden**, und klicke auf den Knopf.
3. Wähle auf der Seite von CCP den Alt aus. Gehört er zu einem anderen Account, melde dich dort mit diesem Account an.
4. Kopiere die ganze Adresse der letzten Seite, füge sie unter dem Knopf ein und klicke auf **Übernehmen**. Oben steht dann, wer angemeldet ist.

Wiederhole das für jeden Alt. Dein Hauptcharakter bleibt dabei unverändert.

**Wallet (ab Version 0.23.0):**

1. Wähle in deiner Anwendung auf https://developers.eveonline.com/applications zusätzlich diesen Scope aus:

```
esi-wallet.read_character_wallet.v1
```

2. Öffne auf der Seite deines Servers **Wallet** und klicke dort bei jedem Charakter auf **neu anmelden**. Ohne diesen Zugriff läuft alles andere weiter.

Das Tool liest nur. Kontostand, Käufe und Verkäufe liegen auf dem Server in der Datei `wallet.db` im Datenordner und sind nur nach der Anmeldung am Server zu sehen. Das Wallet deiner Corporation liest es nicht.

Die übrigen Befehle in diesem Teil gibst du im Container ein, also nach `ssh root@CONTAINER-IP` oder, auf dem Proxmox-Server, nach `pct enter CT-ID`.

**Aktualisieren ohne Skript:** Wiederhole mit dem neuen Paket Weg A oder die Schritte 1 bis 5 von Weg B aus Teil 2. Am Ende steht `aktualisiert`. Daten, Passwort und Einstellungen bleiben.

**Sichern:** Nutze ab und zu **Daten sichern** in den Einstellungen. Den ganzen Container sicherst du in Proxmox: Container anklicken, **Backup**, **Jetzt sichern**. Diese Sicherung enthält auch deine EVE-Anmeldung, gib sie nicht weiter.

**Neu starten:**

```sh
systemctl restart eve-handelstool
```

**Nachsehen, ob es läuft.** In der Ausgabe steht `active (running)`. Mit der Taste `q` kommst du zurück.

```sh
systemctl status eve-handelstool
```

**Meldungen ansehen:**

```sh
journalctl -u eve-handelstool -n 50 --no-pager
```

**Passwort vergessen:** Lösche das alte Passwort mit dem ersten Befehl, starte mit dem zweiten neu und lass dir mit dem dritten einen neuen Code zeigen. Danach weiter mit Schritt 7. Deine Daten bleiben.

```sh
rm /var/lib/eve-handelstool/zugang.json
```

```sh
systemctl restart eve-handelstool
```

```sh
eve-handelstool-code
```

Wurde der Server zuletzt mit einem Paket bis Version 0.27.0 von Hand eingerichtet, heißt der Ordner in den nächsten beiden Befehlen noch `eve-handelstool-server`.

**Entfernen, Daten behalten:**

```sh
sh /root/hamstero-server/deinstallieren.sh
```

**Entfernen mit allen Daten.** Das lässt sich nicht rückgängig machen:

```sh
sh /root/hamstero-server/deinstallieren.sh --mit-daten
```

Oder du löschst in Proxmox einfach den ganzen Container.

## Wenn etwas nicht klappt

**Die Seite öffnet sich nicht.**
- Beginnt die Adresse mit `http://` und endet sie mit `:8635`? Mit `https://` geht es nicht.
- Hat der Container noch dieselbe Adresse? Prüfe es mit `hostname -I`.
- Läuft der Dienst? Prüfe es mit `systemctl status eve-handelstool`.

**„Der Name … ist auf diesem Server nicht erlaubt.“** Die Seite kennt nur IP-Adressen und die Namen aus ihrer Einstellungsdatei. Öffne die Datei:

```sh
nano /etc/eve-handelstool.conf
```

Ergänze den Namen hinter `NAMEN=`, mit Komma getrennt. Speichere mit `Strg+O` und `Enter`, beende mit `Strg+X` und starte den Dienst neu.

**„Zu viele Fehlversuche.“** Nach fünf falschen Passwörtern musst du warten, erst 30 Sekunden, dann jedes Mal länger. Ein Neustart des Dienstes hebt die Wartezeit auf.

**„Die Anmeldung ist abgelaufen.“** Die kopierte Adresse war zu alt, schon benutzt oder von einem früheren Versuch. Klicke noch einmal auf **Mit EVE anmelden** und kopiere die neue Adresse.

**EVE meldet einen Fehler zur Callback URL.** In deiner EVE-Anwendung muss genau `http://localhost:8635/callback` stehen. Ist **Anmeldung automatisch übernehmen** eingeschaltet, muss dort zusätzlich genau die Adresse aus den Einstellungen stehen. Bis das klappt: Geh im Browser zurück und nimm **Klappt es nicht? Von Hand anmelden**.

**Es kommen keine Preise.** Der Container braucht Internet. Der Befehl zeigt `1 received`, wenn die Verbindung steht:

```sh
ping -c 1 esi.evetech.net
```

**Beim Installieren erscheint ein Hinweis zu „Nesting“.** Das Tool läuft trotzdem. Besser ist es, Nesting einzuschalten: Container anklicken, **Optionen**, **Features**, Haken bei **Nesting**, Container neu starten und Schritt 5 wiederholen.
