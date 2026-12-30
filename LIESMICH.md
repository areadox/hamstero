# Hamstero

**Beta:** Rechne mit Fehlern und Änderungen.

Zeigt anhand deiner Skills, Blueprints und Assets, was sich gerade zu bauen und in Jita, Amarr, Dodixie, Rens oder Hek zu verkaufen lohnt.

- Installer: `Hamstero-Setup.exe`, installiert nur für dein Benutzerkonto, ohne Adminrechte.
- Das Programm läuft im Hintergrund und zeigt sich im Browser unter http://localhost:8635. Es ist nur von diesem PC aus erreichbar und beendet sich etwa zehn Minuten, nachdem die Seite geschlossen wurde.
- In den Einstellungen kannst du „Mit Windows starten und im Hintergrund sammeln“ einschalten. Dann startet das Tool beim Anmelden ohne Browserfenster, hält die Marktdaten aktuell und läuft weiter, bis du es beendest.
- Daten liegen in `%LOCALAPPDATA%\eve-handelstool`. Der Login ist mit deinem Windows-Konto verschlüsselt.

## Was die Seiten zeigen

- **Übersicht:** führt in fünf Schritten durch den Tag: Meldungen, Orders nachbessern, Verkaufen, Einkaufen, Bauen. Jeder Schritt hat eine Zahl und einen Knopf, Erledigtes tritt zurück. Seltener Gebrauchtes steht darunter aufklappbar, weitere Seiten im Menü unter „Mehr“.
- **Vorschläge:** die besten Items, die du jetzt bauen kannst: mit deinen Skills, einem freien Blueprint im Bausystem und Material, das schon da ist. Darunter steht aufklappbar, was dazukommt, wenn du zuerst ein Vorprodukt baust oder Material kaufst.
- **Ganzer Markt:** alle Produkte der Fertigung mit derselben Rechnung, dazu welcher Blueprint oder Skill sich als Nächstes lohnt. Das ist dort als „noch nicht baubar“ gekennzeichnet. Beim ersten Mal lädt das Tool dafür knapp eine Stunde lang Verkaufszahlen. Am PC lädt es nur, wenn die Seite offen ist oder das Sammeln im Hintergrund eingeschaltet ist.
- **Bedarf:** zum Planen für 7 bis 90 Tage. Je Item: Verkäufe pro Tag, Angebot und wie lange es reicht, beides für die ganze Region des Hubs. Verkaufsorders, die mehr als 25 % über dem üblichen Preis liegen, zählen nicht als Angebot. Die empfohlene Stückzahl ist Verkäufe mal Zeitraum mal dein Marktanteil, abzüglich eigener Orders, fertiger Stücke, laufender Jobs und Geplantem. Vorprodukte für geplante oder ausgewählte Jobs kommen dazu. Mehrere Items ankreuzen zeigt Material, Kosten, Gewinn und Bauzeit zusammen, ein Klick übernimmt alles in Bauplan und Einkaufsliste.
- **Bauplan mit Einkaufsliste, Von Grund auf, Industrie:** planen, Material einkaufen, laufende Jobs. Fehlt ein Vorprodukt, etwa ein T1-Item für T2, vergleicht der Bauplan Kaufen mit Selbstbauen. Du kannst es umstellen. Der Bauplan hakt sich selbst ab: Startest du in EVE einen Fertigungsjob für einen geplanten Blueprint, stehen seine Läufe als laufend am Eintrag und ihr Material nicht mehr auf der Einkaufsliste. Holst du die Ware ab, ist der Eintrag erledigt. Unter „Gebaut und aus der Liste genommen“ kannst du ihn 7 Tage lang zurückholen. Es zählen nur Jobs des Hauptcharakters, die nach dem Eintragen gestartet sind. Abschalten kannst du das in den Einstellungen unter „Bauen“.
- **Planeten:** was deine Kolonien liefern, wann Extraktoren ablaufen und ob sich Weiterverarbeiten lohnt. Geschätzt, weil CCP nur den Stand der letzten Änderung im Spiel liefert.
- **Forschungsagenten:** gesammelte Punkte, was die Datacores daraus wert sind und welches Gebiet mehr brächte.
- **Verkauf:** alles, was du verkaufen kannst, an einer Stelle: eigene Produkte, Handelsware und der Inhalt deiner Lager für fertige Sachen. Unter „Zeigen“ und „Urteil“ grenzt du die Liste ein. Daneben stehen offene Verkaufsorders mit dem Rat, ob sich Nachbessern lohnt, bald Fertiges und die Produkte aus dem Bauplan. Bei Produkten eigener Blueprints steht dabei, was ein Stück heute neu gebaut kostet und ob nach allen Abzügen Gewinn oder Verlust bleibt. Hast du das Item gekauft, zählt zuerst der echte Einkaufspreis aus dem Wallet, dann der deiner letzten Kauforder, dann die heutigen Baukosten. Die Quelle steht dabei. Ohne eigenen Blueprint steht dort „Baukosten unbekannt“. „Jetzt verkaufen“ oder „Warten“ hängt nicht von den Baukosten ab.
- **Wiederaufbereiten:** Angebote, die weniger kosten als ihre Materialien, und eigene Sachen, die aufbereitet mehr bringen.
- **Einkauf:** Items, bei denen sich eigene Kauf- und Verkaufsorders in einem Hub lohnen (Station-Trading), für jeden deiner Charaktere mit seinen Gebühren: neue Kauforders und deine offenen Kauforders. Was du so kaufst, steht danach unter **Verkauf** als Handelsware. Dazu zählt, wofür der Charakter in der Station eine Order hat, in den letzten 180 Tagen eine Kauforder hatte, die das Tool gesehen hat, oder was laut Wallet gekauft ist. Als Einkaufspreis gilt der echte aus dem Wallet, sonst der letzte Preis der Kauforder. Alles andere steht unter „Herkunft unbekannt“. Ist zu einer Verkaufsorder kein Einkaufspreis bekannt, du hast aber den Blueprint, stehen die heutigen Baukosten als Vergleich da.
- **Handelskontingent:** So viel ISK soll höchstens im Handel stecken, gemeinsam für alle Charaktere mit der Rolle Handel oder je Charakter ein eigener Betrag, für PLEX ein getrennter. Festlegen kannst du es unter „Einkauf“ und in den Einstellungen unter „Verkaufen“. Das Tool zieht ab, was in Kauforders und in Ware zum Einkaufspreis steckt, und schlägt nur vor, was in den Rest passt. Ohne Eingabe gibt es keine Grenze.
- **PLEX:** eigener Markt, überall derselbe. Den ganzen Bestand (Tresor, Hangar, offene Verkaufsorders) trägst du einmal ein, danach zählt das Tool Käufe und Verkäufe aus dem Wallet mit. Den Tresor zeigt CCP nicht, PLEX für Echtgeld, Omega, Verträge und direkter Handel musst du von Hand nachtragen. Ein Mindestbestand sagt, wie viele PLEX immer da sein sollen. Dazu Durchschnittspreis, Wert heute nach Gebühren, Preisverlauf mit eigenen Käufen, ein Rechner und Meldungen bei eigenen Preisgrenzen. Einen Rat zum Kaufen oder Verkaufen gibt es nur, wenn die Regel dafür im Rückblick trägt.
- **Wallet:** Kontostand, Käufe, Verkäufe, Steuern, Maklergebühren und realisierter Gewinn je Charakter oder zusammen, dazu Meldungen, wenn etwas gekauft, verkauft oder abgelaufen ist, mit Zähler im Menü. CCP liefert Käufe und Verkäufe bis zu eine Stunde verzögert, über deine offenen Orders merkt das Tool es meist nach etwa 20 Minuten. Der Einkaufspreis folgt der Regel „zuerst gekauft, zuerst verkauft“ (FIFO). Das Corporation-Wallet gehört nicht dazu, Handelspartner speichert das Tool nicht. Alles liegt nur bei dir in `wallet.db` und ist in „Daten sichern“ enthalten.

