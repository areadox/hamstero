//! Marktdaten der fünf Tradehubs und die Berechnung, was sich zu bauen lohnt.
use crate::eve::{err, http, int, json, list, now, Error, Eve, Res, Tables, COMPAT};
use crate::store::{Batch, Day, Fetched, Forecast, Key, Snapshot, Stats, Store, DAY};
use crate::{industry, world};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::{thread, time::{Duration, Instant}};

pub mod agents;
pub mod charts;
mod cost;
mod depot;
pub mod lists;
pub mod melt;
pub mod multi;
pub mod need;
pub mod options;
pub mod plan;
pub mod planets;
pub mod budget;
pub mod plex;
pub mod sale;
pub mod scratch;
pub mod tip;
pub mod trade;
pub mod wallet;
pub mod whole;
pub mod worth;
use cost::{Labs, Origin};
use depot::{most, plant, runs_from, secure, Depot, Site};
pub use options::settings;

/// Name, Region, Station
pub const HUBS: [(&str, i64, i64); 5] = [
    ("Jita", 10000002, 60003760),
    ("Amarr", 10000043, 60008494),
    ("Dodixie", 10000032, 60011866),
    ("Rens", 10000030, 60004588),
    ("Hek", 10000042, 60005686),
];
/// Name, Kostenbonus, Materialbonus, Zeitbonus (ohne Rigs)
pub const PLANTS: [(&str, f64, f64, f64); 4] = [
    ("NPC-Station", 0.0, 0.0, 0.0),
    ("Raitaru", 0.03, 0.01, 0.15),
    ("Azbel", 0.04, 0.01, 0.20),
    ("Sotiyo", 0.05, 0.01, 0.30),
];
const SCC: f64 = 0.04;
/// Feste Steuer in NPC-Stationen, in Prozent.
const NPC_TAX: f64 = 0.25;
/// Angenommener Kostenindex, solange kein Bausystem eingetragen ist.
const GUESSED_INDEX: f64 = 0.03;
const PRICE_AGE: f64 = 1200.0;
const HISTORY_AGE: f64 = 72000.0;

/// Verkaufsorders eines Items, günstigste zuerst: (Preis, Menge)
type Book = Vec<(f64, i64)>;

#[derive(Default)]
pub struct Market {
    books: Vec<HashMap<i64, Book>>,
    /// Dasselbe für die ganze Region jedes Hubs, wie die Verkaufszahlen
    area: Vec<HashMap<i64, Book>>,
    /// Von CCP berechnete Preise, nur für die Jobkosten.
    adjusted: HashMap<i64, f64>,
    index: HashMap<i64, f64>,
    /// Kostenindex für Kopieren und Invention
    science: HashMap<i64, (f64, f64)>,
    /// Günstigstes Angebot in allen fünf Regionen: Preis, System, Hub der Region
    offers: HashMap<i64, (f64, i64, usize)>,
    time: f64,
    history: HashMap<Key, Stats>,
    /// Fehlende Historien: Hub, Typ, vollständig speichern
    wanted: VecDeque<(usize, i64, bool)>,
    /// Dasselbe für die Listen
    list_wanted: VecDeque<(usize, i64, bool)>,
    /// Und für den Verkauf aus Containern, dazu dessen Kauforders: Abrufzeit und Orders
    sale_wanted: VecDeque<(usize, i64, bool)>,
    bid_wanted: VecDeque<Key>,
    bids: HashMap<Key, (f64, Vec<sale::Bid>)>,
    /// Für den ganzen Markt, zuletzt an der Reihe
    whole_wanted: VecDeque<(usize, i64, bool)>,
    /// Für Planetenwaren und Datacores, bei weiteren Charakteren mit deren Nummer am Ende
    side_wanted: BTreeMap<String, VecDeque<(usize, i64, bool)>>,
    /// Kauforders der Materialien fürs Wiederaufbereiten
    melt_wanted: VecDeque<Key>,
    trade: trade::Trade,
    /// Einzeln geprüfte Verkaufsorders: Abruf und Stand der Daten
    fresh: HashMap<Key, (f64, f64)>,
    bid_error: Option<String>,
    asked: f64,
    error: Option<String>,
    /// Hinweis zur Datenbank
    note: Option<String>,
    /// Für die Datenbank: was schon festgehalten ist und was der Hintergrund-Thread noch schreibt
    since: Option<i64>,
    forecast_day: i64,
    forecast: HashSet<Key>,
    snapped: HashMap<Key, i64>,
    new_forecasts: Vec<(Key, Forecast)>,
    new_snapshots: Vec<(Key, Snapshot)>,
}

#[derive(Clone)]
pub struct Shared {
    state: Arc<Mutex<Market>>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    pub places: world::Cache,
    /// Eine geprüfte Datenbank, die der Hintergrund-Thread übernehmen soll
    swap: Arc<Mutex<Option<Swap>>>,
}
/// Neue Datei, Ordner für die bisherige und Rückmeldung
struct Swap(PathBuf, PathBuf, mpsc::Sender<Res<()>>);

/// Tauscht die Marktdatenbank aus und wartet, bis der Hintergrund-Thread fertig ist.
pub fn swap(shared: &Shared, new: &Path, old: &Path) -> Res<()> {
    let (tx, rx) = mpsc::channel();
    *shared.swap.lock().unwrap_or_else(|e| e.into_inner()) = Some(Swap(new.into(), old.into(), tx));
    match rx.recv_timeout(Duration::from_secs(300)) {
        Ok(r) => r,
        Err(_) => {
            shared.swap.lock().unwrap_or_else(|e| e.into_inner()).take();
            err(0, "Das Tool ist gerade beschäftigt. Bitte versuche es gleich noch einmal, es wurde nichts geändert.")
        }
    }
}

