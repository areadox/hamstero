//! Lokale Marktdatenbank (markt.db): Tageswerte, Momentaufnahmen und Prognosen samt deren Auswertung.
//! Enthält nur Marktdaten, nichts über den Charakter oder den Login. Nur der Hintergrund-Thread greift darauf zu.
use crate::eve::now;
use rusqlite::{params, Connection, ErrorCode, OpenFlags, Result as Sql};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const DAY: f64 = 86400.0;
/// So viele Tage nach einer Prognose zählen für den Vergleich.
const SPAN: i64 = 7;
/// Ältere Prognosen fließen nicht mehr in die Korrektur ein.
const MEMORY: i64 = 90;
/// Hub und Typ
pub type Key = (usize, i64);

#[derive(Clone, Debug, Default)]
pub struct Day {
    /// Tage seit 1970
    pub date: i64,
    pub average: f64,
    pub highest: f64,
    pub lowest: f64,
    pub volume: i64,
    pub orders: i64,
}
#[derive(Clone, Debug)]
pub struct Forecast {
    pub date: i64,
    pub price: f64,
    pub volume: f64,
}
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub time: i64,
    pub low: f64,
    pub offered: i64,
    pub orders: i64,
}
/// Eine frisch geladene Tageshistorie. `full`: alles speichern, sonst nur die letzten 90 Tage.
pub struct Fetched {
    pub key: Key,
    pub full: bool,
    pub at: f64,
    pub days: Vec<Day>,
}
#[derive(Default)]
pub struct Batch {
    pub history: Vec<Fetched>,
    pub forecasts: Vec<(Key, Forecast)>,
    pub snapshots: Vec<(Key, Snapshot)>,
}
impl Batch {
    pub fn is_empty(&self) -> bool {
        self.history.is_empty() && self.forecasts.is_empty() && self.snapshots.is_empty()
    }
}

/// Kennzahlen eines Items an einem Hub.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Stück pro Tag über 30 Tage
    pub volume: f64,
    /// Durchschnittspreis der letzten 7 Handelstage
    pub price: f64,
    /// Abrufzeit
    pub at: f64,
    /// Median der Tagesdurchschnitte und der Tageshöchstwerte über 30 Tage
    pub median: f64,
    pub high: f64,
    /// Tage mit Handel in den letzten 30 Tagen
    pub days: usize,
    /// Preis der letzten 7 gegen 30 Tage, z. B. 0,05 für 5 % mehr
    pub trend: f64,
    /// Dasselbe für die verkauften Stück pro Tag
    pub flow: f64,
    /// Standardabweichung der Tagesdurchschnitte im Verhältnis zum Mittel
    pub swing: f64,
    pub price_factor: f64,
    pub volume_factor: f64,
    /// Geprüfte Prognosen und die Summe ihrer Preisfehler
    pub checked: usize,
    pub error: f64,
}

pub fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}
/// Korrektur aus tatsächlich/prognostiziert. Wenige Vergleiche wirken schwach, ohne Vergleich ist sie genau 1.
pub fn factor(ratios: &[f64]) -> f64 {
    if ratios.is_empty() {
        return 1.0;
    }
    let n = ratios.len() as f64;
    (1.0 + (median(ratios.to_vec()) - 1.0) * n / (n + 10.0)).clamp(0.7, 1.3)
}
/// Mengengewichteter Preis und Menge.
fn traded<'a>(days: impl Iterator<Item = &'a Day>) -> (f64, f64) {
    let (isk, n) = days.fold((0.0, 0.0), |(i, n), d| (i + d.average * d.volume as f64, n + d.volume as f64));
    (if n > 0.0 { isk / n } else { 0.0 }, n)
}

/// Geprüfte Prognosen: (Tag, prognostizierter Preis, tatsächlicher Preis der 7 Tage danach)
pub fn compared(days: &[Day], forecasts: &[Forecast]) -> Vec<(i64, f64, f64)> {
    let last = days.last().map_or(0, |d| d.date);
    forecasts.iter().filter(|f| f.date + SPAN <= last).filter_map(|f| {
        let (real, _) = traded(days.iter().filter(|d| d.date > f.date && d.date <= f.date + SPAN));
        (real > 0.0).then_some((f.date, f.price, real))
    }).collect()
}

