//! Server-Betrieb (`--server`): Einstellungen, Passwort, Sitzungen und Bremse nach Fehlversuchen.
use crate::eve::{err, now, random, Res};
use crate::platform;
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::{fs, time::Duration};

pub const CONF: &str = "/etc/eve-handelstool.conf";
/// So lange gilt eine Anmeldung.
const SESSION: f64 = 30.0 * 86400.0;
/// So viele Geräte können gleichzeitig angemeldet sein.
const SESSIONS: usize = 20;
/// Ab so vielen Fehlversuchen einer Adresse muss sie warten.
const TRIES: u32 = 5;
const LENGTH: std::ops::RangeInclusive<usize> = 10..=200;

pub struct Config {
    pub data: PathBuf,
    pub address: String,
    pub port: u16,
    /// Erlaubte Namen, klein geschrieben, wahlweise mit Port
    pub hosts: Vec<String>,
    pub callback: String,
}
impl Config {
    /// Zeilen der Form NAME=Wert. Alles nach # ist ein Kommentar.
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut c = Config { data: "/var/lib/eve-handelstool".into(), address: "0.0.0.0".into(), port: 8635, hosts: vec![],
                             callback: crate::eve::CALLBACK.into() };
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let bad = |why: &str| Err(format!("Zeile {} der Einstellungen: {why}", n + 1));
            let Some((k, v)) = line.split_once('=') else { return bad("hier fehlt ein =") };
            let v = v.trim().trim_matches('"');
            match k.trim() {
                "DATEN" if !v.is_empty() => c.data = v.into(),
                "ADRESSE" if v.parse::<IpAddr>().is_ok() => c.address = v.into(),
                "PORT" => match v.parse() {
                    Ok(p) if p > 0 => c.port = p,
                    _ => return bad("PORT muss eine Zahl von 1 bis 65535 sein"),
                },
                "NAMEN" => c.hosts = v.split([',', ' ']).filter(|h| !h.is_empty()).map(str::to_lowercase).collect(),
                "CALLBACK" if url::Url::parse(v).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.query().is_none()) => c.callback = v.into(),
                k @ ("DATEN" | "ADRESSE" | "CALLBACK") => return bad(&format!("{k} ist ungültig")),
                k => return bad(&format!("{k} ist unbekannt")),
            }
        }
        Ok(c)
    }
    /// IP-Adressen sind immer erlaubt, denn eine fremde Webseite kann nur Namen auf den Server umbiegen.
    pub fn allows(&self, host: &str) -> bool {
        let host = host.to_lowercase();
        let (name, port) = match host.rsplit_once(':') {
            Some((n, p)) if !p.ends_with(']') => (n, Some(p)),
            _ => (host.as_str(), None),
        };
        let own = port.map_or(80, |p| p.parse().unwrap_or(0)) == self.port;
        let bare = name.trim_start_matches('[').trim_end_matches(']');
        if bare == "localhost" || bare.parse::<IpAddr>().is_ok() {
            return own;
        }
        self.hosts.iter().any(|h| *h == host || (h == name && (own || port.is_none())))
    }
}

#[derive(Default)]
struct State {
    /// Einmaliger Code, solange es noch kein Passwort gibt
    code: Option<String>,
    password: Value,
    /// Hash des Sitzungsschlüssels und Ablauf
    sessions: HashMap<String, f64>,
    /// Fehlversuche und Ende der Sperre
    fails: HashMap<Vec<u8>, (u32, f64)>,
}

pub struct Guard {
    pub conf: Config,
    file: PathBuf,
    state: Mutex<State>,
    /// Immer nur eine Passwortprüfung zur gleichen Zeit
    checking: Mutex<()>,
}

fn hash(password: &str, salt: &[u8], (m, t, p): (u32, u32, u32)) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    let params = Params::new(m, t, p, Some(32)).ok()?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(password.as_bytes(), salt, &mut out).ok()?;
    Some(out)
}
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}
fn digest(token: &str) -> String {
    B64.encode(Sha256::digest(token))
}
/// IPv6-Anschlüsse haben viele Adressen, daher zählt dort das Netz.
fn source(ip: Option<IpAddr>) -> Vec<u8> {
    match ip {
        Some(IpAddr::V4(a)) => a.octets().to_vec(),
        Some(IpAddr::V6(a)) => a.to_ipv4_mapped().map_or_else(|| a.octets()[..8].to_vec(), |a| a.octets().to_vec()),
        None => vec![],
    }
}

