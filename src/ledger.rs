//! Kassenbuch (wallet.db): Käufe, Verkäufe, Buchungen, eigene Orders und die Meldungen dazu, je Charakter.
//! Getrennt von der Marktdatenbank, damit dort weiter nichts über Charaktere steht. Handelspartner werden nie gespeichert.
use crate::eve::{err, now, Res};
use crate::platform;
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Result as Sql, Transaction};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::path::Path;

const DAY: i64 = 86400;
/// So lange bleiben Käufe und Verkäufe einzeln stehen, danach nur noch der Rest unverkaufter Einkäufe.
const KEEP: i64 = 730 * DAY;
/// Mehr Käufe und Verkäufe je Charakter bewahrt das Tool nicht einzeln auf.
const MOST: i64 = 100_000;
const JOURNAL_KEEP: i64 = 400 * DAY;
const NOTE_KEEP: i64 = 90 * DAY;
/// Verkäufe desselben Items am selben Ort kommen so lange in dieselbe Meldung.
const GROUP: i64 = DAY;
/// So weit dürfen Zeitangaben aus verschiedenen Abfragen auseinanderliegen.
const SLACK: i64 = 90;
/// Buchungen derselben Handlung im Spiel haben höchstens so viele Sekunden Abstand.
const SAME: i64 = 2;
/// Höchster Anteil am Erlös, der noch als Verkaufssteuer durchgeht
const TAX_MOST: f64 = 0.1;

/// Ein Kauf oder Verkauf
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deal {
    pub id: i64,
    pub at: i64,
    pub kind: i64,
    pub place: i64,
    pub buy: bool,
    pub count: i64,
    pub price: f64,
    /// Verkaufssteuer laut Journal
    pub tax: Option<f64>,
    pub order: Option<i64>,
    pub note: Option<i64>,
}
impl Deal {
    pub fn value(&self) -> f64 {
        self.price * self.count as f64
    }
}
/// Eine Buchung im Journal. `context`: Nummer des Kaufs oder Verkaufs, zu dem sie gehört.
#[derive(Clone, Debug)]
pub struct Booking {
    pub id: i64,
    pub at: i64,
    pub kind: String,
    pub amount: f64,
    pub balance: Option<f64>,
    pub context: Option<i64>,
}
/// Eine offene eigene Order
#[derive(Clone, Debug)]
pub struct Open {
    pub id: i64,
    pub kind: i64,
    pub buy: bool,
    pub place: i64,
    pub total: i64,
    pub left: i64,
    pub price: f64,
    pub issued: i64,
    pub ends: i64,
}
#[derive(Clone, Debug)]
pub struct Note {
    pub id: i64,
    /// sale, buy, expired oder first
    pub what: String,
    pub kind: i64,
    pub place: i64,
    pub at: i64,
    pub read: bool,
    /// Eine Order ist damit ganz erfüllt.
    pub full: bool,
    pub left: i64,
    pub total: i64,
    pub price: f64,
    /// Von einer Order gemeldet, im Wallet noch nicht zu sehen: Menge, Wert und ob die Order auch zurückgezogen sein kann
    pub open: i64,
    pub open_value: f64,
    pub unsure: bool,
}
/// Rest eines Einkaufs
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub at: i64,
    pub count: i64,
    pub price: f64,
}
/// Verkauf -> (Stück mit bekanntem Einkauf, was sie gekostet haben) und die übrigen Einkäufe je Item, älteste zuerst
pub type Fifo = (HashMap<i64, (i64, f64)>, HashMap<i64, VecDeque<Lot>>);

/// Was zuerst gekauft wurde, geht zuerst weg.
pub fn fifo(deals: &[Deal]) -> Fifo {
    let (mut sold, mut lots): Fifo = Default::default();
    for d in deals {
        let l = lots.entry(d.kind).or_default();
        if d.buy {
            l.push_back(Lot { at: d.at, count: d.count, price: d.price });
            continue;
        }
        let (mut left, mut cost) = (d.count, 0.0);
        while left > 0 {
            let Some(f) = l.front_mut() else { break };
            let n = left.min(f.count);
            cost += n as f64 * f.price;
            left -= n;
            f.count -= n;
            if f.count == 0 {
                l.pop_front();
            }
        }
        sold.insert(d.id, (d.count - left, cost));
    }
    lots.retain(|_, l| !l.is_empty());
    (sold, lots)
}
/// Die neuesten `have` Stück davon: Was fehlt, ist verbaut oder verbraucht, und zwar das Älteste zuerst.
pub fn newest(lots: &VecDeque<Lot>, have: Option<i64>) -> Vec<Lot> {
    let mut left = have.unwrap_or(i64::MAX);
    let mut out: Vec<Lot> = lots.iter().rev().map_while(|l| {
        let n = l.count.min(left);
        left -= n;
        (n > 0).then(|| Lot { count: n, ..l.clone() })
    }).collect();
    out.reverse();
    out
}

pub struct Ledger(Connection);

