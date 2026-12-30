# Install, set up and use

**Hamstero is in beta.** Expect bugs and changes.

You need Windows 10 or 11 (64-bit) and an EVE Online account.

## Install

1. Download `Hamstero-Setup.exe` from [Releases](https://github.com/areadox/hamstero/releases) and run it. It installs for your user account only and needs no admin rights.
2. Windows may show “Windows protected your PC”, because the installer is not signed. To check your download first, open PowerShell in the download folder, run `Get-FileHash Hamstero-Setup.exe` and compare the result with the checksum in `Hamstero-Setup.exe.sha256` from the same page. If they match, click **More info**, then **Run anyway**.
3. The tool opens in your browser at `http://localhost:8635`. Only your own PC can reach it. The button at the bottom of the menu switches between English and German.

## Connect to EVE

If the page shows **Log in with EVE** right away, click it and pick your character on CCP's page. You are done.

If it shows **One-time setup**, this download has no built-in EVE application and you create your own, which is free:

1. Open [developers.eveonline.com/applications](https://developers.eveonline.com/applications), log in and create a new application. Name and description are up to you.
2. Enter `http://localhost:8635/callback` as the callback URL.
3. Select these scopes. They only read data:

   ```
   esi-skills.read_skills.v1
   esi-assets.read_assets.v1
   esi-characters.read_blueprints.v1
   esi-industry.read_character_jobs.v1
   ```

   Optional, each for one extra feature: names of player stations, planets, research agents, own market orders and standings for station trading, and your wallet (balance, purchases, sales, real purchase prices).

   ```
   esi-universe.read_structures.v1
   esi-planets.manage_planets.v1
   esi-characters.read_agents_research.v1
   esi-markets.read_character_orders.v1
   esi-characters.read_standings.v1
   esi-wallet.read_character_wallet.v1
   ```

4. Copy the **Client ID** into the tool and save. Never enter the Secret Key anywhere, the tool does not need it.
5. Click **Log in with EVE**. Only tick optional access rights that you selected in step 3.

The first start downloads blueprint data and market prices from CCP, which takes a few minutes. Then set your build location under **Settings**, **Building**.

## Every day

**Overview** takes you through five steps: read messages, update orders, sell, buy, build. The menu holds the same tasks:

- **Buying:** items worth a buy order in the hub you choose, and your open buy orders. Set a trading budget here if you want a limit.
- **Selling:** everything you can sell, from your own products to trade goods, and your open sell orders. Under **Settings**, **Storage** you choose the containers and hangars with goods for sale.
- **PLEX** and **Wallet:** stock, price history, purchases, sales and profit. Enter your PLEX stock once, because CCP does not show the PLEX vault.
- **Suggestions**, **Build plan**, **Demand** and **Industry:** what you can build now, what you plan to build with its shopping list, and your running jobs.
- **More:** planets, research agents, reprocessing, the whole market and your raw data.

Click a price or quantity to copy it and paste it in the game. Check every price there before you confirm. You can add more characters under **Settings**, **Account and data**.

## Good to know

- The tool compares its forecasts with later prices and corrects itself. This starts after about a week, and it gets better the longer it collects data. You can switch on **Start with Windows and collect in the background** in the settings.
- Your data is in `%LOCALAPPDATA%\eve-handelstool`. The login is encrypted with your Windows account. You can withdraw access at any time on CCP's page for [third-party applications](https://community.eveonline.com/support/third-party-applications/).
- To uninstall, use the Windows settings. The uninstaller asks whether to delete your data too.
- The tool also runs on a Linux server. The [guide for Proxmox](ANLEITUNG-PROXMOX.md) is in German.