impl Stats {
    /// `days` nach Datum sortiert.
    pub fn new(days: &[Day], forecasts: &[Forecast], at: f64) -> Stats {
        let today = (now() / DAY) as i64;
        let recent: Vec<&Day> = days.iter().filter(|d| today - d.date <= 30).collect();
        let (month, volume) = traded(recent.iter().copied());
        let (price, _) = traded(recent[recent.len().saturating_sub(7)..].iter().copied());
        let averages: Vec<f64> = recent.iter().map(|d| d.average).collect();
        let n = averages.len().max(1) as f64;
        let mean = averages.iter().sum::<f64>() / n;
        let deviation = (averages.iter().map(|a| (a - mean).powi(2)).sum::<f64>() / n).sqrt();

        let last = days.last().map_or(0, |d| d.date);
        // CCP liefert den letzten Tag verspätet, deshalb endet der Vergleich am letzten bekannten Tag
        let end = last.max(today - 2);
        let sold = |n: i64| days.iter().filter(|d| d.date > end - n && d.date <= end).map(|d| d.volume as f64).sum::<f64>() / n as f64;
        let (week, usual) = (sold(7), sold(30));
        let (mut prices, mut volumes) = (vec![], vec![]);
        for f in forecasts.iter().filter(|f| today - f.date <= MEMORY) {
            // Tage ohne Handel fehlen bei ESI, daher zählt auch ein genügend später Abruf.
            if last < f.date + SPAN && ((at / DAY) as i64) < f.date + SPAN + 2 {
                continue;
            }
            let (real, sold) = traded(days.iter().filter(|d| d.date > f.date && d.date <= f.date + SPAN));
            if real > 0.0 && f.price > 0.0 {
                prices.push(real / f.price);
            }
            if f.volume > 0.0 {
                volumes.push(sold / SPAN as f64 / f.volume);
            }
        }
        Stats {
            volume: volume / 30.0, price, at,
            median: median(averages), high: median(recent.iter().map(|d| d.highest).collect()), days: recent.len(),
            trend: if month > 0.0 { price / month - 1.0 } else { 0.0 },
            flow: if usual > 0.0 { week / usual - 1.0 } else { 0.0 },
            swing: if mean > 0.0 { deviation / mean } else { 0.0 },
            price_factor: factor(&prices), volume_factor: factor(&volumes),
            checked: prices.len(), error: prices.iter().map(|r| (r - 1.0).abs()).sum(),
        }
    }
    /// Um wie viel ein Orderpreis deutlich über dem Üblichen liegt, z. B. 0,4 für 40 %. ESI-Durchschnitte enthalten
    /// auch Verkäufe an Kauforders, daher muss er zusätzlich über den üblichen Tageshöchstwerten liegen.
    pub fn too_high(&self, price: f64) -> Option<f64> {
        (self.days >= 5 && price > self.median * 1.25 && price > self.high).then(|| price / self.median - 1.0)
    }
    pub fn confidence(&self) -> &'static str {
        if self.days < 10 || self.swing > 0.35 {
            "niedrig"
        } else if self.days >= 25 && self.swing <= 0.15 && self.checked >= 5 {
            "hoch"
        } else {
            "mittel"
        }
    }
}

/// Was beim Start aus der Datenbank kommt.
#[derive(Default)]
pub struct Loaded {
    pub stats: HashMap<Key, Stats>,
    /// Tag der ersten Prognose
    pub since: Option<i64>,
    /// Heute schon festgehaltene Prognosen
    pub forecast: HashSet<Key>,
    /// Letzte Momentaufnahmen der vergangenen Stunde
    pub snapped: HashMap<Key, i64>,
}

pub struct Store(Connection);