pub fn get(agent: &ureq::Agent, url: &str) -> Res<(Value, i64)> {
    let r = http(agent, url, None, &[("X-Compatibility-Date", COMPAT.into())])?;
    let pages = r.pages;
    Ok((json(r)?, pages))
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Market> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn start(eve: &Eve) -> Shared {
        let shared = Shared { state: Default::default(), done: Default::default(), total: Default::default(), places: Default::default(), swap: Default::default() };
        let (me, net) = (shared.clone(), eve.detached());
        // Beides in einem Thread, damit zusammen höchstens fünf Abfragen pro Sekunde laufen. Abwechselnd, damit nichts verhungert.
        thread::spawn(move || loop {
            let start = Instant::now();
            let busy = match me.trade_step(&net) {
                None => false,
                Some(Ok(())) => {
                    me.lock().trade.error = None;
                    thread::sleep(Duration::from_millis(200).saturating_sub(start.elapsed()));
                    true
                }
                Some(Err(e)) => {
                    me.lock().trade.error = Some(e.text);
                    thread::sleep(Duration::from_secs(30));
                    true
                }
            };
            if !(busy && me.lock().trade.rushed()) {
                me.bid(&net.agent, &net.esi, busy);
            }
        });
        let (me, agent, esi) = (shared.clone(), eve.agent.clone(), eve.esi.clone());
        let (path, old) = (eve.path("markt.db"), eve.path("history.json"));
        thread::spawn(move || {
            let mut w = Worker::open(&me, &path);
            let _ = std::fs::remove_file(old); // Zwischenspeicher früherer Versionen
            loop {
                let wish = me.swap.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(s) = wish {
                    let _ = s.2.send(w.replace(&me, &path, &s));
                }
                me.step(&agent, &esi, &mut w);
            }
        });
        shared
    }

    /// Ein Schritt im Hintergrund: Preise erneuern oder eine Handelshistorie laden.
    fn step(&self, agent: &ureq::Agent, esi: &str, w: &mut Worker) {
        let (refresh, next) = {
            let mut m = self.lock();
            let active = now() - m.asked < 900.0;
            let refresh = active && now() - m.time > PRICE_AGE;
            (refresh, if refresh || !active { None } else { m.list_wanted.pop_front().or_else(|| m.sale_wanted.pop_front()).or_else(|| m.wanted.pop_front())
                .or_else(|| m.next_side())
                .or_else(|| m.whole_wanted.pop_front()) })
        };
        if w.batch.history.len() >= 40 || (next.is_none() && !refresh) {
            w.flush(self);
        }
        if refresh {
            match self.prices(agent, esi) {
                Ok(new) => {
                    let mut m = self.lock();
                    (m.books, m.area, m.adjusted, m.index, m.science, m.offers) = (new.books, new.area, new.adjusted, new.index, new.science, new.offers);
                    m.fresh.clear();
                    (m.time, m.error) = (now(), None);
                }
                Err(e) => {
                    self.lock().error = Some(e.text);
                    thread::sleep(Duration::from_secs(30));
                }
            }
        } else if let Some((hub, kind, full)) = next {
            let start = Instant::now();
            match get(agent, &format!("{esi}/markets/{}/history?type_id={kind}", HUBS[hub].1)) {
                Ok((rows, _)) => w.remember(self, (hub, kind), full, history(&rows)),
                Err(e) if e.status == 400 || e.status == 404 => w.remember(self, (hub, kind), full, vec![]),
                Err(e) => {
                    self.lock().error = Some(e.text);
                    thread::sleep(Duration::from_secs(30));
                }
            }
            thread::sleep(Duration::from_millis(230).saturating_sub(start.elapsed())); // höchstens rund 260 Abfragen pro Minute
        } else {
            thread::sleep(Duration::from_millis(300));
        }
    }

    fn prices(&self, agent: &ureq::Agent, esi: &str) -> Res<Prices> {
        let adjusted = list(&get(agent, &format!("{esi}/markets/prices"))?.0).iter()
            .map(|r| (int(&r["type_id"]), r["adjusted_price"].as_f64().unwrap_or(0.0))).collect();
        let systems = get(agent, &format!("{esi}/industry/systems"))?.0;
        let index = list(&systems).iter().filter_map(world::manufacturing).collect();
        let science = list(&systems).iter().filter_map(|s| Some((int(&s["solar_system_id"]), (world::index(s, "copying")?.1, world::index(s, "invention")?.1)))).collect();
        let mut jobs = vec![];
        let mut out = Prices { books: vec![HashMap::new(); HUBS.len()], area: vec![HashMap::new(); HUBS.len()], adjusted, index, science, offers: HashMap::new() };
        self.done.store(0, Ordering::Relaxed);
        self.total.store(0, Ordering::Relaxed);
        for (hub, (_, region, station)) in HUBS.iter().enumerate() {
            let (rows, pages) = get(agent, &format!("{esi}/markets/{region}/orders?order_type=sell&page=1"))?;
            collect(&mut out, hub, &rows, *station);
            jobs.extend((2..=pages).map(|p| (hub, p)));
        }
        self.total.store(jobs.len(), Ordering::Relaxed);
        let (next, result, failed) = (AtomicI64::new(0), Mutex::new(out), Mutex::new(None::<Error>));
        thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| while let Some((hub, page)) = jobs.get(next.fetch_add(1, Ordering::Relaxed) as usize) {
                    if failed.lock().unwrap().is_some() {
                        return;
                    }
                    let (_, region, station) = HUBS[*hub];
                    match get(agent, &format!("{esi}/markets/{region}/orders?order_type=sell&page={page}")) {
                        Ok((rows, _)) => collect(&mut result.lock().unwrap(), *hub, &rows, station),
                        Err(e) if e.status == 404 => {} // letzte Seite ist inzwischen weggefallen
                        Err(e) => *failed.lock().unwrap() = Some(e),
                    }
                    self.done.fetch_add(1, Ordering::Relaxed);
                });
            }
        });
        if let Some(e) = failed.into_inner().unwrap() {
            return Err(e);
        }
        let mut out = result.into_inner().unwrap();
        for book in out.books.iter_mut().chain(&mut out.area).flat_map(|b| b.values_mut()) {
            book.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Ok(out)
    }
}

struct Prices {
    books: Vec<HashMap<i64, Book>>,
    area: Vec<HashMap<i64, Book>>,
    adjusted: HashMap<i64, f64>,
    index: HashMap<i64, f64>,
    science: HashMap<i64, (f64, f64)>,
    offers: HashMap<i64, (f64, i64, usize)>,
}
/// Orders in der Hub-Station ins Orderbuch, dazu das günstigste Angebot der ganzen Region.
fn collect(out: &mut Prices, hub: usize, rows: &Value, station: i64) {
    for r in list(rows).iter().filter(|r| r["is_buy_order"] != true) {
        let (kind, price) = (int(&r["type_id"]), r["price"].as_f64().unwrap_or(f64::MAX));
        let order = (price, int(&r["volume_remain"]));
        out.area[hub].entry(kind).or_default().push(order);
        if int(&r["location_id"]) == station {
            out.books[hub].entry(kind).or_default().push(order);
        }
        let o = out.offers.entry(kind).or_insert((f64::MAX, 0, hub));
        if price < o.0 {
            *o = (price, int(&r["system_id"]), hub);
        }
    }
}

/// Datum (JJJJ-MM-TT) in Tage seit 1970.
pub fn days(date: &str) -> Option<i64> {
    let mut p = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some(y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + doy - 719468)
}

/// Tageshistorie von ESI, nach Datum sortiert.
fn history(rows: &Value) -> Vec<Day> {
    let f = |r: &Value, k: &str| r[k].as_f64().unwrap_or(0.0);
    let mut out: Vec<Day> = list(rows).iter().filter_map(|r| {
        Some(Day { date: days(r["date"].as_str()?)?, average: f(r, "average"), highest: f(r, "highest"),
                   lowest: f(r, "lowest"), volume: int(&r["volume"]), orders: int(&r["order_count"]) })
    }).collect();
    out.sort_by_key(|d| d.date);
    out
}

/// Die Datenbank und was noch zu schreiben ist. Gehört allein dem Hintergrund-Thread.
struct Worker {
    store: Option<Store>,
    batch: Batch,
    condensed: f64,
}
impl Worker {
    fn open(shared: &Shared, path: &std::path::Path) -> Worker {
        let (store, mut note) = Store::open(path);
        let loaded = store.as_ref().map(|s| s.load());
        let mut m = shared.lock();
        match loaded {
            Some(Ok(l)) => (m.history, m.since, m.forecast, m.snapped) = (l.stats, l.since, l.forecast, l.snapped),
            Some(Err(e)) => note = Some(format!("Die Marktdatenbank ist nicht lesbar: {e}")),
            None => {}
        }
        m.forecast_day = (now() / DAY) as i64;
        m.note = note;
        Worker { store, batch: Batch::default(), condensed: 0.0 }
    }
    /// Legt die bisherige Datenbank in den Ordner und öffnet die neue. Klappt das nicht, bleibt die alte.
    fn replace(&mut self, shared: &Shared, path: &Path, s: &Swap) -> Res<()> {
        self.flush(shared);
        self.store = None; // schließt die Datei, dabei verschwindet auch markt.db-wal
        let move_file = |a: &Path, b: &Path| (0..20).map(|i| {
            if i > 0 {
                thread::sleep(Duration::from_millis(250)); // ein Graf liest vielleicht gerade
            }
            std::fs::rename(a, b)
        }).find(|r| r.is_ok()).is_some();
        let kept = s.1.join("markt.db");
        let mut ok = !path.exists() || move_file(path, &kept);
        if ok {
            for end in ["-wal", "-shm"] {
                let rest = path.with_file_name(format!("markt.db{end}"));
                if rest.exists() {
                    ok &= move_file(&rest, &s.1.join(format!("markt.db{end}")));
                }
            }
            ok = ok && move_file(&s.0, path);
            if !ok && !path.exists() {
                for end in ["", "-wal", "-shm"] {
                    let _ = std::fs::rename(s.1.join(format!("markt.db{end}")), path.with_file_name(format!("markt.db{end}")));
                }
            }
        }
        *self = Worker::open(shared, path);
        if ok { Ok(()) } else { err(0, "Die Marktdatenbank ließ sich nicht austauschen. Es wurde nichts geändert.") }
    }
    fn remember(&mut self, shared: &Shared, key: Key, full: bool, days: Vec<Day>) {
        let old = self.store.as_ref().and_then(|s| s.forecasts(key).ok()).unwrap_or_default();
        let stats = Stats::new(&days, &old, now());
        self.batch.history.push(Fetched { key, full, at: stats.at, days });
        let mut m = shared.lock();
        m.history.insert(key, stats);
        m.error = None;
    }
    fn flush(&mut self, shared: &Shared) {
        {
            let mut m = shared.lock();
            self.batch.forecasts.append(&mut m.new_forecasts);
            self.batch.snapshots.append(&mut m.new_snapshots);
        }
        let batch = std::mem::take(&mut self.batch);
        let Some(store) = self.store.as_mut() else { return };
        let mut result = if batch.is_empty() { Ok(()) } else { store.write(&batch) };
        if result.is_ok() && now() - self.condensed > DAY {
            self.condensed = now();
            result = store.condense();
        }
        if let Err(e) = result {
            shared.lock().note = Some(format!("Die Marktdatenbank ließ sich nicht beschreiben: {e}"));
        }
    }
}

