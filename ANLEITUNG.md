# Installieren, einrichten und benutzen

**Hamstero ist in der Beta-Phase.** Rechne mit Fehlern und Änderungen.

Du brauchst Windows 10 oder 11 (64 Bit) und einen Account in EVE Online.

## Installieren

1. Lade `Hamstero-Setup.exe` unter [Releases](https://github.com/areadox/hamstero/releases) herunter und starte es. Das Tool wird nur für dein Benutzerkonto installiert und braucht keine Adminrechte.
2. Windows zeigt vielleicht „Der Computer wurde durch Windows geschützt“, weil der Installer nicht signiert ist. Willst du deinen Download vorher prüfen, öffne PowerShell im Download-Ordner, gib `Get-FileHash Hamstero-Setup.exe` ein und vergleiche das Ergebnis mit der Prüfsumme in `Hamstero-Setup.exe.sha256` von derselben Seite. Stimmt sie überein, klicke auf **Weitere Informationen** und dann auf **Trotzdem ausführen**.
3. Das Tool öffnet sich im Browser unter `http://localhost:8635`. Nur dein eigener PC erreicht es. Mit dem Knopf unten im Menü wechselst du zwischen Deutsch und Englisch.

## Mit EVE verbinden

Zeigt die Seite gleich **Mit EVE anmelden**, klicke darauf und wähle auf der Seite von CCP deinen Charakter. Mehr ist nicht nötig.

Zeigt sie **Einmalige Einrichtung**, ist in diesem Download keine EVE-Anwendung eingebaut. Dann legst du kostenlos deine eigene an:

1. Öffne [developers.eveonline.com/applications](https://developers.eveonline.com/applications), melde dich an und lege eine neue Anwendung an. Name und Beschreibung sind egal.
2. Trage als Callback URL `http://localhost:8635/callback` ein.
3. Wähle diese Scopes aus. Sie lesen nur:

   ```
   esi-skills.read_skills.v1
   esi-assets.read_assets.v1
   esi-characters.read_blueprints.v1
   esi-industry.read_character_jobs.v1
   ```

   Freiwillig, jeder für eine Zusatzfunktion: Namen von Spielerstationen, Planeten, Forschungsagenten, eigene Marktorders und Standings für das Station-Trading, und dein Wallet (Kontostand, Käufe, Verkäufe, echte Einkaufspreise).

   ```
   esi-universe.read_structures.v1
   esi-planets.manage_planets.v1
   esi-characters.read_agents_research.v1
   esi-markets.read_character_orders.v1
   esi-characters.read_standings.v1
   esi-wallet.read_character_wallet.v1
   ```

4. Kopiere die **Client ID** in das Tool und speichere. Gib den Secret Key nirgends ein, das Tool braucht ihn nicht.
5. Klicke auf **Mit EVE anmelden**. Setze nur Haken für freiwillige Zugriffe, die du in Schritt 3 ausgewählt hast.

Beim ersten Start lädt das Tool Blueprint-Daten und Marktpreise von CCP, das dauert ein paar Minuten. Stelle danach unter **Einstellungen**, **Bauen** deinen Bauort ein.

## Jeden Tag

Die **Übersicht** führt dich durch fünf Schritte: Meldungen lesen, Orders nachbessern, verkaufen, einkaufen, bauen. Im Menü findest du dieselben Aufgaben:

- **Einkauf:** Items, für die sich im gewählten Hub eine Kauforder lohnt, und deine offenen Kauforders. Willst du eine Grenze, leg hier ein Handelskontingent fest.
- **Verkauf:** alles, was du verkaufen kannst, von eigenen Produkten bis Handelsware, und deine offenen Verkaufsorders. Unter **Einstellungen**, **Lager** wählst du die Container und Hangars mit Ware zum Verkaufen.
- **PLEX** und **Wallet:** Bestand, Preisverlauf, Käufe, Verkäufe und Gewinn. Deinen PLEX-Bestand trägst du einmal ein, weil CCP den PLEX-Tresor nicht zeigt.
- **Vorschläge**, **Bauplan**, **Bedarf** und **Industrie:** was du jetzt bauen kannst, was du planst samt Einkaufsliste, und deine laufenden Jobs.
- **Mehr:** Planeten, Forschungsagenten, Wiederaufbereiten, der ganze Markt und deine Rohdaten.

Ein Klick auf Preis oder Menge kopiert den Wert, einfügen musst du ihn im Spiel. Prüfe dort jeden Preis, bevor du bestätigst. Weitere Charaktere meldest du unter **Einstellungen**, **Konto und Daten** an.

## Gut zu wissen

- Das Tool vergleicht seine Prognosen mit späteren Preisen und korrigiert sich. Das beginnt nach etwa einer Woche und wird besser, je länger es Daten sammelt. In den Einstellungen kannst du **Mit Windows starten und im Hintergrund sammeln** einschalten.
- Deine Daten liegen in `%LOCALAPPDATA%\eve-handelstool`. Der Login ist mit deinem Windows-Konto verschlüsselt. Den Zugriff kannst du jederzeit bei CCP unter [Third Party Applications](https://community.eveonline.com/support/third-party-applications/) entziehen.
- Zum Entfernen nimmst du die Windows-Einstellungen. Dabei wirst du gefragt, ob auch deine Daten gelöscht werden sollen.
- Das Tool läuft auch auf einem Linux-Server, siehe [ANLEITUNG-PROXMOX.md](ANLEITUNG-PROXMOX.md).