impl Store {
    /// Öffnet die Datenbank. Eine defekte wird umbenannt und neu angelegt. Dazu ein Hinweis für die Oberfläche.
    pub fn open(path: &Path) -> (Option<Store>, Option<String>) {
        let broken = |e: &rusqlite::Error| matches!(e.sqlite_error_code(), Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt));
        let failed = |e: rusqlite::Error| (None, Some(format!("Die Marktdatenbank ist nicht nutzbar, das Tool läuft ohne sie weiter: {e}")));
        match Store::connect(path) {
            Ok(s) => (Some(s), None),
            Err(e) if broken(&e) => {
                let name = format!("markt-defekt-{}", now() as i64);
                for end in ["", "-wal", "-shm"] {
                    let from = path.with_file_name(format!("markt.db{end}"));
                    if from.exists() && std::fs::rename(&from, path.with_file_name(format!("{name}.db{end}"))).is_err() {
                        return failed(e);
                    }
                }
                match Store::connect(path) {
                    Ok(s) => (Some(s), Some(format!("Die Marktdatenbank war defekt. Sie heißt jetzt {name}.db, das Tool sammelt neu."))),
                    Err(e) => failed(e),
                }
            }
            Err(e) => failed(e),
        }
    }
    fn connect(path: &Path) -> Sql<Store> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let c = Connection::open(path)?;
        c.busy_timeout(std::time::Duration::from_secs(3))?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS fetched(hub INTEGER, type_id INTEGER, time REAL, full INTEGER, PRIMARY KEY(hub, type_id)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS daily(hub INTEGER, type_id INTEGER, date INTEGER, average REAL, highest REAL, lowest REAL,
                volume INTEGER, order_count INTEGER, PRIMARY KEY(hub, type_id, date)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS snapshot(hub INTEGER, type_id INTEGER, time INTEGER, low REAL, offered INTEGER, orders INTEGER,
                PRIMARY KEY(hub, type_id, time)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS forecast(hub INTEGER, type_id INTEGER, date INTEGER, price REAL, volume REAL,
                PRIMARY KEY(hub, type_id, date)) WITHOUT ROWID;")?;
        let check: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT), Some(check)));
        }
        Ok(Store(c))
    }

    /// Eigene Verbindung nur zum Lesen, für die Grafen. Wartet nicht auf den Hintergrund-Thread.
    pub fn reader(path: &Path) -> Sql<Store> {
        let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        c.busy_timeout(std::time::Duration::from_secs(2))?;
        Ok(Store(c))
    }
    /// Vollständige Kopie in eine neue Datei, auch während das Tool schreibt.
    pub fn copy(from: &Path, to: &Path) -> Sql<()> {
        let s = Store::reader(from)?;
        s.0.busy_timeout(std::time::Duration::from_secs(10))?;
        s.0.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        Ok(())
    }
    /// Prüft eine fremde Datenbank: genau unsere Tabellen, unbeschädigt, nur Werte vom richtigen Typ.
    pub fn check(path: &Path) -> Result<(), String> {
        let text = |e: rusqlite::Error| e.to_string();
        let plan = |c: &Connection| -> Sql<Vec<(String, String, String)>> {
            let mut q = c.prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY name")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default().split_whitespace().collect())))?;
            rows.collect()
        };
        let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(text)?;
        c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA cell_size_check=ON;").map_err(text)?;
        if plan(&c).map_err(text)? != plan(&Store::connect(Path::new(":memory:")).map_err(text)?.0).map_err(text)? {
            return Err("unbekannte Tabellen".into());
        }
        let ok: String = c.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(text)?;
        if ok != "ok" {
            return Err("beschädigt".into());
        }
        for (table, whole, real) in [("fetched", "type_id", "time"), ("daily", "type_id, date, volume, order_count", "average, highest, lowest"),
                                     ("snapshot", "type_id, time, offered, orders", "low"), ("forecast", "type_id, date", "price, volume")] {
            let mut bad = vec!["typeof(hub) <> 'integer' OR hub NOT BETWEEN 0 AND 4".to_string()];
            bad.extend(whole.split(", ").map(|k| format!("typeof({k}) <> 'integer'")));
            bad.extend(real.split(", ").map(|k| format!("typeof({k}) NOT IN ('real', 'integer')")));
            let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE {}", bad.join(" OR ")), [], |r| r.get(0)).map_err(text)?;
            if n > 0 {
                return Err(format!("{n} ungültige Zeilen"));
            }
        }
        Ok(())
    }
    pub fn days(&self, (hub, kind): Key, from: i64) -> Sql<Vec<Day>> {
        let mut q = self.0.prepare_cached("SELECT date, average, highest, lowest, volume, order_count FROM daily WHERE hub = ?1 AND type_id = ?2 AND date >= ?3 ORDER BY date")?;
        let rows = q.query_map(params![hub as i64, kind, from], |r| Ok(Day { date: r.get(0)?, average: r.get(1)?, highest: r.get(2)?,
            lowest: r.get(3)?, volume: r.get(4)?, orders: r.get(5)? }))?;
        rows.collect()
    }

    pub fn load(&self) -> Sql<Loaded> {
        let today = (now() / DAY) as i64;
        let key = |r: &rusqlite::Row| -> Sql<Key> { Ok((r.get::<_, i64>(0)? as usize, r.get(1)?)) };
        let mut out = Loaded::default();
        let mut days: HashMap<Key, Vec<Day>> = HashMap::new();
        let mut q = self.0.prepare("SELECT hub, type_id, date, average, highest, lowest, volume, order_count FROM daily WHERE date >= ?1 ORDER BY hub, type_id, date")?;
        let mut rows = q.query([today - MEMORY - 1])?;
        while let Some(r) = rows.next()? {
            days.entry(key(r)?).or_default().push(Day { date: r.get(2)?, average: r.get(3)?, highest: r.get(4)?,
                lowest: r.get(5)?, volume: r.get(6)?, orders: r.get(7)? });
        }
        let mut forecasts: HashMap<Key, Vec<Forecast>> = HashMap::new();
        let mut q = self.0.prepare("SELECT hub, type_id, date, price, volume FROM forecast WHERE date >= ?1")?;
        let mut rows = q.query([today - MEMORY])?;
        while let Some(r) = rows.next()? {
            let f = Forecast { date: r.get(2)?, price: r.get(3)?, volume: r.get(4)? };
            if f.date == today {
                out.forecast.insert(key(r)?);
            }
            forecasts.entry(key(r)?).or_default().push(f);
        }
        // Zu alte Zahlen lieber neu laden.
        let mut q = self.0.prepare("SELECT hub, type_id, time FROM fetched WHERE time > ?1")?;
        let mut rows = q.query([now() - 5.0 * DAY])?;
        while let Some(r) = rows.next()? {
            let k = key(r)?;
            let (d, f) = (days.get(&k).map_or(&[][..], |v| v), forecasts.get(&k).map_or(&[][..], |v| v));
            out.stats.insert(k, Stats::new(d, f, r.get(2)?));
        }
        let mut q = self.0.prepare("SELECT hub, type_id, MAX(time) FROM snapshot WHERE time > ?1 GROUP BY hub, type_id")?;
        let mut rows = q.query([now() - 3600.0])?;
        while let Some(r) = rows.next()? {
            out.snapped.insert(key(r)?, r.get(2)?);
        }
        out.since = self.0.query_row("SELECT MIN(date) FROM forecast", [], |r| r.get(0))?;
        Ok(out)
    }
    pub fn forecasts(&self, (hub, kind): Key) -> Sql<Vec<Forecast>> {
        let mut q = self.0.prepare_cached("SELECT date, price, volume FROM forecast WHERE hub = ?1 AND type_id = ?2")?;
        let rows = q.query_map(params![hub as i64, kind], |r| Ok(Forecast { date: r.get(0)?, price: r.get(1)?, volume: r.get(2)? }))?;
        rows.collect()
    }

    /// Schreibt alles in einer Transaktion. Von der Historie nur, was noch fehlt.
    pub fn write(&mut self, b: &Batch) -> Sql<()> {
        let today = (now() / DAY) as i64;
        let t = self.0.transaction()?;
        {
            let mut had = t.prepare_cached("SELECT full, (SELECT MAX(date) FROM daily WHERE hub = ?1 AND type_id = ?2) FROM fetched WHERE hub = ?1 AND type_id = ?2")?;
            let mut day = t.prepare_cached("INSERT OR REPLACE INTO daily VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
            let mut mark = t.prepare_cached("INSERT OR REPLACE INTO fetched VALUES(?1, ?2, ?3, ?4)")?;
            for h in &b.history {
                let (hub, kind) = (h.key.0 as i64, h.key.1);
                let old: Option<(bool, Option<i64>)> = had.query_map([hub, kind], |r| Ok((r.get(0)?, r.get(1)?)))?.next().transpose()?;
                let from = match old {
                    Some((full, Some(last))) if full || !h.full => last - 2,
                    _ if h.full => 0,
                    _ => today - MEMORY,
                };
                for d in h.days.iter().filter(|d| d.date >= from) {
                    day.execute(params![hub, kind, d.date, d.average, d.highest, d.lowest, d.volume, d.orders])?;
                }
                mark.execute(params![hub, kind, h.at, h.full || old.is_some_and(|o| o.0)])?;
            }
            let mut f = t.prepare_cached("INSERT OR IGNORE INTO forecast VALUES(?1, ?2, ?3, ?4, ?5)")?;
            for ((hub, kind), x) in &b.forecasts {
                f.execute(params![*hub as i64, kind, x.date, x.price, x.volume])?;
            }
            let mut s = t.prepare_cached("INSERT OR IGNORE INTO snapshot VALUES(?1, ?2, ?3, ?4, ?5, ?6)")?;
            for ((hub, kind), x) in &b.snapshots {
                s.execute(params![*hub as i64, kind, x.time, x.low, x.offered, x.orders])?;
            }
        }
        t.commit()
    }

    /// Momentaufnahmen, die älter als 30 Tage sind, auf einen Durchschnitt pro Tag verdichten.
    /// Tageswerte und Prognosen, die nicht vollständig gewollt sind (ganzer Markt), nach gut drei Monaten löschen.
    pub fn condense(&mut self) -> Sql<()> {
        let limit = ((now() / DAY) as i64 - 30) * DAY as i64;
        let t = self.0.transaction()?;
        t.execute_batch(&format!("
            CREATE TEMP TABLE thin AS SELECT hub, type_id, time / 86400 AS day, MIN(time) AS time, AVG(low) AS low,
                CAST(AVG(offered) AS INTEGER) AS offered, CAST(ROUND(AVG(orders)) AS INTEGER) AS orders
                FROM snapshot WHERE time < {limit} GROUP BY hub, type_id, time / 86400 HAVING COUNT(*) > 1;
            DELETE FROM snapshot WHERE time < {limit} AND (hub, type_id, time / 86400) IN (SELECT hub, type_id, day FROM thin);
            INSERT INTO snapshot SELECT hub, type_id, time, low, offered, orders FROM thin;
            DROP TABLE thin;
            DELETE FROM daily WHERE date < {old} AND EXISTS(SELECT 1 FROM fetched f WHERE f.hub = daily.hub AND f.type_id = daily.type_id AND f.full = 0);
            DELETE FROM forecast WHERE date < {old} AND EXISTS(SELECT 1 FROM fetched f WHERE f.hub = forecast.hub AND f.type_id = forecast.type_id AND f.full = 0);",
            old = (now() / DAY) as i64 - MEMORY - 5))?;
        t.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> i64 {
        (now() / DAY) as i64
    }
    fn days(from: i64, to: i64, price: f64) -> Vec<Day> {
        (from..=to).map(|k| Day { date: today() - from - to + k, average: price, highest: price * 1.1, lowest: price, volume: 70, orders: 3 }).collect()
    }
    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("eve-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn correction() {
        assert_eq!(factor(&[]), 1.0);
        assert!((factor(&[1.2]) - (1.0 + 0.2 / 11.0)).abs() < 1e-9);
        assert!((factor(&[1.2; 10]) - 1.1).abs() < 1e-9);
        assert!((factor(&[1.0, 1.2, 9.0]) - (1.0 + 0.2 * 3.0 / 13.0)).abs() < 1e-9); // Median, nicht Mittelwert
        assert_eq!(factor(&[5.0; 100]), 1.3);
        assert_eq!(factor(&[0.0; 100]), 0.7);
    }
    #[test]
    fn forecasts_are_checked_after_seven_days() {
        let d = days(1, 30, 120.0);
        let f = |ago| Forecast { date: today() - ago, price: 100.0, volume: 70.0 };
        let s = Stats::new(&d, &[f(10), f(8), f(7), f(0)], now());
        assert_eq!(s.checked, 2); // vor 7 Tagen: es fehlt noch der heutige Tag
        assert!((s.error - 0.4).abs() < 1e-9 && (s.price_factor - (1.0 + 0.2 / 6.0)).abs() < 1e-9 && s.volume_factor == 1.0);
        let none = Stats::new(&d, &[], now());
        assert_eq!((none.price_factor, none.volume_factor, none.checked), (1.0, 1.0, 0));
        // Kein Handel nach der Prognose: kein Preisvergleich, aber die Menge war null.
        let quiet = Stats::new(&days(20, 30, 120.0), &[f(12)], now());
        assert!(quiet.checked == 0 && quiet.price_factor == 1.0 && quiet.volume_factor < 1.0);
    }
    #[test]
    fn warnings_and_confidence() {
        let mut s = Stats::new(&days(1, 30, 100.0), &[], now());
        assert_eq!((s.days, s.median, s.trend, s.swing), (30, 100.0, 0.0, 0.0));
        assert!(s.too_high(120.0).is_none() && (s.too_high(150.0).unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(s.confidence(), "mittel");
        s.checked = 5;
        assert_eq!(s.confidence(), "hoch");
        s.swing = 0.4;
        assert_eq!(s.confidence(), "niedrig");
        s.high = 160.0; // solche Preise kommen täglich vor
        assert!(s.too_high(150.0).is_none());
        let few = Stats::new(&days(1, 4, 100.0), &[], now());
        assert!(few.too_high(1000.0).is_none() && few.confidence() == "niedrig");
    }
    #[test]
    fn keeps_data_and_condenses() {
        let dir = folder("daten");
        let (path, old) = (dir.join("markt.db"), (today() - 40) * 86400);
        let snap = |time, low| ((0, 34), Snapshot { time, low, offered: 10, orders: 2 });
        {
            let (s, note) = Store::open(&path);
            let mut s = s.unwrap();
            assert!(note.is_none());
            s.write(&Batch {
                history: vec![Fetched { key: (0, 34), full: false, at: now(), days: days(1, 200, 5.0) }],
                forecasts: vec![((0, 34), Forecast { date: today(), price: 5.0, volume: 1.0 }), ((0, 34), Forecast { date: today(), price: 9.0, volume: 1.0 })],
                snapshots: vec![snap(old + 10, 4.0), snap(old + 7210, 6.0), snap(old + 86410, 7.0), snap(now() as i64 - 60, 5.0)],
            }).unwrap();
            s.condense().unwrap();
        }
        let mut s = Store::open(&path).0.unwrap();
        let count = |s: &Store, t: &str| s.0.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((count(&s, "snapshot"), count(&s, "daily"), count(&s, "forecast")), (3, 90, 1));
        assert_eq!(s.0.query_row("SELECT low FROM snapshot ORDER BY time", [], |r| r.get::<_, f64>(0)).unwrap(), 5.0);
        let l = s.load().unwrap();
        assert!(l.stats[&(0, 34)].price == 5.0 && l.since == Some(today()) && l.forecast.contains(&(0, 34)) && l.snapped.len() == 1);
        assert_eq!(s.forecasts((0, 34)).unwrap()[0].price, 5.0); // die erste Prognose des Tages zählt
        // Nicht vollständig gewollte Reihen wachsen nicht über gut drei Monate hinaus
        s.0.execute("INSERT INTO daily VALUES(0, 34, ?1, 1, 1, 1, 1, 1)", [today() - 200]).unwrap();
        s.condense().unwrap();
        assert_eq!(count(&s, "daily"), 90);
        s.write(&Batch { history: vec![Fetched { key: (0, 34), full: true, at: now(), days: days(1, 200, 5.0) }], ..Default::default() }).unwrap();
        assert_eq!(count(&s, "daily"), 200);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn broken_file_is_renamed() {
        let dir = folder("defekt");
        let path = dir.join("markt.db");
        std::fs::write(&path, vec![7u8; 5000]).unwrap();
        let (s, note) = Store::open(&path);
        assert!(s.unwrap().load().unwrap().stats.is_empty() && note.unwrap().contains("markt-defekt-"));
        assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("markt-defekt-")
            && f.metadata().unwrap().len() == 5000));
        let _ = std::fs::remove_dir_all(dir);
        // Ein Ordner statt einer Datei: weiter ohne Datenbank.
        let dir = folder("ordner");
        std::fs::create_dir_all(dir.join("markt.db")).unwrap();
        let (s, note) = Store::open(&dir.join("markt.db"));
        assert!(s.is_none() && note.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