## Einstellungen

- **Vorschläge:** Anzahl, Mindestgewinn, Mindestmarge, Grenzen für Material und Bauzeit, welches Material zählt, ausgeblendete Items.
- **Bauen:** Bauort, Steuer, Materialeinkauf und die Boni deiner Rigs. „Kosten für Invention und Kopien einrechnen“ gilt für T2- und T3-Kopien und ist an: Datacores, Decryptor und die Jobs für Kopie und Invention mit allen erwarteten Fehlversuchen, verteilt auf die Läufe der Kopie. Welcher Decryptor es war, liest das Tool an ME, TE und Läufen ab. Ist das nicht eindeutig, steht die Annahme dabei. Bei T2-Originalen und Fraktions-Kopien fehlen die Blueprint-Kosten, auch das steht dabei.
- **Verkaufen:** Marktanteil, welche Hubs zählen, eigene Maklergebühr und Transportkosten je Hub. Dazu der Rabatt in Amarr: CCP hat Verkaufssteuer und Maklergebühr dort seit dem 10.11.2026 für sechs Monate halbiert, das Tool rechnet bis zum eingetragenen Tag damit.
- **Lager:** Lege Container, Hangars oder Laderäume als Lager für „Material“ oder „Fertige Sachen“ fest. Gibt es ein Materiallager, zählen Rohstoffe nur noch von dort. Verkauft wird nur aus Lagern für fertige Sachen. Vorprodukte zählen aus beiden als Material, und was der Bauplan davon braucht, wird nicht zum Verkauf vorgeschlagen. Container, die du früher zum Verkaufen ausgewählt hast, sind jetzt Lager für fertige Sachen.
- **Weitere, Anzeige, Konto und Daten:** Wiederaufbereiten, Planeten und Agenten, helle oder dunkle Farben, Startseite, Charaktere, Sicherung.

