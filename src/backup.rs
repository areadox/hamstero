//! Umzug und Sicherung: eine Datei mit der Marktdatenbank, Einstellungen, Rollen, Bauplan, Projekten und Container-Auswahl,
//! seit 0.25 auch mit dem Handelskontingent, seit 0.24 auch mit PLEX-Bestand und gesammelten PLEX-Preisen, seit 0.23 auch mit Käufen, Verkäufen und Buchungen aus dem Wallet. Nie dabei: Login, Tokens, Passwort und Client ID.
//! Aufbau (gzip): Kennung, eine Zeile JSON, die Datenbank, dann das Kassenbuch mit einer Zeile JSON je Eintrag.
use crate::eve::{err, int, list, now, random, Eve, Res};
use crate::ledger::{self, Ledger};
use crate::market::{self, wallet::BOOK, Shared};
use crate::store::Store;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &str = "EVE-HANDELSTOOL-SICHERUNG 1\n";
/// Größte Sicherung, gepackt und entpackt, und größter Kopf.
pub const PACKED: u64 = 500 << 20;
const DB: u64 = 1500 << 20;
const HEAD: u64 = 4 << 20;
const WALLET: u64 = 200 << 20;
const PARTS: [&str; 8] = ["settings", "plan", "projects", "sale", "roles", "plex", "plexdays", "budget"];

