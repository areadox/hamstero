//! Zugriff auf EVE: Login (SSO mit PKCE), ESI und statische Daten (SDE).
use crate::market::days;
use crate::{lang, platform};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs, thread};

/// 8635, für Tests über EVE_PORT änderbar.
pub fn port() -> u16 {
    std::env::var("EVE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8635)
}
pub const CALLBACK: &str = "http://localhost:8635/callback";
const SERVER_STATE: &str = "server-";
pub const SCOPES: [&str; 4] =
    [SKILLS, ASSETS, BLUEPRINTS, JOBS];
const SKILLS: &str = "esi-skills.read_skills.v1";
const ASSETS: &str = "esi-assets.read_assets.v1";
const BLUEPRINTS: &str = "esi-characters.read_blueprints.v1";
/// Seit 0.5.1. Ältere Anmeldungen haben ihn nicht, dann bleibt nur die Industrie-Seite leer.
pub const JOBS: &str = "esi-industry.read_character_jobs.v1";
/// Freiwillig, nur für Namen von Spieler-Strukturen. CCP lehnt den ganzen Login ab,
/// wenn ein Scope in der EVE-Anwendung nicht ausgewählt ist.
pub const STRUCTURES: &str = "esi-universe.read_structures.v1";
pub const PLANETS: &str = "esi-planets.manage_planets.v1";
pub const AGENTS: &str = "esi-characters.read_agents_research.v1";
/// Für „Station-Trading“
const ORDERS: &str = "esi-markets.read_character_orders.v1";
const STANDINGS: &str = "esi-characters.read_standings.v1";
/// Seit 0.23.0, für Kontostand, Käufe und Verkäufe
const WALLET: &str = "esi-wallet.read_character_wallet.v1";
/// Alle freiwilligen Scopes mit dem Kürzel für die Adresse /login?with=…
const OPTIONAL: [(&str, &str); 6] = [("structures", STRUCTURES), ("planets", PLANETS), ("agents", AGENTS), ("orders", ORDERS), ("standings", STANDINGS), ("wallet", WALLET)];
/// Weitere Charaktere brauchen immer die Skills. Alles andere ist freiwillig, je nachdem, was die Übersicht von ihnen zeigen soll.
const SIDE: [(&str, &str); 9] = [("orders", ORDERS), ("standings", STANDINGS), ("assets", ASSETS), ("blueprints", BLUEPRINTS), ("jobs", JOBS),
                                 ("planets", PLANETS), ("agents", AGENTS), ("structures", STRUCTURES), ("wallet", WALLET)];
/// Dateien eines Charakters. Die des Hauptcharakters liegen im Datenordner, alle anderen in `charaktere/<Nummer>`.
const OWN: [&str; 12] = ["login.bin", "character-v2.json", "jobs.json", "names.json", "planets.json", "agents.json",
                         "orders.json", "standings.json", "skills.json", "stock.json", "wallet.json", "orders-old.json"];
/// Hub, Kapital und Annahmen fürs Station-Trading, der Name, der eine abgelaufene Anmeldung überdauert, und als verkauft Abgehaktes
const KEPT: [&str; 3] = ["trade.json", "who.json", "sold.json"];
/// Rollen, die ein Charakter im Tool haben kann. Sie steuern nur die Anzeige. Namen, Bereiche und Zugriffe dazu stehen in index.html unter ROLES.
const ROLES: [&str; 4] = ["build", "trade", "planets", "research"];
/// Rollen aller Charaktere, nach Nummer
const ROLE_FILE: &str = "roles.json";
pub const COMPAT: &str = "2026-12-01";
/// Gruppe der Datacores und Agentenart „ResearchAgent“ im SDE
const DATACORE: i64 = 333;
const RESEARCHER: i64 = 4;
const AGENT: &str = concat!("eve-handelstool/", env!("CARGO_PKG_VERSION"));
/// EVE-Anwendung, die in den Download eingebaut ist. Beim Bauen über EVE_CLIENT_ID gesetzt, sonst trägt jeder seine eigene ein.
/// Eine Client ID ist öffentlich. Der Secret Key gehört nie in das Programm, die Anmeldung mit PKCE braucht ihn nicht.
const BUILT_IN: Option<&str> = option_env!("EVE_CLIENT_ID");
/// So meldet sich das Tool bei CCP. EVE_CONTACT ist beim Bauen eine Adresse, unter der CCP den Betreiber erreicht.
fn agent() -> String {
    match option_env!("EVE_CONTACT").filter(|c| !c.is_empty()) {
        Some(c) => format!("{AGENT} (+{c})"),
        None => AGENT.into(),
    }
}
fn built_in() -> Option<String> {
    BUILT_IN.map(str::trim).filter(|c| !c.is_empty()).map(String::from)
}

#[derive(Debug)]
pub struct Error {
    pub text: String,
    pub status: u16,
}
pub type Res<T> = Result<T, Error>;
pub fn err<T>(status: u16, text: impl Into<String>) -> Res<T> {
    Err(Error { text: text.into(), status })
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error { text: format!("Datei oder Übertragung fehlgeschlagen: {e}"), status: 0 }
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error { text: format!("Unerwartetes Datenformat: {e}"), status: 0 }
    }
}

fn setting(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.into())
}
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}
pub fn int(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0)
}
pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], |a| a.as_slice())
}
/// Zeitangabe von ESI (2026-12-29T09:00:00Z) in Sekunden seit 1970.
pub fn moment(v: &Value) -> Option<f64> {
    let (day, time) = v.as_str()?.trim_end_matches('Z').split_once('T')?;
    let mut p = time.split(':').map(|x| x.parse::<f64>().ok());
    Some(days(day)? as f64 * 86400.0 + p.next()?? * 3600.0 + p.next()?? * 60.0 + p.next()??)
}
/// Zeitangabe aus HTTP-Kopfzeilen (Tue, 29 Dec 2026 09:00:00 GMT).
fn http_date(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.split_whitespace().collect();
    let month = "JanFebMarAprMayJunJulAugSepOctNovDec".find(p.get(2)?)? / 3 + 1;
    moment(&json!(format!("{}-{month}-{}T{}Z", p.get(3)?, p.get(1)?, p.get(4)?)))
}
/// Wie lange eine Antwort noch gilt: Cache-Control vor Expires
fn fresh(control: Option<String>, age: Option<String>, expires: Option<String>) -> Option<f64> {
    let most = control.and_then(|c| c.split(',').find_map(|p| p.trim().strip_prefix("max-age=")?.parse::<f64>().ok()))
        .map(|m| m - age.and_then(|a| a.trim().parse::<f64>().ok()).unwrap_or(0.0));
    most.or_else(|| Some(http_date(&expires?)? - now())).filter(|s| s.is_finite())
}
pub fn random() -> Res<String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).or_else(|_| err(0, "Kein Zufallsgenerator verfügbar."))?;
    Ok(B64.encode(b))
}

/// Warum CCP die Anmeldung nicht angenommen hat.
pub fn refused(q: &HashMap<String, String>) -> String {
    let get = |k: &str| q.get(k).map_or("", |s| s.as_str());
    if get("error") == "invalid_scope" || get("error_description").to_lowercase().contains("scope") {
        return "CCP hat die Anmeldung abgelehnt, weil ein angekreuzter Zugriff in deiner EVE-Anwendung nicht ausgewählt ist. Wähle ihn dort aus oder nimm hier den Haken weg und melde dich noch einmal an. Neu seit Version 0.23 ist der Zugriff auf dein Wallet: esi-wallet.read_character_wallet.v1.".into();
    }
    format!("Die Anmeldung wurde abgebrochen. {}", get("error_description"))
}