/// Kosten, um `need` Stück aus den Verkaufsorders zu kaufen. None, wenn es nicht genug gibt.
fn buy(book: Option<&Book>, mut need: i64) -> Option<f64> {
    let mut cost = 0.0;
    for (price, volume) in book? {
        let n = need.min(*volume);
        cost += price * n as f64;
        need -= n;
        if need == 0 {
            return Some(cost);
        }
    }
    None
}

/// Material für einen Job. Gerundet wird pro Job, jeder Lauf braucht mindestens ein Stück.
pub fn material(base: i64, runs: i64, me: i64, plant: f64) -> i64 {
    let exact = (base * runs) as f64 * (1.0 - me as f64 / 100.0) * (1.0 - plant);
    runs.max(((exact * 100.0).round() / 100.0).ceil() as i64)
}

struct Terms<'a> {
    index: f64,
    tax: f64,
    /// Bauort samt Rigs
    plant: (&'static str, f64, f64, f64),
    /// Kostenbonus ohne Rigs, für Kopieren und Invention
    bonus: f64,
    speed: f64,
    /// Verkaufssteuer je Hub
    sales: [f64; HUBS.len()],
    /// Maklergebühr je Hub und ob sie von Hand eingetragen ist
    /// Bis wann der Rabatt in Amarr eingerechnet ist
    deal: Option<String>,
    brokers: [f64; HUBS.len()],
    own: [bool; HUBS.len()],
    /// Transport je Hub in ISK pro m³
    freight: [f64; HUBS.len()],
    /// Hier darf verkauft werden
    markets: Vec<usize>,
    size: &'a HashMap<i64, f64>,
    share: f64,
    source: usize,
    /// Grenzen für einen Job
    max_material: Option<f64>,
    max_hours: Option<f64>,
    /// Kosten erfundener Kopien
    labs: Rc<Labs>,
}
impl Terms<'_> {
    fn job_rate(&self) -> f64 {
        self.index * (1.0 - self.plant.1) + self.tax + SCC
    }
    /// Maklergebühr und Verkaufssteuer zusammen
    fn fees(&self, hub: usize) -> f64 {
        self.brokers[hub] + self.sales[hub]
    }
    /// Transport für ein Stück
    fn haul(&self, hub: usize, kind: i64) -> f64 {
        self.freight[hub] * self.size.get(&kind).copied().unwrap_or(0.0)
    }
    /// Was von einem Stück als Verkaufsorder übrig bleibt
    fn net(&self, hub: usize, kind: i64, price: f64) -> f64 {
        price * (1.0 - self.fees(hub)) - self.haul(hub, kind)
    }
    /// Sekunden für einen Lauf
    fn seconds(&self, bp: &Value, te: i64) -> f64 {
        (bp["time"].as_f64().unwrap_or(0.0) * (1.0 - te as f64 / 100.0) * self.speed * (1.0 - self.plant.3)).max(1.0)
    }
    fn unlimited(&self) -> Terms<'_> {
        Terms { max_material: None, max_hours: None, markets: self.markets.clone(), labs: self.labs.clone(), deal: self.deal.clone(), ..*self }
    }
    fn costs(&self) -> Value {
        json!({"sales": self.sales, "deal": self.deal, "brokers": self.brokers, "own": self.own, "freight": self.freight, "markets": self.markets})
    }
}
#[cfg(test)]
impl<'a> Terms<'a> {
    /// Ohne Gebühren und Boni, Index 5 %
    fn plain(size: &'a HashMap<i64, f64>) -> Terms<'a> {
        Terms { index: 0.05, tax: 0.0025, plant: PLANTS[0], bonus: 0.0, speed: 1.0, sales: [0.0; HUBS.len()], deal: None, brokers: [0.0; HUBS.len()], own: [false; HUBS.len()], freight: [0.0; HUBS.len()],
                markets: (0..HUBS.len()).collect(), size, share: 0.1, source: 0, max_material: None, max_hours: None, labs: Rc::default() }
    }
}
#[derive(Clone, Copy)]
struct Print {
    me: i64,
    te: i64,
    /// Läufe einer Kopie, None bei Originalen
    runs: Option<i64>,
    owned: bool,
    /// Ende des Jobs, in dem er gerade steckt
    busy: Option<f64>,
    /// Station oder Struktur, 0 wenn unbekannt
    place: i64,
    /// Erwartete Kosten der Kopie pro Lauf, wenn sie aus einer Invention stammt
    extra: f64,
    origin: Origin,
}
struct Plan {
    runs: i64,
    units: f64,
    material: f64,
    job: f64,
    extra: f64,
    /// Nach Gebühren, vor dem Transport
    revenue: f64,
    haul: f64,
    profit: f64,
    per_day: f64,
}

impl Plan {
    fn margin(&self) -> f64 {
        self.profit / (self.material + self.job + self.extra + self.haul).max(0.01) * 100.0
    }
}

/// Höchste Zahl an Läufen für einen Blueprint, gegeben die sonst mögliche Zahl
type Cap<'a> = &'a dyn Fn(&Print, i64) -> i64;
/// Ein Job, der etwa einen Tag läuft, aber nicht mehr baut, als der Markt pro Tag abnimmt. None, wenn kein Lauf geht.
#[allow(clippy::too_many_arguments)]
fn plan(m: &Market, bp: &Value, p: &Print, t: &Terms, hub: usize, price: f64, volume: f64, cap: Option<Cap>) -> Option<Plan> {
    let amount = int(&bp["products"][0]["quantity"]).max(1);
    bp["time"].as_f64()?;
    let seconds = t.seconds(bp, p.te);
    let sellable = volume * t.share;
    if sellable <= 0.0 || price <= 0.0 {
        return None;
    }
    let mut runs = ((86400.0 / seconds).min(sellable / amount as f64) as i64).clamp(1, p.runs.unwrap_or(i64::MAX).max(1));
    if let Some(h) = t.max_hours {
        runs = runs.min((h * 3600.0 / seconds + 1e-9) as i64);
    }
    if let Some(cap) = cap.filter(|_| runs > 0) {
        runs = runs.min(cap(p, runs));
    }
    let cost = |runs: i64| -> Option<f64> {
        list(&bp["materials"]).iter().map(|x| buy(m.books[t.source].get(&int(&x["typeID"])), material(int(&x["quantity"]), runs, p.me, t.plant.2))).sum()
    };
    while runs > 0 && cost(runs).is_none() {
        runs /= 2;
    }
    if let Some(limit) = t.max_material.filter(|l| runs > 0 && cost(runs).is_some_and(|c| c > *l)) {
        runs = most(runs, |r| r == 0 || cost(r).is_some_and(|c| c <= limit));
    }
    if runs < 1 {
        return None;
    }
    batch(m, bp, p, t, hub, price, volume, &[runs])
}
/// Kosten und Gewinn für feste Läufe, aufgeteilt auf Jobs. None, wenn der Markt das Material nicht hergibt.
#[allow(clippy::too_many_arguments)]
fn batch(m: &Market, bp: &Value, p: &Print, t: &Terms, hub: usize, price: f64, volume: f64, split: &[i64]) -> Option<Plan> {
    let (amount, product, runs) = (int(&bp["products"][0]["quantity"]).max(1), int(&bp["products"][0]["typeID"]), split.iter().sum::<i64>());
    let (units, sellable, seconds) = ((runs * amount) as f64, volume * t.share, t.seconds(bp, p.te));
    let material = list(&bp["materials"]).iter().map(|x| {
        buy(m.books[t.source].get(&int(&x["typeID"])), split.iter().map(|r| material(int(&x["quantity"]), *r, p.me, t.plant.2)).sum())
    }).sum::<Option<f64>>()?;
    let job = value(m, bp) * runs as f64 * t.job_rate();
    let revenue = units * price * (1.0 - t.fees(hub));
    let (extra, haul) = (p.extra * runs as f64, units * t.haul(hub, product));
    let profit = revenue - material - job - extra - haul;
    let time = (runs as f64 * seconds / 86400.0).max(units / sellable);
    Some(Plan { runs, units, material, job, extra, revenue, haul, profit, per_day: profit / time.max(1.0) })
}

/// Rechengrundlagen aus Einstellungen und Skills. Dazu der Kostenindex, falls ein Bausystem gewählt ist.
fn terms<'a>(m: &Market, set: &Value, c: &Value, t: &'a Tables) -> (Terms<'a>, Option<f64>) {
    let skill = |id: i64| list(&c["skills"]["skills"]).iter().find(|s| int(&s["skill_id"]) == id)
        .map_or(0.0, |s| int(&s["active_skill_level"]) as f64);
    let index = set["system_id"].as_i64().map(|i| m.index.get(&i).copied().unwrap_or(0.0));
    // Dieselbe Rechnung wie im Station-Trading, mit Ansehen und Rabatt des Hubs
    let standing = |id: i64| list(&c["standings"]).iter().find(|s| int(&s["from_id"]) == id).and_then(|s| s["standing"].as_f64()).unwrap_or(0.0);
    let fees: [(f64, f64); HUBS.len()] = std::array::from_fn(|h| trade::rates(&|i| skill(i) as i64, &standing, h, options::deal(set, h, now())));
    let manual = |h: usize| set["brokers"][h].as_f64();
    (Terms {
        index: index.unwrap_or(GUESSED_INDEX),
        tax: set["tax"].as_f64().unwrap_or(0.25) / 100.0,
        plant: plant(set),
        bonus: PLANTS[int(&set["plant"]) as usize % PLANTS.len()].1,
        speed: (1.0 - 0.04 * skill(3380)) * (1.0 - 0.03 * skill(3388)),
        sales: fees.map(|f| f.1),
        deal: (options::deal(set, 1, now()) < 1.0).then(|| set["amarr_until"].as_str().unwrap_or("").to_string()),
        brokers: std::array::from_fn(|h| manual(h).map_or(fees[h].0, |b| b / 100.0)),
        own: std::array::from_fn(|h| manual(h).is_some()),
        freight: std::array::from_fn(|h| set["freight"][h].as_f64().unwrap_or(0.0)),
        markets: list(&set["markets"]).iter().map(|h| int(h) as usize % HUBS.len()).collect(),
        size: &t.size,
        share: set["share"].as_f64().unwrap_or(10.0) / 100.0,
        source: int(&set["source"]) as usize % HUBS.len(),
        max_material: set["max_material"].as_f64(),
        max_hours: set["max_hours"].as_f64(),
        labs: Rc::new(Labs::new(m, set, c, t)),
    }, index)
}