fn failed<T>(e: rusqlite::Error) -> Res<T> {
    err(0, format!("Das Kassenbuch ist nicht nutzbar: {e}"))
}
impl Ledger {
    /// Öffnet das Kassenbuch. Ein defektes wird umbenannt und neu angelegt.
    pub fn open(path: &Path) -> Res<Ledger> {
        if !path.exists() {
            // Zuerst leer anlegen, damit auf dem Server nur der Dienst die Datei lesen darf
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            platform::write_private(path, b"")?;
        }
        Ledger::connect(path).or_else(|e| {
            if !matches!(e.sqlite_error_code(), Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)) {
                return failed(e);
            }
            std::fs::rename(path, path.with_file_name(format!("wallet-defekt-{}.db", now() as i64)))?;
            platform::write_private(path, b"")?;
            Ledger::connect(path).or_else(failed)
        })
    }
    fn connect(path: &Path) -> Sql<Ledger> {
        let c = Connection::open(path)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.execute_batch("PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS trade(who INTEGER, id INTEGER, at INTEGER, type INTEGER, place INTEGER, buy INTEGER, count INTEGER, price REAL,
                tax REAL, ord INTEGER, note INTEGER, PRIMARY KEY(who, id)) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS trade_type ON trade(who, type, at);
            CREATE INDEX IF NOT EXISTS trade_note ON trade(who, note);
            CREATE TABLE IF NOT EXISTS journal(who INTEGER, id INTEGER, at INTEGER, kind TEXT, amount REAL, balance REAL, context INTEGER, PRIMARY KEY(who, id)) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS journal_at ON journal(who, kind, at);
            CREATE TABLE IF NOT EXISTS ord(who INTEGER, id INTEGER, type INTEGER, buy INTEGER, place INTEGER, total INTEGER, left INTEGER, price REAL, issued INTEGER, ends INTEGER,
                closed INTEGER, PRIMARY KEY(who, id)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS stamp(who INTEGER, ord INTEGER, at INTEGER, fee REAL, PRIMARY KEY(who, ord, at)) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS fill(id INTEGER PRIMARY KEY, who INTEGER, ord INTEGER, type INTEGER, buy INTEGER, place INTEGER, since INTEGER, at INTEGER, left INTEGER,
                price REAL, before REAL, gone INTEGER, note INTEGER);
            CREATE TABLE IF NOT EXISTS note(id INTEGER PRIMARY KEY AUTOINCREMENT, who INTEGER, what TEXT, type INTEGER, place INTEGER, at INTEGER, read INTEGER, complete INTEGER DEFAULT 0,
                left INTEGER DEFAULT 0, total INTEGER DEFAULT 0, price REAL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS state(who INTEGER PRIMARY KEY, orders INTEGER, trades INTEGER, journal INTEGER, trimmed INTEGER);")?;
        Ok(Ledger(c))
    }
    fn change<T>(&mut self, f: impl FnOnce(&Transaction) -> Sql<T>) -> Res<T> {
        let go = |c: &mut Connection| -> Sql<T> {
            let t = c.transaction()?;
            let r = f(&t)?;
            t.commit()?;
            Ok(r)
        };
        go(&mut self.0).or_else(failed)
    }

    // --- Lesen ---
    /// Stand der letzten Abfrage: orders, trades oder journal
    pub fn stand(&self, who: i64, what: &str) -> Option<i64> {
        self.0.query_row(&format!("SELECT {what} FROM state WHERE who=?1"), [who], |r| r.get(0)).optional().ok().flatten().flatten()
    }
    /// Höchste bekannte Nummer in trade oder journal
    pub fn last(&self, who: i64, table: &str) -> Option<i64> {
        self.0.query_row(&format!("SELECT MAX(id) FROM {table} WHERE who=?1"), [who], |r| r.get(0)).ok().flatten()
    }
    /// Alle Käufe und Verkäufe, älteste zuerst
    pub fn deals(&self, who: i64) -> Res<Vec<Deal>> {
        deals(&self.0, who).or_else(failed)
    }
    /// Buchungen seit einem Zeitpunkt, älteste zuerst
    pub fn bookings(&self, who: i64, from: i64) -> Res<Vec<Booking>> {
        let get = || -> Sql<Vec<Booking>> {
            let mut q = self.0.prepare("SELECT id, at, kind, amount, balance, context FROM journal WHERE who=?1 AND at>=?2 ORDER BY at, id")?;
            let rows = q.query_map([who, from], |r| Ok(Booking { id: r.get(0)?, at: r.get(1)?, kind: r.get(2)?, amount: r.get(3)?, balance: r.get(4)?, context: r.get(5)? }))?;
            rows.collect()
        };
        get().or_else(failed)
    }
    /// Maklergebühr je Stück für Orders, bei denen sie eindeutig feststeht
    pub fn fees(&self, who: i64) -> Res<HashMap<i64, f64>> {
        let get = || -> Sql<HashMap<i64, f64>> {
            let mut q = self.0.prepare("SELECT o.id, SUM(s.fee) / o.total FROM ord o JOIN stamp s ON s.who=o.who AND s.ord=o.id WHERE o.who=?1 AND o.total>0 GROUP BY o.id HAVING COUNT(s.fee)=COUNT(*)")?;
            let rows = q.query_map([who], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        };
        get().or_else(failed)
    }
    /// Meldungen, neueste zuerst
    pub fn notes(&self, who: i64, most: i64) -> Res<Vec<Note>> {
        let get = || -> Sql<Vec<Note>> {
            let mut q = self.0.prepare("SELECT n.id, n.what, n.type, n.place, n.at, n.read, n.complete, n.left, n.total, n.price,
                COALESCE((SELECT SUM(left) FROM fill f WHERE f.note=n.id), 0), COALESCE((SELECT SUM(left*price) FROM fill f WHERE f.note=n.id), 0),
                EXISTS(SELECT 1 FROM fill f WHERE f.note=n.id AND f.left>0 AND f.gone=1) FROM note n WHERE n.who=?1 ORDER BY n.read, n.at DESC, n.id DESC LIMIT ?2")?;
            let rows = q.query_map([who, most], |r| Ok(Note { id: r.get(0)?, what: r.get(1)?, kind: r.get(2)?, place: r.get(3)?, at: r.get(4)?, read: r.get(5)?, full: r.get(6)?,
                left: r.get(7)?, total: r.get(8)?, price: r.get(9)?, open: r.get(10)?, open_value: r.get(11)?, unsure: r.get(12)? }))?;
            rows.collect()
        };
        get().or_else(failed)
    }
    pub fn unread(&self, who: i64) -> i64 {
        self.0.query_row("SELECT COUNT(*) FROM note WHERE who=?1 AND read=0", [who], |r| r.get(0)).unwrap_or(0)
    }
    /// Ist etwas über diesen Charakter gespeichert?
    pub fn any(&self, who: i64) -> bool {
        self.0.query_row("SELECT EXISTS(SELECT 1 FROM trade WHERE who=?1) OR EXISTS(SELECT 1 FROM journal WHERE who=?1) OR EXISTS(SELECT 1 FROM note WHERE who=?1)", [who], |r| r.get(0)).unwrap_or(false)
    }
    /// Verschwand eine Order, von der noch nicht feststeht, ob sie erfüllt oder zurückgezogen ist?
    pub fn unsure(&self, who: i64) -> bool {
        self.0.query_row("SELECT EXISTS(SELECT 1 FROM fill WHERE who=?1 AND gone=1 AND left>0)", [who], |r| r.get(0)).unwrap_or(false)
    }

    // --- Schreiben ---
    /// Neue Käufe und Verkäufe. Beim ersten Mal gilt alles als gelesen, dazu kommt eine Zusammenfassung.
    pub fn add_deals(&mut self, who: i64, rows: &[Deal], stand: i64) -> Res<usize> {
        let mut rows = rows.to_vec();
        rows.sort_by_key(|d| (d.at, d.id));
        self.change(|c| {
            let first = c.query_row("SELECT trades FROM state WHERE who=?1", [who], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten().is_none();
            let mut new = 0;
            for d in &rows {
                let (order, note) = (None::<i64>, None::<i64>);
                if c.prepare_cached("INSERT OR IGNORE INTO trade VALUES(?1,?2,?3,?4,?5,?6,?7,?8,NULL,?9,?10)")?
                    .execute(params![who, d.id, d.at, d.kind, d.place, d.buy, d.count, d.price, order, note])? == 0 {
                    continue;
                }
                new += 1;
                // Schon aus den Orders gemeldet? Dann gehört der Verkauf in dieselbe Meldung.
                let fill: Option<(i64, i64, i64, i64, i64)> = c.prepare_cached("SELECT id, ord, left, gone, note FROM fill WHERE who=?1 AND type=?2 AND buy=?3 AND left>0 AND (buy=1 OR place=?4)
                    AND since<=?5+?6 AND at>=?5-?6 AND (ABS(price-?7)<0.005 OR ABS(before-?7)<0.005) ORDER BY left<?8, at LIMIT 1")?
                    .query_row(params![who, d.kind, d.buy, d.place, d.at, SLACK, d.price, d.count], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?;
                let (order, note) = match fill {
                    Some((fill, order, left, gone, note)) => {
                        let left = (left - d.count).max(0);
                        c.execute("UPDATE fill SET left=?2, gone=CASE WHEN ?2=0 AND gone=1 THEN 2 ELSE gone END WHERE id=?1", [fill, left])?;
                        if left == 0 && gone > 0 {
                            c.execute("UPDATE note SET complete=1 WHERE id=?1", [note])?;
                        }
                        (Some(order), note)
                    }
                    None => (None, attach(c, who, d.buy, d.kind, d.place, d.at, first)?),
                };
                c.prepare_cached("UPDATE trade SET ord=?3, note=?4 WHERE who=?1 AND id=?2")?.execute(params![who, d.id, order, note])?;
            }
            if first && new > 0 {
                c.execute("INSERT INTO note(who, what, type, place, at, read) VALUES(?1, 'first', 0, 0, ?2, 0)", [who, stand])?;
            }
            mark(c, who, "trades", stand)?;
            Ok(new)
        })
    }
    pub fn add_bookings(&mut self, who: i64, rows: &[Booking], stand: i64) -> Res<()> {
        self.change(|c| {
            for b in rows {
                c.prepare_cached("INSERT OR IGNORE INTO journal VALUES(?1,?2,?3,?4,?5,?6,?7)")?.execute(params![who, b.id, b.at, b.kind, b.amount, b.balance, b.context])?;
            }
            mark(c, who, "journal", stand)
        })
    }
    /// Neuer Stand der offenen Orders. Was weniger wurde, ist gekauft oder verkauft. Der erste Stand ist nur der Ausgangspunkt.
    pub fn track(&mut self, who: i64, rows: &[Open], stand: i64) -> Res<()> {
        self.change(|c| {
            let before: Option<i64> = c.query_row("SELECT orders FROM state WHERE who=?1", [who], |r| r.get(0)).optional()?.flatten();
            if before.is_some_and(|b| stand <= b) {
                return Ok(());
            }
            let since = before.unwrap_or(stand);
            for o in rows {
                let old: Option<(i64, f64, i64, bool)> = c.query_row("SELECT left, price, issued, closed FROM ord WHERE who=?1 AND id=?2", [who, o.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
                c.execute("INSERT OR REPLACE INTO ord VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0)", params![who, o.id, o.kind, o.buy, o.place, o.total, o.left, o.price, o.issued, o.ends])?;
                c.execute("INSERT OR IGNORE INTO stamp VALUES(?1,?2,?3,NULL)", [who, o.id, o.issued])?;
                let (less, start, price) = match old {
                    Some((left, price, _, closed)) => {
                        if closed {
                            // War nur kurz nicht zu sehen
                            withdraw(c, who, o.id)?;
                        }
                        (left - o.left, since, price)
                    }
                    // Zwischen zwei Abfragen eingestellt und schon teilweise erfüllt
                    None if before.is_some() && o.issued > since => (o.total - o.left, o.issued, o.price),
                    None => (0, since, o.price),
                };
                if less > 0 {
                    decrease(c, who, o, less, start, stand, price, false)?;
                }
            }
            let there: HashSet<i64> = rows.iter().map(|o| o.id).collect();
            for o in open(c, who)?.into_iter().filter(|o| !there.contains(&o.id)) {
                c.execute("UPDATE ord SET closed=1 WHERE who=?1 AND id=?2", [who, o.id])?;
                if o.ends <= stand {
                    expired(c, who, &o, o.ends)?;
                } else {
                    decrease(c, who, &o, o.left, since, stand, o.price, true)?;
                }
            }
            mark(c, who, "orders", stand)
        })
    }
    /// Abgebrochene und abgelaufene Orders laut CCP: (Nummer, abgelaufen). Was nach `stand` noch fehlt, war erfüllt.
    pub fn closed(&mut self, who: i64, rows: &HashMap<i64, bool>, stand: i64) -> Res<()> {
        self.change(|c| {
            let open: Vec<(i64, i64, i64)> = {
                let mut q = c.prepare("SELECT ord, at, note FROM fill WHERE who=?1 AND gone=1 AND left>0")?;
                let r = q.query_map([who], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Sql<_>>()?;
                r
            };
            for (order, at, note) in open {
                match rows.get(&order) {
                    Some(expired_) => {
                        withdraw(c, who, order)?;
                        if *expired_ {
                            if let Some(o) = one(c, who, order)? {
                                expired(c, who, &o, o.ends.min(at))?;
                            }
                        }
                    }
                    None if stand > at + SLACK => {
                        c.execute("UPDATE fill SET gone=2 WHERE who=?1 AND ord=?2 AND gone=1", [who, order])?;
                        c.execute("UPDATE note SET complete=1 WHERE id=?1", [note])?;
                    }
                    None => {}
                }
            }
            Ok(())
        })
    }
    /// Ordnet Steuern den Verkäufen und Maklergebühren den Orders zu, aber nur, wo es eindeutig ist.
    pub fn settle(&mut self, who: i64) -> Res<()> {
        self.change(|c| {
            let sales: Vec<(i64, i64, f64)> = {
                let mut q = c.prepare("SELECT id, at, count*price FROM trade WHERE who=?1 AND buy=0 AND tax IS NULL")?;
                let r = q.query_map([who], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Sql<_>>()?;
                r
            };
            for (id, at, value) in sales {
                let near = |sql: &str| -> Sql<Vec<f64>> { c.prepare_cached(sql)?.query_map(params![who, at, SAME], |r| r.get(0))?.collect() };
                let by: Vec<f64> = c.prepare_cached("SELECT -amount FROM journal WHERE who=?1 AND kind='transaction_tax' AND at BETWEEN ?2-60 AND ?2+60 AND context=?3")?.query_map([who, at, id], |r| r.get(0))?.collect::<Sql<_>>()?;
                let tax = if by.len() == 1 { by } else if near("SELECT id FROM trade WHERE who=?1 AND buy=0 AND at BETWEEN ?2-?3 AND ?2+?3")?.len() == 1 {
                    near("SELECT -amount FROM journal WHERE who=?1 AND kind='transaction_tax' AND at BETWEEN ?2-?3 AND ?2+?3")?
                } else { vec![] };
                if let [t] = tax[..] {
                    if t > 0.0 && t <= value * TAX_MOST + 0.01 {
                        c.prepare_cached("UPDATE trade SET tax=?3 WHERE who=?1 AND id=?2")?.execute(params![who, id, t])?;
                    }
                }
            }
            c.execute("UPDATE stamp SET fee=(SELECT -MAX(j.amount) FROM journal j WHERE j.who=stamp.who AND j.kind='brokers_fee' AND j.at BETWEEN stamp.at-?2 AND stamp.at+?2)
                WHERE who=?1 AND fee IS NULL AND (SELECT COUNT(*) FROM journal j WHERE j.who=stamp.who AND j.kind='brokers_fee' AND j.at BETWEEN stamp.at-?2 AND stamp.at+?2)=1
                AND (SELECT COUNT(*) FROM stamp s WHERE s.who=stamp.who AND s.at BETWEEN stamp.at-2*?2 AND stamp.at+2*?2)=1", [who, SAME])?;
            Ok(())
        })
    }
    /// Meldungen als gelesen merken, ohne Nummern alle dieser Charaktere
    pub fn read(&mut self, whos: &[i64], ids: Option<&[i64]>, read: bool) -> Res<()> {
        self.change(|c| {
            for w in whos {
                match ids {
                    None => {
                        c.execute("UPDATE note SET read=?2 WHERE who=?1", params![w, read])?;
                    }
                    Some(l) => for i in l {
                        c.execute("UPDATE note SET read=?3 WHERE who=?1 AND id=?2", params![w, i, read])?;
                    },
                }
            }
            Ok(())
        })
    }
    /// Löscht alles über diesen Charakter.
    pub fn wipe(&mut self, who: i64) -> Res<()> {
        self.change(|c| {
            for t in ["trade", "journal", "ord", "stamp", "fill", "note", "state"] {
                c.execute(&format!("DELETE FROM {t} WHERE who=?1"), [who])?;
            }
            Ok(())
        })
    }
    /// Einmal am Tag Altes zusammenfassen: Von alten Einkäufen bleibt, was davon noch da sein müsste.
    pub fn trim(&mut self, who: i64, now: i64) -> Res<()> {
        self.change(|c| {
            if c.query_row("SELECT trimmed FROM state WHERE who=?1", [who], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten().is_some_and(|t| now - t < DAY) {
                return Ok(());
            }
            let over: Option<i64> = c.query_row("SELECT at FROM trade WHERE who=?1 ORDER BY at DESC, id DESC LIMIT 1 OFFSET ?2", [who, MOST], |r| r.get(0)).optional()?;
            fold(c, who, (now - KEEP).max(over.unwrap_or(0)))?;
            c.execute("DELETE FROM journal WHERE who=?1 AND at<?2", [who, now - JOURNAL_KEEP])?;
            c.execute("DELETE FROM note WHERE who=?1 AND read=1 AND at<?2", [who, now - NOTE_KEEP])?;
            c.execute("DELETE FROM note WHERE who=?1 AND id NOT IN (SELECT id FROM note WHERE who=?1 ORDER BY at DESC, id DESC LIMIT 1000)", [who])?;
            c.execute("DELETE FROM fill WHERE who=?1 AND note NOT IN (SELECT id FROM note)", [who])?;
            c.execute("DELETE FROM ord WHERE who=?1 AND closed=1 AND ends<?2", [who, now - KEEP])?;
            c.execute("DELETE FROM stamp WHERE who=?1 AND ord NOT IN (SELECT id FROM ord WHERE who=?1)", [who])?;
            mark(c, who, "trimmed", now)
        })
    }

    // --- Sicherung: eine Zeile JSON je Kauf, Verkauf und Buchung ---
    pub fn export(&self, out: &mut impl Write) -> Res<()> {
        let go = |out: &mut dyn Write| -> Sql<std::io::Result<()>> {
            let mut q = self.0.prepare("SELECT who, id, at, type, place, buy, count, price, tax FROM trade")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let l = json!(["t", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, bool>(5)?, r.get::<_, i64>(6)?, r.get::<_, f64>(7)?, r.get::<_, Option<f64>>(8)?]);
                if let Err(e) = writeln!(out, "{l}") {
                    return Ok(Err(e));
                }
            }
            let mut q = self.0.prepare("SELECT who, id, at, kind, amount, balance, context FROM journal")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let l = json!(["j", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?, r.get::<_, Option<f64>>(5)?, r.get::<_, Option<i64>>(6)?]);
                if let Err(e) = writeln!(out, "{l}") {
                    return Ok(Err(e));
                }
            }
            Ok(Ok(()))
        };
        match go(out) {
            Ok(r) => Ok(r?),
            Err(e) => failed(e),
        }
    }
    /// Ergänzt, was in der Sicherung steht und hier fehlt. Vorher wird jede Zeile geprüft. Antwort: neue Käufe und Verkäufe.
    pub fn import(&mut self, from: impl BufRead) -> Res<usize> {
        let mut rows = vec![];
        for l in from.lines() {
            let Some(r) = l.ok().and_then(|l| parse(&l)) else { return err(400, "Das Kassenbuch darin ist ungültig.") };
            rows.push(r);
        }
        self.change(|c| {
            let mut n = 0;
            for r in &rows {
                match r {
                    Line::Deal(w, d) => n += c.prepare_cached("INSERT OR IGNORE INTO trade VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,NULL,NULL)")?.execute(params![w, d.id, d.at, d.kind, d.place, d.buy, d.count, d.price, d.tax])?,
                    Line::Booking(w, b) => {
                        c.prepare_cached("INSERT OR IGNORE INTO journal VALUES(?1,?2,?3,?4,?5,?6,?7)")?.execute(params![w, b.id, b.at, b.kind, b.amount, b.balance, b.context])?;
                    }
                }
            }
            Ok(n)
        })
    }
    /// Vollständige Kopie in eine neue Datei
    pub fn copy(&self, to: &Path) -> Res<()> {
        self.0.execute("VACUUM INTO ?1", [to.to_string_lossy()]).map(|_| ()).or_else(failed)
    }
}
pub enum Line {
    Deal(i64, Deal),
    Booking(i64, Booking),
}
/// Liest und prüft eine Zeile aus einer Sicherung.
pub fn parse(line: &str) -> Option<Line> {
    let v: Value = serde_json::from_str(line).ok()?;
    let l = v.as_array()?;
    let id = |i: usize| l.get(i)?.as_i64().filter(|n| *n > 0);
    let at = |i: usize| id(i).filter(|t| *t < 10_000_000_000);
    let isk = |v: &Value| v.as_f64().filter(|x| x.abs() < 1e16);
    // Leer oder gültig
    let maybe = |v: &Value| if v.is_null() { Some(None) } else { isk(v).map(Some) };
    match (l.first()?.as_str()?, l.len()) {
        ("t", 10) => Some(Line::Deal(id(1)?, Deal { id: id(2)?, at: at(3)?, kind: id(4)?, place: id(5)?, buy: l[6].as_bool()?, count: id(7)?, price: isk(&l[8]).filter(|p| *p >= 0.0)?, tax: maybe(&l[9])?, order: None, note: None })),
        ("j", 8) => Some(Line::Booking(id(1)?, Booking { id: id(2)?, at: at(3)?, kind: l[4].as_str().filter(|k| k.len() <= 80 && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))?.into(),
            amount: isk(&l[5])?, balance: maybe(&l[6])?, context: if l[7].is_null() { None } else { Some(id(7)?) } })),
        _ => None,
    }
}

fn mark(c: &Connection, who: i64, what: &str, at: i64) -> Sql<()> {
    c.execute(&format!("INSERT INTO state(who, {what}) VALUES(?1, ?2) ON CONFLICT(who) DO UPDATE SET {what}=?2"), [who, at])?;
    Ok(())
}
fn deals(c: &Connection, who: i64) -> Sql<Vec<Deal>> {
    let mut q = c.prepare("SELECT id, at, type, place, buy, count, price, tax, ord, note FROM trade WHERE who=?1 ORDER BY at, id")?;
    let rows = q.query_map([who], |r| Ok(Deal { id: r.get(0)?, at: r.get(1)?, kind: r.get(2)?, place: r.get(3)?, buy: r.get(4)?, count: r.get(5)?, price: r.get(6)?, tax: r.get(7)?, order: r.get(8)?, note: r.get(9)? }))?;
    rows.collect()
}
/// Fasst alles vor `until` zusammen.
fn fold(c: &Connection, who: i64, until: i64) -> Sql<()> {
    let mut old = deals(c, who)?;
    old.retain(|d| d.at < until);
    if old.is_empty() {
        return Ok(());
    }
    // Von hinten: Was laut FIFO übrig ist, gehört zu den neuesten Einkäufen.
    let mut left: HashMap<i64, i64> = fifo(&old).1.into_iter().map(|(k, l)| (k, l.iter().map(|l| l.count).sum())).collect();
    for d in old.iter().rev() {
        let n = if d.buy { left.get_mut(&d.kind).map_or(0, |l| { let n = d.count.min(*l); *l -= n; n }) } else { 0 };
        if n == 0 {
            c.prepare_cached("DELETE FROM trade WHERE who=?1 AND id=?2")?.execute([who, d.id])?;
        } else if n < d.count {
            c.prepare_cached("UPDATE trade SET count=?3 WHERE who=?1 AND id=?2")?.execute([who, d.id, n])?;
        }
    }
    Ok(())
}
const ORD: &str = "SELECT id, type, buy, place, total, left, price, issued, ends FROM ord";
fn read_open(r: &rusqlite::Row) -> Sql<Open> {
    Ok(Open { id: r.get(0)?, kind: r.get(1)?, buy: r.get(2)?, place: r.get(3)?, total: r.get(4)?, left: r.get(5)?, price: r.get(6)?, issued: r.get(7)?, ends: r.get(8)? })
}
fn open(c: &Connection, who: i64) -> Sql<Vec<Open>> {
    c.prepare(&format!("{ORD} WHERE who=?1 AND closed=0"))?.query_map([who], read_open)?.collect()
}
fn one(c: &Connection, who: i64, id: i64) -> Sql<Option<Open>> {
    c.query_row(&format!("{ORD} WHERE who=?1 AND id=?2"), [who, id], read_open).optional()
}
/// Meldung, zu der ein Kauf oder Verkauf gehört: eine ungelesene zum selben Item und Ort, sonst eine neue
fn attach(c: &Connection, who: i64, buy: bool, kind: i64, place: i64, at: i64, read: bool) -> Sql<i64> {
    let what = if buy { "buy" } else { "sale" };
    let old: Option<i64> = c.prepare_cached("SELECT id FROM note WHERE who=?1 AND what=?2 AND type=?3 AND place=?4 AND read=?5 AND complete=0 AND at BETWEEN ?6-?7 AND ?6+?7 ORDER BY at DESC LIMIT 1")?
        .query_row(params![who, what, kind, place, read, at, GROUP], |r| r.get(0)).optional()?;
    if let Some(id) = old {
        c.prepare_cached("UPDATE note SET at=MAX(at, ?2) WHERE id=?1")?.execute([id, at])?;
        return Ok(id);
    }
    c.prepare_cached("INSERT INTO note(who, what, type, place, at, read) VALUES(?1,?2,?3,?4,?5,?6)")?.execute(params![who, what, kind, place, at, read])?;
    Ok(c.last_insert_rowid())
}
/// Von einer Order fehlen `less` Stück. Was davon schon im Wallet steht, ist schon gemeldet.
#[allow(clippy::too_many_arguments)]
fn decrease(c: &Connection, who: i64, o: &Open, less: i64, since: i64, at: i64, before: f64, gone: bool) -> Sql<()> {
    let mut left = less;
    let seen: Vec<(i64, i64)> = c.prepare_cached("SELECT id, count FROM trade WHERE who=?1 AND type=?2 AND buy=?3 AND ord IS NULL AND (buy=1 OR place=?4) AND at BETWEEN ?5-?7 AND ?6+?7
        AND (ABS(price-?8)<0.005 OR ABS(price-?9)<0.005) ORDER BY at, id")?
        .query_map(params![who, o.kind, o.buy, o.place, since, at, SLACK, o.price, before], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Sql<_>>()?;
    for (id, n) in seen {
        if n <= left {
            c.execute("UPDATE trade SET ord=?3 WHERE who=?1 AND id=?2", [who, id, o.id])?;
            left -= n;
        }
    }
    if left > 0 {
        let note = attach(c, who, o.buy, o.kind, o.place, at, false)?;
        c.execute("INSERT INTO fill(who, ord, type, buy, place, since, at, left, price, before, gone, note) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![who, o.id, o.kind, o.buy, o.place, since, at, left, o.price, before, gone, note])?;
    } else if gone {
        c.execute("UPDATE note SET complete=1 WHERE id=(SELECT MAX(note) FROM trade WHERE who=?1 AND ord=?2)", [who, o.id])?;
    }
    Ok(())
}
/// Nimmt zurück, was über das Verschwinden einer Order gemeldet war. Steht sonst nichts in der Meldung, geht sie mit.
fn withdraw(c: &Connection, who: i64, order: i64) -> Sql<()> {
    let notes: Vec<i64> = c.prepare("SELECT note FROM fill WHERE who=?1 AND ord=?2 AND gone>0 AND left>0")?.query_map([who, order], |r| r.get(0))?.collect::<Sql<_>>()?;
    c.execute("DELETE FROM fill WHERE who=?1 AND ord=?2 AND gone>0 AND left>0", [who, order])?;
    for n in notes {
        c.execute("DELETE FROM note WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM trade WHERE who=?2 AND note=?1) AND NOT EXISTS(SELECT 1 FROM fill WHERE note=?1 AND left>0)", [n, who])?;
    }
    Ok(())
}
fn expired(c: &Connection, who: i64, o: &Open, at: i64) -> Sql<()> {
    c.execute("INSERT INTO note(who, what, type, place, at, read, left, total, price) VALUES(?1, 'expired', ?2, ?3, ?4, 0, ?5, ?6, ?7)", params![who, o.kind, o.place, at, o.left, o.total, o.price])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: i64 = 7;
    const T: i64 = 1_800_000_000;
    fn book() -> Ledger {
        Ledger::connect(Path::new(":memory:")).unwrap()
    }
    fn deal(id: i64, at: i64, buy: bool, count: i64, price: f64) -> Deal {
        Deal { id, at: T + at, kind: 34, place: 60, buy, count, price, ..Default::default() }
    }
    fn order(id: i64, buy: bool, left: i64, price: f64) -> Open {
        Open { id, kind: 34, buy, place: 60, total: 10, left, price, issued: T - 5000, ends: T + 90 * DAY }
    }
    fn tell(l: &Ledger, who: i64) -> Vec<(String, i64, bool, bool)> {
        let d = l.deals(who).unwrap();
        let mut n: Vec<_> = l.notes(who, 99).unwrap().into_iter().map(|n| (n.what, n.open + d.iter().filter(|d| d.note == Some(n.id)).map(|d| d.count).sum::<i64>(), n.full, n.read)).collect();
        n.sort();
        n
    }
    fn say(what: &str, count: i64, full: bool, read: bool) -> (String, i64, bool, bool) {
        (what.into(), count, full, read)
    }

    #[test]
    fn purchase_price_by_hand() {
        // 10 zu 100 und 5 zu 130. Verkauf 4: kostet 400. Verkauf 8: 6 zu 100 und 2 zu 130 = 860. Es bleiben 3 zu 130.
        let d = [deal(1, 0, true, 10, 100.0), deal(2, 10, true, 5, 130.0), deal(3, 20, false, 4, 200.0), deal(4, 30, false, 8, 120.0)];
        let (sold, lots) = fifo(&d);
        assert_eq!((sold[&3], sold[&4]), ((4, 400.0), (8, 860.0)));
        assert_eq!(lots[&34], [Lot { at: T + 10, count: 3, price: 130.0 }]);
        // Verkauf ohne bekannten Kauf und nur zum Teil bekannt
        let (sold, lots) = fifo(&[deal(1, 0, false, 3, 9.0), deal(2, 5, true, 2, 7.0), deal(3, 9, false, 5, 9.0)]);
        assert_eq!((sold[&1], sold[&3], lots.is_empty()), ((0, 0.0), (2, 14.0), true));
        // Verbrauchtes: 15 gekauft, 7 noch da. Gerechnet wird mit den neuesten: 5 zu 130 und 2 zu 100.
        let (_, lots) = fifo(&d[..2]);
        assert_eq!(newest(&lots[&34], Some(7)).iter().map(|l| (l.count, l.price)).collect::<Vec<_>>(), [(2, 100.0), (5, 130.0)]);
        assert_eq!(newest(&lots[&34], None).len(), 2);
    }
    #[test]
    fn first_time_and_overlap() {
        let mut l = book();
        let old = [deal(1, 0, true, 10, 5.0), deal(2, 60, false, 4, 9.0), deal(3, 90, false, 1, 9.0)];
        assert_eq!(l.add_deals(W, &old, T + 100).unwrap(), 3);
        assert_eq!(tell(&l, W), [say("buy", 10, false, true), say("first", 0, false, false), say("sale", 5, false, true)]);
        l.read(&[W], None, true).unwrap();
        // Dieselbe Seite noch einmal und dazu zwei neue Teilverkäufe: eine einzige neue Meldung
        let more = [old[1].clone(), old[2].clone(), deal(4, 4000, false, 2, 9.0), deal(5, 4100, false, 3, 9.0), deal(4, 4000, false, 2, 9.0)];
        assert_eq!(l.add_deals(W, &more, T + 5000).unwrap(), 2);
        assert_eq!(l.unread(W), 1);
        assert_eq!(tell(&l, W)[2..], [say("sale", 5, false, false), say("sale", 5, false, true)]);
        // Ein zweiter Charakter mit derselben Nummer, etwa weil er vom ersten gekauft hat
        assert_eq!(l.add_deals(8, &[deal(4, 4000, true, 2, 9.0)], T + 5000).unwrap(), 1);
        l.read(&[8], None, true).unwrap();
        assert_eq!((l.unread(W), l.unread(8), l.deals(W).unwrap().len(), l.deals(8).unwrap().len()), (1, 0, 5, 1));
        l.wipe(8).unwrap();
        assert!(!l.any(8) && l.any(W));
    }
    #[test]
    fn order_first_then_wallet() {
        let mut l = book();
        l.add_deals(W, &[], T).unwrap();
        l.track(W, &[order(1, false, 10, 9.0)], T).unwrap();
        assert!(tell(&l, W).is_empty());
        l.track(W, &[order(1, false, 6, 9.0)], T + 1200).unwrap();
        assert_eq!(tell(&l, W), [say("sale", 4, false, false)]);
        // Zwei Verkäufe aus dem Wallet bestätigen dieselbe Meldung
        l.add_deals(W, &[deal(1, 300, false, 3, 9.0), deal(2, 400, false, 1, 9.0)], T + 3000).unwrap();
        assert_eq!((tell(&l, W), l.notes(W, 9).unwrap()[0].open), (vec![say("sale", 4, false, false)], 0));
        // Gelesen bleibt gelesen, Neues danach ist eine neue Meldung
        l.read(&[W], None, true).unwrap();
        l.track(W, &[order(1, false, 5, 9.0)], T + 4000).unwrap();
        assert_eq!(tell(&l, W), [say("sale", 1, false, false), say("sale", 4, false, true)]);
        // Ganz weg: erst ungewiss, das Wallet klärt es
        l.read(&[W], None, true).unwrap();
        l.track(W, &[], T + 5200).unwrap();
        assert!(l.unsure(W));
        l.add_deals(W, &[deal(3, 3500, false, 1, 9.0), deal(4, 5000, false, 5, 9.0)], T + 6000).unwrap();
        assert!(!l.unsure(W));
        assert_eq!(tell(&l, W), [say("sale", 1, false, true), say("sale", 4, false, true), say("sale", 5, true, false)]);
    }
    #[test]
    fn wallet_first_then_order() {
        let mut l = book();
        l.add_deals(W, &[], T).unwrap();
        l.track(W, &[order(1, false, 10, 9.0), order(2, true, 10, 5.0)], T).unwrap();
        // Preis zwischendurch geändert, verkauft zum alten. Der Kauf kam an einem anderen Ort in Reichweite zustande.
        l.add_deals(W, &[deal(1, 300, false, 10, 9.0), Deal { place: 61, ..deal(2, 310, true, 2, 5.0) }], T + 900).unwrap();
        let n = tell(&l, W);
        l.track(W, &[order(2, true, 8, 5.5)], T + 1200).unwrap();
        assert_eq!(n, [say("buy", 2, false, false), say("sale", 10, false, false)]);
        assert_eq!(tell(&l, W), [say("buy", 2, false, false), say("sale", 10, true, false)]);
        assert_eq!(l.deals(W).unwrap().iter().map(|d| d.order).collect::<Vec<_>>(), [Some(1), Some(2)]);
        // Zwischen zwei Abfragen eingestellt und zum Teil erfüllt
        l.track(W, &[order(2, true, 8, 5.5), Open { issued: T + 1500, kind: 35, ..order(3, false, 7, 3.0) }], T + 2400).unwrap();
        assert_eq!(l.unread(W), 3);
    }
    #[test]
    fn cancelled_expired_or_filled() {
        let mut l = book();
        l.add_deals(W, &[], T).unwrap();
        let soon = Open { ends: T + 600, ..order(4, false, 2, 4.0) };
        l.track(W, &[order(1, false, 10, 9.0), Open { kind: 35, ..order(2, false, 3, 8.0) }, Open { kind: 36, ..order(3, true, 3, 7.0) }, Open { kind: 37, ..soon }], T).unwrap();
        l.track(W, &[], T + 1200).unwrap();
        // Abgelaufenes steht sofort fest, der Rest ist ungewiss
        assert_eq!(tell(&l, W), [say("buy", 3, false, false), say("expired", 0, false, false), say("sale", 3, false, false), say("sale", 10, false, false)]);
        // Zu alte Angaben klären nur, was darin steht
        l.closed(W, &HashMap::from([(1, false)]), T + 600).unwrap();
        assert_eq!(tell(&l, W), [say("buy", 3, false, false), say("expired", 0, false, false), say("sale", 3, false, false)]);
        l.closed(W, &HashMap::from([(1, false), (3, true)]), T + 4000).unwrap();
        assert_eq!(tell(&l, W), [say("expired", 0, false, false), say("expired", 0, false, false), say("sale", 3, true, false)]);
        assert!(!l.unsure(W));
    }
    #[test]
    fn hidden_for_a_moment() {
        let mut l = book();
        l.track(W, &[order(1, false, 10, 9.0)], T).unwrap();
        l.track(W, &[], T + 1200).unwrap();
        l.track(W, &[order(1, false, 10, 9.0)], T + 2400).unwrap();
        assert!(tell(&l, W).is_empty());
        // Ein älterer Stand ändert nichts
        l.track(W, &[], T + 1300).unwrap();
        assert!(tell(&l, W).is_empty());
    }
    #[test]
    fn taxes_and_fees() {
        let mut l = book();
        let b = |id, at, kind: &str, amount, context| Booking { id, at: T + at, kind: kind.into(), amount, balance: Some(1.0), context };
        l.track(W, &[Open { issued: T, ..order(1, false, 10, 100.0) }, Open { issued: T + 50, ..order(2, false, 10, 90.0) }, Open { issued: T + 51, ..order(3, false, 10, 80.0) }], T + 60).unwrap();
        l.add_deals(W, &[deal(1, 100, false, 2, 100.0), deal(2, 200, false, 1, 100.0), deal(3, 201, false, 1, 90.0), deal(4, 300, false, 1, 80.0), deal(5, 400, false, 1, 80.0)], T + 500).unwrap();
        l.add_bookings(W, &[b(1, 0, "brokers_fee", -30.0, None), b(2, 50, "brokers_fee", -27.0, None), b(3, 51, "brokers_fee", -24.0, None),
            b(4, 101, "transaction_tax", -7.5, None), b(5, 200, "transaction_tax", -3.75, None), b(6, 201, "transaction_tax", -3.4, Some(3)), b(7, 300, "transaction_tax", -60.0, None)], T + 500).unwrap();
        l.settle(W).unwrap();
        // 1: zur selben Zeit. 2: zu nah an 3, also offen. 3: über die Nummer. 4: zu viel für eine Steuer. 5: keine Buchung.
        assert_eq!(l.deals(W).unwrap().iter().map(|d| d.tax).collect::<Vec<_>>(), [Some(7.5), None, Some(3.4), None, None]);
        assert_eq!(l.fees(W).unwrap(), HashMap::from([(1, 3.0)]));
    }
    #[test]
    fn old_deals_are_folded() {
        let mut l = book();
        l.add_deals(W, &[deal(1, 0, true, 10, 5.0), deal(2, 10, false, 4, 9.0), deal(3, 20, true, 3, 6.0), deal(4, KEEP, false, 7, 9.0)], T).unwrap();
        let before = fifo(&l.deals(W).unwrap());
        l.trim(W, T + KEEP + 60).unwrap();
        let after = l.deals(W).unwrap();
        assert_eq!(after.iter().map(|d| (d.id, d.count)).collect::<Vec<_>>(), [(1, 6), (3, 3), (4, 7)]);
        assert_eq!((fifo(&after).1, fifo(&after).0[&4]), (before.1, before.0[&4]));
    }
    #[test]
    fn backup_lines() {
        let mut l = book();
        l.add_deals(W, &[deal(1, 0, true, 10, 5.25), deal(2, 10, false, 4, 9.0)], T).unwrap();
        l.add_bookings(W, &[Booking { id: 1, at: T, kind: "transaction_tax".into(), amount: -1.5, balance: None, context: Some(2) }], T).unwrap();
        l.settle(W).unwrap();
        let mut out = vec![];
        l.export(&mut out).unwrap();
        let mut n = book();
        n.add_deals(W, &[deal(2, 10, false, 4, 9.0)], T).unwrap();
        assert_eq!((n.import(&out[..]).unwrap(), n.import(&out[..]).unwrap()), (1, 0));
        assert_eq!((n.deals(W).unwrap().len(), n.bookings(W, 0).unwrap().len(), n.unread(W)), (2, 1, 1));
        for bad in ["", "[]", "{}", r#"["t",7,1,5,34,60,true,-1,5.0,null]"#, r#"["t",7,1,5,34,60,1,1,5.0,null]"#, r#"["j",7,1,5,"x y",1,null,null]"#, r#"["j",7,1,5,"a",1,null,"b"]"#, r#"["x"]"#] {
            assert!(n.import(format!("{bad}\n").as_bytes()).is_err(), "{bad}");
        }
    }
}