impl Guard {
    pub fn open(conf: Config) -> Res<Guard> {
        fs::create_dir_all(&conf.data)?;
        let file = conf.data.join("zugang.json");
        let mut state = State::default();
        // Eine unlesbare Datei darf den Server nicht öffnen und auch keinen neuen Code auslösen.
        match fs::read(&file) {
            Ok(b) => {
                let v: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
                if v["hash"].as_str().is_none() || v["salt"].as_str().is_none() {
                    return err(0, format!("{} ist beschädigt. Lösche die Datei, um ein neues Passwort zu setzen.", file.display()));
                }
                state.sessions = v["sessions"].as_object().into_iter().flatten()
                    .filter_map(|(k, t)| Some((k.clone(), t.as_f64().filter(|t| *t > now())?))).collect();
                state.password = v;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut b = [0u8; 12];
                getrandom::fill(&mut b).or_else(|_| err(0, "Kein Zufallsgenerator verfügbar."))?;
                state.code = Some(b.iter().map(|x| b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[*x as usize % 32] as char).collect());
            }
            Err(e) => return Err(e.into()),
        }
        Ok(Guard { conf, file, state: Mutex::new(state), checking: Mutex::new(()) })
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Für das Protokoll des Dienstes, in Vierergruppen.
    pub fn code(&self) -> Option<String> {
        self.lock().code.as_ref().map(|c| c.as_bytes().chunks(4).map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join("-"))
    }
    fn store(&self, s: &State) -> Res<()> {
        let mut v = s.password.clone();
        v["sessions"] = s.sessions.iter().map(|(k, t)| (k.clone(), json!(t))).collect::<Map<_, _>>().into();
        Ok(platform::write_private(&self.file, &serde_json::to_vec(&v)?)?)
    }
    fn begin(&self, s: &mut State) -> Res<String> {
        let token = random()?;
        s.sessions.retain(|_, t| *t > now());
        while s.sessions.len() >= SESSIONS {
            let first = s.sessions.iter().min_by(|a, b| a.1.total_cmp(b.1)).map(|x| x.0.clone()).unwrap_or_default();
            s.sessions.remove(&first);
        }
        s.sessions.insert(digest(&token), now() + SESSION);
        self.store(s)?;
        Ok(token)
    }
    pub fn valid(&self, token: &str) -> bool {
        !token.is_empty() && self.lock().sessions.get(&digest(token)).is_some_and(|t| *t > now())
    }
    pub fn end(&self, token: &str) -> Res<()> {
        let mut s = self.lock();
        s.sessions.remove(&digest(token));
        self.store(&s)
    }
    /// Zählt Fehlversuche. `check` läuft nur, wenn die Adresse gerade nicht warten muss.
    fn guarded<T>(&self, ip: Option<IpAddr>, check: impl FnOnce() -> Res<Option<T>>, wrong: &str) -> Res<T> {
        let _one = match self.checking.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(g)) => g.into_inner(),
            Err(TryLockError::WouldBlock) => return err(429, "Gerade läuft schon eine Anmeldung. Bitte versuche es gleich noch einmal."),
        };
        let key = source(ip);
        if let Some((_, until)) = self.lock().fails.get(&key).filter(|f| f.1 > now()) {
            return err(429, format!("Zu viele Fehlversuche. Bitte warte noch {} Sekunden.", (until - now()).ceil()));
        }
        if let Some(x) = check()? {
            self.lock().fails.remove(&key);
            return Ok(x);
        }
        {
            let mut s = self.lock();
            s.fails.retain(|_, f| f.1 > now() - 3600.0);
            let f = s.fails.entry(key).or_insert((0, now()));
            f.0 += 1;
            // 30 Sekunden, dann jedes Mal doppelt so lang, höchstens eine Stunde
            f.1 = now() + if f.0 < TRIES { 0.0 } else { (30.0 * 2f64.powi((f.0 - TRIES).min(10) as i32)).min(3600.0) };
        }
        std::thread::sleep(Duration::from_millis(500));
        err(403, wrong)
    }
    /// Erstes Passwort setzen. Gibt den Sitzungsschlüssel zurück.
    pub fn setup(&self, ip: Option<IpAddr>, code: &str, password: &str) -> Res<String> {
        if !LENGTH.contains(&password.chars().count()) {
            return err(400, "Das Passwort muss mindestens 10 Zeichen haben.");
        }
        let given: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
        self.guarded(ip, || {
            if !self.lock().code.as_ref().is_some_and(|c| same(c.as_bytes(), given.as_bytes())) {
                return Ok(None);
            }
            let (salt, cost) = (random()?, (19456, 2, 1));
            let Some(h) = hash(password, salt.as_bytes(), cost) else { return err(0, "Das Passwort ließ sich nicht speichern.") };
            let mut s = self.lock();
            s.password = json!({"hash": B64.encode(h), "salt": salt, "cost": [cost.0, cost.1, cost.2]});
            s.sessions.clear();
            let token = self.begin(&mut s)?;
            s.code = None;
            Ok(Some(token))
        }, "Der Einrichtungscode stimmt nicht.")
    }
    pub fn login(&self, ip: Option<IpAddr>, password: &str) -> Res<String> {
        self.guarded(ip, || {
            let p = self.lock().password.clone();
            let cost = |i: usize| p["cost"][i].as_u64().unwrap_or(0) as u32;
            let right = password.chars().count() <= *LENGTH.end()
                && hash(password, p["salt"].as_str().unwrap_or("").as_bytes(), (cost(0), cost(1), cost(2)))
                    .zip(B64.decode(p["hash"].as_str().unwrap_or("")).ok()).is_some_and(|(a, b)| same(&a, &b));
            if right { self.begin(&mut self.lock()).map(Some) } else { Ok(None) }
        }, "Das Passwort stimmt nicht.")
    }
}