/// Vorsichtiger Verkaufspreis: der niedrigere Wert aus günstigster Order und tatsächlichem Durchschnitt.
fn quote(ask: Option<f64>, s: &Stats) -> f64 {
    ask.map_or(s.price, |a| if s.price > 0.0 { a.min(s.price) } else { a })
}

/// So viele Items empfiehlt „Ganzer Markt“ je Gruppe.
const TOP: usize = 10;
/// Für die Empfehlungen zählt ein Preis über dem Üblichen (Median der letzten 30 Tage) nur bis zum Üblichen.
fn cautious(price: f64, median: f64) -> f64 {
    if median > 0.0 { price.min(median) } else { price }
}
// Gruppen nach den Industrie-Tabellen in CCPs SDE. Alles andere, auch Frachter, geht in der normalen Fertigungsanlage.
/// Nur in der Capital Shipyard, die höchstens im Lowsec läuft: Dreadnoughts, Carrier, Rorqual, Force Auxiliaries.
const CAPITALS: [i64; 6] = [485, 547, 883, 1538, 4594, 5120];
/// Nur in der Supercapital Shipyard, die nur in eine Sotiyo passt: Titanen und Supercarrier.
const SUPERCAPITALS: [i64; 2] = [30, 659];
/// Warum ein Item am eingestellten Bauort nicht gebaut werden kann.
fn forbidden(group: i64, plant: i64, security: Option<f64>) -> Option<&'static str> {
    if SUPERCAPITALS.contains(&group) {
        return (plant != 3 || security.is_none_or(|s| s > 0.0)).then_some("nur in einer Sotiyo im Nullsec baubar");
    }
    if !CAPITALS.contains(&group) {
        return None;
    }
    match security {
        None => Some("nicht im Highsec baubar, dein Bausystem fehlt noch in den Einstellungen"),
        Some(s) if s >= 0.5 => Some("nicht im Highsec baubar"),
        _ if plant == 1 => Some("nicht in einer Raitaru baubar"),
        _ => None,
    }
}
/// Warum ein baubares Item trotz Gewinn keine Empfehlung ist. `safe`: vorsichtig gerechnet, None ohne verlässlichen Hub.
/// `least`: Mindestgewinn pro Tag und Mindestmarge in Prozent.
fn barred(job_known: bool, lab_known: bool, safe: Option<&Plan>, least: (f64, f64)) -> Option<&'static str> {
    match safe {
        _ if !job_known => Some("Jobkosten unbekannt"),
        _ if !lab_known => Some("Kosten der Invention unbekannt"),
        None => Some("Verlässlichkeit niedrig"),
        Some(p) if p.profit <= 0.0 => Some("beim üblichen Preis kein Gewinn"),
        Some(p) if p.per_day < least.0 => Some("unter deinem Mindestgewinn"),
        Some(p) if p.margin() < least.1 => Some("unter deiner Mindestmarge"),
        _ => None,
    }
}
fn least(set: &Value) -> (f64, f64) {
    (set["min_day"].as_f64().unwrap_or(0.0), set["min_margin"].as_f64().unwrap_or(0.0))
}

/// Rechenwert von CCP für einen Lauf, Grundlage der Jobkosten. 0, wenn CCP keinen liefert.
fn value(m: &Market, bp: &Value) -> f64 {
    list(&bp["materials"]).iter()
        .map(|x| int(&x["quantity"]) as f64 * m.adjusted.get(&int(&x["typeID"])).copied().unwrap_or(0.0)).sum()
}

