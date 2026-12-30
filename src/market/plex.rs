//! „PLEX“: Bestand, Lage des Preises und Rechner für ein Item, das es an allen Orten zum selben Markt gibt.
//! PLEX hat eine eigene Marktregion. Den PLEX-Tresor zeigt CCP nicht, deshalb zählt das Tool ab einem eingetragenen
//! Bestand mit, was laut Wallet gekauft und verkauft wurde. Es rechnet und zeigt nur, Orders stellt es nicht.
use super::sale::{dump, Bid};
use super::trade::{Order, Trader};
use super::*;
use crate::eve::moment;
use crate::ledger::{Deal, Ledger};

pub const KIND: i64 = 44992;
pub const REGION: i64 = 19000001;
const STATE: &str = "plex.json";
const DAYS: &str = "plexdays.json";
/// So viele Einträge von Hand, Käufe und Verkäufe und Tage passen höchstens hinein.
const ENTRIES: usize = 500;
const MOVES: usize = 50_000;
const LONGEST: usize = 20_000;
/// So viele Meldungen bleiben.
const NOTES: usize = 30;
/// Größte Menge und größter Preis
const MOST: i64 = 100_000_000;
const DEAR: f64 = 1e9;
/// Erst wenn der Preis so weit zurück ist, meldet sich eine Grenze wieder.
const BACK: f64 = 0.01;
/// Unteres und oberes Viertel der Spanne aus so vielen Tagen
const WINDOW: usize = 90;
const LOW: f64 = 0.25;
/// Haltedauern der Prüfung in Tagen
const HOLD: [usize; 3] = [30, 91, 182];
/// So oft muss eine Lage getrennt vorgekommen sein, damit die Prüfung etwas sagt.
const SPELLS: usize = 3;
/// Spielerstrukturen haben sehr große Nummern.
const PLAYER: i64 = 100_000_000;
/// So viele Preisstufen gehen an den Rechner der Oberfläche.
const LEVELS: usize = 150;