pub fn cookie(token: &str, secure: bool) -> String {
    let age = if token.is_empty() { 0 } else { SESSION as i64 };
    format!("sitzung={token}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{}", if secure { "; Secure" } else { "" })
}
pub fn session(cookies: &str) -> &str {
    cookies.split(';').find_map(|c| c.trim().strip_prefix("sitzung=")).unwrap_or("")
}
/// Führt diese Adresse zu dem Server zurück, der gerade unter `host` offen ist? Nur dort gilt das Sitzungs-Cookie.
pub fn leads(address: &str, host: &str) -> bool {
    let rest = address.strip_prefix("http://").or(address.strip_prefix("https://")).unwrap_or("");
    !host.is_empty() && rest.split('/').next().is_some_and(|h| h.eq_ignore_ascii_case(host))
}
/// Code und Kennung aus der Adresse, auf die CCP nach der Anmeldung leitet.
pub fn pasted(address: &str, callback: &str) -> Res<(String, String)> {
    let address = address.trim();
    let Some(query) = address.strip_prefix(callback).and_then(|q| q.strip_prefix('?')) else {
        return err(400, format!("Das ist nicht die richtige Adresse. Sie beginnt mit {callback}?code="));
    };
    let q: HashMap<String, String> = url::form_urlencoded::parse(query.split('#').next().unwrap_or("").as_bytes()).into_owned().collect();
    match (q.get("code"), q.get("state")) {
        (Some(c), Some(s)) if !c.is_empty() => Ok((c.clone(), s.clone())),
        _ if q.contains_key("error") => err(400, crate::eve::refused(&q)),
        _ => err(400, "In dieser Adresse fehlt der Anmeldecode. Kopiere sie bitte vollständig oder starte die Anmeldung noch einmal."),
    }
}
pub fn read(path: &Path) -> Result<Config, String> {
    match fs::read_to_string(path) {
        Ok(t) => Config::parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::parse(""),
        Err(e) => Err(format!("{} ist nicht lesbar: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(name: &str) -> Guard {
        let dir = std::env::temp_dir().join(format!("eve-guard-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Guard::open(Config { data: dir, ..Config::parse("").unwrap() }).unwrap()
    }
    const IP: Option<IpAddr> = Some(IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1)));
    const PC: Option<IpAddr> = Some(IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 2)));

    #[test]
    fn password_and_session() {
        let g = guard("password");
        let code = g.code().unwrap();
        assert_eq!(code.len(), 14);
        assert_eq!(g.setup(IP, &code, "zu kurz").unwrap_err().status, 400);
        assert_eq!(g.setup(IP, "AAAA-AAAA-AAAA", "ein gutes Passwort").unwrap_err().status, 403);
        assert_eq!(g.login(IP, "").unwrap_err().status, 403); // ohne Passwort geht nichts
        let t = g.setup(IP, &code.to_lowercase(), "ein gutes Passwort").unwrap();
        assert!(g.valid(&t) && !g.valid("") && !g.valid("x") && !g.valid(&digest(&t)));
        // Der Code gilt nur einmal.
        assert!(g.code().is_none() && g.setup(IP, &code, "noch ein Passwort").is_err() && g.setup(IP, "", "noch ein Passwort").is_err());
        assert_eq!(g.login(PC, "falsches Passwort").unwrap_err().status, 403);
        let u = g.login(PC, "ein gutes Passwort").unwrap();
        // Weder Passwort noch Schlüssel stehen in der Datei, und ein Neustart behält beides.
        let text = fs::read_to_string(&g.file).unwrap();
        assert!(!text.contains("gutes") && !text.contains(&t) && !text.contains(&u));
        let h = Guard::open(Config { data: g.conf.data.clone(), ..Config::parse("").unwrap() }).unwrap();
        assert!(h.code().is_none() && h.valid(&t) && h.valid(&u));
        h.end(&t).unwrap();
        assert!(!h.valid(&t) && h.valid(&u));
        // Abgelaufene Sitzungen gelten nicht mehr.
        h.lock().sessions.values_mut().for_each(|t| *t = now() - 1.0);
        assert!(!h.valid(&u));
        // Eine beschädigte Datei öffnet nichts.
        fs::write(&g.file, "{}").unwrap();
        assert!(Guard::open(Config { data: g.conf.data.clone(), ..Config::parse("").unwrap() }).is_err());
    }
    #[test]
    fn brake() {
        let g = guard("brake");
        g.setup(IP, &g.code().unwrap(), "ein gutes Passwort").unwrap();
        for _ in 0..TRIES {
            assert_eq!(g.login(IP, "falsch").unwrap_err().status, 403);
        }
        // Jetzt hilft auch das richtige Passwort nicht, andere Geräte sind nicht betroffen.
        assert_eq!(g.login(IP, "ein gutes Passwort").unwrap_err().status, 429);
        assert!(g.login(PC, "ein gutes Passwort").is_ok());
        g.lock().fails.values_mut().for_each(|f| f.1 = now() - 1.0);
        assert_eq!(g.login(IP, "falsch").unwrap_err().status, 403);
        assert!(g.lock().fails.values().any(|f| f.1 > now() + 50.0)); // länger als beim ersten Mal
        g.lock().fails.values_mut().for_each(|f| f.1 = now() - 1.0);
        assert!(g.login(IP, "ein gutes Passwort").is_ok() && g.lock().fails.is_empty());
        let net = |s: &str| source(Some(s.parse().unwrap()));
        assert!(net("2001:db8::1") == net("2001:db8::ffff") && net("2001:db8::1") != net("2001:db8:1::1") && net("::ffff:10.0.0.1") == net("10.0.0.1"));
    }
    #[test]
    fn hosts() {
        let c = Config::parse("PORT=8635\nNAMEN=eve-tool, Eve.Example.org # Kommentar\n\n").unwrap();
        for h in ["192.168.1.50:8635", "[fd00::1]:8635", "localhost:8635", "eve-tool:8635", "EVE-Tool", "eve.example.org"] {
            assert!(c.allows(h), "{h}");
        }
        for h in ["", "192.168.1.50", "192.168.1.50:80", "boese.example:8635", "eve-tool.boese.example:8635", "eve-tool:99", "localhost.boese.example:8635"] {
            assert!(!c.allows(h), "{h}");
        }
        for t in ["PORT=0", "PORT=abc", "ADRESSE=quatsch", "UNBEKANNT=1", "ohne", "CALLBACK=ftp://x", "DATEN="] {
            assert!(Config::parse(t).is_err(), "{t}");
        }
    }
    #[test]
    fn address_from_eve() {
        let cb = crate::eve::CALLBACK;
        assert_eq!(pasted(&format!(" {cb}?code=a%2Bb&state=server-x\n"), cb).unwrap(), ("a+b".into(), "server-x".into()));
        for a in ["", "http://localhost:8635/callback", "http://localhost:8635/callback?state=x", "http://localhost:8635/callback?code=&state=x",
                  "https://boese.example/callback?code=a&state=b", "http://localhost:8635/callback2?code=a&state=b"] {
            assert_eq!(pasted(a, cb).unwrap_err().status, 400, "{a}");
        }
    }
    #[test]
    fn way_back() {
        assert!(leads("http://192.168.1.5:8635/callback", "192.168.1.5:8635") && leads("https://Eve.lan/callback", "eve.lan"));
        for (a, h) in [("http://192.168.1.5:8635/callback", "192.168.1.6:8635"), ("http://192.168.1.5:8635/callback", "192.168.1.5"), ("http://localhost:8635/callback", "192.168.1.5:8635"), ("", ""), ("http:///callback", "")] {
            assert!(!leads(a, h), "{a} {h}");
        }
    }
    #[test]
    fn cookies() {
        let c = cookie("abc", false);
        assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && !c.contains("Secure") && cookie("a", true).contains("Secure"));
        assert_eq!(session("a=b; sitzung=abc; c=d"), "abc");
        assert_eq!(session("xsitzung=abc"), "");
        assert!(cookie("", false).contains("Max-Age=0"));
    }
}