fn roman(mut n: u64) -> String {
    let mut out = String::new();
    for (v, s) in [(50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

pub struct Eve {
    sso: String,
    pub esi: String,
    /// Adresse, auf die CCP nach der Anmeldung leitet, und ob das Tool als Server läuft
    pub callback: String,
    server: bool,
    sde: String,
    data: PathBuf,
    pub agent: ureq::Agent,
    /// Status, Prüfwert und ob ein weiterer Charakter dazukommt
    pending: Option<(String, String, bool, String)>,
    /// Weiterer Charakter, dem dieser Zugang gehört
    who: Option<i64>,
    /// Wer sich gerade angemeldet hat, für eine Meldung auf der nächsten Seite
    news: Option<String>,
    pub tables: Option<Tables>,
}

#[derive(Default)]
/// Statische Daten: Typnamen, handelbare Typen, T1-Blueprints vom Markt und alle Fertigungsdaten.
pub struct Tables {
    pub names: HashMap<i64, String>,
    /// Nur wo der englische Name anders lautet
    pub english: HashMap<i64, String>,
    pub group: HashMap<i64, i64>,
    /// Verpacktes Volumen in m³
    pub size: HashMap<i64, f64>,
    pub published: HashSet<i64>,
    pub tradable: HashSet<i64>,
    /// Fertigung
    pub blueprints: BTreeMap<i64, Value>,
    pub reactions: BTreeMap<i64, Value>,
    /// Nach Ausgangs-Blueprint oder Relikt
    pub inventions: BTreeMap<i64, Value>,
    /// Aufbereitung: Losgröße und Materialien bei voller Ausbeute
    pub melts: HashMap<i64, (i64, Vec<(i64, i64)>)>,
    /// Erz und Eis: der Skill für die Ausbeute. Alles andere gilt als Schrott.
    pub ore_skill: HashMap<i64, i64>,
    /// Skill -> Trainingsfaktor und vorausgesetzte Skills mit Stufe
    pub training: HashMap<i64, (f64, Vec<(i64, i64)>)>,
    /// Planetenwaren: Wert pro Stück, auf den die Zollstation ihre Steuer berechnet
    pub planet_value: HashMap<i64, f64>,
    /// Forschungsgebiet (Skill) -> Datacore, der genau diesen Skill voraussetzt
    pub datacore: BTreeMap<i64, i64>,
}

impl Tables {
    pub fn name(&self, i: i64) -> String {
        self.names.get(&i).cloned().unwrap_or_else(|| format!("Typ {i}"))
    }
    /// Englischer Name, wenn es einen gibt
    pub fn en(&self, i: i64) -> String {
        self.english.get(&i).cloned().unwrap_or_else(|| self.name(i))
    }
}

/// Ort, an dem etwas letztlich liegt: Station oder Struktur statt Container oder Schiff.
pub fn root(c: &Value) -> impl Fn(i64) -> i64 {
    let parent: HashMap<i64, i64> =
        list(&c["assets"]).iter().map(|a| (int(&a["item_id"]), int(&a["location_id"]))).collect();
    move |mut at| {
        let mut seen = HashSet::new();
        while let Some(up) = parent.get(&at).filter(|_| seen.insert(at)) {
            at = *up;
        }
        at
    }
}

/// Bestand nach Ort, Typ und ob es eine Blueprint-Kopie ist. Gegenstände in Containern und Schiffen zählen zu dem Ort,
/// an dem diese stehen. `free`: ohne Montiertes und Ausgerüstetes, das man weder verbauen noch verkaufen kann.
pub fn stock(c: &Value, free: bool) -> BTreeMap<(i64, i64, bool), i64> {
    let root = root(c);
    let mut stock = BTreeMap::new();
    for a in list(&c["assets"]).iter().filter(|a| !free || a["is_singleton"] != true) {
        let k = (root(int(&a["location_id"])), int(&a["type_id"]), a["is_blueprint_copy"] == true);
        *stock.entry(k).or_default() += int(&a["quantity"]);
    }
    stock
}

pub struct Reply {
    pub pages: i64,
    etag: Option<String>,
    unchanged: bool,
    /// Stand der Daten
    pub modified: Option<f64>,
    /// So viele Sekunden gibt es laut CCP nichts Neues.
    pub fresh: Option<f64>,
    body: ureq::Body,
}

pub struct Page {
    pub rows: Value,
    pub pages: i64,
    pub modified: Option<f64>,
    pub fresh: Option<f64>,
}

// --- HTTP ---
/// `body`: (Inhaltstyp, Daten) für POST, sonst GET.
pub fn http(agent: &ureq::Agent, url: &str, body: Option<(&str, &[u8])>, headers: &[(&str, String)]) -> Res<Reply> {
    let host = url.split('/').nth(2).unwrap_or("");
    for attempt in 0..3u64 {
        let sent = if let Some((kind, data)) = body {
            let mut r = agent.post(url).header("Content-Type", kind);
            for (k, v) in headers {
                r = r.header(*k, v);
            }
            r.send(data)
        } else {
            let mut r = agent.get(url);
            for (k, v) in headers {
                r = r.header(*k, v);
            }
            r.call()
        };
        let mut r = match sent {
            Ok(r) => r,
            Err(_) if attempt < 2 => {
                thread::sleep(Duration::from_secs(1));
                continue;
            }
            Err(e) => return err(0, format!("{host} ist nicht erreichbar: {e}")),
        };
        let head = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).map(String::from);
        let (status, wait) = (r.status().as_u16(), head("Retry-After").and_then(|v| v.parse::<u64>().ok()));
        if status < 300 || status == 304 {
            let pages = head("X-Pages").and_then(|v| v.parse().ok()).unwrap_or(1);
            return Ok(Reply { pages, etag: head("ETag"), unchanged: status == 304,
                              modified: head("Last-Modified").and_then(|v| http_date(&v)), fresh: fresh(head("Cache-Control"), head("Age"), head("Expires")), body: r.into_body() });
        }
        let pause = wait.unwrap_or(2 * (attempt + 1));
        if attempt < 2 && [429, 502, 503, 504].contains(&status) && pause <= 30 {
            thread::sleep(Duration::from_secs(pause));
            continue;
        }
        let text: String = r.body_mut().read_to_string().unwrap_or_default().chars().take(300).collect();
        return err(status, format!("{host} antwortet mit Fehler {status}: {text}"));
    }
    unreachable!()
}
pub fn json(mut reply: Reply) -> Res<Value> {
    Ok(serde_json::from_reader(BufReader::new(reply.body.as_reader()))?)
}

/// So lange gelten Bestand, Skills und Blueprints. CCP erneuert den Bestand höchstens stündlich, gezählt ab `assets_time`.
/// Vorher lohnt sich keine Abfrage, danach soll neue Ware nicht noch einmal eine Stunde fehlen.
fn own_age(c: &Value) -> f64 {
    let (time, stand) = (c["time"].as_f64().unwrap_or(0.0), c["assets_time"].as_f64());
    stand.map_or(3600.0, |s| (s + 3630.0 - time).clamp(900.0, 3600.0))
}

impl Eve {
    /// `server`: Datenordner und Rückleitung im Server-Betrieb.
    pub fn new(server: Option<(PathBuf, String)>) -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        #[cfg(any(not(windows), feature = "rustls"))]
        let (provider, roots) = {
            #[allow(deprecated)] // ring braucht zum Bauen nur einen C-Compiler
            let _ = rustls::crypto::ring::default_provider().install_default();
            (TlsProvider::Rustls, RootCerts::WebPki)
        };
        #[cfg(not(any(not(windows), feature = "rustls")))]
        let (provider, roots) = (TlsProvider::NativeTls, RootCerts::PlatformVerifier);
        let tls = TlsConfig::builder().provider(provider).root_certs(roots).build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .user_agent(agent())
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_global(Some(Duration::from_secs(600)))
            .build();
        let (home, callback) = server.map_or((None, None), |(d, c)| (Some(d), Some(c)));
        let is_server = home.is_some();
        let data = home.or_else(|| env::var("EVE_DATA").ok().map(PathBuf::from)).unwrap_or_else(|| {
            PathBuf::from(env::var("LOCALAPPDATA").or_else(|_| env::var("HOME")).unwrap_or_default()).join("eve-handelstool")
        });
        // Reste der Python-Version, darunter der unverschlüsselte Login. Die Client ID bleibt.
        // Dazu Tabellen älterer Versionen, denen Volumen, Gruppen, englische Namen oder Reaktionen fehlen.
        lang::open(&data);
        for f in ["login.json", "character.json", "sde.json", "sde-types.jsonl", "sde-blueprints.jsonl",
                  "static-types.json", "static-types-v2.json", "static-types-v3.json", "static-typeMaterials.json", "static-typeDogma.json", "static-blueprints.json", "static-groups.json", "static-groups-v2.json"] {
            let _ = fs::remove_file(data.join(f));
        }
        Eve {
            sso: setting("EVE_SSO", "https://login.eveonline.com"),
            esi: setting("EVE_ESI", "https://esi.evetech.net"),
            sde: setting("EVE_SDE", "https://sde.evetech.net/tranquility/latest"),
            callback: callback.unwrap_or_else(|| CALLBACK.into()),
            server: is_server,
            data,
            agent: ureq::Agent::new_with_config(config),
            pending: None,
            who: None,
            news: None,
            tables: None,
        }
    }

    /// Zugang zu Netz und Dateien ohne Login-Vorgang und Tabellen, für lange Abrufe ohne Sperre.
    pub fn detached(&self) -> Eve {
        Eve { sso: self.sso.clone(), esi: self.esi.clone(), sde: self.sde.clone(), data: self.data.clone(),
              callback: self.callback.clone(), server: self.server,
              agent: self.agent.clone(), pending: None, who: self.who, news: None, tables: None }
    }
    /// Derselbe Zugang für einen weiteren Charakter
    fn side(&self, id: i64) -> Eve {
        Eve { who: Some(id), ..self.detached() }
    }
    fn folder(&self, id: i64) -> PathBuf {
        self.data.join("charaktere").join(id.to_string())
    }

    // --- Dateien ---
    pub fn load(&self, name: &str) -> Value {
        fs::read(self.path(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
    }
    /// Sprache der Oberfläche beim ersten Aufruf festlegen oder später wechseln
    pub fn first_language(&self, accept: &str) {
        lang::first(&self.data, accept);
    }
    pub fn set_language(&mut self, english: bool) -> Res<()> {
        lang::set(&self.data, english)?;
        self.tables = None; // Item-Namen kommen in der neuen Sprache
        Ok(())
    }
    pub fn path(&self, name: &str) -> PathBuf {
        match self.who {
            Some(id) if OWN.contains(&name) || KEPT.contains(&name) => self.folder(id).join(name),
            _ => self.data.join(name),
        }
    }
    fn write(&self, name: &str, bytes: &[u8]) -> Res<()> {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap_or(&self.data))?;
        Ok(platform::write_private(&path, bytes)?)
    }
    pub fn save(&self, name: &str, v: &Value) -> Res<()> {
        self.write(name, &serde_json::to_vec(v)?)
    }
    fn session(&self) -> Value {
        fs::read(self.path("login.bin")).ok().and_then(|b| platform::unprotect(&b))
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
    }
    /// Login und Zwischenspeicher dieses Charakters löschen. Seine Angaben fürs Station-Trading bleiben.
    fn expire(&self) {
        // Welche freiwilligen Zugriffe erlaubt waren, gilt auch für die nächste Anmeldung.
        self.remember(&self.session()["scopes"]);
        for f in OWN {
            let _ = fs::remove_file(self.path(f));
        }
    }
    /// Löscht Käufe, Verkäufe und Meldungen eines Charakters aus dem Kassenbuch.
    pub fn wipe(&self, id: i64) -> Res<()> {
        let path = self.path(crate::market::wallet::BOOK);
        if path.exists() { crate::ledger::Ledger::open(&path)?.wipe(id) } else { Ok(()) }
    }
    pub fn logout(&self) {
        let id = self.card()["id"].as_i64();
        self.expire();
        if let Some(id) = id {
            let _ = self.write_roles(id, vec![]);
        }
        for f in KEPT {
            let _ = fs::remove_file(self.path(f));
        }
    }
    pub fn client_id(&self) -> Option<String> {
        self.load("config.json")["client_id"].as_str().map(String::from).or_else(built_in)
    }
    pub fn set_client_id(&self, id: &str) -> Res<()> {
        self.logout();
        // Anmeldungen gelten nur für die Client ID, mit der sie entstanden sind.
        if self.client_id().is_some_and(|old| old != id) {
            self.sides().iter().for_each(Eve::expire);
        }
        // Auch die eingetragene Adresse gehört zu dieser Anwendung.
        let auto = if self.client_id().as_deref() == Some(id) { self.auto() } else { None };
        self.save("config.json", &json!({ "client_id": id, "auto": auto }))
    }
    /// Adresse dieses Servers, an die CCP die Anmeldung direkt schicken soll, wenn das eingeschaltet ist
    pub fn auto(&self) -> Option<String> {
        self.load("config.json")["auto"].as_str().map(String::from)
    }
    pub fn set_auto(&self, address: Option<String>) -> Res<()> {
        let mut c = self.load("config.json");
        if !c["client_id"].is_string() {
            return err(400, "Trage zuerst die Client ID ein.");
        }
        c["auto"] = json!(address);
        self.save("config.json", &c)
    }
    /// Adresse, zu der die gerade laufende Anmeldung zurückkommen muss
    pub fn expected(&self) -> String {
        self.pending.as_ref().map_or_else(|| self.callback.clone(), |p| p.3.clone())
    }

    // --- Charaktere ---
    /// Alle weiteren Charaktere, nach Namen sortiert
    fn sides(&self) -> Vec<Eve> {
        let mut out: Vec<(String, Eve)> = fs::read_dir(self.data.join("charaktere")).into_iter().flatten().flatten()
            .filter_map(|d| d.file_name().to_str()?.parse().ok()).map(|id| self.side(id))
            .filter_map(|e| Some((e.load("who.json")["name"].as_str()?.to_lowercase(), e))).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.into_iter().map(|x| x.1).collect()
    }
    /// Alle Charaktere, der Hauptcharakter zuerst, auch solche mit abgelaufener Anmeldung
    pub fn everyone(&self) -> Vec<Eve> {
        let main = (!self.session().is_null()).then(|| Eve { who: None, ..self.detached() });
        main.into_iter().chain(self.sides()).collect()
    }
    /// Nummer, Name und erlaubte Zugriffe
    pub fn card(&self) -> Value {
        let (s, kept) = (self.session(), self.load("who.json"));
        let have = |scope: &str| list(&s["scopes"]).contains(&json!(scope));
        let id = if s.is_null() { &kept["id"] } else { &s["id"] };
        json!({"id": id, "roles": Self::known_roles(&self.load(ROLE_FILE)[int(id).to_string()]), "name": if s.is_null() { &kept["name"] } else { &s["name"] },
               "main": self.who.is_none(), "expired": s.is_null(), "orders": have(ORDERS), "standings": have(STANDINGS), "assets": have(ASSETS),
               "blueprints": have(BLUEPRINTS), "jobs": have(JOBS), "planets": have(PLANETS), "agents": have(AGENTS), "wallet": have(WALLET), "structures": have(STRUCTURES),
               "full": SCOPES.iter().all(|x| have(x))})
    }
    fn known(&self, id: i64) -> Res<Eve> {
        self.sides().into_iter().find(|e| e.who == Some(id)).ok_or(Error { text: "Diesen Charakter kennt das Tool nicht.".into(), status: 400 })
    }
    /// Gehört dieser Zugang dem Hauptcharakter? Nur für ihn gelten Bauplan, Projekte und Lager.
    pub fn is_main(&self) -> bool {
        self.who.is_none()
    }
    /// Name einer Warteschlange, die jeder Charakter für sich hat
    pub fn queue(&self, name: &str) -> String {
        self.who.map_or_else(|| name.into(), |i| format!("{name}-{i}"))
    }
    /// Führt `f` für den Charakter mit dieser Nummer aus, ohne Angabe für den Hauptcharakter. Die statischen Tabellen werden geteilt.
    pub fn as_who<T>(&mut self, id: Option<&String>, f: impl FnOnce(&mut Eve) -> Res<T>) -> Res<T> {
        let Some(id) = id else { return f(self) };
        let id: i64 = id.parse().or_else(|_| err(400, "Diesen Charakter kennt das Tool nicht."))?;
        if self.session()["id"] == id {
            return f(self);
        }
        let mut e = self.known(id)?;
        let name = e.card()["name"].as_str().unwrap_or("?").to_string();
        // 401 hieße für die Oberfläche, dass der Hauptcharakter abgemeldet ist.
        let gone = || Error { text: format!("Die Anmeldung von {name} ist abgelaufen."), status: 403 };
        if e.session().is_null() {
            return Err(gone());
        }
        e.tables = self.tables.take();
        let r = f(&mut e);
        self.tables = e.tables.take();
        r.map_err(|e| if e.status == 401 { gone() } else { e })
    }
    /// Entfernt einen weiteren Charakter mit seinen Daten, sonst nichts.
    pub fn forget(&self, id: i64) -> Res<()> {
        self.known(id)?;
        self.wipe(id)?;
        fs::remove_dir_all(self.folder(id))?;
        self.write_roles(id, vec![])
    }
    /// Bekannte Rollen aus einer Liste, jede einmal und in fester Reihenfolge
    fn known_roles(v: &Value) -> Vec<&'static str> {
        ROLES.into_iter().filter(|r| list(v).contains(&json!(r))).collect()
    }
    /// Prüft gespeicherte Rollen, etwa aus einer Sicherung. Unbekannte Rollen fallen weg, bei falschem Aufbau passt das Ganze nicht.
    pub fn clean_roles(v: &Value) -> Option<Value> {
        let all = v.as_object().filter(|o| o.len() <= 200)?;
        let mut out = Map::new();
        for (id, l) in all {
            let id = id.parse::<i64>().ok().filter(|i| *i > 0)?;
            if !l.as_array()?.iter().all(Value::is_string) {
                return None;
            }
            let l = Self::known_roles(l);
            if !l.is_empty() {
                out.insert(id.to_string(), json!(l));
            }
        }
        Some(Value::Object(out))
    }
    fn write_roles(&self, id: i64, roles: Vec<&str>) -> Res<()> {
        let old = self.load(ROLE_FILE);
        let mut all = Self::clean_roles(&old).unwrap_or_else(|| json!({}));
        if roles.is_empty() {
            all.as_object_mut().unwrap().remove(&id.to_string());
        } else {
            all[id.to_string()] = json!(roles);
        }
        if all == old || old.is_null() && all == json!({}) { Ok(()) } else { self.save(ROLE_FILE, &all) }
    }
    /// Setzt die Rollen eines angemeldeten Charakters. Eine leere Liste heißt: überall anzeigen.
    pub fn set_roles(&self, id: i64, roles: &Value) -> Res<()> {
        if !self.everyone().iter().any(|e| e.card()["id"] == id) {
            return err(400, "Diesen Charakter kennt das Tool nicht.");
        }
        if !roles.as_array().is_some_and(|l| l.iter().all(|r| r.as_str().is_some_and(|r| ROLES.contains(&r)))) {
            return err(400, "Diese Rolle kennt das Tool nicht.");
        }
        self.write_roles(id, Self::known_roles(roles))
    }
    /// Verschiebt die Dateien eines Charakters, den Login zuerst.
    fn hand(&self, from: &Eve, to: &Eve) -> Res<()> {
        for f in OWN.iter().chain(&KEPT) {
            let (a, b) = (from.path(f), to.path(f));
            fs::create_dir_all(b.parent().unwrap_or(&self.data))?;
            if a.exists() {
                fs::rename(a, b)?;
            } else {
                let _ = fs::remove_file(b);
            }
        }
        Ok(())
    }
    /// Der Hauptcharakter wird ein weiterer Charakter.
    fn step_down(&self) -> Res<()> {
        let s = self.session();
        if let Some(id) = s["id"].as_i64() {
            self.save("who.json", &json!({"id": id, "name": s["name"]}))?;
            self.hand(self, &self.side(id))?;
        }
        Ok(())
    }
    pub fn promote(&self, id: i64) -> Res<()> {
        let new = self.known(id)?;
        if new.card()["full"] != true {
            return err(400, "Als Hauptcharakter braucht er weitere Zugriffe. Melde ihn dafür neu an.");
        }
        self.step_down()?;
        self.hand(&new, self)?;
        self.remember(&self.session()["scopes"]);
        let _ = fs::remove_dir_all(self.folder(id));
        Ok(())
    }
    pub fn status(&mut self) -> Value {
        let news = self.news.take();
        let (s, with) = (self.session(), self.with());
        json!({"app": AGENT, "client_id": self.client_id(), "built_in": built_in().is_some() && self.client_id() == built_in(), "lang": lang::code(), "name": s["name"], "callback": self.callback, "server": self.server, "scopes": SCOPES, "news": news,
               "characters": self.everyone().iter().map(Eve::card).collect::<Vec<_>>(), "side": SIDE.map(|(k, scope)| json!({"key": k, "scope": scope})), "side_need": SKILLS,
               "optional": OPTIONAL.iter().map(|(k, scope)| json!({"key": k, "scope": scope, "on": with.contains(k),
                   "have": list(&s["scopes"]).contains(&json!(scope))})).collect::<Vec<_>>()})
    }
    /// Kürzel der freiwilligen Scopes, die zuletzt erlaubt waren.
    fn with(&self) -> Vec<&'static str> {
        let (saved, scopes) = (self.load("config.json")["with"].take(), self.session()["scopes"].take());
        OPTIONAL.iter().filter(|(k, scope)| if saved.is_array() { list(&saved).contains(&json!(k)) } else { list(&scopes).contains(&json!(scope)) })
            .map(|o| o.0).collect()
    }
    fn remember(&self, scopes: &Value) {
        if self.who.is_some() {
            return;
        }
        let mut c = self.load("config.json");
        let new = json!(OPTIONAL.iter().filter(|o| list(scopes).contains(&json!(o.1))).map(|o| o.0).collect::<Vec<_>>());
        if scopes.is_array() && self.client_id().is_some() && c["with"] != new {
            c["with"] = new;
            let _ = self.save("config.json", &c);
        }
    }

    // --- Login ---
    /// `with`: Kürzel der freiwilligen Scopes, None wie bei der letzten Anmeldung. `side`: für einen weiteren Charakter.
    /// `back`: Adresse, zu der CCP zurückleiten soll, None für die übliche.
    pub fn login_url(&mut self, with: Option<&str>, side: bool, back: Option<String>) -> Res<String> {
        let back = back.unwrap_or_else(|| self.callback.clone());
        let (verifier, mut state) = (random()?, random()?);
        if self.server {
            // Daran erkennt ein Tool auf dem PC, dass die Anmeldung nicht ihm gilt.
            state.insert_str(0, SERVER_STATE);
        }
        let mut scopes = if side { vec![SKILLS] } else { SCOPES.to_vec() };
        let last = if side { vec!["orders", "standings"] } else { self.with() };
        scopes.extend(if side { &SIDE[..] } else { &OPTIONAL[..] }.iter().filter(|(k, _)| with.map_or(last.contains(k), |w| w.split(',').any(|x| x == *k))).map(|o| o.1));
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id().unwrap_or_default())
            .append_pair("redirect_uri", &back)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("state", &state)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &B64.encode(Sha256::digest(&verifier)))
            .finish();
        self.pending = Some((state, verifier, side, back));
        Ok(format!("{}/v2/oauth/authorize?{query}", self.sso))
    }
    /// Gehört diese Rückleitung zu einer Anmeldung auf dem Server statt zu dieser hier?
    pub fn foreign(&self, state: &str) -> bool {
        state.starts_with(SERVER_STATE) && self.pending.as_ref().is_none_or(|p| p.0 != state)
    }
    pub fn finish_login(&mut self, code: &str, state: &str) -> Res<()> {
        match self.pending.take_if(|p| p.0 == state) {
            Some((_, verifier, side, _)) => {
                let new = self.token(&[("grant_type", "authorization_code"), ("code", code), ("code_verifier", &verifier)], None)?;
                let (id, main) = (int(&new["id"]), self.session());
                let name = new["name"].as_str().unwrap_or("?").to_string();
                let other = self.side(id);
                if side {
                    if int(&main["id"]) == id {
                        return err(400, format!("{name} ist schon dein Hauptcharakter. Wähle bei der Anmeldung einen anderen Charakter aus."));
                    }
                    other.expire();
                    other.keep(&new)?;
                } else {
                    if int(&main["id"]) != id {
                        self.step_down()?;
                    }
                    if self.folder(id).exists() {
                        self.hand(&other, self)?;
                        let _ = fs::remove_dir_all(self.folder(id));
                    }
                    self.expire();
                    self.keep(&new)?;
                }
                self.news = Some(format!("{name} ist angemeldet{}.", if side { " und steht unter „Weitere Charaktere“" } else { ", als Hauptcharakter" }));
                Ok(())
            }
            _ => err(0, "Die Anmeldung ist abgelaufen. Bitte starte sie noch einmal."),
        }
    }
    /// Holt einen Token bei CCP und prüft ihn, speichert aber noch nichts.
    fn token(&self, fields: &[(&str, &str)], old_refresh: Option<&str>) -> Res<Value> {
        let id = self.client_id().unwrap_or_default();
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields).append_pair("client_id", &id).finish();
        let t = json(http(&self.agent, &format!("{}/v2/oauth/token", self.sso),
            Some(("application/x-www-form-urlencoded", form.as_bytes())), &[])?)?;
        // Der Token kommt direkt per TLS von CCP, daher genügt die Prüfung der Angaben darin.
        let access = t["access_token"].as_str().unwrap_or("");
        let raw = access.split('.').nth(1).and_then(|p| B64.decode(p.trim_end_matches('=')).ok()).unwrap_or_default();
        let c: Value = serde_json::from_slice(&raw).or_else(|_| err(0, "Der Login-Token ist nicht lesbar."))?;
        let one = |v: &Value| if v.is_array() { list(v).to_vec() } else { vec![v.clone()] };
        let aud = one(&c["aud"]);
        let iss = c["iss"].as_str().unwrap_or("").trim_start_matches("https://").trim_end_matches('/');
        // CCP dokumentiert beide Reihenfolgen.
        let who = c["sub"].as_str()
            .and_then(|s| s.strip_prefix("CHARACTER:EVE:").or_else(|| s.strip_prefix("EVE:CHARACTER:")))
            .and_then(|s| s.parse::<i64>().ok());
        let mut wrong = vec![];
        for (k, ok) in [("iss", iss == "login.eveonline.com"),
                        ("aud", aud.contains(&json!(id)) && aud.contains(&json!("EVE Online"))),
                        ("sub", who.is_some())] {
            if !ok {
                wrong.push(format!("{k}={}", c[k]));
            }
        }
        if !wrong.is_empty() {
            return err(0, format!("Der Login-Token hat unerwartete Angaben: {}", wrong.join(", ")));
        }
        Ok(json!({"access": access, "refresh": t["refresh_token"].as_str().or(old_refresh), "expires": c["exp"],
                       "id": who, "name": c["name"], "scopes": one(&c["scp"])}))
    }
    fn keep(&self, s: &Value) -> Res<()> {
        let locked = platform::protect(&serde_json::to_vec(s)?);
        self.write("login.bin", &locked.ok_or(Error { text: "Der Login ließ sich nicht verschlüsseln.".into(), status: 0 })?)?;
        self.save("who.json", &json!({"id": s["id"], "name": s["name"]}))?;
        self.remember(&s["scopes"]);
        Ok(())
    }
    fn access(&self) -> Res<Value> {
        let s = self.session();
        if s.is_null() {
            return err(401, "Du bist nicht angemeldet.");
        }
        if s["expires"].as_f64().unwrap_or(0.0) > now() + 60.0 {
            return Ok(s);
        }
        let refresh = s["refresh"].as_str().unwrap_or("");
        match self.token(&[("grant_type", "refresh_token"), ("refresh_token", refresh)], Some(refresh)) {
            // Ein anderer Charakter in der Antwort darf nie unter diesem Namen landen.
            Ok(new) if new["id"] == s["id"] => {
                self.keep(&new)?;
                Ok(new)
            }
            Ok(_) => err(0, "CCP hat eine Anmeldung für einen anderen Charakter geschickt."),
            Err(e) if e.status == 400 || e.status == 401 => {
                self.expire();
                err(401, "Die Anmeldung ist abgelaufen. Bitte melde dich neu an.")
            }
            Err(e) => Err(e),
        }
    }

    // --- ESI ---
    /// Antwort, Zahl der Seiten und Stand der Daten.
    fn esi(&self, path: &str) -> Res<(Value, i64, Option<f64>)> {
        let token = self.access()?["access"].as_str().unwrap_or("").to_string();
        let r = http(&self.agent, &format!("{}{path}", self.esi), None,
            &[("X-Compatibility-Date", COMPAT.into()), ("Authorization", format!("Bearer {token}"))])?;
        let (pages, modified) = (r.pages, r.modified);
        Ok((json(r)?, pages, modified))
    }
    /// Eine Seite mit Charakterdaten samt Angaben, wie frisch sie sind
    pub fn read(&self, path: &str) -> Res<Page> {
        let token = self.access()?["access"].as_str().unwrap_or("").to_string();
        let r = http(&self.agent, &format!("{}{path}", self.esi), None,
            &[("X-Compatibility-Date", COMPAT.into()), ("Authorization", format!("Bearer {token}"))])?;
        let (pages, modified, fresh) = (r.pages, r.modified, r.fresh);
        Ok(Page { rows: json(r)?, pages, modified, fresh })
    }
    /// Vom Spieler vergebene Namen von Containern und Schiffen. Ein ungültiger Eintrag lässt bei ESI die ganze Anfrage
    /// scheitern, dann wird sie geteilt. Ohne Namen bleibt der Eintrag weg, ein Fehler verhindert nichts.
    pub fn asset_names(&self, c: &Value, ids: &[i64]) -> Value {
        let old = self.load("names.json");
        let same = old["id"] == c["id"];
        if same && old["stand"] == c["time"] || ids.is_empty() {
            return old["names"].clone();
        }
        let (mut names, mut tries) = (Map::new(), 40);
        for part in ids.chunks(1000) {
            if self.ask_names(&format!("/characters/{}/assets/names", c["id"]), part, &mut names, &mut tries).is_err() {
                // Erst mit dem nächsten Bestandsabruf wieder versuchen
                names = if same { old["names"].as_object().cloned().unwrap_or_default() } else { Map::new() };
                break;
            }
        }
        let names = Value::Object(names);
        let _ = self.save("names.json", &json!({"id": c["id"], "stand": c["time"], "names": names}));
        names
    }
    fn ask_names(&self, path: &str, ids: &[i64], names: &mut Map<String, Value>, tries: &mut i32) -> Res<()> {
        if *tries == 0 {
            return Ok(());
        }
        *tries -= 1;
        let token = self.access()?["access"].as_str().unwrap_or("").to_string();
        let answer = http(&self.agent, &format!("{}{path}", self.esi), Some(("application/json", &serde_json::to_vec(ids)?)),
            &[("X-Compatibility-Date", COMPAT.into()), ("Authorization", format!("Bearer {token}"))]).and_then(json);
        match answer {
            Ok(rows) => {
                // Unbenanntes meldet ESI als „None“.
                for r in list(&rows).iter().filter(|r| !matches!(r["name"].as_str(), None | Some("" | "None"))) {
                    names.insert(int(&r["item_id"]).to_string(), r["name"].clone());
                }
                Ok(())
            }
            Err(e) if [400, 404, 422].contains(&e.status) => {
                if ids.len() > 1 {
                    let (a, b) = ids.split_at(ids.len() / 2);
                    self.ask_names(path, a, names, tries)?;
                    self.ask_names(path, b, names, tries)?;
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    fn esi_pages(&self, path: &str) -> Res<(Vec<Value>, Option<f64>)> {
        let (first, pages, modified) = self.esi(path)?;
        let mut rows = list(&first).to_vec();
        for p in 2..=pages {
            rows.extend_from_slice(list(&self.esi(&format!("{path}?page={p}"))?.0));
        }
        Ok((rows, modified))
    }
    /// ESI aktualisiert Assets höchstens stündlich, daher der Zwischenspeicher.
    /// Dazu das Ansehen für die Maklergebühr, falls der Zugriff da ist
    pub fn character(&self, force: bool) -> Res<Value> {
        let mut c = self.own_data(force)?;
        c["standings"] = self.standings().map_or(Value::Null, |s| s["rows"].clone());
        Ok(c)
    }
    fn own_data(&self, force: bool) -> Res<Value> {
        let s = self.access()?;
        let c = self.load("character-v2.json");
        let age = now() - c["time"].as_f64().unwrap_or(0.0);
        if c["id"] == s["id"] && age < if force { 300.0 } else { own_age(&c) } {
            return Ok(c);
        }
        let base = format!("/characters/{}", s["id"]);
        // Weitere Charaktere haben oft nur einen Teil der Zugriffe erlaubt, der Rest bleibt null.
        let may = |scope: &str| self.who.is_none() || list(&s["scopes"]).contains(&json!(scope));
        let (assets, stand) = if may(ASSETS) { self.esi_pages(&format!("{base}/assets")).map(|(a, t)| (json!(a), t))? } else { (Value::Null, None) };
        let blueprints = if may(BLUEPRINTS) { json!(self.esi_pages(&format!("{base}/blueprints"))?.0) } else { Value::Null };
        let c = json!({"id": s["id"], "name": s["name"], "time": now(), "assets_time": stand,
                       "skills": self.esi(&format!("{base}/skills"))?.0,
                       "assets": assets,
                       "blueprints": blueprints});
        self.save("character-v2.json", &c)?;
        Ok(c)
    }
    /// Weitere Charakterdaten mit Zwischenspeicher, `rows` ist null, solange es keine gibt. Ein Fehler hier darf andere
    /// Seiten nicht aufhalten, er steht deshalb in `error`. `load` bekommt Charakter und bisherige Zeilen.
    fn extra(&self, file: &str, scope: &str, age: f64, load: &dyn Fn(&Value, &Value) -> Res<(Value, Option<f64>)>) -> Res<Value> {
        let s = self.access()?;
        if !list(&s["scopes"]).contains(&json!(scope)) {
            return Ok(json!({"allowed": false, "rows": null}));
        }
        let mut old = self.load(file);
        if old["id"] != s["id"] {
            old = json!({"id": s["id"], "rows": null});
        }
        let wait = if old["error"].is_null() { age } else { 60.0 };
        if now() - old["asked"].as_f64().unwrap_or(0.0) >= wait {
            old["asked"] = json!(now());
            match load(&s["id"], &old["rows"]) {
                Ok((rows, stand)) => {
                    old["rows"] = rows;
                    old["time"] = json!(stand.unwrap_or(now()));
                    old["error"] = Value::Null;
                }
                Err(e) => old["error"] = json!(e.text),
            }
            self.save(file, &old)?;
        }
        old["allowed"] = json!(true);
        let wait = if old["error"].is_null() { age } else { 60.0 };
        old["wait"] = json!((old["asked"].as_f64().unwrap_or(0.0) + wait - now()).max(0.0));
        Ok(old)
    }
    /// Industriejobs der letzten 90 Tage. ESI erneuert sie alle fünf Minuten.
    pub fn jobs(&self) -> Res<Value> {
        let mut out = self.extra("jobs.json", JOBS, 300.0, &|id, _| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/industry/jobs?include_completed=true"))?;
            Ok((rows, stand))
        })?;
        out["structures"] = json!(crate::industry::structures(&self.session()["scopes"]));
        Ok(out)
    }
    /// Kolonien mit ihren Anlagen. ESI erneuert sie alle zehn Minuten, rechnet aber nichts weiter: Der Inhalt hat den
    /// Stand, zu dem die Kolonie zuletzt im Spiel geöffnet war.
    pub fn planets(&self) -> Res<Value> {
        self.extra("planets.json", PLANETS, 600.0, &|id, old| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/planets"))?;
            let mut out = vec![];
            for r in list(&rows) {
                let planet = int(&r["planet_id"]);
                let name = match list(old).iter().find(|o| int(&o["planet_id"]) == planet && o["name"].is_string()) {
                    Some(o) => o["name"].clone(),
                    None => self.planet_name(planet, int(&r["solar_system_id"])),
                };
                let mut r = r.clone();
                r["name"] = name;
                r["pins"] = self.esi(&format!("/characters/{id}/planets/{planet}"))?.0["pins"].clone();
                out.push(r);
            }
            Ok((json!(out), stand))
        })
    }
    /// „Jita IV“. Die ESI-Route für Planeten gibt es seit dem 19.11.2026 nicht mehr, die Nummer der Umlaufbahn steht im SDE.
    fn planet_name(&self, planet: i64, system: i64) -> Value {
        let orbit = self.table("mapPlanets", |r| Some((r["planetID"].as_i64().or(r["_key"].as_i64())?, r["celestialIndex"].clone())))
            .ok().and_then(|t| t[planet.to_string()].as_u64());
        let places = self.places(BTreeSet::from([system])).unwrap_or_default();
        match (places.get(&system.to_string()).and_then(|s| s.as_str()), orbit) {
            (Some(s), Some(n)) => json!(format!("{s} {}", roman(n))),
            _ => Value::Null,
        }
    }
    /// Forschungsagenten mit Punkten und Punkten pro Tag. ESI erneuert sie stündlich.
    pub fn agents(&self) -> Res<Value> {
        self.extra("agents.json", AGENTS, 3600.0, &|id, _| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/agents_research"))?;
            Ok((rows, stand))
        })
    }
    /// Offene Marktorders. ESI erneuert sie alle 20 Minuten.
    pub fn orders(&self) -> Res<Value> {
        self.extra("orders.json", ORDERS, 1200.0, &|id, _| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/orders"))?;
            Ok((rows, stand))
        })
    }
    /// Abgelaufene und zurückgezogene Orders der letzten 90 Tage, nur Nummer und ob abgelaufen. ESI erneuert sie stündlich.
    pub fn past_orders(&self) -> Res<Value> {
        self.extra("orders-old.json", ORDERS, 3600.0, &|id, _| {
            let (rows, stand) = self.esi_pages(&format!("/characters/{id}/orders/history"))?;
            Ok((rows.iter().map(|r| json!([r["order_id"], r["state"] == "expired"])).collect(), stand))
        })
    }
    pub fn standings(&self) -> Res<Value> {
        self.extra("standings.json", STANDINGS, 3600.0, &|id, _| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/standings"))?;
            Ok((rows, stand))
        })
    }
    /// Skills eines beliebigen Charakters
    pub fn skills(&self) -> Res<Value> {
        self.extra("skills.json", SKILLS, 3600.0, &|id, _| {
            let (rows, _, stand) = self.esi(&format!("/characters/{id}/skills"))?;
            Ok((rows, stand))
        })
    }
    /// Freie Gegenstände in Stationen und deren Containern: Station -> Typ -> Stück. Beim Hauptcharakter ohne weiteren Abruf.
    pub fn stock(&self) -> Res<Value> {
        let sum = |c: &Value| {
            let mut out: HashMap<String, HashMap<String, i64>> = HashMap::new();
            for ((place, kind, copy), n) in stock(c, true) {
                if !copy {
                    *out.entry(place.to_string()).or_default().entry(kind.to_string()).or_default() += n;
                }
            }
            json!(out)
        };
        // Sind die Assets für die Übersicht schon da, werden sie nicht ein zweites Mal geholt.
        if self.who.is_none() || self.load("character-v2.json")["assets"].is_array() {
            let c = self.character(false)?;
            return Ok(json!({"allowed": true, "rows": sum(&c), "time": c["assets_time"]}));
        }
        self.extra("stock.json", ASSETS, 3600.0, &|id, _| {
            let (rows, stand) = self.esi_pages(&format!("/characters/{id}/assets"))?;
            Ok((sum(&json!({ "assets": rows })), stand))
        })
    }
    pub fn places(&self, ids: BTreeSet<i64>) -> Res<Map<String, Value>> {
        let mut names = self.load("places-v2.json").as_object().cloned().unwrap_or_default();
        // Was ein weiterer Charakter nicht sehen darf, sieht der Hauptcharakter vielleicht doch. Deshalb merkt sich das Tool es getrennt.
        let hidden = |i: i64| self.who.map(|w| format!("{w}:{i}"));
        let mut closed: Vec<i64> = vec![];
        let todo: Vec<i64> = ids.into_iter().filter(|i| !names.contains_key(&i.to_string())).filter(|i| {
            let known = hidden(*i).is_some_and(|k| names.contains_key(&k));
            if known {
                closed.push(*i);
            }
            !known
        }).collect();
        let (public, player): (Vec<i64>, Vec<i64>) = todo.into_iter().partition(|i| *i < 100_000_000);
        for part in public.chunks(1000) {
            let body = serde_json::to_vec(part)?;
            let rows = json(http(&self.agent, &format!("{}/universe/names", self.esi), Some(("application/json", &body)),
                &[("X-Compatibility-Date", COMPAT.into())])?)?;
            for r in list(&rows) {
                names.insert(int(&r["id"]).to_string(), r["name"].clone());
            }
        }
        let allowed = crate::industry::structures(&self.access()?["scopes"]);
        if allowed {
            for i in &player {
                let name = match self.esi(&format!("/universe/structures/{i}")) {
                    Ok((v, ..)) => v["name"].clone(),
                    Err(e) if e.status == 403 || e.status == 404 => {
                        if let Some(k) = hidden(*i) {
                            names.insert(k, json!(true));
                            closed.push(*i);
                            continue;
                        }
                        json!(format!("Struktur ohne Zugriff ({i})"))
                    }
                    Err(e) => return Err(e),
                };
                names.insert(i.to_string(), name);
            }
        }
        self.save("places-v2.json", &Value::Object(names.clone()))?;
        for i in closed {
            names.insert(i.to_string(), json!(format!("Struktur ohne Zugriff ({i})")));
        }
        if !allowed {
            for i in player {
                names.insert(i.to_string(), json!(format!("Struktur {i}")));
            }
        }
        Ok(names)
    }

    // --- statische Daten ---
    /// Lädt eine SDE-Tabelle, behält davon nur `pick` und fragt höchstens alle 12 Stunden nach Neuerungen.
    pub fn table(&self, name: &str, pick: impl Fn(&Value) -> Option<(i64, Value)>) -> Res<Value> {
        let version = match name { "types" => "-v4", "blueprints" => "-v2", "groups" => "-v3", "typeMaterials" | "typeDogma" => "-v2", _ => "" };
        // Von diesen Tabellen ist nur der Name in einer Sprache gespeichert
        let language = if lang::english() && ["categories", "groups", "mapRegions", "mapSolarSystems"].contains(&name) { "-en" } else { "" };
        let file = format!("static-{name}{version}{language}.json");
        let mut old = self.load(&file);
        let have = old["rows"].as_object().is_some_and(|r| !r.is_empty());
        if have && now() - old["checked"].as_f64().unwrap_or(0.0) < 43200.0 {
            return Ok(old["rows"].take());
        }
        let etag = old["etag"].as_str().filter(|_| have).map(|e| ("If-None-Match", e.to_string()));
        let fresh = http(&self.agent, &format!("{}/{name}.jsonl", self.sde), None, etag.as_slice()).and_then(|mut r| {
            if r.unchanged {
                return Ok(None);
            }
            let mut rows = Map::new();
            let reader = r.body.with_config().limit(u64::MAX).reader();
            for line in BufReader::new(reader).lines() {
                let line = line?;
                if !line.trim().is_empty() {
                    if let Some((k, v)) = pick(&serde_json::from_str(&line)?) {
                        rows.insert(k.to_string(), v);
                    }
                }
            }
            if rows.is_empty() {
                return err(0, format!("Die Tabelle {name} von CCP hat ein unerwartetes Format."));
            }
            Ok(Some(json!({"etag": r.etag, "rows": rows})))
        });
        match fresh {
            Ok(Some(new)) => old = new,
            Ok(None) => {}
            Err(_) if have => return Ok(old["rows"].take()),
            Err(e) => return Err(e),
        }
        old["checked"] = json!(now());
        self.save(&file, &old)?;
        Ok(old["rows"].take())
    }
    /// Gruppe -> Kategorie
    /// Kategorie -> Name
    pub fn category_names(&self) -> Res<Value> {
        self.table("categories", |c| {
            Some((c["categoryID"].as_i64().or(c["_key"].as_i64())?, json!(lang::name(&c["name"]))))
        })
    }
    pub fn categories(&self) -> Res<Value> {
        let rows = self.groups()?;
        Ok(rows.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v[0].clone())).collect::<Map<_, _>>().into())
    }
    /// Gruppe -> [Kategorie, Name]
    fn groups(&self) -> Res<Value> {
        self.table("groups", |g| {
            Some((g["groupID"].as_i64().or(g["_key"].as_i64())?, json!([g["categoryID"], lang::name(&g["name"])])))
        })
    }
    pub fn load_tables(&mut self) -> Res<()> {
        if self.tables.is_some() {
            return Ok(());
        }
        let key = |r: &Value, k: &str| r[k].as_i64().or_else(|| r["_key"].as_i64());
        let types = self.table("types", |r| {
            let n = &r["name"];
            let name = n["de"].as_str().or(n["en"].as_str()).or(n.as_str())?;
            Some((key(r, "typeID")?, json!([name, r["published"] == true, r["marketGroupID"], r["metaGroupID"],
                n["en"].as_str().filter(|e| *e != name), r["packagedVolume"].as_f64().or(r["volume"].as_f64()), r["groupID"], r["portionSize"]])))
        })?;
        let blueprints = self.table("blueprints", |r| {
            let mut a = r["activities"].as_object()?.clone();
            a.retain(|k, _| ["manufacturing", "reaction", "invention", "copying"].contains(&k.as_str()));
            a.insert("limit".into(), r["maxProductionLimit"].clone());
            Some((key(r, "blueprintTypeID")?, Value::Object(a)))
        })?;
        let materials = self.table("typeMaterials", |r| Some((key(r, "typeID")?,
            json!(list(&r["materials"]).iter().map(|m| json!([m["materialTypeID"], m["quantity"]])).collect::<Vec<_>>()))))?;
        // Wenige Angaben je Typ: der Aufbereitungsskill (790), bei Skills Faktor (275) und Voraussetzungen, bei Planetenwaren
        // der Steuerwert (1641), und wo es sonst nichts gibt, der eine nötige Skill (Datacores)
        let dogma = self.table("typeDogma", |r| {
            let a: HashMap<i64, f64> = list(&r["dogmaAttributes"]).iter().map(|a| (int(&a["attributeID"]), a["value"].as_f64().unwrap_or(0.0))).collect();
            let need: Vec<_> = [(182, 277), (183, 278), (184, 279), (1285, 1286), (1289, 1287), (1290, 1288)].iter()
                .filter_map(|(s, l)| Some([*a.get(s)? as i64, *a.get(l)? as i64])).collect();
            let v = match (a.get(&790), a.get(&275)) {
                (Some(s), _) => json!(*s as i64),
                (_, Some(f)) => json!([f, need]),
                _ if a.contains_key(&1641) => json!({"tax": a[&1641]}),
                _ if a.len() == 2 && need.len() == 1 => json!({"skill": need[0][0]}),
                _ => return None,
            };
            Some((key(r, "typeID")?, v))
        })?;
        let id = |k: &String| k.parse::<i64>().unwrap_or(0);
        let types = types.as_object().unwrap();
        let pairs = |v: &Value| list(v).iter().map(|m| (int(&m[0]), int(&m[1]))).collect::<Vec<_>>();
        let pick = |f: &dyn Fn(&Value) -> bool| types.iter().filter(|(_, v)| f(v)).map(|(k, _)| id(k)).collect();
        let recipes = |kind: &str| blueprints.as_object().unwrap().iter()
            .filter(|(k, v)| v[kind]["products"][0]["typeID"].is_i64() && types.get(*k).is_some_and(|t| t[1] == true))
            .map(|(k, v)| (id(k), v[kind].clone())).collect();
        let dogmas = || dogma.as_object().unwrap().iter();
        self.tables = Some(Tables {
            planet_value: dogmas().filter_map(|(k, v)| Some((id(k), v["tax"].as_f64()?))).collect(),
            datacore: dogmas().filter_map(|(k, v)| Some((v["skill"].as_i64()?, id(k))))
                .filter(|(_, d)| types.get(&d.to_string()).is_some_and(|t| t[6] == DATACORE && t[1] == true && t[2].is_i64())).collect(),
            names: types.iter().map(|(k, v)| (id(k), v[4].as_str().filter(|_| lang::english()).or(v[0].as_str()).unwrap_or("").to_string())).collect(),
            english: types.iter().filter_map(|(k, v)| Some((id(k), v[4].as_str()?.to_string()))).collect(),
            group: types.iter().filter_map(|(k, v)| Some((id(k), v[6].as_i64()?))).collect(),
            size: types.iter().filter_map(|(k, v)| Some((id(k), v[5].as_f64()?))).collect(),
            published: pick(&|v| v[1] == true),
            tradable: pick(&|v| v[1] == true && v[2].is_i64()),
            blueprints: recipes("manufacturing"),
            reactions: recipes("reaction"),
            inventions: recipes("invention"),
            melts: materials.as_object().unwrap().iter().filter(|(_, v)| !list(v).is_empty())
                .map(|(k, v)| (id(k), (int(&types.get(k).map_or(Value::Null, |t| t[7].clone())).max(1), pairs(v)))).collect(),
            ore_skill: dogma.as_object().unwrap().iter().filter_map(|(k, v)| Some((id(k), v.as_i64()?))).collect(),
            training: dogma.as_object().unwrap().iter().filter_map(|(k, v)| Some((id(k), (v[0].as_f64()?, pairs(&v[1]))))).collect(),
        });
        Ok(())
    }

    /// Rezepte der Planeten-Fabriken: Material, Produkt und Sekunden pro Durchlauf
    pub fn schematics(&self) -> Res<Value> {
        self.table("planetSchematics", |r| {
            let part = |input: bool| list(&r["types"]).iter().filter(|t| t["isInput"] == input).cloned().collect::<Vec<_>>();
            Some((r["schematicID"].as_i64().or(r["_key"].as_i64())?, json!({"materials": part(true), "products": part(false), "time": r["cycleTime"]})))
        })
    }
    /// Alle Forschungsagenten: [Stufe, Corporation, Station, Skills]
    pub fn researchers(&self) -> Res<Value> {
        self.table("npcCharacters", |r| (r["agent"]["agentTypeID"] == RESEARCHER).then(|| Some((r["characterID"].as_i64().or(r["_key"].as_i64())?,
            json!([r["agent"]["level"], r["corporationID"], r["locationID"], list(&r["skills"]).iter().map(|s| s["typeID"].clone()).collect::<Vec<_>>()]))))?)
    }

    // --- Auswertung ---
    pub fn overview(&mut self, force: bool) -> Res<Value> {
        let c = self.character(force)?;
        self.load_tables()?;
        let busy = crate::industry::busy(&self.jobs()?);
        let groups = self.groups().unwrap_or_default();
        let Tables { names: types, blueprints, group, .. } = self.tables.as_ref().unwrap();
        let name = |i: i64| types.get(&i).cloned().unwrap_or_else(|| format!("Typ {i}"));
        let level: HashMap<i64, i64> =
            list(&c["skills"]["skills"]).iter().map(|s| (int(&s["skill_id"]), int(&s["active_skill_level"]))).collect();
        let missing = |b: &Value| -> Vec<String> {
            list(&b["skills"]).iter()
                .filter(|s| level.get(&int(&s["typeID"])).copied().unwrap_or(0) < int(&s["level"]))
                .map(|s| format!("{} {}", name(int(&s["typeID"])), int(&s["level"]))).collect()
        };

        let stock = stock(&c, false);
        let places = self.places(stock.keys().map(|k| k.0).collect())?;
        let mut assets: Vec<(String, String, bool, i64, i64)> = stock.into_iter().map(|((p, t, copy), n)| {
            let place = places.get(&p.to_string()).and_then(|v| v.as_str()).map_or(p.to_string(), String::from);
            (place, name(t), copy, n, t)
        }).collect();
        assets.sort();

        let mut own: BTreeMap<(String, i64, bool, i64, i64, i64), (i64, i64)> = BTreeMap::new();
        for b in list(&c["blueprints"]) {
            let (t, q) = (int(&b["type_id"]), int(&b["quantity"]));
            let k = (name(t), t, q == -2, int(&b["material_efficiency"]), int(&b["time_efficiency"]), int(&b["runs"]));
            let n = own.entry(k).or_default();
            *n = (n.0 + q.max(1), n.1 + busy.contains_key(&int(&b["item_id"])) as i64);
        }
        let mut skills: Vec<(String, i64, i64)> = level.iter().map(|(i, l)| (name(*i), *l, *i)).collect();
        skills.sort();
        Ok(json!({
            "name": c["name"], "time": c["time"], "stock": crate::industry::stand(&c),
            "wait": (c["time"].as_f64().unwrap_or(0.0) + own_age(&c) - now()).max(0.0),
            "skills": skills.iter().map(|(n, l, i)| json!({"id": i, "name": n, "level": l,
                "group": group.get(i).and_then(|g| groups[g.to_string()][1].as_str())})).collect::<Vec<_>>(),
            "blueprints": own.iter().map(|((n, t, copy, me, te, runs), (count, busy))| json!({
                "id": t, "name": n, "copy": copy, "me": me, "te": te, "runs": runs, "count": count, "busy": busy,
                "product": blueprints.get(t).map(|b| name(int(&b["products"][0]["typeID"]))),
                "missing": blueprints.get(t).map(&missing)})).collect::<Vec<_>>(),
            "assets": assets.iter().map(|(p, n, copy, count, t)|
                json!({"id": t, "blueprint": blueprints.contains_key(t), "place": p, "name": n, "copy": copy, "count": count})).collect::<Vec<_>>(),
            "buildable": blueprints.values().filter(|b| missing(b).is_empty()).count(),
            "all_blueprints": blueprints.len()}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_say_how_long_they_last() {
        let s = |x: &str| Some(x.to_string());
        assert_eq!(fresh(s("public, max-age=120"), s("20"), None), Some(100.0));
        assert_eq!(fresh(s("private"), None, None), None);
        assert!(fresh(None, None, s("Tue, 29 Dec 2026 09:00:00 GMT")).is_some());
        assert!(fresh(None, None, s("bald")).is_none());
    }
    #[test]
    fn own_data_waits_for_ccp() {
        assert_eq!(own_age(&json!({"time": 10_000.0, "assets_time": null})), 3600.0);
        assert_eq!(own_age(&json!({"time": 10_000.0, "assets_time": 10_000.0})), 3600.0);
        assert_eq!(own_age(&json!({"time": 10_000.0, "assets_time": 8_200.0})), 1830.0);
        assert_eq!(own_age(&json!({"time": 10_000.0, "assets_time": 100.0})), 900.0);
    }
}