// --- Bestand ---
/// Eintrag von Hand: Anfangsbestand, neuer Gesamtbestand oder eine Änderung
#[derive(Clone, Debug)]
struct Entry {
    at: i64,
    /// Änderung statt neuem Gesamtbestand
    add: bool,
    count: i64,
    price: Option<f64>,
}
/// Kauf oder Verkauf laut Wallet. `fee`: Maklergebühr, beim Verkauf auch die Steuer
#[derive(Clone, Debug)]
struct Move {
    at: i64,
    buy: bool,
    count: i64,
    price: f64,
    fee: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Stock {
    count: i64,
    /// Stück mit bekanntem Einkauf und was sie zusammen gekostet haben
    known: f64,
    cost: f64,
    /// Gewinn aus Verkäufen seit dem Eintragen, nur für Stück mit bekanntem Einkauf
    gain: f64,
}
impl Stock {
    fn average(&self) -> Option<f64> {
        (self.known >= 0.5).then(|| self.cost / self.known)
    }
    fn put(&mut self, n: i64, price: Option<f64>) {
        self.count += n;
        if let Some(p) = price {
            (self.known, self.cost) = (self.known + n as f64, self.cost + n as f64 * p);
        }
    }
    /// Was weggeht, kostet den Durchschnitt. Antwort: Stück mit bekanntem Einkauf und ihre Kosten
    fn take(&mut self, n: i64) -> (f64, f64) {
        let share = if self.count > 0 { (n as f64 / self.count as f64).min(1.0) } else { 1.0 };
        let gone = (self.known * share, self.cost * share);
        self.count -= n;
        (self.known, self.cost) = (self.known - gone.0, self.cost - gone.1);
        gone
    }
}
/// Rechnet den Bestand der Reihe nach aus. Was vor dem ersten Eintrag war, zählt nicht. Dazu der Bestand nach jedem Schritt.
fn walk(entries: &[Entry], moves: &[Move]) -> Option<(Stock, Vec<i64>, Vec<i64>)> {
    let start = entries.first()?.at;
    let mut steps: Vec<(i64, bool, usize)> = entries.iter().enumerate().map(|(i, e)| (e.at, false, i)).collect();
    steps.extend(moves.iter().enumerate().filter(|(_, m)| m.at > start).map(|(i, m)| (m.at, true, i)));
    steps.sort();
    let (mut s, mut a, mut b) = (Stock::default(), vec![0; entries.len()], vec![0; moves.len()]);
    for (_, trade, i) in steps {
        if trade {
            let m = &moves[i];
            if m.buy {
                s.put(m.count, Some(m.price + m.fee / m.count.max(1) as f64));
            } else {
                let (known, cost) = s.take(m.count);
                s.gain += (m.price - m.fee / m.count.max(1) as f64) * known - cost;
            }
            b[i] = s.count;
            continue;
        }
        let e = &entries[i];
        match (e.add, e.price) {
            (true, p) if e.count >= 0 => s.put(e.count, p),
            (true, _) => {
                s.take(-e.count);
            }
            // Neuer Gesamtbestand mit Durchschnittspreis: Beides gilt ab jetzt.
            (false, Some(p)) => (s.count, s.known, s.cost) = (e.count, e.count as f64, e.count as f64 * p),
            (false, None) if e.count <= s.count => {
                s.take(s.count - e.count);
            }
            (false, None) => s.count = e.count,
        }
        a[i] = s.count;
    }
    Some((s, a, b))
}

fn entries(v: &Value) -> Vec<Entry> {
    list(&v["entries"]).iter().map(|e| Entry { at: int(&e["at"]), add: e["kind"] == "add", count: int(&e["count"]), price: e["price"].as_f64() }).collect()
}
/// Käufe und Verkäufe: [Nummer, Kauf, Zeit, Stück, Preis, Gebühr]
fn moves(v: &Value) -> Vec<Move> {
    list(&v["moves"]).iter().map(|m| Move { at: int(&m[2]), buy: m[1] == true, count: int(&m[3]), price: m[4].as_f64().unwrap_or(0.0), fee: m[5].as_f64().unwrap_or(0.0) }).collect()
}
fn state(eve: &Eve) -> Value {
    let v = eve.load(STATE);
    let or = |k: &str, d: Value| if v[k].is_null() { d } else { v[k].clone() };
    json!({"entries": or("entries", json!([])), "moves": or("moves", json!([])), "keep": v["keep"], "below": v["below"], "above": v["above"], "who": v["who"], "hub": or("hub", json!(0)),
           "told": or("told", json!({})), "notes": or("notes", json!([]))})
}
/// Prüft den gespeicherten Stand aus einer Sicherung.
pub fn clean(v: &Value) -> Option<Value> {
    let whole = |v: &Value, a: i64, b: i64| v.as_i64().filter(|n| (a..=b).contains(n));
    let money = |v: &Value| if v.is_null() { Some(None) } else { v.as_f64().filter(|p| (0.0..=1e15).contains(p)).map(Some) };
    let time = |v: &Value| whole(v, 0, 1 << 40);
    let e: Option<Vec<Value>> = v["entries"].as_array().filter(|a| a.len() <= ENTRIES)?.iter().map(|e| {
        let kind = e["kind"].as_str().filter(|k| ["set", "add"].contains(k))?;
        let note = e["note"].as_str().filter(|s| s.chars().count() <= 200 && !s.contains(char::is_control))?;
        Some(json!({"at": time(&e["at"])?, "kind": kind, "count": whole(&e["count"], if kind == "add" { -MOST } else { 0 }, MOST)?, "price": money(&e["price"])?, "note": note}))
    }).collect();
    let m: Option<Vec<Value>> = v["moves"].as_array().filter(|a| a.len() <= MOVES)?.iter()
        .map(|m| Some(json!([whole(&m[0], 0, i64::MAX)?, m[1].as_bool()?, time(&m[2])?, whole(&m[3], 1, 1 << 40)?, money(&m[4])??, money(&m[5])??]))).collect();
    let keep = if v["keep"].is_null() { None } else { Some(whole(&v["keep"], 0, MOST)?) };
    // Meldungen gehören zum Rechner, auf dem sie entstanden sind.
    Some(json!({"entries": e?, "moves": m?, "keep": keep, "below": money(&v["below"])?, "above": money(&v["above"])?, "who": v["who"].as_i64(), "hub": whole(&v["hub"], 0, HUBS.len() as i64 - 1)?, "told": {}, "notes": []}))
}
/// Prüft gesammelte Tageswerte aus einer Sicherung.
pub fn clean_days(v: &Value) -> Option<Value> {
    let rows: Option<Vec<Value>> = v["rows"].as_array().filter(|a| a.len() <= LONGEST)?.iter()
        .map(|r| r.as_array().filter(|r| r.len() == 6 && r[0].is_i64() && r.iter().all(|x| x.as_f64().is_some_and(|x| (0.0..1e18).contains(&x)))).map(|r| json!(r))).collect();
    Some(json!({"next": 0, "rows": rows?}))
}
/// Ergänzt die gesammelten Tage. Neue Werte für denselben Tag gelten.
pub fn merge(old: &Value, new: &Value) -> Value {
    let days: BTreeMap<i64, &Value> = list(&old["rows"]).iter().chain(list(&new["rows"])).map(|r| (int(&r[0]), r)).collect();
    json!({"next": new["next"], "rows": days.into_values().collect::<Vec<_>>()})
}

/// Übernimmt Käufe und Verkäufe aller Charaktere, jede Nummer nur einmal. Eine genauere Gebühr ersetzt die geschätzte.
fn collect_moves(eve: &Eve, s: &mut Value) {
    let (Some(start), path) = (s["entries"][0]["at"].as_i64(), eve.path(wallet::BOOK)) else { return };
    let Some(book) = path.exists().then(|| Ledger::open(&path).ok()).flatten() else { return };
    let mut have: HashMap<(i64, bool), usize> = list(&s["moves"]).iter().enumerate().map(|(i, m)| ((int(&m[0]), m[1] == true), i)).collect();
    let mut rows = list(&s["moves"]).to_vec();
    for e in eve.everyone() {
        let who = int(&e.card()["id"]);
        let deals: Vec<Deal> = book.deals(who).unwrap_or_default().into_iter().filter(|d| d.kind == KIND && d.at > start).collect();
        if deals.is_empty() {
            continue;
        }
        let fees = book.fees(who).unwrap_or_default();
        let t = Trader::load(&e);
        for d in deals {
            let row = json!([d.id, d.buy, d.at, d.count, d.price, cost(&d, &fees, t.rates(d.place))]);
            match have.get(&(d.id, d.buy)) {
                Some(i) => rows[*i] = row,
                None if rows.len() < MOVES => {
                    have.insert((d.id, d.buy), rows.len());
                    rows.push(row);
                }
                None => {}
            }
        }
    }
    s["moves"] = json!(rows);
}
/// Gebühren eines Kaufs oder Verkaufs: laut Journal, sonst nach den heutigen Sätzen. Ohne erkannte Order gab es keine Maklergebühr.
fn cost(d: &Deal, fees: &HashMap<i64, f64>, (broker, tax): (f64, f64)) -> f64 {
    let made = d.order.map_or(0.0, |o| fees.get(&o).map_or(d.value() * broker, |f| f * d.count as f64));
    made + if d.buy { 0.0 } else { d.tax.unwrap_or(d.value() * tax) }
}

/// Was CCP zeigt: PLEX im Item-Hangar und in offenen Orders je Charakter
#[derive(Default)]
struct Seen {
    hangar: i64,
    selling: i64,
    buying: i64,
    /// Charaktere, bei denen ein Zugriff fehlt: Name und was fehlt
    missing: Vec<Value>,
    orders: Vec<(usize, Value)>,
}
fn seen(all: &[Eve]) -> Seen {
    let mut out = Seen::default();
    for (i, e) in all.iter().enumerate() {
        let c = e.card();
        let lacks: Vec<&str> = ["wallet", "orders", "assets"].into_iter().filter(|k| c["expired"] == true || c[*k] != true).collect();
        if !lacks.is_empty() {
            out.missing.push(json!({"id": c["id"], "name": c["name"], "lacks": lacks}));
        }
        let o = e.load("orders.json");
        let rows: Vec<Value> = list(&o["rows"]).iter().filter(|r| o["id"] == c["id"] && c["orders"] == true && int(&r["type_id"]) == KIND && r["is_corporation"] != true).cloned().collect();
        let sum = |buy: bool| rows.iter().filter(|r| (r["is_buy_order"] == true) == buy).map(|r| int(&r["volume_remain"])).sum::<i64>();
        out.selling += sum(false);
        out.buying += sum(true);
        // `holding` zählt Verkaufsorders mit
        if c["assets"] == true {
            out.hangar += (wallet::holding(e, &c["id"]).and_then(|h| h.get(&KIND).copied()).unwrap_or(0) - sum(false)).max(0);
        }
        out.orders.extend(rows.into_iter().map(|r| (i, r)));
    }
    out
}

// --- Markt ---
/// Orders am PLEX-Markt ohne die eigenen, beste zuerst. `open`: nur solche, die sicher zu erreichen sind
struct Side {
    all: Vec<Bid>,
    open: Vec<Bid>,
}
fn side(rows: &[Order], buy: bool, mine: &HashSet<i64>, open: &dyn Fn(i64) -> bool) -> Side {
    let mut l: Vec<&Order> = rows.iter().filter(|o| o.buy == buy && o.left > 0 && !mine.contains(&o.id)).collect();
    l.sort_by(|a, b| if buy { b.price.total_cmp(&a.price) } else { a.price.total_cmp(&b.price) });
    let row = |o: &&Order| (o.price, o.left, o.least);
    Side { all: l.iter().map(row).collect(), open: l.iter().filter(|o| open(o.place)).map(row).collect() }
}
/// Kauft sofort: (Stück, Kosten)
fn grab(asks: &[Bid], count: i64) -> (i64, f64) {
    let (mut left, mut isk) = (count, 0.0);
    for (price, volume, _) in asks {
        let n = left.min(*volume);
        isk += price * n as f64;
        left -= n;
    }
    (count - left, isk)
}
/// Günstigstes Angebot, soweit schon geladen
pub(super) fn ask(m: &Market) -> Option<f64> {
    m.trade.pair(REGION, KIND)?.2.iter().filter(|o| !o.buy && o.place < PLAYER).map(|o| o.price).min_by(f64::total_cmp)
}
/// Tageswerte: höchstens einmal nach jeder Erneuerung bei CCP laden und für immer behalten, denn CCP zeigt nur gut ein Jahr.
fn days_of(eve: &Eve) -> (Vec<Day>, Option<String>) {
    let mut d = eve.load(DAYS);
    let mut error = None;
    if d["next"].as_f64().is_none_or(|n| n <= now()) {
        match get(&eve.agent, &format!("{}/markets/{REGION}/history?type_id={KIND}", eve.esi)) {
            Ok((rows, _)) => {
                let new = history(&rows);
                let today = (now() / DAY) as i64;
                let last = new.last().map_or(0, |d| d.date);
                // CCP rechnet die Tage gegen 11 Uhr EVE-Zeit ab.
                let eleven = today as f64 * DAY + 11.2 * 3600.0;
                let next = if last >= today - 1 { eleven + DAY } else if now() < eleven { eleven } else { now() + 3600.0 };
                let rows: Vec<Value> = new.iter().map(|d| json!([d.date, d.average, d.highest, d.lowest, d.volume, d.orders])).collect();
                d = merge(&d, &json!({"next": next, "rows": rows}));
            }
            Err(e) => {
                error = Some(e.text);
                d["next"] = json!(now() + 300.0);
            }
        }
        let _ = eve.save(DAYS, &d);
    }
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    (list(&d["rows"]).iter().map(|r| Day { date: int(&r[0]), average: f(&r[1]), highest: f(&r[2]), lowest: f(&r[3]), volume: f(&r[4]) as i64, orders: f(&r[5]) as i64 }).collect(), error)
}

// --- Lage ---
/// Wo der letzte Tagespreis in der Spanne der Tage davor liegt: 0 ganz unten, 1 ganz oben
fn spot(p: &[f64]) -> Option<f64> {
    let (lo, hi) = (p.iter().copied().min_by(f64::total_cmp)?, p.iter().copied().max_by(f64::total_cmp)?);
    (hi > lo).then(|| (p[p.len() - 1] - lo) / (hi - lo))
}
fn mean(l: &[f64]) -> Option<f64> {
    (!l.is_empty()).then(|| l.iter().sum::<f64>() / l.len() as f64)
}
/// Wie es nach Tagen in dieser Lage weiterging, gegen alle Tage: Tage, getrennte Zeiträume und mittlere Änderung je Haltedauer
struct Past {
    days: usize,
    spells: usize,
    after: [Option<f64>; 3],
}
fn past(p: &[f64], fits: &dyn Fn(f64) -> bool) -> Past {
    let hits: Vec<usize> = (WINDOW - 1..p.len()).filter(|i| spot(&p[i + 1 - WINDOW..=*i]).is_some_and(fits)).collect();
    // Tage kurz hintereinander sind ein und dieselbe Lage.
    let spells = usize::from(!hits.is_empty()) + hits.windows(2).filter(|w| w[1] - w[0] > 14).count();
    Past { days: hits.len(), spells, after: HOLD.map(|h| mean(&hits.iter().filter(|i| *i + h < p.len()).map(|i| p[i + h] / p[*i] - 1.0).collect::<Vec<_>>())) }
}
/// Taugt die Regel? Sie muss in jeder Haltedauer besser gewesen sein als einfach halten, und das nicht nur ein- oder zweimal.
fn sound(low: &Past, high: &Past, all: &Past) -> bool {
    low.spells >= SPELLS && high.spells >= SPELLS && (0..HOLD.len()).all(|i| matches!((low.after[i], high.after[i], all.after[i]), (Some(l), Some(h), Some(a)) if l > a && h < a))
}
fn position(days: &[Day], today: i64) -> Value {
    let Some(last) = days.last() else { return Value::Null };
    let of = |n: i64| -> Vec<&Day> { days.iter().filter(|d| d.date > today - n - 1).collect() };
    let span = |n: i64| {
        let l: Vec<f64> = of(n).iter().map(|d| d.average).collect();
        let s = spot(&l)?;
        // Ein Jahr heißt nur so, wenn auch genug Tage da sind.
        (l.len() as i64 >= n * 3 / 4).then(|| json!({"days": n, "low": l.iter().copied().min_by(f64::total_cmp), "high": l.iter().copied().max_by(f64::total_cmp), "spot": s, "average": mean(&l)}))
    };
    let p: Vec<f64> = days.iter().map(|d| d.average).collect();
    let (low, high, all) = (past(&p, &|s| s <= LOW), past(&p, &|s| s >= 1.0 - LOW), past(&p, &|_| true));
    let now_at = p.len().checked_sub(WINDOW).and_then(|i| spot(&p[i..]));
    let month: Vec<f64> = of(30).iter().map(|d| d.average).collect();
    let week: Vec<f64> = of(7).iter().map(|d| d.average).collect();
    let trend = mean(&week).zip(mean(&month)).map(|(w, m)| w / m - 1.0);
    let quarter: Vec<f64> = of(90).iter().map(|d| d.average).collect();
    let swing = mean(&quarter).map(|m| (mean(&quarter.iter().map(|x| (x - m).powi(2)).collect::<Vec<_>>()).unwrap_or(0.0)).sqrt() / m);
    let spans = [30, 90, 365].map(span);
    let show = |x: &Past| json!({"days": x.days, "spells": x.spells, "after": x.after});
    json!({"date": last.date, "price": last.average, "spans": spans, "where": now_at.map(|s| if s <= LOW { "low" } else if s >= 1.0 - LOW { "high" } else { "middle" }),
        "trend": trend, "swing": swing, "volume": mean(&of(30).iter().map(|d| d.volume as f64).collect::<Vec<_>>()),
        "test": {"sound": sound(&low, &high, &all), "from": days[0].date, "hold": HOLD, "low": show(&low), "high": show(&high), "all": show(&all), "least": SPELLS}})
}

// --- Meldungen ---
/// Was die Meldungen auslöst
struct Look {
    /// Tresor und Hangar zusammen, None ohne eingetragenen Bestand
    free: Option<i64>,
    odd: bool,
    ask: Option<f64>,
    bid: Option<f64>,
}
/// Meldet jede Unterschreitung und jede Grenze einmal, bis sie wieder verlassen ist. Antwort: neue Meldungen
fn alarm(s: &mut Value, l: &Look, fill: &dyn Fn(i64) -> Value) -> usize {
    let mut new = vec![];
    let mut flag = |told: &mut Value, k: &str, on: bool, off: bool, note: Value| {
        if on && told[k] != true {
            told[k] = json!(true);
            new.push(note);
        } else if off {
            told[k] = json!(false);
        }
    };
    let keep = s["keep"].as_i64().filter(|k| *k > 0);
    let mut told = s["told"].take();
    let short = keep.zip(l.free).map_or(0, |(k, f)| k - f);
    flag(&mut told, "short", short > 0, short <= 0, json!({"kind": "plexshort", "missing": short, "keep": keep, "fill": if short > 0 { fill(short) } else { Value::Null }}));
    flag(&mut told, "odd", l.odd, !l.odd, json!({"kind": "plexodd"}));
    let (below, above) = (s["below"].as_f64(), s["above"].as_f64());
    let (cheap, dear) = (l.ask.zip(below), l.bid.zip(above));
    // Ohne Preis bleibt alles, wie es ist.
    flag(&mut told, "below", cheap.is_some_and(|(a, b)| a <= b), below.is_none() || cheap.is_some_and(|(a, b)| a > b * (1.0 + BACK)), json!({"kind": "plexlow", "price": l.ask, "limit": below}));
    flag(&mut told, "above", dear.is_some_and(|(b, a)| b >= a), above.is_none() || dear.is_some_and(|(b, a)| b < a * (1.0 - BACK)), json!({"kind": "plexhigh", "price": l.bid, "limit": above}));
    s["told"] = told;
    let n = new.len();
    let notes = s["notes"].as_array_mut().unwrap();
    let mut id = notes.iter().map(|x| int(&x["id"])).max().unwrap_or(0);
    for mut x in new {
        id += 1;
        (x["id"], x["at"], x["read"], x["who"]) = (json!(id), json!(now() as i64), json!(false), json!(0));
        notes.push(x);
    }
    let over = notes.len().saturating_sub(NOTES);
    notes.drain(..over);
    n
}

/// Alles, was Seite und Meldungen gemeinsam brauchen
struct Desk {
    s: Value,
    all: Vec<Eve>,
    seen: Seen,
    stock: Option<(Stock, Vec<i64>, Vec<i64>)>,
    bids: Side,
    asks: Side,
    rows: Vec<Order>,
    stand: Option<f64>,
    error: Option<String>,
    /// Bessere Orders in Strukturen, zu denen kein Zugang bekannt ist, je Seite
    closed: [Option<(f64, String)>; 2],
    places: Value,
}
impl Desk {
    fn open(eve: &Eve, shared: &Shared) -> Desk {
        let all = eve.everyone();
        let mut s = state(eve);
        let before = s.clone();
        for e in &all {
            let c = e.card();
            if c["expired"] != true {
                if c["orders"] == true { let _ = e.orders(); }
                if c["assets"] == true && c["main"] != true { let _ = e.stock(); }
            }
        }
        collect_moves(eve, &mut s);
        let seen = seen(&all);
        let stock = walk(&entries(&s), &moves(&s));
        let mut error = None;
        if let Err(e) = trade::fresh(eve, shared, REGION, KIND) {
            error = Some(e.text);
        }
        let pair = shared.lock().trade.pair(REGION, KIND).cloned();
        let (stand, rows) = pair.map_or((None, vec![]), |p| (Some(p.1), p.2));
        let mine: HashSet<i64> = seen.orders.iter().map(|o| int(&o.1["order_id"])).collect();
        // Nur die Strukturen nachschlagen, deren Orders besser sind als die beste in einer Station, und auch davon höchstens drei je Seite.
        let mut ask: BTreeSet<i64> = seen.orders.iter().map(|o| int(&o.1["location_id"])).collect();
        for buy in [true, false] {
            let station = side(&rows, buy, &mine, &|p| p < PLAYER).open.first().map(|o| o.0);
            let mut better: Vec<&Order> = rows.iter().filter(|o| o.buy == buy && o.place >= PLAYER && !mine.contains(&o.id) && station.is_none_or(|s| if buy { o.price > s } else { o.price < s })).collect();
            better.sort_by(|a, b| if buy { b.price.total_cmp(&a.price) } else { a.price.total_cmp(&b.price) });
            let mut few: Vec<i64> = vec![];
            for o in better {
                if few.len() < 3 && !few.contains(&o.place) {
                    few.push(o.place);
                }
            }
            ask.extend(few);
        }
        let places = Value::Object(eve.places(ask).unwrap_or_default());
        let open = |p: i64| p < PLAYER || places[p.to_string()].as_str().is_some_and(|n| !n.starts_with("Struktur "));
        let (bids, asks) = (side(&rows, true, &mine, &open), side(&rows, false, &mine, &open));
        let hidden = |x: &Side, buy: bool| {
            let best = x.all.first()?.0;
            if x.open.first().is_some_and(|o| o.0 == best) { return None; }
            let o = rows.iter().find(|o| o.buy == buy && o.price == best && !mine.contains(&o.id) && !open(o.place))?;
            Some((best, place(&places, o.place)))
        };
        let closed = [hidden(&bids, true), hidden(&asks, false)];
        let mut d = Desk { s, all, seen, stock, bids, asks, rows, stand, error, closed, places };
        d.alarm();
        if d.s != before {
            let _ = eve.save(STATE, &d.s);
        }
        d
    }
    fn count(&self) -> Option<i64> {
        self.stock.as_ref().map(|s| s.0.count)
    }
    /// Weniger als nichts oder weniger, als sichtbar daliegt
    fn odd(&self) -> bool {
        self.count().is_some_and(|c| c < 0 || c < self.seen.hangar + self.seen.selling)
    }
    /// Kosten zum Auffüllen: mit einer Kauforder und sofort, ohne Maklergebühr
    fn fill(&self, n: i64) -> Value {
        let (got, isk) = grab(&self.asks.open, n);
        json!({"order": self.price(true).map(|p| p.0 * n as f64), "now": (got == n).then_some(isk)})
    }
    fn alarm(&mut self) {
        let l = Look { free: self.count().map(|c| c - self.seen.selling), odd: self.odd(), ask: self.asks.open.first().map(|o| o.0), bid: self.bids.open.first().map(|o| o.0) };
        let mut s = self.s.take();
        alarm(&mut s, &l, &|n| self.fill(n));
        self.s = s;
    }
    /// Preis für eine neue Order: eine Stufe besser als die beste fremde. Liegt ein eigener Charakter vorn, derselbe wie er.
    fn price(&self, buy: bool) -> Option<(f64, Option<String>)> {
        let names: HashMap<i64, String> = self.seen.orders.iter().map(|(i, o)| (int(&o["order_id"]), self.all[*i].card()["name"].as_str().unwrap_or("?").to_string())).collect();
        let lines: Vec<tip::Line> = self.rows.iter().filter(|o| o.buy == buy && o.left > 0).map(|o| (o.price, o.issued, names.get(&o.id).cloned())).collect();
        tip::step(&lines, buy).map(|t| (t.price, t.own))
    }
}
/// Lohnt sich ein Blick? Nur wer Bestand oder Grenzen eingetragen hat, bekommt Meldungen.
fn used(s: &Value) -> bool {
    !list(&s["entries"]).is_empty() || !s["below"].is_null() || !s["above"].is_null()
}
/// Im Hintergrund: Tageswerte sammeln, Käufe und Verkäufe übernehmen und Grenzen prüfen
pub fn background(eve: &Eve, shared: &Shared) {
    if eve.everyone().is_empty() {
        return;
    }
    let _ = days_of(eve);
    notes(eve, shared);
}
/// Meldungen für das gemeinsame Postfach, vorher auf den neuesten Stand gebracht
pub(super) fn notes(eve: &Eve, shared: &Shared) -> Vec<Value> {
    if !used(&state(eve)) {
        return list(&state(eve)["notes"]).to_vec();
    }
    list(&Desk::open(eve, shared).s["notes"]).to_vec()
}
pub(super) fn read(eve: &Eve, ids: Option<&[i64]>, read: bool) -> Res<()> {
    let mut s = state(eve);
    for n in s["notes"].as_array_mut().unwrap() {
        if ids.is_none_or(|l| l.contains(&int(&n["id"]))) {
            n["read"] = json!(read);
        }
    }
    eve.save(STATE, &s)
}

// --- Anzeige ---
pub fn view(eve: &mut Eve, shared: &Shared) -> Res<Value> {
    if eve.everyone().is_empty() {
        return err(401, "Du bist nicht angemeldet.");
    }
    eve.load_tables()?;
    let (days, late) = days_of(eve);
    let d = Desk::open(eve, shared);
    shared.lock().asked = now();
    let traders: Vec<Trader> = d.all.iter().map(Trader::load).collect();
    let hub = int(&d.s["hub"]).clamp(0, HUBS.len() as i64 - 1) as usize;
    let me = d.all.iter().position(|e| e.card()["id"] == d.s["who"])
        .or_else(|| traders.iter().position(|t| list(&t.card["roles"]).contains(&json!("trade")))).unwrap_or(0);
    let fees: Vec<Value> = traders.iter().map(|t| json!({"who": t.card["id"], "name": t.card["name"], "sure": t.sure(), "hubs": HUBS.map(|h| { let r = t.rates(h.2); [r.0, r.1] })})).collect();
    let set = settings(eve);
    let deal: Vec<bool> = (0..HUBS.len()).map(|h| options::deal(&set, h, now()) < 1.0).collect();
    let (broker, tax) = traders[me].rates(HUBS[hub].2);

    let (buy, sell) = (d.price(true), d.price(false));
    let keep = d.s["keep"].as_i64().unwrap_or(0);
    let stock = d.stock.as_ref().map(|(s, after, moved)| {
        let (vault, free) = (s.count - d.seen.hangar - d.seen.selling, s.count - d.seen.selling);
        let average = s.average();
        // So viel müsste ein Stück bringen, damit nach Gebühren nichts verloren geht. Aufgerundet auf einen erlaubten Preis.
        let even = |cut: f64| average.map(|a| { let p = a / (1.0 - cut); let v = trade::valid(p); if v + 1e-6 < p { trade::above(v) } else { v } });
        let quick = dump(&d.bids.open, s.count.max(0));
        let mut log: Vec<Value> = list(&d.s["entries"]).iter().zip(after).enumerate().map(|(i, (e, n))| json!({"at": e["at"], "kind": if i == 0 { "start" } else { e["kind"].as_str().unwrap_or("set") }, "count": e["count"], "price": e["price"], "note": e["note"], "after": n})).collect();
        let start = int(&d.s["entries"][0]["at"]);
        log.extend(list(&d.s["moves"]).iter().zip(moved).filter(|(m, _)| int(&m[2]) > start).map(|(m, n)| json!({"at": m[2], "kind": if m[1] == true { "buy" } else { "sell" }, "count": m[3], "price": m[4], "after": n})));
        log.sort_by_key(|l| std::cmp::Reverse(int(&l["at"])));
        let steps = log.len();
        log.truncate(50);
        json!({"count": s.count, "hangar": d.seen.hangar, "selling": d.seen.selling, "vault": vault, "free": free, "spare": (free - keep).max(0), "odd": d.odd(), "average": average, "known": s.known.round() as i64, "gain": s.gain,
            "even": {"order": even(broker + tax), "now": even(tax)},
            "worth": {"order": sell.as_ref().map(|p| p.0 * s.count.max(0) as f64 * (1.0 - broker - tax)), "now": (quick.0 == s.count).then_some(quick.1 * (1.0 - tax)), "sold": quick.0},
            "log": log, "steps": steps, "since": start})
    });
    let short = d.s["keep"].as_i64().zip(d.count()).map(|(k, c)| k - (c - d.seen.selling)).filter(|n| *n > 0);

    let short = short.map(|n| {
        let mut fill = d.fill(n);
        fill["order"] = json!(fill["order"].as_f64().map(|v| v * (1.0 + broker)));
        json!({"count": n, "fill": fill})
    });

    let mut out = vec![];
    for (i, o) in &d.seen.orders {
        let (is_buy, price, left, at) = (o["is_buy_order"] == true, o["price"].as_f64().unwrap_or(0.0), int(&o["volume_remain"]), int(&o["location_id"]));
        let best = (if is_buy { &d.bids } else { &d.asks }).all.first().map(|x| x.0);
        let beaten = best.is_some_and(|b| if is_buy { b > price } else { b < price });
        let next = if is_buy { &buy } else { &sell };
        let live = d.rows.iter().find(|x| x.id == int(&o["order_id"]));
        let issued = moment(&o["issued"]).unwrap_or(0.0);
        let t = &traders[*i];
        out.push(json!({"id": o["order_id"], "who": t.card["id"], "name": t.card["name"], "buy": is_buy, "price": price, "left": left, "total": o["volume_total"], "place": place(&d.places, at),
            "gone": d.stand.is_some_and(|s| live.is_none() && s > issued), "state": if beaten { "beaten" } else { "first" }, "best": best, "ends": issued + int(&o["duration"]) as f64 * DAY,
            "new": next.as_ref().filter(|_| beaten).map(|n| n.0), "own": next.as_ref().filter(|_| beaten).and_then(|n| n.1.clone()), "cost": next.as_ref().filter(|_| beaten).map(|n| t.change(at, n.0 * left as f64, price * left as f64))}));
    }
    out.sort_by_key(|o| (o["state"] != "beaten", o["buy"] != true, int(&o["id"])));

    // Eigene Käufe und Verkäufe für den Verlauf, auch von vor dem Eintragen
    let mut points: BTreeMap<(i64, bool), Value> = list(&d.s["moves"]).iter().map(|m| ((int(&m[0]), m[1] == true), json!([m[2], m[1], m[3], m[4]]))).collect();
    if let Some(l) = eve.path(wallet::BOOK).exists().then(|| Ledger::open(&eve.path(wallet::BOOK)).ok()).flatten() {
        for t in &traders {
            for x in l.deals(int(&t.card["id"])).unwrap_or_default().iter().filter(|x| x.kind == KIND) {
                points.insert((x.id, x.buy), json!([x.at, x.buy, x.count, x.price]));
            }
        }
    }
    // Eigenes Kontingent: der Bestand zum Durchschnittspreis und offene Kauforders zählen dagegen.
    let budget = budget::plex(eve).map(|limit| {
        let stock = d.stock.as_ref().map_or(0.0, |s| s.0.average().unwrap_or(0.0) * s.0.known);
        let blind = d.stock.as_ref().map_or(0, |s| (s.0.count - s.0.known.round() as i64).max(0));
        let orders: f64 = d.seen.orders.iter().filter(|o| o.1["is_buy_order"] == true).map(|o| budget::value(&o.1)).sum::<f64>() + 0.0;
        let balance = d.all.iter().zip(&traders).filter(|(_, t)| t.card["wallet"] == true).map(|(e, t)| wallet::balance(e, &t.card)).try_fold(0.0, |a, b| b.map(|b| a + b)).filter(|_| traders.iter().all(|t| t.card["wallet"] == true));
        let left = limit - stock - orders;
        json!({"limit": limit, "stock": stock, "orders": orders, "blind": blind, "over": (-left).max(0.0), "free": balance.map_or(left, |b| left.min(b)).max(0.0), "balance": balance, "short": balance.is_some_and(|b| b < left)})
    });
    let today = (now() / DAY) as i64;
    let levels = |s: &Side| s.open.iter().take(LEVELS).map(|b| json!([b.0, b.1, b.2])).collect::<Vec<_>>();
    let tip = |p: &Option<(f64, Option<String>)>| p.as_ref().map(|p| json!({"price": p.0, "own": p.1}));
    Ok(json!({"id": KIND, "region": REGION, "time": d.stand, "error": d.error.or(late), "hubs": HUBS.map(|h| h.0), "hub": hub, "who": traders[me].card["id"], "fees": fees, "deal": deal, "deal_until": set["amarr_until"],
        "keep": d.s["keep"], "below": d.s["below"], "above": d.s["above"], "stock": stock, "hangar": d.seen.hangar, "selling": d.seen.selling, "buying": d.seen.buying, "missing": d.seen.missing,
        "short": short, "budget": budget,
        "bid": d.bids.open.first().map(|x| x.0), "ask": d.asks.open.first().map(|x| x.0), "tips": {"buy": tip(&buy), "sell": tip(&sell)}, "bids": levels(&d.bids), "asks": levels(&d.asks),
        "closed": {"buy": d.closed[0].as_ref().map(|c| json!({"price": c.0, "place": c.1})), "sell": d.closed[1].as_ref().map(|c| json!({"price": c.0, "place": c.1}))},
        "orders": out, "position": position(&days, today), "today": today, "points": points.into_values().collect::<Vec<_>>(),
        "days": days.iter().filter(|x| x.date >= today - 395).map(|x| json!([x.date, x.average, x.volume])).collect::<Vec<_>>()}))
}

// --- Eingaben ---
pub fn change(eve: &Eve, v: &Value) -> Res<()> {
    let mut s = state(eve);
    let amount = |x: &Value, a: i64| x.as_f64().filter(|n| n.fract() == 0.0 && (a as f64..=MOST as f64).contains(n)).map(|n| n as i64);
    let money = |x: &Value, what: &str| -> Res<Value> {
        if x.is_null() { return Ok(Value::Null); }
        if x.as_f64().is_some_and(|p| p > 0.0 && p <= DEAR) { Ok(x.clone()) } else { err(400, format!("{what} ist ungültig.")) }
    };
    match v["do"].as_str() {
        Some(kind @ ("set" | "add")) => {
            let Some(n) = amount(&v["count"], if kind == "add" { -MOST } else { 0 }).filter(|n| kind == "set" || *n != 0) else { return err(400, "Die Menge ist ungültig.") };
            let l = s["entries"].as_array_mut().unwrap();
            if kind == "add" && l.is_empty() {
                return err(400, "Trage zuerst deinen ganzen Bestand ein.");
            }
            if l.len() >= ENTRIES {
                return err(400, "Mehr Einträge passen nicht hinein.");
            }
            let note: String = v["note"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect();
            // Zwei Einträge in derselben Sekunde behalten ihre Reihenfolge.
            let at = (now() as i64).max(l.last().map_or(0, |e| int(&e["at"])));
            l.push(json!({"at": at, "kind": kind, "count": n, "price": if kind == "add" && n < 0 { Value::Null } else { money(&v["price"], "Der Preis")? }, "note": note}));
        }
        Some("undo") => {
            let l = s["entries"].as_array_mut().unwrap();
            // Die Oberfläche nennt den Eintrag, damit ein zweiter Klick nicht noch einen zurücknimmt.
            if l.last().is_none_or(|e| e["at"] != v["at"]) {
                return err(400, "Dieser Eintrag ist schon zurückgenommen.");
            }
            l.pop();
            if l.is_empty() {
                s["moves"] = json!([]);
            }
        }
        Some("keep") => {
            s["keep"] = match &v["count"] {
                Value::Null => Value::Null,
                x => match amount(x, 0) { Some(0) => Value::Null, Some(n) => json!(n), None => return err(400, "Der Mindestbestand ist ungültig.") },
            };
            s["told"]["short"] = json!(false);
        }
        Some("limits") => {
            let (b, a) = (money(&v["below"], "Die untere Grenze")?, money(&v["above"], "Die obere Grenze")?);
            for (k, x) in [("below", b), ("above", a)] {
                if s[k] != x {
                    (s["told"][k], s[k]) = (json!(false), x);
                }
            }
        }
        Some("place") => {
            if let Some(h) = v.get("hub") {
                let Some(h) = h.as_i64().filter(|h| (0..HUBS.len() as i64).contains(h)) else { return err(400, "Der Hub ist ungültig.") };
                s["hub"] = json!(h);
            }
            if let Some(w) = v.get("who") {
                if !eve.everyone().iter().any(|e| e.card()["id"] == *w) {
                    return err(400, "Diesen Charakter kennt das Tool nicht.");
                }
                s["who"] = w.clone();
            }
        }
        _ => return err(400, "Das geht nicht."),
    }
    eve.save(STATE, &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(at: i64, count: i64, price: Option<f64>) -> Entry {
        Entry { at, add: false, count, price }
    }
    fn add(at: i64, count: i64, price: Option<f64>) -> Entry {
        Entry { at, add: true, count, price }
    }
    fn deal(at: i64, buy: bool, count: i64, price: f64, fee: f64) -> Move {
        Move { at, buy, count, price, fee }
    }
    fn total(e: &[Entry], m: &[Move]) -> (i64, Option<f64>) {
        let s = walk(e, m).unwrap().0;
        (s.count, s.average())
    }
    #[test]
    fn stock_by_hand() {
        assert!(walk(&[], &[deal(5, true, 10, 1.0, 0.0)]).is_none());
        // Ein Kauf vor dem Eintragen steckt schon im Bestand.
        assert_eq!(total(&[set(10, 1000, Some(4.0))], &[deal(9, true, 500, 9.0, 0.0), deal(10, true, 500, 9.0, 0.0)]), (1000, Some(4.0)));
        // 1000 zu 4 und 500 zu 5 mit 50 Gebühr: (4000 + 2500 + 50) / 1500
        let m = [deal(20, true, 500, 5.0, 50.0), deal(30, false, 300, 6.0, 90.0)];
        assert_eq!(total(&[set(10, 1000, Some(4.0))], &m[..1]), (1500, Some(6550.0 / 1500.0)));
        // Ein Verkauf ändert den Durchschnitt nicht. Gewinn: 300 * 6 - 90 - 300 * 4,3667 = 400
        let s = walk(&[set(10, 1000, Some(4.0))], &m).unwrap().0;
        assert_eq!((s.count, (s.average().unwrap() * 1500.0).round(), s.gain.round()), (1200, 6550.0, 400.0));
        // Ohne eingetragenen Preis zählen nur die späteren Käufe
        assert_eq!(total(&[set(10, 1000, None)], &m[..1]), (1500, Some(5.1)));
    }
    #[test]
    fn corrections() {
        let start = set(10, 1000, Some(4.0));
        assert_eq!(total(&[start.clone(), set(50, 700, None)], &[deal(20, true, 500, 4.0, 0.0)]), (700, Some(4.0)));
        assert_eq!(total(&[start.clone(), set(50, 700, Some(6.0))], &[]), (700, Some(6.0)));
        assert_eq!(total(&[start.clone(), add(50, -400, None), add(60, 100, Some(9.0))], &[]), (700, Some(3300.0 / 700.0)));
        // Der neue Gesamtbestand gilt, auch wenn ein früherer Kauf erst später im Wallet auftaucht
        assert_eq!(total(&[start.clone(), set(50, 700, None)], &[deal(40, true, 500, 4.0, 0.0), deal(60, false, 100, 5.0, 0.0)]).0, 600);
        // Mehr verkauft als eingetragen: Der Bestand passt nicht, und das bleibt sichtbar.
        assert_eq!(total(&[start], &[deal(20, false, 1200, 5.0, 0.0)]).0, -200);
    }
    #[test]
    fn fees_of_a_deal() {
        let d = Deal { count: 10, price: 100.0, buy: true, ..Default::default() };
        let (fees, rates) = (HashMap::from([(7, 1.5)]), (0.01, 0.04));
        assert_eq!(cost(&d, &fees, rates), 0.0);
        assert_eq!(cost(&Deal { order: Some(7), ..d.clone() }, &fees, rates), 15.0);
        assert_eq!(cost(&Deal { order: Some(8), ..d.clone() }, &fees, rates), 10.0);
        assert_eq!(cost(&Deal { order: Some(7), buy: false, tax: Some(33.0), ..d.clone() }, &fees, rates), 48.0);
        assert_eq!(cost(&Deal { buy: false, ..d }, &fees, rates), 40.0);
    }
    fn look(free: i64, ask: f64, bid: f64) -> Look {
        Look { free: Some(free), odd: false, ask: Some(ask), bid: Some(bid) }
    }
    fn fresh(keep: Value, below: Value, above: Value) -> Value {
        json!({"keep": keep, "below": below, "above": above, "told": {}, "notes": []})
    }
    #[test]
    fn minimum_is_told_once() {
        let none = |_| Value::Null;
        let mut s = fresh(json!(2000), Value::Null, Value::Null);
        assert_eq!(alarm(&mut s, &look(2001, 5.0, 4.0), &none), 0);
        assert_eq!(alarm(&mut s, &look(2000, 5.0, 4.0), &none), 0);
        assert_eq!(alarm(&mut s, &look(1999, 5.0, 4.0), &|n| json!(n)), 1);
        assert_eq!((s["notes"][0]["missing"].as_i64(), s["notes"][0]["fill"].as_i64()), (Some(1), Some(1)));
        assert_eq!(alarm(&mut s, &look(1500, 5.0, 4.0), &none), 0);
        // Aufgefüllt und wieder darunter: neue Meldung
        assert_eq!((alarm(&mut s, &look(2100, 5.0, 4.0), &none), alarm(&mut s, &look(10, 5.0, 4.0), &none)), (0, 1));
        assert_eq!(alarm(&mut fresh(Value::Null, Value::Null, Value::Null), &look(0, 5.0, 4.0), &none), 0);
        assert_eq!(alarm(&mut fresh(json!(2000), Value::Null, Value::Null), &Look { free: None, odd: false, ask: None, bid: None }, &none), 0);
    }
    #[test]
    fn limits_are_told_once() {
        let none = |_| Value::Null;
        let mut s = fresh(Value::Null, json!(100.0), json!(200.0));
        assert_eq!(alarm(&mut s, &look(0, 101.0, 90.0), &none), 0);
        assert_eq!(alarm(&mut s, &look(0, 100.0, 90.0), &none), 1);
        // Pendelt der Preis um die Grenze oder fehlt er, bleibt es bei einer Meldung.
        assert_eq!(alarm(&mut s, &look(0, 100.5, 90.0), &none), 0);
        assert_eq!(alarm(&mut s, &Look { free: None, odd: false, ask: None, bid: None }, &none), 0);
        assert_eq!(alarm(&mut s, &look(0, 99.0, 90.0), &none), 0);
        assert_eq!((alarm(&mut s, &look(0, 102.0, 90.0), &none), alarm(&mut s, &look(0, 99.0, 90.0), &none)), (0, 1));
        assert_eq!(alarm(&mut s, &look(0, 210.0, 200.0), &none), 1);
        assert_eq!(s["notes"].as_array().unwrap().iter().map(|n| n["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["plexlow", "plexlow", "plexhigh"]);
    }
    #[test]
    fn reachable_orders() {
        let o = |id: i64, buy: bool, price: f64, place: i64| json!({"order_id": id, "is_buy_order": buy, "price": price, "volume_remain": 10, "min_volume": 1, "location_id": place, "system_id": 1, "range": "region", "issued": "2026-01-01T00:00:00Z"});
        let rows: Vec<Order> = [o(1, true, 9.0, 60003760), o(2, true, 10.0, 1_040_000_000_000), o(3, true, 11.0, 60003760), o(4, false, 12.0, 60008494)].iter().map(Order::read).collect();
        let s = side(&rows, true, &HashSet::from([3]), &|p| p < PLAYER);
        assert_eq!((s.all[0].0, s.open[0].0, s.all.len()), (10.0, 9.0, 2));
        assert!(side(&[], false, &HashSet::new(), &|_| true).open.is_empty());
        assert_eq!(grab(&[(5.0, 10, 1), (6.0, 10, 1)], 15), (15, 80.0));
        assert_eq!(grab(&[(5.0, 10, 1)], 15), (10, 50.0));
    }
    #[test]
    fn rules_are_checked() {
        // Schwingt der Preis gleichmäßig, liegt er nach „tief“ höher und nach „hoch“ tiefer, je Schwingung ein Zeitraum.
        let p: Vec<f64> = (0..1000).map(|i| 100.0 + 10.0 * (i as f64 / 120.0 * std::f64::consts::TAU).sin()).collect();
        let (low, high, all) = (past(&p, &|s| s <= LOW), past(&p, &|s| s >= 1.0 - LOW), past(&p, &|_| true));
        assert!(low.spells >= 7 && high.spells >= 7 && low.after[0].unwrap() > all.after[0].unwrap() && high.after[0].unwrap() < 0.0);
        // Steigt er immer nur, gibt es keine günstige Lage und keine Aussage.
        let up: Vec<f64> = (0..300).map(|i| 100.0 + i as f64).collect();
        let (low, high) = (past(&up, &|s| s <= LOW), past(&up, &|s| s >= 1.0 - LOW));
        assert_eq!((low.days, low.spells, high.spells), (0, 0, 1));
        assert!(!sound(&low, &high, &past(&up, &|_| true)));
        assert_eq!(past(&up[..50], &|_| true).days, 0);
    }
    #[test]
    fn backup_parts() {
        let s = json!({"entries": [{"at": 5, "kind": "set", "count": 2000, "price": null, "note": "Start"}, {"at": 9, "kind": "add", "count": -5, "price": null, "note": ""}], "moves": [[1, true, 7, 3, 5.0, 0.1]],
            "keep": 2000, "below": 4e6, "above": null, "who": 9, "hub": 1, "told": {"short": true}, "notes": [{"id": 1}]});
        let c = clean(&s).unwrap();
        assert_eq!((&c["entries"], &c["moves"], &c["keep"], &c["notes"]), (&s["entries"], &s["moves"], &s["keep"], &json!([])));
        for (k, bad) in [("keep", json!(-1)), ("hub", json!(9)), ("below", json!("x")), ("moves", json!([[1, true, 7, 0, 5.0, 0.1]])), ("entries", json!([{"at": 5, "kind": "x", "count": 1, "note": ""}]))] {
            let mut x = s.clone();
            x[k] = bad;
            assert!(clean(&x).is_none(), "{k}");
        }
        let d = json!({"next": 5, "rows": [[1, 2.0, 3.0, 1.0, 5, 6]]});
        assert_eq!(clean_days(&d).unwrap()["rows"], d["rows"]);
        assert!(clean_days(&json!({"rows": [[1, 2]]})).is_none());
        assert_eq!(merge(&d, &json!({"next": 9, "rows": [[1, 4.0, 4.0, 4.0, 1, 1], [2, 5.0, 5.0, 5.0, 1, 1]]})), json!({"next": 9, "rows": [[1, 4.0, 4.0, 4.0, 1, 1], [2, 5.0, 5.0, 5.0, 1, 1]]}));
    }
}