/// Ein Hub mit dem passendsten Blueprint und dem Ergebnis.
struct Pick<'p> {
    hub: usize,
    print: &'p Print,
    plan: Plan,
    price: f64,
    volume: f64,
}
/// Alle Hubs für ein Produkt durchgerechnet. Vorschläge und ganzer Markt nutzen dieselbe Rechnung.
#[derive(Default)]
struct Choice<'p> {
    best: Option<Pick<'p>>,
    /// Dasselbe vorsichtig gerechnet: höchstens der übliche Preis und nur Hubs mit verlässlichen Zahlen. Dazu der aktuelle Preis.
    safe: Option<(Pick<'p>, f64)>,
    /// Hub, Preis, Verkäufe, Gewinn pro Stück und pro Tag
    hubs: Vec<(usize, f64, f64, f64, f64)>,
    /// Hubs ohne Verkaufszahlen, an denen es sich beim aktuellen Preis lohnen könnte, mit dieser Hoffnung
    open: Vec<(usize, f64)>,
    /// Hubs mit Verkaufszahlen: Abrufzeit, unkorrigierter Preis und Menge
    known: Vec<(usize, f64, f64, f64)>,
}
fn choose<'p>(m: &Market, bp: &Value, product: i64, variants: &'p [Print], terms: &Terms, cap: Option<Cap>) -> Choice<'p> {
    let mut out = Choice::default();
    for &hub in &terms.markets {
        let ask = m.books[hub].get(&product).and_then(|b| b.first()).map(|o| o.0);
        let Some(s) = m.history.get(&(hub, product)) else {
            let hope = ask.and_then(|a| variants.iter().filter_map(|p| plan(m, bp, p, terms, hub, a, 1e9, cap))
                .map(|x| x.per_day).max_by(f64::total_cmp)).unwrap_or(0.0);
            if hope > 0.0 {
                out.open.push((hub, hope));
            }
            continue;
        };
        let price = quote(ask, s);
        out.known.push((hub, s.at, price, s.volume));
        let (price, volume) = (price * s.price_factor, s.volume * s.volume_factor);
        let choose = |price: f64| variants.iter().filter_map(|p| Some((p, plan(m, bp, p, terms, hub, price, volume, cap)?)))
            .max_by(|a, b| a.1.per_day.total_cmp(&b.1.per_day));
        let usual = cautious(price, s.median);
        if let Some((print, plan)) = choose(usual).filter(|_| s.confidence() != "niedrig") {
            if out.safe.as_ref().is_none_or(|b| plan.per_day > b.0.plan.per_day) {
                out.safe = Some((Pick { hub, print, plan, price: usual, volume }, price));
            }
        }
        if let Some((print, plan)) = choose(price) {
            out.hubs.push((hub, price, volume, plan.profit / plan.units, plan.per_day));
            if out.best.as_ref().is_none_or(|b| plan.per_day > b.plan.per_day) {
                out.best = Some(Pick { hub, print, plan, price, volume });
            }
        }
    }
    out
}

/// Eigene Blueprints. Gerechnet wird mit einem freien. Nur wenn alle in Benutzung sind, bleibt ein belegter stehen.
/// Zu Kopien aus einer Invention gehören deren Kosten je Lauf.
fn own_prints(m: &Market, t: &Tables, terms: &Terms, c: &Value, jobs: &Value, near: &dyn Fn(i64) -> bool) -> HashMap<i64, Vec<Print>> {
    let mut prints: HashMap<i64, Vec<Print>> = HashMap::new();
    let (busy, root, mut known) = (industry::busy(jobs), crate::eve::root(c), HashMap::new());
    for b in list(&c["blueprints"]) {
        let (id, me, te) = (int(&b["type_id"]), int(&b["material_efficiency"]), int(&b["time_efficiency"]));
        let runs = (int(&b["quantity"]) == -2).then(|| int(&b["runs"]));
        let (extra, origin) = *known.entry((id, me, te, runs)).or_insert_with(|| terms.labs.copy(m, t, terms, id, me, te, runs));
        prints.entry(id).or_default().push(Print {
            me, te, runs, owned: true,
            busy: busy.get(&int(&b["item_id"])).copied(), place: root(int(&b["location_id"])), extra, origin });
    }
    for v in prints.values_mut().filter(|v| v.iter().any(|p| p.busy.is_none())) {
        v.retain(|p| p.busy.is_none());
    }
    // Bei Gleichstand gewinnt später der letzte, also einer vor Ort.
    for v in prints.values_mut() {
        v.sort_by_key(|p| near(p.place));
    }
    prints
}

/// Was eine Ergebniszeile außer der Rechnung braucht.
struct Frame<'a> {
    m: &'a Market,
    t: &'a Tables,
    terms: &'a Terms<'a>,
    places: &'a Value,
    system: Option<&'a str>,
    depot: &'a Depot,
    /// Was der Bauplan braucht
    works: &'a lists::Works,
    work: BTreeMap<i64, industry::Work>,
    /// Was die eigenen Planeten pro Tag liefern
    planets: HashMap<i64, f64>,
}
impl<'a> Frame<'a> {
    /// Freies Material für diesen Blueprint. Was andere Einträge im Bauplan brauchen, ist schon vergeben.
    fn free(&self, blueprint: i64, kind: i64) -> i64 {
        (self.depot.have(kind) - self.works.others(blueprint, kind)).max(0)
    }
    /// Eine Zeile mit allen Angaben für die Oberfläche.
    fn row(&self, id: i64, bp: &Value, p: &Pick, hubs: &[(usize, f64, f64, f64, f64)]) -> Value {
        let (m, t, x, product) = (self.m, self.t, &p.plan, int(&bp["products"][0]["typeID"]));
        let need: Vec<Value> = list(&bp["materials"]).iter().map(|q| {
            let (k, n) = (int(&q["typeID"]), material(int(&q["quantity"]), x.runs, p.print.me, self.terms.plant.2));
            let free = self.free(id, k);
            let have = free.min(n);
            let cost = buy(m.books[self.terms.source].get(&k), n);
            let usual = m.history.get(&(self.terms.source, k));
            let high = cost.and_then(|c| usual?.too_high(c / n as f64));
            json!({"id": k, "name": t.name(k), "need": n, "have": have, "free": free, "cost": cost, "high": high, "planet": self.planets.get(&k),
                "part": self.depot.maker.contains_key(&k), "finished": self.depot.from_finished(k, have, self.works.others(id, k)), "away": self.depot.away.get(&k)})
        }).collect();
        let s = &m.history[&(p.hub, product)];
        let ask = m.books[p.hub].get(&product).and_then(|b| b.first()).map(|o| o.0);
        json!({"ask": ask, "high": ask.and_then(|a| s.too_high(a)), "trend": s.trend, "swing": s.swing, "days": s.days,
            "checked": s.checked, "price_factor": s.price_factor, "volume_factor": s.volume_factor, "confidence": s.confidence(),
            "busy": p.print.busy, "work": self.work.get(&product).map(|w| w.json()), "id": product, "blueprint": id, "job_known": value(m, bp) > 0.0,
            "name": t.name(product), "hub": HUBS[p.hub].0, "price": p.price, "volume": p.volume, "runs": x.runs, "units": x.units,
            "material": x.material, "job": x.job, "extra": x.extra, "origin": p.print.origin.json(t), "revenue": x.revenue, "haul": x.haul, "time": x.runs as f64 * self.terms.seconds(bp, p.print.te), "profit": x.profit, "per_day": x.per_day,
            "margin": x.margin(), "owned": p.print.owned, "me": p.print.me, "te": p.print.te, "copy": p.print.runs.is_some(),
            "place": (p.print.owned && !near(self.places, self.system, p.print.place)).then(|| place(self.places, p.print.place)),
            "hubs": hubs.iter().map(|h| json!({"hub": HUBS[h.0].0, "price": h.1, "volume": h.2, "unit": h.3, "per_day": h.4})).collect::<Vec<_>>(),
            "materials": need, "missing": need.iter().filter(|n| int(&n["have"]) < int(&n["need"])).count()})
    }
}
fn place(places: &Value, i: i64) -> String {
    places[i.to_string()].as_str().map_or_else(|| format!("Struktur {i}"), String::from)
}
/// Orte in EVE beginnen mit dem Namen des Systems.
fn near(places: &Value, system: Option<&str>, i: i64) -> bool {
    system.is_some_and(|s| place(places, i).starts_with(&format!("{s} ")))
}
fn levels(c: &Value) -> HashMap<i64, i64> {
    list(&c["skills"]["skills"]).iter().map(|s| (int(&s["skill_id"]), int(&s["active_skill_level"]))).collect()
}
impl Market {
    /// Neuer Tag: Prognosen dürfen wieder festgehalten werden.
    fn today(&mut self) -> i64 {
        let today = (now() / DAY) as i64;
        if self.forecast_day != today {
            self.forecast_day = today;
            self.forecast.clear();
        }
        today
    }
    fn forecast(&mut self, mut new: Vec<(Key, Forecast)>) {
        if !new.is_empty() {
            let today = self.forecast_day;
            self.since.get_or_insert(today);
            self.forecast.extend(new.iter().map(|f| f.0));
            self.new_forecasts.append(&mut new);
        }
    }
}