/// Räumt eine Zwischendatei auch nach Fehlern weg.
pub struct Temp(PathBuf);
impl Temp {
    fn new(eve: &Eve) -> Res<Temp> {
        Ok(Temp(eve.path(&format!("umzug-{}.tmp", &random()?[..12]))))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Schreibt die Sicherung in eine Zwischendatei und gibt sie geöffnet zurück. Dazu, was danach zu löschen ist.
pub fn export(eve: &Eve) -> Res<(File, Temp)> {
    let (db, book, out) = (Temp::new(eve)?, Temp::new(eve)?, Temp::new(eve)?);
    let from = eve.path("markt.db");
    if from.exists() {
        Store::copy(&from, &db.0).or_else(|e| err(0, format!("Die Marktdatenbank ließ sich nicht sichern: {e}")))?;
    }
    let size = fs::metadata(&db.0).map_or(0, |m| m.len());
    if eve.path(BOOK).exists() {
        let mut f = BufWriter::new(File::create(&book.0)?);
        Ledger::open(&eve.path(BOOK))?.export(&mut f)?;
        f.flush()?;
    }
    let lines = fs::metadata(&book.0).map_or(0, |m| m.len());
    let mut head = json!({"db": size, "wallet": lines, "time": now() as i64, "version": env!("CARGO_PKG_VERSION")});
    for p in PARTS {
        head[p] = clean(p, &eve.load(&format!("{p}.json"))).unwrap_or(Value::Null);
    }
    let mut z = GzEncoder::new(BufWriter::new(File::create(&out.0)?), Compression::new(4));
    z.write_all(MAGIC.as_bytes())?;
    z.write_all(head.to_string().as_bytes())?;
    z.write_all(b"\n")?;
    if size > 0 {
        io::copy(&mut File::open(&db.0)?, &mut z)?;
    }
    if lines > 0 {
        io::copy(&mut File::open(&book.0)?, &mut z)?;
    }
    z.finish()?.flush()?;
    Ok((File::open(&out.0)?, out))
}

/// Übernimmt nur bekannte Angaben im erwarteten Format. None, wenn etwas nicht passt.
fn clean(part: &str, v: &Value) -> Option<Value> {
    let within = |v: &Value, a: i64, b: i64| v.as_i64().filter(|n| (a..=b).contains(n));
    let number = |v: &Value, a: f64, b: f64| v.as_f64().filter(|n| (a..=b).contains(n));
    let text = |v: &Value, max: usize| v.as_str().filter(|s| s.chars().count() <= max && !s.contains(char::is_control)).map(String::from);
    let id = |v: &Value| within(v, 1, i64::MAX);
    // Leer oder gültig, sonst passt das Ganze nicht.
    let rows = |max: usize| v.as_array().filter(|a| a.len() <= max);
    match part {
        "settings" => market::options::clean(v),
        "roles" => Eve::clean_roles(v),
        "plan" => market::plan::clean(v),
        "plex" => market::plex::clean(v),
        "budget" => market::budget::clean(v),
        "plexdays" => market::plex::clean_days(v),
        "projects" => rows(50)?.iter().map(|p| {
            let ticks: Option<Vec<String>> = p["ticks"].as_array().filter(|t| t.len() <= 5000)?.iter()
                .map(|t| text(t, 20).filter(|t| t.starts_with(['m', 'b', 'i']) && t[1..].parse::<i64>().is_ok())).collect();
            let ores: Option<Vec<i64>> = p["ores"].as_array().filter(|o| o.len() <= 200)?.iter().map(id).collect();
            Some(json!({"id": id(&p["id"])?, "product": id(&p["product"])?, "count": within(&p["count"], 1, 100_000)?, "stock": p["stock"].as_bool()?, "planets": p["planets"] == true,
                "base": number(&p["base"], 1.0, 100.0)?, "ores": ores?, "ticks": ticks?}))
        }).collect(),
        "sale" => rows(300)?.iter().map(|s| {
            let key = text(&s["key"], 30).filter(|k| k.starts_with(['c', 'h']) && k[1..].parse::<i64>().is_ok())?;
            let mut out = json!({"key": key, "owner": id(&s["owner"])?, "name": text(&s["name"], 200)?, "place": text(&s["place"], 200)?});
            // Bis 0.13 gab es nur Lager zum Verkaufen, dort fehlt die Angabe
            match &s["use"] {
                Value::Null => {}
                u if u == "material" || u == "sell" => out["use"] = u.clone(),
                _ => return None,
            }
            Some(out)
        }).collect(),
        _ => None,
    }
}

fn wrong<T>(why: &str) -> Res<T> {
    err(400, format!("Diese Datei lässt sich nicht einspielen: {why} Es wurde nichts geändert."))
}

/// Liest und prüft eine Sicherung. Die Datenbank landet in `db`, das Kassenbuch in `book`. Gibt den geprüften Kopf zurück.
fn unpack(from: impl Read, db: &Path, book: &Path) -> Res<Value> {
    let mut r = BufReader::new(GzDecoder::new(from.take(PACKED + 1)));
    let mut magic = vec![0; MAGIC.len()];
    if r.read_exact(&mut magic).is_err() || magic != MAGIC.as_bytes() {
        return wrong("Es ist keine Sicherung aus Hamstero.");
    }
    let mut line = vec![];
    if r.by_ref().take(HEAD).read_until(b'\n', &mut line).is_err() || line.last() != Some(&b'\n') {
        return wrong("Sie ist unvollständig oder beschädigt.");
    }
    let head: Value = serde_json::from_slice(&line).or_else(|_| wrong("Sie ist beschädigt."))?;
    let Some(size) = head["db"].as_u64().filter(|s| *s <= DB) else { return wrong("Sie ist zu groß oder beschädigt.") };
    // Bis 0.22 gab es kein Kassenbuch
    let Some(lines) = (if head["wallet"].is_null() { Some(0) } else { head["wallet"].as_u64().filter(|s| *s <= WALLET) }) else { return wrong("Sie ist zu groß oder beschädigt.") };
    let mut out = json!({ "db": size });
    for p in PARTS {
        if !head[p].is_null() {
            let Some(v) = clean(p, &head[p]) else { return wrong("Sie enthält ungültige Angaben.") };
            out[p] = v;
        }
    }
    let mut part = |to: &Path, size: u64| -> Res<()> {
        let mut f = BufWriter::new(File::create(to)?);
        match io::copy(&mut r.by_ref().take(size), &mut f) {
            Ok(n) if n == size => Ok(f.flush()?),
            _ => wrong("Sie ist unvollständig oder beschädigt."),
        }
    };
    part(db, size)?;
    part(book, lines)?;
    // Danach darf nichts mehr kommen. Das Lesen bis zum Ende prüft auch die Prüfsumme.
    if !matches!(r.read(&mut [0]), Ok(0)) {
        return wrong("Sie ist unvollständig oder beschädigt.");
    }
    if lines > 0 {
        out["wallet"] = json!(lines);
        if !BufReader::new(File::open(book)?).lines().all(|l| l.is_ok_and(|l| ledger::parse(&l).is_some())) {
            return wrong("Sie enthält ungültige Angaben.");
        }
    }
    if size > 0 {
        if let Err(e) = Store::check(db) {
            return wrong(&format!("Die Marktdatenbank darin ist ungültig ({e})."));
        }
    }
    Ok(out)
}

/// Spielt eine Sicherung ein. Der bisherige Stand bleibt in einem eigenen Ordner, dessen Name zurückkommt.
pub fn import(eve: &Eve, shared: &Shared, from: impl Read) -> Res<Value> {
    fs::create_dir_all(eve.path(""))?;
    let (db, book) = (Temp::new(eve)?, Temp::new(eve)?);
    let new = unpack(from, &db.0, &book.0)?;
    let folder = format!("vorher-{}-{}", now() as i64, &random()?[..4]);
    let old = eve.path(&folder);
    fs::create_dir_all(&old)?;
    for p in PARTS {
        let f = format!("{p}.json");
        if eve.path(&f).exists() {
            fs::copy(eve.path(&f), old.join(&f))?;
        }
    }
    let keep = eve.path(BOOK);
    if int(&new["wallet"]) > 0 && keep.exists() {
        Ledger::open(&keep)?.copy(&old.join(BOOK))?;
    }
    if int(&new["db"]) > 0 {
        market::swap(shared, &db.0, &old)?;
    }
    // Käufe und Verkäufe werden nur ergänzt. Was seit der Sicherung dazukam, gäbe es bei CCP vielleicht nicht mehr.
    let added = if int(&new["wallet"]) > 0 { Ledger::open(&keep)?.import(BufReader::new(File::open(&book.0)?))? } else { 0 };
    for p in PARTS {
        if !new[p].is_null() {
            let f = format!("{p}.json");
            // Gesammelte Tage werden nur ergänzt.
            let v = if p == "plexdays" { market::plex::merge(&eve.load(&f), &new[p]) } else { new[p].clone() };
            eve.save(&f, &v)?;
        }
    }
    Ok(json!({"folder": folder, "plan": market::plan::count(&new["plan"]), "projects": list(&new["projects"]).len(), "sale": list(&new["sale"]).len(), "db": new["db"], "wallet": added}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(head: &str, db: &[u8]) -> Vec<u8> {
        let mut z = GzEncoder::new(vec![], Compression::fast());
        z.write_all(MAGIC.as_bytes()).unwrap();
        z.write_all(head.as_bytes()).unwrap();
        z.write_all(b"\n").unwrap();
        z.write_all(db).unwrap();
        z.finish().unwrap()
    }
    fn book(p: &Path) -> PathBuf {
        p.with_extension("zeilen")
    }
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("eve-backup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn manipulated_files() {
        let d = dir("bad");
        let to = d.join("neu.db");
        let bad = |b: &[u8]| assert_eq!(unpack(b, &to, &book(&to)).unwrap_err().status, 400, "{:?}", &b[..b.len().min(20)]);
        bad(b"");
        bad(b"PK irgendwas");
        bad(&pack("{}", b""));
        bad(&pack("kein json", b""));
        bad(&pack(r#"{"db":5}"#, b"1234")); // zu kurz
        bad(&pack(r#"{"db":3}"#, b"1234")); // zu lang
        bad(&pack(r#"{"db":4}"#, b"1234")); // keine Datenbank
        bad(&pack(r#"{"db":-1}"#, b""));
        bad(&pack(r#"{"db":99999999999999}"#, b""));
        for x in [r#""settings":[1]"#, r#""settings":{"source":99,"plant":0,"tax":1,"share":10}"#, r#""plan":{}"#,
                  r#""plan":[{"blueprint":1,"me":0,"te":0,"copy":false,"runs":-5}]"#, r#""plan":[{"blueprint":"../x","me":0,"te":0,"copy":false,"runs":5}]"#,
                  r#""projects":[{"id":1,"product":2,"count":1,"stock":false,"base":50,"ores":[],"ticks":["../../x"]}]"#,
                  r#""sale":[{"key":"c/../1","owner":1,"name":"a","place":"b"}]"#, r#""sale":[{"key":"c1","owner":1,"name":"a","place":"b","use":"x"}]"#,
                  r#""settings":{"source":0,"plant":0,"tax":1,"share":10,"markets":[]}"#,
                  r#""roles":[1]"#, r#""roles":{"../x":["build"]}"#, r#""roles":{"-5":["build"]}"#, r#""roles":{"5":"build"}"#, r#""roles":{"5":[7]}"#] {
            bad(&pack(&format!(r#"{{"db":0,{x}}}"#), b""));
        }
        let good = pack(r#"{"db":0,"plan":[]}"#, b"");
        assert!(unpack(&good[..], &to, &book(&to)).is_ok());
        // Lager aus 0.13 ohne und aus neueren Versionen mit Angabe
        let sale = r#"[{"key":"c1","name":"a","owner":1,"place":"b"},{"key":"h2","name":"a","owner":1,"place":"b","use":"material"}]"#;
        assert_eq!(unpack(&pack(&format!(r#"{{"db":0,"sale":{sale}}}"#), b"")[..], &to, &book(&to)).unwrap()["sale"], serde_json::from_str::<Value>(sale).unwrap());
        bad(&good[..good.len() - 12]);
        // Rollen: Doppelte und solche, die es hier noch nicht gibt, fallen weg
        let v = unpack(&pack(r#"{"db":0,"roles":{"5":["trade","build","trade","fliegen"],"6":[],"7":["fliegen"]}}"#, b"")[..], &to, &book(&to)).unwrap();
        assert_eq!(v, json!({"db": 0, "roles": {"5": ["build", "trade"]}}));
        // Unbekanntes wie Pfade oder Logins fällt weg.
        let v = unpack(&pack(r#"{"db":0,"../../login.bin":"x","plan":[{"blueprint":5,"me":1,"te":2,"copy":true,"runs":3,"pfad":"/etc"}]}"#, b"")[..], &to, &book(&to)).unwrap();
        assert_eq!(v, json!({"db": 0, "plan": [{"blueprint": 5, "me": 1, "te": 2, "copy": true, "runs": 3}]}));
    }
    #[test]
    fn wallet_lines() {
        let to = dir("wallet").join("neu.db");
        let test = |lines: &str, size: usize| unpack(&pack(&json!({"db": 0, "wallet": size}).to_string(), lines.as_bytes())[..], &to, &book(&to));
        let good = "[\"t\",7,1,5,34,60,true,1,5.0,null]\n[\"j\",7,1,5,\"brokers_fee\",-1.0,2.0,null]\n";
        assert_eq!(test(good, good.len()).unwrap()["wallet"], json!(good.len()));
        assert!(test(good, good.len() - 1).is_err() && test(good, good.len() + 1).is_err() && test("{}\n", 3).is_err() && test("[\"t\",7]\n", 9).is_err());
        assert!(unpack(&pack(r#"{"db":0,"wallet":"x"}"#, b"")[..], &to, &book(&to)).is_err());
        // Alte Sicherungen haben keines
        assert!(unpack(&pack(r#"{"db":0}"#, b"")[..], &to, &book(&to)).unwrap()["wallet"].is_null());
    }
    #[test]
    fn manipulated_database() {
        let d = dir("db");
        let make = |name: &str, extra: &str| {
            let p = d.join(name);
            drop(Store::open(&p));
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(&format!("PRAGMA journal_mode=DELETE; INSERT INTO daily VALUES(0, 34, 20000, 5.0, 6.0, 4.0, 100, 3); {extra}")).unwrap();
            drop(c);
            fs::read(p).unwrap()
        };
        let to = d.join("neu.db");
        let test = |b: &[u8]| unpack(&pack(&json!({ "db": b.len() }).to_string(), b)[..], &to, &book(&to));
        let good = make("gut.db", "");
        test(&good).unwrap();
        for (i, x) in ["CREATE TRIGGER t AFTER INSERT ON daily BEGIN DELETE FROM daily; END", "CREATE VIEW v AS SELECT 1", "DROP TABLE forecast",
                       "ALTER TABLE daily ADD COLUMN x", "INSERT INTO daily VALUES(0, 35, 20000, 'text', 6.0, 4.0, 100, 3)",
                       "INSERT INTO daily VALUES(99, 35, 20000, 5.0, 6.0, 4.0, 100, 3)", "INSERT INTO forecast VALUES(0, 35, 20000, NULL, 1.0)"].iter().enumerate() {
            assert!(test(&make(&format!("{i}.db"), x)).is_err(), "{x}");
        }
        let mut broken = good.clone();
        broken[4096..5000].fill(7);
        assert!(test(&broken).is_err() && test(&good[..good.len() / 2]).is_err());
    }
}