Jede Gruppe hat „Standard wiederherstellen“. Bauort, Lager und ausgeblendete Items bleiben dabei.

Das Tool liest nur. Es stellt keine Orders ein und startet keine Jobs.

## Kopieren zum Handeln

Auf den Handelsseiten steht unter jedem Item eine Zeile mit **Name**, Preis und Menge. Ein Klick kopiert den Wert, einfügen musst du ihn im Spiel selbst.

- Der Preis liegt eine Stufe besser als die beste fremde Order in der Hub-Station. CCP erlaubt vier zählende Stellen, also etwa 1.234.000, aber nicht 1.234.500. Liegt schon einer deiner Charaktere vorn, unterbietet das Tool ihn nicht.
- Droht ein Verlust, wird der Preis rot und die Warnung kommt beim Kopieren mit. Das geht nur dort, wo das Tool die Kosten kennt.
- **Die Seite erneuert sich selbst:** Preise, Orders und Jobs etwa alle 5 Minuten, Bestand, Skills und Blueprints etwa jede Stunde. Oben steht, wann zuletzt und wann wieder. Eingaben, Haken und die Zeile unter dem Mauszeiger bleiben, wo sie sind. Im Hintergrund lädt sie seltener, nach einer Stunde gar nicht mehr, und holt beim Zurückkommen alles nach. Nach einem Update lädt sie sich einmal selbst neu. Ausschalten geht unter Einstellungen, „Anzeige“.
- Marktpreise erneuert CCP alle 5 Minuten, deine Orders alle 20 Minuten. **Preis neu laden** holt den Preis für ein Item.
- **Mehrere verkaufen:** Unter „Verkauf“ Items einzeln oder mit „Alle mit Gewinn anhaken“ auswählen, dann „Verkauf starten“. Das Tool sortiert nach Hub, vergleicht Verkaufsorder und Sofortverkauf und kopiert mit „Preise für EVE kopieren“ alle Preise auf einmal. Im Spiel die Items markieren, verkaufen wählen und im Verkaufsfenster die Preise über das Symbol links oben aus der Zwischenablage übernehmen. Mengen stehen nicht in der Liste. Abgehakte Verkäufe zählen bis zum nächsten Bestandsabruf nicht mehr als vorhanden.
- **Handeln der Reihe nach** (ein Durchgang nur für den Einkauf, einer nur für den Verkauf) zeigt ein Item nach dem anderen, auf Wunsch in einem schmalen Fenster. Tasten: 1 Name, 2 Preis, 3 Menge, Enter erledigt. Sie wirken nur, wenn dieses Fenster vorn ist.
- **Alles für Multibuy kopieren** legt Name und Menge zeilenweise in die Zwischenablage. Multibuy ist nur zum Kaufen da.
- Zahlen kommen ohne Tausenderpunkte. Falls EVE einen Preis falsch liest, stell unter **Einstellungen** die Nachkommastellen auf Komma oder Punkt um. Ob das Einfügen in EVE klappt, ist nicht getestet.

## Freiwillige Zugriffe

Für Planeten, Forschungsagenten, eigene Marktorders, Standings, das Wallet und die Namen von Spielerstationen braucht das Tool zusätzliche Zugriffe. Wähle sie unter developers.eveonline.com/applications in deiner Anwendung aus, setze im Tool bei der Anmeldung dieselben Haken und melde dich neu an. Ohne sie läuft alles andere wie bisher.

## Mehrere Charaktere

Unter **Einstellungen**, **Konto und Daten** meldest du weitere Charaktere an. Oben in der **Übersicht** wechselst du zwischen „Alle“ und einem einzelnen Charakter, ebenso bei Industrie, Planeten und Forschungsagenten. Vorschläge gibt es je Charakter, gerechnet mit seinen Skills, Blueprints und seinem Bestand. Bauplan, Listen, Lager, Bedarf und alle übrigen Seiten gelten für den Hauptcharakter.