/// Bester Hub für laufenden Verkauf: höchster vorsichtiger Preis dort, wo der Markt die Menge pro Tag abnimmt.
struct Sale {
    hub: usize,
    /// Höchstens der übliche Preis
    price: f64,
    /// Nach Maklergebühr, Verkaufssteuer und Transport
    net: f64,
    median: f64,
    /// Aktueller Preis ohne die Grenze nach oben
    now: f64,
    /// Nimmt der Markt die Menge beim eingestellten Marktanteil ab?
    enough: bool,
}
fn outlet(m: &Market, t: &Terms, kind: i64, per_day: f64) -> Option<Sale> {
    let all = t.markets.iter().filter_map(|&hub| {
        let s = m.history.get(&(hub, kind))?;
        let now = quote(m.books[hub].get(&kind).and_then(|b| b.first()).map(|o| o.0), s) * s.price_factor;
        let (price, sold) = (cautious(now, s.median), s.volume * s.volume_factor * t.share);
        (price > 0.0 && sold > 0.0).then(|| (sold, Sale { hub, price, net: t.net(hub, kind, price), median: s.median, now, enough: sold >= per_day && s.confidence() != "niedrig" }))
    }).collect::<Vec<_>>();
    if all.iter().any(|s| s.1.enough) {
        all.into_iter().map(|s| s.1).filter(|s| s.enough).max_by(|a, b| a.net.total_cmp(&b.net))
    } else {
        all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1)
    }
}
impl Market {
    /// Fehlende oder alte Verkaufszahlen für diese Items vormerken. Gibt zurück, wie viele ganz fehlen.
    fn want(&mut self, who: String, kinds: impl Iterator<Item = i64>, markets: &[usize], load: bool) -> usize {
        let mut open: Vec<(bool, usize, i64)> = vec![];
        for kind in kinds {
            for hub in markets.iter().copied().filter(|h| self.books[*h].contains_key(&kind)) {
                let s = self.history.get(&(hub, kind));
                if s.is_none_or(|s| now() - s.at > HISTORY_AGE) {
                    open.push((s.is_some(), hub, kind));
                }
            }
        }
        open.sort_by_key(|o| o.0);
        if load {
            self.side_wanted.insert(who, open.iter().map(|o| (o.1, o.2, true)).collect());
        }
        open.iter().filter(|o| !o.0).count()
    }
    /// Der nächste Wunsch nach den eigenen Listen. Mehrere Charaktere wünschen sich oft dasselbe, geholt wird es nur einmal.
    fn next_side(&mut self) -> Option<(usize, i64, bool)> {
        let Market { side_wanted, history, .. } = self;
        side_wanted.values_mut().find_map(|w| loop {
            let k = w.pop_front()?;
            if history.get(&(k.0, k.1)).is_none_or(|s| now() - s.at > HISTORY_AGE) {
                return Some(k);
            }
        })
    }
}

/// Fremde Verkaufszahlen und Material werden nur bei Vorschlägen mit Gewinn gebraucht. So viele Zeilen gehen an die Oberfläche.
const ROWS: usize = 300;

/// Vorschläge: nur was sich jetzt bauen lässt, mit eigenem Blueprint, Skills und dem Material, das da ist.
pub fn advice(eve: &mut Eve, shared: &Shared) -> Res<Value> {
    let side = (!eve.is_main()).then(|| eve.card());
    if side.as_ref().is_some_and(|c| c["full"] != true) {
        return Ok(json!({"allowed": false}));
    }
    let c = multi::character(eve)?;
    eve.load_tables()?;
    let (set, jobs) = (settings(eve), eve.jobs()?);
    // Der Bauplan gehört dem Hauptcharakter. Seine Orte sind schon bekannt, die der anderen vielleicht noch nicht.
    let (places, plan_file) = if side.is_none() { (eve.load("places-v2.json"), plan::open(eve, &c, &jobs)?) } else {
        (json!(eve.places(crate::eve::stock(&c, false).into_keys().map(|k| k.0).collect()).unwrap_or_default()), Value::Null)
    };
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let own = planets::supply(eve);
    let depot = Depot::new(eve, &c, &set, &jobs, &places)?;
    let tables = eve.tables.as_ref().unwrap();
    let Tables { tradable, blueprints, .. } = tables;

    let mut m = shared.lock();
    m.asked = now();
    let today = m.today();
    let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
    if m.books.is_empty() {
        return Ok(json!({"state": "prices", "progress": progress, "error": m.error, "settings": set}));
    }
    let (terms, index) = terms(&m, &set, &c, tables);
    let free_terms = terms.unlimited();
    let prints = own_prints(&m, tables, &terms, &c, &jobs, &|i| near(&places, set["system"].as_str(), i));
    let shelf = lists::Shelf::new(&c, &jobs, &plan_file, &site);
    let works = lists::Works::new(&plan_file, &shelf, &jobs, tables, &m, &terms, &depot, &site, &set, &|k| depot.have(k), true);

    let (mut wanted, mut seen) = (vec![], HashSet::new());
    let mut extra: HashSet<Key> = HashSet::new();
    let (mut checked, mut no_skill) = (0, 0);
    // Baubar mit Gewinn, davon empfohlen, erst nach dem Bau von Vorprodukten baubar, nur mit Einkauf baubar
    let (mut rows, mut top, mut first, mut short) = (vec![], vec![], vec![], vec![]);
    let (mut left_out, mut weak) = (BTreeMap::<&str, i64>::new(), BTreeMap::<&str, i64>::new());
    let (mut forecasts, mut watched): (Vec<(Key, Forecast)>, HashSet<Key>) = Default::default();
    let frame = Frame { m: &m, t: tables, terms: &terms, places: &places, system: set["system"].as_str(), depot: &depot, works: &works, work: industry::work(tables, &jobs, industry::stand(&c), now()), planets: own };
    let (least, stocked) = (least(&set), set["material"] != "buy");
    for (id, all) in &prints {
        let Some(bp) = blueprints.get(id) else { continue };
        let product = int(&bp["products"][0]["typeID"]);
        if !tradable.contains(&product) {
            continue;
        }
        let skilled = site.skilled(bp);
        checked += 1;
        no_skill += !skilled as i64;
        let any = choose(&m, bp, product, all, &free_terms, None);
        if skilled {
            // Historie nur laden, wenn es sich beim aktuellen Preis überhaupt lohnen könnte.
            for (hub, hope) in &any.open {
                if seen.insert((*hub, product)) {
                    wanted.push((false, -hope, *hub, product));
                }
            }
            for &(hub, at, price, volume) in &any.known {
                if now() - at > HISTORY_AGE && seen.insert((hub, product)) {
                    wanted.push((false, 0.0, hub, product));
                }
                // Festgehalten wird immer die unkorrigierte Prognose, gerechnet mit der korrigierten.
                if price > 0.0 && volume > 0.0 && !m.forecast.contains(&(hub, product)) {
                    forecasts.push(((hub, product), Forecast { date: today, price, volume }));
                }
            }
        }
        if any.best.as_ref().is_none_or(|b| b.plan.profit <= 0.0) {
            continue;
        }
        if !skilled {
            *left_out.entry("Skill fehlt").or_default() += 1;
            continue;
        }
        for q in list(&bp["materials"]) {
            let t = int(&q["typeID"]);
            watched.insert((terms.source, t));
            if m.history.get(&(terms.source, t)).is_none_or(|s| now() - s.at > HISTORY_AGE) && seen.insert((terms.source, t)) {
                wanted.push((true, 0.0, terms.source, t)); // erst nach den eigenen Produkten
                extra.insert((terms.source, t));
            }
        }
        watched.extend((0..HUBS.len()).map(|h| (h, product)));

        // Was gerade gar nicht geht, zählt nur in der Zeile darunter
        if let Some(why) = site.blocked(tables, product, all, frame.work.contains_key(&product)) {
            *left_out.entry(why).or_default() += 1;
            continue;
        }
        let usable: Vec<Print> = all.iter().filter(|p| site.usable(p)).copied().collect();
        let gains = |c: &Choice| c.best.as_ref().is_some_and(|b| b.plan.profit > 0.0);
        let full = choose(&m, bp, product, &usable, &terms, None);
        if !gains(&full) {
            if gains(&choose(&m, bp, product, &usable, &free_terms, None)) {
                *left_out.entry("über deinen Grenzen für Material oder Bauzeit").or_default() += 1;
            }
            continue;
        }
        let known = value(&m, bp) > 0.0;
        let bar = |c: &Choice| barred(known, c.safe.as_ref().is_none_or(|s| s.0.print.origin != Origin::Missing), c.safe.as_ref().map(|s| &s.0.plan), least);
        let careful = |c: &Choice| {
            let (safe, current) = c.safe.as_ref().unwrap();
            let mut v = frame.row(*id, bp, safe, &c.hubs);
            if *current > safe.price {
                if let Some(c) = plan(&m, bp, safe.print, &terms, safe.hub, *current, safe.volume, Some(&|_, n| n.min(safe.plan.runs))) {
                    v["now"] = json!({"price": current, "profit": c.profit, "per_day": c.per_day, "margin": c.margin()});
                }
            }
            (safe.plan.per_day, v)
        };
        let free = |k: i64| frame.free(*id, k);
        // Mit dem, was laufende Jobs und der Bauplan noch liefern
        let later = |k: i64| (depot.have(k) + if depot.maker.contains_key(&k) { works.coming(k) } else { 0 } - works.others(*id, k)).max(0);
        let cap = |p: &Print, hi: i64| runs_from(bp, p.me, terms.plant.2, hi, &free);
        let found = if stocked { choose(&m, bp, product, &usable, &terms, Some(&cap)) } else { Choice::default() };
        let found = if !stocked { full } else if gains(&found) { found } else {
            // Es fehlt nur Material. Lässt es sich aus dem Bestand selbst herstellen, ohne einzukaufen?
            let by_hand = |p: &Print, hi: i64| most(hi, |r| lists::parts(bp, p.me, r, &shelf, tables, &terms, &depot, &site, &later).is_some());
            let made = choose(&m, bp, product, &usable, &terms, Some(&by_hand));
            if gains(&made) && bar(&made).is_none() {
                let (day, mut v) = careful(&made);
                let pick = &made.safe.as_ref().unwrap().0;
                let steps = lists::parts(bp, pick.print.me, pick.plan.runs, &shelf, tables, &terms, &depot, &site, &later).unwrap_or_default();
                v["steps"] = steps.iter().map(|s| s.json(tables)).collect();
                first.push((day, v));
            } else if bar(&full).is_none() {
                short.push(careful(&full));
            }
            continue;
        };
        let best = found.best.as_ref().unwrap();
        let mut v = frame.row(*id, bp, best, &found.hubs);
        match bar(&found) {
            Some(why) => {
                *weak.entry(why).or_default() += 1;
                v["barred"] = json!(why);
            }
            None => top.push(careful(&found)),
        }
        rows.push((best.plan.per_day, v));
    }
    let sorted = |mut l: Vec<(f64, Value)>, n: usize| {
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        l.truncate(n);
        l.into_iter().map(|r| r.1).collect::<Vec<_>>()
    };
    let (found, short_count, first_count) = (rows.len(), short.len(), first.len());
    let mut top = sorted(top, int(&set["top"]).max(1) as usize);
    if stocked {
        share(&mut top);
    }
    let (rows, first, short) = (sorted(rows, 1000), sorted(first, ROWS), sorted(short, ROWS));
    drop(frame);
    let costs = terms.costs();
    let rate = terms.index;
    wanted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let queue = wanted.iter().map(|w| (w.2, w.3, !w.0 || extra.contains(&(w.2, w.3)))).collect();
    match &side {
        Some(_) => drop(m.side_wanted.insert(eve.queue("advice"), queue)),
        None => m.wanted = queue,
    }
    m.forecast(forecasts);
    let time = m.time as i64;
    for k in watched {
        if m.snapped.get(&k).is_some_and(|t| time - t < 3600) {
            continue;
        }
        let Some(b) = m.books[k.0].get(&k.1).filter(|b| !b.is_empty()) else { continue };
        let snap = Snapshot { time, low: b[0].0, offered: b.iter().map(|o| o.1).sum(), orders: b.len() as i64 };
        m.snapped.insert(k, time);
        m.new_snapshots.push((k, snap));
    }
    let (tested, off) = m.history.values().fold((0, 0.0), |(n, e), s| (n + s.checked, e + s.error));
    let db = json!({"since": m.since.map(|d| d * DAY as i64), "checked": tested, "note": m.note,
                    "error": (tested > 0).then(|| off / tested as f64)});
    let hidden: Vec<Value> = list(&set["hidden"]).iter().map(|i| json!({"id": i, "name": tables.name(int(i))})).collect();
    Ok(json!({
        "allowed": true, "state": if wanted.is_empty() { "ready" } else { "history" }, "open": wanted.len(), "error": m.error,
        "db": db, "progress": progress, "time": m.time, "settings": set, "checked": checked, "no_skill": no_skill, "hidden": hidden,
        "top": top, "rows": rows, "found": found, "left_out": left_out, "weak": weak, "stores": depot.json(),
        "first": first, "first_count": first_count, "short": short, "short_count": short_count,
        "index": rate, "guessed": index.is_none(), "costs": costs}))
}
/// Jede Zeile rechnet für sich. Reicht ein Material nicht für alle gezeigten zusammen, steht das bei diesen dabei.
fn share(rows: &mut [Value]) {
    let mut sum: HashMap<i64, (i64, i64, usize)> = HashMap::new();
    for x in rows.iter().flat_map(|r| list(&r["materials"])) {
        let s = sum.entry(int(&x["id"])).or_default();
        *s = (s.0 + int(&x["need"]), s.1.max(int(&x["free"])), s.2 + 1);
    }
    for r in rows {
        let names: Vec<Value> = list(&r["materials"]).iter().filter(|x| { let s = sum[&int(&x["id"])]; s.2 > 1 && s.0 > s.1 }).map(|x| x["name"].clone()).collect();
        r["shares"] = json!(names);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        assert_eq!(material(100, 3, 10, 0.0), 270);
        assert_eq!(material(1, 100, 10, 0.0), 100);
        assert_eq!(material(33, 1, 10, 0.01), 30); // 29,403
    }
    #[test]
    fn dates_and_history() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2024-02-29"), Some(19782));
        assert_eq!(days("2026-12-29"), Some(20816));
        let old = history(&json!([{"date": "2020-01-02", "volume": 9, "average": 5}, {"date": "2020-01-01", "volume": 1, "average": 5}]));
        assert!(old[0].date < old[1].date);
        let s = Stats::new(&old, &[], now());
        assert_eq!((s.volume, s.price), (0.0, 0.0));
    }
    #[test]
    fn order_book() {
        let b = vec![(1.0, 10), (2.0, 10)];
        assert_eq!(buy(Some(&b), 15), Some(20.0));
        assert_eq!(buy(Some(&b), 21), None);
        assert_eq!(buy(None, 1), None);
    }
    #[test]
    fn recommendations() {
        assert_eq!((cautious(120.0, 100.0), cautious(80.0, 100.0), cautious(80.0, 0.0)), (100.0, 80.0, 80.0));
        let p = |profit: f64| Plan { runs: 1, units: 1.0, material: 90.0, job: 10.0, extra: 0.0, revenue: 0.0, haul: 0.0, profit, per_day: profit };
        let barred = |known, profit: Option<f64>, least| super::barred(known, true, profit.map(p).as_ref(), least);
        assert_eq!(barred(true, Some(5.0), (0.0, 0.0)), None);
        assert_eq!(barred(false, Some(5.0), (0.0, 0.0)), Some("Jobkosten unbekannt"));
        assert_eq!(barred(true, None, (0.0, 0.0)), Some("Verlässlichkeit niedrig"));
        assert_eq!(barred(true, Some(0.0), (0.0, 0.0)), Some("beim üblichen Preis kein Gewinn"));
        assert_eq!((barred(true, Some(5.0), (5.1, 0.0)), barred(true, Some(5.0), (5.0, 0.0))), (Some("unter deinem Mindestgewinn"), None));
        assert_eq!((barred(true, Some(5.0), (0.0, 5.1)), barred(true, Some(5.0), (0.0, 5.0))), (Some("unter deiner Mindestmarge"), None));
    }
    #[test]
    fn building_sites() {
        // Fregatte und Frachter gehen überall
        assert_eq!((forbidden(25, 0, Some(1.0)), forbidden(513, 0, Some(0.9)), forbidden(25, 0, None)), (None, None, None));
        // Dreadnought: Highsec nie, Lowsec in Station oder Azbel, nicht in der Raitaru
        assert!(forbidden(485, 0, Some(0.5)).is_some() && forbidden(485, 2, Some(0.9)).is_some() && forbidden(485, 0, None).is_some());
        assert!(forbidden(485, 0, Some(0.4)).is_none() && forbidden(485, 2, Some(-0.3)).is_none() && forbidden(485, 1, Some(0.4)).is_some());
        assert!(forbidden(30, 3, Some(-0.2)).is_none() && forbidden(30, 3, Some(0.3)).is_some() && forbidden(659, 0, Some(-0.2)).is_some());
    }
    #[test]
    fn whole_job() {
        // 100 Einheiten zu 5 ISK, 1 Produkt zu 1000 ISK, 1 Lauf dauert 8640 s, also 10 Läufe pro Tag.
        let mut m = Market { books: vec![HashMap::new(); 5], ..Default::default() };
        m.books[0].insert(34, vec![(5.0, 1_000_000)]);
        m.adjusted.insert(34, 4.0);
        let bp = json!({"time": 8640, "materials": [{"typeID": 34, "quantity": 100}], "products": [{"typeID": 1, "quantity": 1}]});
        let size = HashMap::from([(1, 2.0)]);
        let t = Terms { brokers: [0.05; 5], sales: [0.05; 5], ..Terms::plain(&size) };
        let p = Print { me: 10, te: 0, runs: None, owned: true, busy: None, place: 0, extra: 0.0, origin: Origin::Plain };
        let plan = |p: &Print, t: &Terms, hub, volume, cap: Option<Cap>| super::plan(&m, &bp, p, t, hub, 1000.0, volume, cap);
        // Material 900 * 5 = 4500, Job 400 * 10 * 0,0925 = 370, Erlös 10 * 900 = 9000
        let x = plan(&p, &t, 0, 1e6, None).unwrap();
        assert_eq!(x.runs, 10);
        assert!((x.profit - 4130.0).abs() < 0.01 && (x.per_day - 4130.0).abs() < 0.01);
        // Markt nimmt nur 0,5 Stück pro Tag ab: ein Lauf, Gewinn auf zwei Tage verteilt.
        let y = plan(&p, &t, 0, 5.0, None).unwrap();
        assert_eq!(y.runs, 1);
        assert!((y.per_day - y.profit / 2.0).abs() < 0.01);
        // Eine Kopie mit 3 Läufen begrenzt den Job.
        assert_eq!(plan(&Print { runs: Some(3), ..p }, &t, 0, 1e6, None).unwrap().runs, 3);
        assert!(plan(&p, &t, 0, 0.0, None).is_none());
        // Rigs, Transport und eigene Maklergebühr von Hand: Raitaru mit 1 % Material und 15 % Zeit, dazu Rigs mit 4, 20 und 10 %.
        // Zeit je Lauf 8640 * 0,85 * 0,8 = 5875,2 s, also 14 Läufe. Material 1400 * 0,9 * 0,99 * 0,96 = 1197,504, also 1198 zu 5 = 5990.
        // Job 400 * 14 * (0,05 * 0,97 * 0,9 + 0,0025 + 0,04) = 482,44. Erlös in Hub 1: 14.000 * (1 - 0,02 - 0,05) = 13.020.
        // Transport 14 Stück * 2 m³ * 30 ISK = 840. Bleiben 5707,56.
        let r = Terms { plant: plant(&json!({"plant": 1, "rig_me": 4, "rig_te": 20, "rig_cost": 10})), brokers: [0.05, 0.02, 0.05, 0.05, 0.05], freight: [0.0, 30.0, 0.0, 0.0, 0.0], ..t.unlimited() };
        let x = plan(&p, &r, 1, 1e6, None).unwrap();
        assert_eq!((x.runs, x.material), (14, 5990.0));
        assert!((x.job - 482.44).abs() < 1e-6 && (x.revenue - 13020.0).abs() < 1e-6 && x.haul == 840.0 && (x.profit - 5707.56).abs() < 1e-6, "{}", x.profit);
        // Halbe Steuer nur in Hub 1
        let half = Terms { sales: [0.05, 0.025, 0.05, 0.05, 0.05], ..r.unlimited() };
        assert!((plan(&p, &half, 1, 1e6, None).unwrap().profit - 5707.56 - 350.0).abs() < 1e-6 && half.net(0, 1, 1000.0) == r.net(0, 1, 1000.0));
        assert!((r.net(1, 1, 1000.0) - 870.0).abs() < 1e-9 && r.net(0, 1, 1000.0) == 900.0);
        // Grenzen: 5 Stunden sind 2 Läufe zu 8640 s, 1000 ISK reichen für 2 Läufe zu je 450
        let limit = |max_hours, max_material| plan(&p, &Terms { max_hours, max_material, markets: vec![], ..t.unlimited() }, 0, 1e6, None).map(|x| (x.runs, x.material));
        assert_eq!([limit(Some(5.0), None), limit(None, Some(1000.0)), limit(Some(2.0), None), limit(None, Some(449.0)), limit(Some(2.4), Some(450.0))],
                   [Some((2, 900.0)), Some((2, 900.0)), None, None, Some((1, 450.0))]);
        // Das Material reicht nur für 4 Läufe, gar nicht, oder für alles
        let stock = |n: i64| plan(&p, &t, 0, 1e6, Some(&|p, hi| runs_from(&bp, p.me, 0.0, hi, &|_| n))).map(|x| (x.runs, x.material));
        assert_eq!([stock(449), stock(89), stock(1_000_000)], [Some((4, 1800.0)), None, Some((10, 4500.0))]);
    }
}