Unter **Einstellungen**, **Konto und Daten** kreuzt du je Charakter Rollen an: Bauen, Handel, Planeten, Forschung. Mehrere sind möglich. Umschalter, Hinweise und Vorschläge zeigen dann nur Charaktere mit passender Rolle. Ohne Haken erscheint ein Charakter überall. Fertige Jobs und offene Orders ohne passende Rolle stehen in der Übersicht als eigene Zeile, eigene Orders unterbietet das Tool auch dann nicht. Rollen gelten nur im Tool, stecken mit der Charakternummer in „Daten sichern“ und verschwinden beim Abmelden oder Entfernen des Charakters.

Für Station-Trading reichen Skills, eigene Marktorders und Standings. Für Vorschläge braucht ein Charakter auch Assets, Blueprints und Industriejobs, für Planeten und Forschungsagenten je einen eigenen Zugriff. Fehlt etwas, steht es in der Übersicht mit einem Knopf zum neu Anmelden.

Jede Anmeldung liegt einzeln geschützt im Datenordner unter `charaktere`. Entfernst du einen Charakter, verschwinden nur seine Daten. „Daten sichern“ enthält keine Anmeldungen.

## Auf einem Server

`eve-handelstool --server` läuft als Dienst im Heimnetz, hinter einem Passwort. Wie du es auf einen Proxmox-Container bekommst, steht in [ANLEITUNG-PROXMOX.md](ANLEITUNG-PROXMOX.md). Das Paket baut `server/bauen.sh` unter Linux. Aktualisiert wird der Server mit einem Befehl, `bash server-update.sh root@PROXMOX-IP CT-ID`, oder ohne CT-ID direkt per ssh im Container.

## Sprache

Die Oberfläche gibt es auf Deutsch und Englisch. Beim ersten Start entscheidet die Sprache des Browsers, danach der Knopf unten im Menü. Sie gilt für das ganze Tool, auch für Item-Namen.

Geschrieben wird nur die deutsche Oberfläche. Beim Bauen übersetzt `build.rs` sie mit `src/englisch.tsv`: je Zeile der deutsche Text, ein Tabulator, der englische Text, oder `=`, wenn er gleich bleibt. Eingesetzte Werte heißen dort {0}, {1} und so weiter. Fehlt eine Übersetzung, bleibt der Text deutsch, und `cargo test` listet ihn auf. Einzelne kleingeschriebene Wörter erkennt die Prüfung nicht, die trägst du von Hand ein.

## Bauen und testen

Selbst bauen unter Windows: Rust installieren, dann `cargo build --release`. Den Installer baut NSIS mit `makensis /DVERSION=<Version aus Cargo.toml> installer.nsi`.
Tests: `cargo test` und `python tests/simulation.py <Pfad zur Programmdatei>`, für Station-Trading und mehrere Charaktere ebenso `tests/handel.py`, das auch PLEX, Handelskontingent, Kopierpreise und „Handeln der Reihe nach“ prüft. Das Installationsskript prüft `unshare -rm sh tests/install.sh` unter Linux, das fertige Paket `unshare -rm sh tests/paket.sh eve-handelstool-server.tar.gz`, das Update `unshare -rm sh tests/update.sh ALTES-PAKET NEUES-PAKET`.

Bei jedem Pull Request baut und testet GitHub den Windows-Installer und das Server-Paket (`.github/workflows/bauen.yml`). Die Dateien liegen danach beim Lauf unter „Artifacts“. Veröffentlicht wird dabei nichts. Erst ein Tag wie `v0.27.0` im Repository areadox/hamstero stellt sie dort als Beta unter „Releases“ bereit.

Mit `EVE_CLIENT_ID` beim Bauen wird eine EVE-Anwendung fest eingebaut, dann melden sich Nutzer ohne eigene Einrichtung an. In dieser Anwendung müssen alle Scopes aus [ANLEITUNG.md](ANLEITUNG.md) ausgewählt sein. `EVE_CONTACT` ist eine Adresse, unter der CCP dich erreicht. Das Tool nennt sie bei jeder Anfrage. Der Secret Key gehört nie ins Programm.

Ändern sich die Bausteine in `Cargo.toml`, erzeugst du ihre Lizenzliste neu: `cargo about generate -c lizenzen/about.toml lizenzen/vorlage.hbs -o src/lizenzen.html` (`cargo install cargo-about --features cli`).
