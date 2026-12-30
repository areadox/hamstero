//! „Station-Trading“: in einem Hub mit eigenen Orders ein- und verkaufen, für jeden Charakter mit seinen Gebühren.
//! Das Tool rechnet und zeigt nur. Orders stellt oder ändert es nicht.
use super::*;
use std::sync::OnceLock;

/// Corporation und Fraktion, denen die Hub-Station gehört, in der Reihenfolge von HUBS (SDE: npcStations, npcCorporations)
const OWNERS: [(i64, i64); 5] = [(1000035, 500001), (1000086, 500003), (1000120, 500004), (1000049, 500002), (1000057, 500002)];
/// Kleinste Maklergebühr je Order
const LEAST: f64 = 100.0;
/// So lange gelten die Kauforders eines Hubs und einzeln geprüfte Items.
const DEALS_AGE: f64 = 1200.0;
const PAIR_AGE: f64 = 600.0;
/// Für so viele Items je Hub werden Verkaufszahlen geladen, die mit den meisten Orders zuerst.
const LOAD: usize = 2500;
/// Als Konkurrenz zählen Orders, die höchstens so weit vom besten Preis weg sind.
const CLOSE: f64 = 0.05;
/// Preis der letzten 7 Handelstage gegen den Monat: Ab hier gilt es als Sprung.
const JUMP: f64 = 0.15;
/// So viele Tage darf ein Kauf samt Verkauf höchstens dauern.
const SLOW: f64 = 7.0;
/// Reichweite „ganze Region“
const REGION: i64 = 999;

/// Eine Order am Markt
#[derive(Clone, Debug)]
pub struct Order {
    pub id: i64,
    pub buy: bool,
    pub price: f64,
    pub left: i64,
    pub place: i64,
    pub system: i64,
    /// -1 Station, 0 System, sonst Sprünge
    pub range: i64,
    pub issued: f64,
    /// Mindestmenge einer Kauforder
    pub least: i64,
}
impl Order {
    pub fn read(r: &Value) -> Order {
        Order { id: int(&r["order_id"]), buy: r["is_buy_order"] == true, price: r["price"].as_f64().unwrap_or(0.0), left: int(&r["volume_remain"]), least: int(&r["min_volume"]),
                place: int(&r["location_id"]), system: int(&r["system_id"]), issued: crate::eve::moment(&r["issued"]).unwrap_or(0.0),
                range: match r["range"].as_str().unwrap_or("station") { "station" => -1, "solarsystem" => 0, "region" => REGION, n => n.parse().unwrap_or(-1) } }
    }
    /// Kauft diese Order Ware, die in der Station `place` liegt? `jumps`: Sprünge von dort.
    fn reaches(&self, place: i64, system: i64, jumps: &HashMap<i64, i64>) -> bool {
        self.place == place || self.range >= 0 && self.system == system && system > 0
            || self.range == REGION || self.range > 0 && jumps.get(&self.system).is_some_and(|j| *j <= self.range)
    }
}
/// Alle Orders zu einem Item in einer Region: Abruf, Stand der Daten und die Orders
pub type Pair = (f64, f64, Vec<Order>);

#[derive(Default)]
pub struct Trade {
    /// Kauforders, die in der Hub-Station gelten, beste zuerst: (Preis, Menge, Order-Nummer)
    deals: HashMap<usize, (f64, HashMap<i64, Vec<(f64, i64, i64)>>)>,
    /// Hub, der gerade geladen wird: nächste Seite, Seiten und bisher Gesammeltes
    part: Option<(usize, i64, i64, HashMap<i64, Vec<(f64, i64, i64)>>)>,
    wish: Option<usize>,
    pairs: HashMap<Key, Pair>,
    /// (Region, Typ)
    pair_wanted: VecDeque<(i64, i64)>,
    /// So viele davon gehen vor allem anderen, weil jemand gerade verkaufen will
    rush: usize,
    pub error: Option<String>,
}

/// Sprungverbindungen, einmal je Programmstart geladen
static GATES: OnceLock<HashMap<i64, Vec<i64>>> = OnceLock::new();
fn gates(eve: &Eve) -> Option<&'static HashMap<i64, Vec<i64>>> {
    if GATES.get().is_none() {
        let t = eve.table("mapStargates", |r| Some((r["stargateID"].as_i64().or(r["_key"].as_i64())?, json!([r["solarSystemID"], r["destination"]["solarSystemID"]])))).ok()?;
        let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
        for g in t.as_object()?.values() {
            out.entry(int(&g[0])).or_default().push(int(&g[1]));
        }
        let _ = GATES.set(out);
    }
    GATES.get()
}
/// Sprünge von einem System zu allen anderen in Reichweite von Orders
fn jumps(from: i64) -> HashMap<i64, i64> {
    let mut out = HashMap::from([(from, 0)]);
    let (Some(gates), mut queue) = (GATES.get(), VecDeque::from([from])) else { return out };
    while let Some(at) = queue.pop_front() {
        let n = out[&at] + 1;
        for to in gates.get(&at).into_iter().flatten().filter(|_| n <= 40) {
            if !out.contains_key(to) {
                out.insert(*to, n);
                queue.push_back(*to);
            }
        }
    }
    out
}

impl Shared {
    /// Eine Abfrage im Hintergrund: ein einzelnes Item oder die nächste Seite Kauforders. None, wenn nichts ansteht.
    pub(super) fn trade_step(&self, eve: &Eve) -> Option<Res<()>> {
        let pair = {
            let mut m = self.lock();
            if now() - m.asked >= 900.0 {
                return None;
            }
            let t = &mut m.trade;
            let next = t.pair_wanted.pop_front();
            if next.is_none() {
                if let Some(hub) = t.wish.take_if(|h| t.part.as_ref().is_none_or(|p| p.0 != *h)) {
                    t.part = Some((hub, 1, 1, HashMap::new()));
                }
            }
            next
        };
        let url = |region: i64, rest: String| format!("{}/markets/{region}/orders?{rest}", eve.esi);
        if let Some((region, kind)) = pair {
            return Some(match load_pair(eve, region, kind) {
                Ok(p) => {
                    self.lock().trade.pairs.insert((region as usize, kind), p);
                    Ok(())
                }
                Err(e) if e.status == 400 || e.status == 404 => {
                    self.lock().trade.pairs.insert((region as usize, kind), (now(), now(), vec![]));
                    Ok(())
                }
                Err(e) => Err(e),
            });
        }
        let (hub, page) = self.lock().trade.part.as_ref().map(|p| (p.0, p.1))?;
        gates(eve);
        let (_, region, station) = HUBS[hub];
        // Das System der Station steht in den Orders selbst, bei Jita & Co. aber auch fest.
        let near = jumps(SYSTEMS[hub]);
        Some(match get(&eve.agent, &url(region, format!("order_type=buy&page={page}"))) {
            Ok((rows, pages)) => {
                let mut m = self.lock();
                let Some(p) = m.trade.part.as_mut() else { return Some(Ok(())) };
                for r in list(&rows).iter().filter(|r| r["is_buy_order"] == true) {
                    let o = Order::read(r);
                    if o.reaches(station, SYSTEMS[hub], &near) {
                        p.3.entry(int(&r["type_id"])).or_default().push((o.price, o.left, o.id));
                    }
                }
                (p.1, p.2) = (page + 1, pages);
                if page >= pages {
                    m.trade.finish();
                }
                Ok(())
            }
            Err(e) if e.status == 404 && page > 1 => {
                self.lock().trade.finish(); // letzte Seite ist inzwischen weggefallen
                Ok(())
            }
            Err(e) => Err(e),
        })
    }
}
/// Orders einer Seite, die in der Hub-Station gelten: (Nummer, Preis, Zeitpunkt)
pub(super) fn at_hub(all: &[Order], hub: usize, buy: bool) -> impl Iterator<Item = (i64, f64, f64)> + '_ {
    all.iter().filter(move |o| o.buy == buy && if buy { o.reaches(HUBS[hub].2, SYSTEMS[hub], near(hub)) } else { o.place == HUBS[hub].2 }).map(|o| (o.id, o.price, o.issued))
}
/// Fremde Kauforders, die ein Verkäufer in der Hub-Station erreicht, die beste zuerst
pub(super) fn bids_at(all: &[Order], hub: usize, mine: &HashSet<i64>) -> Vec<sale::Bid> {
    let mut out: Vec<sale::Bid> = all.iter().filter(|o| o.buy && !mine.contains(&o.id) && o.reaches(HUBS[hub].2, SYSTEMS[hub], near(hub))).map(|o| (o.price, o.left, o.least)).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}
/// Lädt alle Orders eines Items in einer Region.
fn load_pair(eve: &Eve, region: i64, kind: i64) -> Res<Pair> {
    gates(eve);
    let (mut rows, mut stand, mut page) = (vec![], now(), 1);
    loop {
        let r = http(&eve.agent, &format!("{}/markets/{region}/orders?order_type=all&type_id={kind}&page={page}", eve.esi), None, &[("X-Compatibility-Date", COMPAT.into())])?;
        let pages = r.pages;
        stand = r.modified.unwrap_or(stand).min(stand);
        rows.extend(list(&json(r)?).iter().map(Order::read));
        if page >= pages {
            return Ok((now(), stand, rows));
        }
        page += 1;
    }
}
/// CCP erneuert Marktorders alle fünf Minuten.
const RENEW: f64 = 300.0;
/// Lädt ein einzelnes Item auf Wunsch neu, wenn CCP inzwischen neuere Daten haben kann.
pub fn fresh(eve: &Eve, shared: &Shared, region: i64, kind: i64) -> Res<Value> {
    if !(10_000_000..12_000_000).contains(&region) && (region, kind) != (plex::REGION, plex::KIND) || kind < 1 {
        return err(400, "Dieses Item gibt es nicht.");
    }
    let out = |stand: f64, again: bool| Ok(json!({"time": stand, "again": again, "next": stand + RENEW}));
    let key = (region as usize, kind);
    if let Some(p) = shared.lock().trade.pairs.get(&key).filter(|p| now() - p.1 < RENEW) {
        return out(p.1, false);
    }
    let pair = load_pair(eve, region, kind)?;
    let stand = pair.1;
    let mut m = shared.lock();
    if let Some(hub) = HUBS.iter().position(|h| h.1 == region).filter(|h| *h < m.books.len()) {
        let mut book: Book = pair.2.iter().filter(|o| !o.buy && o.place == HUBS[hub].2).map(|o| (o.price, o.left)).collect();
        book.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut area: Book = pair.2.iter().filter(|o| !o.buy).map(|o| (o.price, o.left)).collect();
        area.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(a) = m.area.get_mut(hub) {
            a.insert(kind, area);
        }
        if book.is_empty() {
            m.books[hub].remove(&kind);
        } else {
            m.books[hub].insert(kind, book);
        }
        m.fresh.insert((hub, kind), (now(), stand));
    }
    m.trade.pairs.insert(key, pair);
    out(stand, true)
}
/// Systeme der Hub-Stationen
const SYSTEMS: [i64; 5] = [30000142, 30002187, 30002659, 30002510, 30002053];
impl Trade {
    /// Einzeln geprüfte Orders eines Items in einer Region
    pub(super) fn pair(&self, region: i64, kind: i64) -> Option<&Pair> {
        self.pairs.get(&(region as usize, kind))
    }
    /// Soll die nächste Abfrage wieder eine von `hurry` sein?
    pub(super) fn rushed(&mut self) -> bool {
        self.rush = self.rush.saturating_sub(1);
        self.rush > 0
    }
    /// Diese Items als Nächstes laden, je (Region, Typ)
    pub(super) fn hurry(&mut self, keys: Vec<(i64, i64)>) {
        self.rush = keys.len();
        self.pair_wanted.retain(|k| !keys.contains(k));
        keys.into_iter().rev().for_each(|k| self.pair_wanted.push_front(k));
    }
    pub(super) fn deals_time(&self, hub: usize) -> f64 {
        self.deals.get(&hub).map_or(0.0, |d| d.0)
    }
    /// Preise der Kauforders, die in der Hub-Station gelten
    pub(super) fn deals_of(&self, hub: usize, kind: i64) -> Vec<f64> {
        self.deals.get(&hub).and_then(|d| d.1.get(&kind)).map(|b| b.iter().map(|o| o.0).collect()).unwrap_or_default()
    }
    fn finish(&mut self) {
        let Some((hub, _, _, mut book)) = self.part.take() else { return };
        for b in book.values_mut() {
            // Seiten verschieben sich beim Laden, dann kommt eine Order zweimal.
            b.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
            b.dedup_by_key(|o| o.2);
            b.shrink_to_fit();
        }
        // Höchstens zwei Hubs im Speicher
        while self.deals.len() > 1 && !self.deals.contains_key(&hub) {
            let Some(old) = self.deals.iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|d| *d.0) else { break };
            self.deals.remove(&old);
        }
        self.deals.insert(hub, (now(), book));
    }
}

// --- Rechnung ---
/// Kleinster Preisschritt: Orders haben höchstens vier gültige Ziffern.
fn tick(price: f64) -> f64 {
    10f64.powf(((price.max(1e-9)).log10() + 1e-9).floor() - 3.0).max(0.01)
}
fn cents(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
/// Nächster erlaubter Preis darüber und darunter
pub(super) fn above(price: f64) -> f64 {
    let t = tick(price);
    cents(((price / t + 1e-6).floor() + 1.0) * t)
}
pub(super) fn below(price: f64) -> f64 {
    let t = tick(price * (1.0 - 1e-7));
    cents(((price / t - 1e-6).ceil() - 1.0) * t).max(0.01)
}
/// Höchster erlaubter Preis bis zu diesem
pub(super) fn valid(price: f64) -> f64 {
    let t = tick(price);
    cents((price / t + 1e-6).floor() * t)
}

/// Gebühren eines Charakters
#[derive(Clone, Copy, Debug)]
struct Fees {
    broker: f64,
    sales: f64,
    /// Anteil der Maklergebühr, den eine Preisänderung kostet
    relist: f64,
    /// Angenommene Preisänderungen je Order
    changes: f64,
}
impl Fees {
    fn new(skill: &dyn Fn(i64) -> i64, corporation: f64, faction: f64, changes: f64) -> Fees {
        Fees { broker: (0.03 - 0.003 * skill(3446) as f64 - 0.0003 * faction - 0.0002 * corporation).max(0.0),
               sales: 0.075 * (1.0 - 0.11 * skill(16622) as f64), relist: 1.0 - (0.5 + 0.06 * skill(16597) as f64), changes }
    }
    /// Maklergebühr beim Einstellen
    fn place(&self, value: f64) -> f64 {
        (self.broker * value).max(LEAST)
    }
    /// Kosten einer Preisänderung: ermäßigte Gebühr auf den neuen Wert, volle auf eine Erhöhung
    fn change(&self, new: f64, old: f64) -> f64 {
        (self.relist * self.broker * new + self.broker * (new - old).max(0.0)).max(LEAST)
    }
}
/// Berechnete Maklergebühr und Verkaufssteuer in einem Hub mit Skills und Ansehen. `deal`: Rabatt des Hubs als Faktor
pub(super) fn rates(skill: &dyn Fn(i64) -> i64, standing: &dyn Fn(i64) -> f64, hub: usize, deal: f64) -> (f64, f64) {
    let f = Fees::new(skill, standing(OWNERS[hub].0), standing(OWNERS[hub].1), 0.0);
    (f.broker * deal, f.sales * deal)
}
/// Ein Durchgang: `count` Stück mit einer Kauforder kaufen und mit einer Verkaufsorder verkaufen
#[derive(Debug)]
struct Round {
    broker: f64,
    tax: f64,
    changes: f64,
    profit: f64,
}
fn round(buy: f64, sell: f64, count: f64, f: &Fees) -> Round {
    let (b, s) = (buy * count, sell * count);
    let broker = f.place(b) + f.place(s);
    let changes = f.changes * (f.change(b, b - tick(buy) * count) + f.change(s, s));
    let tax = f.sales * s;
    Round { broker, tax, changes, profit: s - b - broker - tax - changes }
}
/// Anteil des Handels, der an Verkaufsorders lief: Liegt der Durchschnittspreis nah am Verkaufspreis, haben die meisten
/// aus Verkaufsorders gekauft.
fn split(average: f64, bid: f64, ask: f64) -> f64 {
    if ask > bid { ((average - bid) / (ask - bid)).clamp(0.0, 1.0) } else { 0.5 }
}

/// Was gegen ein Item spricht: Kürzel für die Oberfläche und Text
type Why = (&'static str, String);
struct Row {
    kind: i64,
    bid: f64,
    ask: f64,
    buy: f64,
    sell: f64,
    /// Konkurrierende Orders auf beiden Seiten
    rivals: (usize, usize),
    /// Stück pro Tag bei meinem Marktanteil
    per_day: f64,
    count: i64,
    days: f64,
    round: Round,
    daily: f64,
    need: f64,
    why: Vec<Why>,
}
struct Limits {
    /// Handelskontingent und was davon noch frei ist, None ohne Angabe
    capital: Option<f64>,
    left: Option<f64>,
    /// Höchstens so viel vom Kontingent je Item
    part: f64,
    share: f64,
}
/// Rechnet ein Item durch. `bids` und `asks`: (Preis, Menge), die besten zuerst.
fn judge(kind: i64, bids: &[(f64, i64)], asks: &[(f64, i64)], s: &Stats, f: &Fees, l: &Limits) -> Option<Row> {
    let (bid, ask) = (bids.first()?.0, asks.first()?.0);
    let buy = above(bid);
    // Nie mit mehr rechnen als dem üblichen Tageshöchstpreis
    let sell = if s.high > 0.0 { below(ask).min(valid(s.high)) } else { below(ask) };
    if buy >= sell || bid <= 0.0 {
        return None;
    }
    let side = split(s.price, bid, ask);
    let per_day = s.volume * s.volume_factor * side.min(1.0 - side) * l.share;
    let mut count = (per_day.floor() as i64).max(1);
    // Ein Durchgang bindet die Ware zweimal: einmal in der Kauforder, einmal in der Verkaufsorder.
    let unit = 2.0 * buy * (1.0 + f.broker) + f.broker * sell;
    let mut why: Vec<Why> = vec![];
    if let Some(c) = l.capital {
        let most = (c * l.part / unit).floor() as i64;
        if most < 1 {
            why.push(("teuer", "Teurer als dein Anteil je Item".into()));
        }
        count = count.min(most.max(1));
    }
    let days = if per_day > 0.0 { count as f64 / per_day } else { f64::INFINITY };
    let r = round(buy, sell, count as f64, f);
    let daily = r.profit / days.max(1.0);
    if s.days < 10 || per_day <= 0.0 || days > SLOW {
        why.push(("ruhig", if s.days < 10 { format!("Nur an {} von 30 Tagen gehandelt", s.days) } else if per_day <= 0.0 { "Gehandelt wird nur zu einem der beiden Preise".into() } else { "Zu wenig Handel für deinen Marktanteil".into() }));
    }
    if bids.len() < 2 || asks.len() < 2 {
        why.push(("einzeln", "Die Spanne hängt an einer einzelnen Order".into()));
    }
    if let Some(x) = s.too_high(ask) {
        why.push(("preis", format!("Verkaufspreis {:.0} % über dem Üblichen", x * 100.0)));
    }
    if s.median > 0.0 && bid < s.median * 0.5 {
        why.push(("preis", format!("Kaufpreis {:.0} % unter dem Üblichen", (1.0 - bid / s.median) * 100.0)));
    }
    if s.days >= 10 && (s.trend.abs() > JUMP || s.swing > 0.35) {
        why.push(("sprung", if s.trend.abs() > JUMP { format!("Preis zuletzt {:.0} % {} als im Monat", s.trend.abs() * 100.0, if s.trend > 0.0 { "höher" } else { "niedriger" }) } else { "Preis springt stark".into() }));
    }
    if r.profit <= 0.0 {
        why.push(("verlust", "Nach allen Gebühren kein Gewinn".into()));
    }
    let close = |b: &[(f64, i64)], best: f64| b.iter().filter(|o| (o.0 / best - 1.0).abs() <= CLOSE).count();
    Some(Row { kind, bid, ask, buy, sell, rivals: (close(bids, bid), close(asks, ask)), per_day, count, days, need: unit * count as f64, daily, round: r, why })
}

/// Verteilt, was frei ist: bester Gewinn pro Tag zuerst, höchstens zehn Items und nur so viele, wie Orders frei sind.
/// Reicht der Rest nicht mehr für die ganze Menge, wird sie kleiner. Antwort: wie viele vorn stehen und wie viele nicht mehr hineinpassen.
fn spread(rows: &mut Vec<Row>, l: &Limits, f: &Fees, free: Option<i64>, busy: &HashSet<i64>) -> (usize, usize) {
    rows.sort_by(|a, b| a.why.is_empty().cmp(&b.why.is_empty()).reverse().then(b.daily.total_cmp(&a.daily)));
    let most = free.map_or(TOP, |f| (f.max(0) / 2) as usize).min(TOP);
    let mut left = l.left.unwrap_or(f64::INFINITY);
    let (mut picked, mut rest) = (vec![], 0);
    for (i, r) in rows.iter_mut().enumerate() {
        if picked.len() >= most || !r.why.is_empty() || busy.contains(&r.kind) {
            continue;
        }
        if r.need > left {
            let unit = r.need / r.count as f64;
            let n = (left / unit + 1e-9).floor() as i64;
            let small = round(r.buy, r.sell, n as f64, f);
            // Winzige Reste lohnen keine zwei Orders.
            if n < 1 || n * FIFTH < r.count || small.profit <= 0.0 {
                rest += 1;
                continue;
            }
            (r.count, r.need, r.days) = (n, unit * n as f64, if r.per_day > 0.0 { n as f64 / r.per_day } else { f64::INFINITY });
            r.daily = small.profit / r.days.max(1.0);
            r.round = small;
        }
        left -= r.need;
        picked.push(i);
    }
    let n = picked.len();
    for (to, from) in picked.into_iter().enumerate() {
        let r = rows.remove(from); // von vorn nach vorn, die übrigen behalten ihre Reihenfolge
        rows.insert(to, r);
    }
    (n, rest)
}
/// Ein gekürzter Vorschlag behält mindestens den fünften Teil seiner Menge.
const FIFTH: i64 = 5;

// --- eigene Orders ---
/// Wo eine eigene Order im Vergleich steht
#[derive(Debug, PartialEq)]
enum Place {
    First,
    /// Beste fremde Order: Preis
    Foreign(f64),
    /// Vorn liegt eine eigene Order dieses Charakters
    Own(String, f64),
}
/// Orders, die vor dieser drankommen: Stück davor und die Position. Bei gleichem Preis kommt die ältere zuerst.
fn position(me: &Order, all: &[Order], mine: &HashMap<i64, String>, near: &HashMap<i64, i64>) -> (i64, usize, Place) {
    let better = |o: &&Order| o.id != me.id && o.buy == me.buy && (if me.buy { o.reaches(me.place, me.system, near) } else { o.place == me.place })
        && (if me.buy { o.price > me.price } else { o.price < me.price } || o.price == me.price && o.issued < me.issued);
    let mut ahead: Vec<&Order> = all.iter().filter(better).collect();
    ahead.sort_by(|a, b| if me.buy { b.price.total_cmp(&a.price) } else { a.price.total_cmp(&b.price) }.then(a.issued.total_cmp(&b.issued)));
    let place = match ahead.first() {
        None => Place::First,
        Some(o) => match mine.get(&o.id) {
            Some(name) => Place::Own(name.clone(), o.price),
            None => Place::Foreign(o.price),
        },
    };
    (ahead.iter().map(|o| o.left).sum(), ahead.len(), place)
}
/// Offene Orders, die ein Charakter haben darf
fn slots(skill: &dyn Fn(i64) -> i64) -> i64 {
    5 + 4 * skill(3443) + 8 * skill(3444) + 16 * skill(16596) + 32 * skill(18580)
}

/// Bestand, Lager und Bauplan des Hauptcharakters: Was davon ist Handelsware?
struct Home {
    c: Value,
    set: Value,
    jobs: Value,
    places: Value,
    plan: Value,
    depot: depot::Depot,
    secure: Option<f64>,
}
impl Home {
    fn load(eve: &mut Eve, shared: &Shared) -> Option<Home> {
        let c = multi::character(eve).ok()?;
        let (set, jobs, places) = (settings(eve), eve.jobs().ok()?, eve.load("places-v2.json"));
        let depot = depot::Depot::new(eve, &c, &set, &jobs, &places).ok()?;
        Some(Home { secure: secure(eve, shared, &set), plan: plan::open(eve, &c, &jobs).ok()?, c, set, jobs, places, depot })
    }
    /// Bestand in der Station ohne Materiallager und ohne Zurückgelegtes, dazu die Produkte eigener Blueprints und was als Material dient.
    /// Eigene Produkte stehen in der Verkaufsliste und fehlen deshalb im Bestand.
    fn goods(&self, m: &Market, t: &Tables, station: i64) -> (HashMap<i64, i64>, Vec<(i64, i64)>, HashSet<i64>) {
        let site = Site::new(&self.set, &self.places, self.secure, &self.c);
        let shelf = lists::Shelf::new(&self.c, &self.jobs, &self.plan, &site);
        let (terms, _) = terms(m, &self.set, &self.c, t);
        let works = lists::Works::new(&self.plan, &shelf, &self.jobs, t, m, &terms, &self.depot, &site, &self.set, &|k| self.depot.have(k), true);
        let mut goods: HashMap<i64, i64> = self.depot.at(station).into_iter().map(|k| (k, self.depot.trade(k, station, works.need.get(&k).copied().unwrap_or(0)))).filter(|x| x.1 > 0).collect();
        let (mut made, mut uses) = (vec![], HashSet::new());
        for bp in shelf.own.keys().filter_map(|e| t.blueprints.get(&e.blueprint)) {
            uses.extend(list(&bp["materials"]).iter().map(|x| int(&x["typeID"])));
            let product = int(&bp["products"][0]["typeID"]);
            if let Some(n) = goods.remove(&product).filter(|_| t.tradable.contains(&product)) {
                made.push((product, n));
            }
        }
        made.sort();
        (goods, made, uses)
    }
}

/// Alles zu einem Charakter
pub(super) struct Trader {
    id: i64,
    pub card: Value,
    levels: Option<HashMap<i64, i64>>,
    standings: Option<HashMap<i64, f64>>,
    pub orders: Value,
    error: Option<String>,
    /// Von Hand eingetragene Maklergebühr je Hub in Prozent, nur beim Hauptcharakter
    brokers: Value,
    /// Rabatt je Hub als Faktor auf Steuer und berechnete Maklergebühr
    deals: [f64; HUBS.len()],
    /// Preise seiner Kauforders je Station und Item
    /// Echte Einkaufspreise laut Wallet
    held: HashMap<i64, wallet::Paid>,
    bought: Value,
}
impl Trader {
    pub fn load(e: &Eve) -> Trader {
        let card = e.card();
        let mut error = None;
        let mut get = |r: Res<Value>| match r {
            Ok(v) => {
                if let Some(t) = v["error"].as_str() {
                    error = Some(t.to_string());
                }
                v
            }
            Err(e) => {
                error = Some(e.text);
                Value::Null
            }
        };
        let expired = card["expired"] == true;
        let (skills, standings, orders) = if expired { Default::default() } else { (get(e.skills()), get(e.standings()), get(e.orders())) };
        if !expired && card["main"] != true && card["assets"] == true {
            let _ = e.stock(); // `held` braucht ihn und liest nur, was schon da ist
        }
        let set = settings(e);
        let deals = std::array::from_fn(|h| options::deal(&set, h, now()));
        let brokers = if card["main"] == true { settings(e)["brokers"].take() } else { Value::Null };
        Trader { id: int(&card["id"]), card, error, brokers, deals, held: wallet::held(e), bought: saved(e)["bought"].take(),
                 levels: skills["rows"].is_object().then(|| levels(&json!({ "skills": skills["rows"] }))),
                 standings: standings["rows"].as_array().map(|r| r.iter().map(|s| (int(&s["from_id"]), s["standing"].as_f64().unwrap_or(0.0))).collect()),
                 orders }
    }
    fn skill(&self, id: i64) -> i64 {
        self.levels.as_ref().and_then(|l| l.get(&id).copied()).unwrap_or(0)
    }
    /// Gebühren in einer Station. Das Ansehen zählt nur in den Hubs, für andere Stationen ist der Besitzer nicht bekannt.
    fn fees(&self, place: i64, changes: f64) -> Fees {
        let of = |id: i64| self.standings.as_ref().and_then(|s| s.get(&id).copied()).unwrap_or(0.0);
        let mut fees = Fees::new(&|i| self.skill(i), 0.0, 0.0, changes);
        if let Some(h) = HUBS.iter().position(|h| h.2 == place) {
            (fees.broker, fees.sales) = rates(&|i| self.skill(i), &of, h, self.deals[h]);
            if let Some(b) = self.brokers[h].as_f64() {
                fees.broker = b / 100.0;
            }
        }
        fees
    }
    /// Maklergebühr und Verkaufssteuer in einer Station
    pub fn rates(&self, place: i64) -> (f64, f64) {
        let f = self.fees(place, 0.0);
        (f.broker, f.sales)
    }
    /// Kosten einer Preisänderung in einer Station, vom alten auf den neuen Orderwert
    pub fn change(&self, place: i64, new: f64, old: f64) -> f64 {
        self.fees(place, 0.0).change(new, old)
    }
    /// Sind Skills und Ansehen bekannt, stimmen also die berechneten Gebühren?
    pub fn sure(&self) -> bool {
        self.levels.is_some() && self.standings.is_some()
    }
    /// Einkaufspreis: der echte laut Wallet, sonst der zuletzt gebotene in dieser Station
    pub fn bought(&self, place: i64, kind: i64) -> Option<wallet::Paid> {
        self.held.get(&kind).cloned().or_else(|| self.bought[format!("{place}-{kind}")]["price"].as_f64().map(wallet::Paid::order))
    }
    /// Handelsware dieses Charakters: alles in Verkaufsorders und was in Stationen liegt, in denen er dafür eine Order oder einen Einkauf hat.
    pub fn wares(&self, orders: &[&Value], stock: &Value, own: &dyn Fn(i64) -> bool) -> Vec<(i64, super::budget::Ware)> {
        let mut spots: BTreeMap<(i64, i64), i64> = BTreeMap::new();
        for o in orders {
            *spots.entry((int(&o["type_id"]), int(&o["location_id"]))).or_default() += if o["is_buy_order"] == true { 0 } else { int(&o["volume_remain"]) };
        }
        let traded: Vec<(i64, i64)> = self.bought.as_object().into_iter().flatten().filter_map(|(k, _)| { let (p, k) = k.split_once('-')?; Some((k.parse().ok()?, p.parse().ok()?)) })
            .chain(self.held.keys().flat_map(|k| HUBS.map(|h| (*k, h.2)))).collect();
        for s in traded {
            spots.entry(s).or_default();
        }
        let mut out: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        for ((kind, place), n) in spots {
            let x = out.entry(kind).or_insert((0, place));
            x.0 += n + int(&stock[place.to_string()][kind.to_string()]);
            if self.bought(x.1, kind).is_none() {
                x.1 = place;
            }
        }
        out.into_iter().filter(|(k, x)| x.0 > 0 && *k != plex::KIND).map(|(kind, (count, place))| {
            let paid = self.bought(place, kind);
            (kind, super::budget::Ware { count, price: paid.as_ref().and_then(|p| p.price(own(kind))), known: paid.map_or(0, |p| p.sure(count)) })
        }).collect()
    }
    pub fn free(&self) -> Option<i64> {
        self.levels.as_ref()?;
        Some(slots(&|i| self.skill(i)) - self.orders["rows"].as_array()?.len() as i64)
    }
}

// --- Angaben je Charakter ---
fn saved(e: &Eve) -> Value {
    let (s, id) = (e.load("trade.json"), &e.card()["id"]);
    let s = if s["id"] == *id { s } else { Value::Null };
    let or = |k: &str, d: Value| if s[k].is_null() { d } else { s[k].clone() };
    json!({"id": id, "hub": or("hub", json!(0)), "part": or("part", json!(20)), "changes": or("changes", json!(2)), "at": or("at", json!(0)), "bought": or("bought", json!({}))})
}
/// Freies Kapital aus Versionen vor dem Handelskontingent
pub(super) fn capital(e: &Eve) -> Option<f64> {
    let s = e.load("trade.json");
    s["capital"].as_f64().filter(|_| s["id"] == e.card()["id"])
}
/// Zuletzt gebotener Einkaufspreis je Item über alle Charaktere und Stationen
pub(super) fn paid(eve: &Eve) -> HashMap<i64, f64> {
    let mut out: HashMap<i64, (f64, f64)> = HashMap::new();
    for e in eve.everyone() {
        for (k, x) in saved(&e)["bought"].as_object().into_iter().flatten() {
            let (Some(kind), Some(price), at) = (k.rsplit('-').next().and_then(|k| k.parse().ok()), x["price"].as_f64(), x["at"].as_f64().unwrap_or(0.0)) else { continue };
            if now() - at < MEMORY && out.get(&kind).is_none_or(|o| at > o.0) {
                out.insert(kind, (at, price));
            }
        }
    }
    out.into_iter().map(|(k, x)| (k, x.1)).collect()
}
/// So lange merkt sich das Tool den Preis einer Kauforder.
const MEMORY: f64 = 180.0 * DAY;
fn spot(o: &Value) -> String {
    format!("{}-{}", int(&o["location_id"]), int(&o["type_id"]))
}
/// Hält fest, zu welchem Preis ein Charakter wo gekauft hat, denn erfüllte Orders nennt CCP nicht mehr. Antwort: Hat sich etwas geändert?
fn remember(bought: &mut Value, orders: &[Value]) -> bool {
    let Some(map) = bought.as_object_mut() else { return false };
    let before = map.len();
    map.retain(|_, x| now() - x["at"].as_f64().unwrap_or(0.0) < MEMORY);
    let mut new = map.len() != before;
    // Bei mehreren Orders für dasselbe Item zählt die zuletzt eingestellte
    let mut open: Vec<&Value> = orders.iter().filter(|o| o["is_buy_order"] == true && o["is_corporation"] != true).collect();
    open.sort_by(|a, b| a["issued"].as_str().cmp(&b["issued"].as_str()));
    let open: HashMap<String, &Value> = open.into_iter().map(|o| (spot(o), &o["price"])).collect();
    for (k, price) in open {
        let old = map.get(&k);
        if old.is_none_or(|x| x["price"] != *price || now() - x["at"].as_f64().unwrap_or(0.0) > DAY) {
            map.insert(k, json!({"price": price, "at": now()}));
            new = true;
        }
    }
    new
}
/// Merkt sich Hub, Anteil je Item und angenommene Preisänderungen für einen Charakter.
pub fn save(eve: &Eve, v: &Value) -> Res<()> {
    let id = int(&v["who"]);
    let Some(e) = eve.everyone().into_iter().find(|e| int(&e.card()["id"]) == id) else { return err(400, "Diesen Charakter kennt das Tool nicht.") };
    let mut s = saved(&e);
    for (k, a, b, what) in [("hub", 0.0, HUBS.len() as f64 - 1.0, "Der Hub"), ("part", 1.0, 100.0, "Der Anteil je Item"), ("changes", 0.0, 50.0, "Die Zahl der Preisänderungen")] {
        if let Some(x) = v.get(k) {
            let Some(x) = x.as_f64().filter(|x| (a..=b).contains(x)) else { return err(400, format!("{what} ist ungültig, möglich ist {a} bis {b}.")) };
            s[k] = if k == "hub" { json!(x as i64) } else { json!(x) };
        }
    }
    s["at"] = json!(now());
    if let Some(c) = capital(&e) {
        s["capital"] = json!(c); // bis es im Handelskontingent steht
    }
    e.save("trade.json", &s)
}
/// Zuletzt benutzter Charakter
fn last(all: &[Eve]) -> Option<usize> {
    (0..all.len()).max_by(|a, b| { let at = |i: usize| saved(&all[i])["at"].as_f64().unwrap_or(0.0); at(*a).total_cmp(&at(*b)).then(b.cmp(a)) })
}
/// Hält im Hintergrund die Zahlen für den zuletzt benutzten Hub aktuell, wenn die Seite in den letzten sieben Tagen offen war.
pub fn background(eve: &mut Eve, shared: &Shared) {
    let all = eve.everyone();
    if last(&all).is_some_and(|i| now() - saved(&all[i])["at"].as_f64().unwrap_or(0.0) < 7.0 * DAY) {
        let _ = view(eve, shared, &HashMap::new());
    }
}

pub fn view(eve: &mut Eve, shared: &Shared, q: &HashMap<String, String>) -> Res<Value> {
    let all = eve.everyone();
    if all.is_empty() {
        return err(401, "Du bist nicht angemeldet.");
    }
    eve.load_tables()?;
    let want = q.get("who").and_then(|w| w.parse::<i64>().ok());
    let at = all.iter().position(|e| Some(int(&e.card()["id"])) == want).or(last(&all)).unwrap_or(0);
    // Die Übersicht fragt nur mit, wenn jemand das Station-Trading benutzt
    if q.contains_key("dash") && now() - saved(&all[at])["at"].as_f64().unwrap_or(0.0) > 7.0 * DAY {
        return Ok(json!({"state": "idle"}));
    }
    let mut set = saved(&all[at]);
    if want.is_some() && now() - set["at"].as_f64().unwrap_or(0.0) > 3600.0 {
        set["at"] = json!(now());
        let _ = all[at].save("trade.json", &set);
    }
    let mut traders: Vec<Trader> = all.iter().map(Trader::load).collect();
    for (t, e) in traders.iter_mut().zip(&all) {
        let mut s = saved(e);
        if remember(&mut s["bought"], list(&t.orders["rows"])) {
            let _ = e.save("trade.json", &s);
        }
        t.bought = s["bought"].take();
    }
    let me = &traders[at];
    set.as_object_mut().unwrap().remove("bought");
    let hub = int(&set["hub"]) as usize % HUBS.len();
    let (_, region, station) = HUBS[hub];
    let changes = set["changes"].as_f64().unwrap_or(2.0);
    let fees = me.fees(station, changes);
    let share = settings(eve)["share"].as_f64().unwrap_or(10.0) / 100.0;
    let pools = budget::pools(eve, &all, &traders);
    let room = budget::room(&pools, me.id, wallet::balance(&all[at], &me.card), station);
    let limits = Limits { capital: room.map(|r| r.0), left: room.map(|r| r.1), part: set["part"].as_f64().unwrap_or(20.0) / 100.0, share };
    let home = if me.card["main"] == true && me.card["expired"] != true { Home::load(eve, shared) } else { None };
    // Blueprints und Bauort des Hauptcharakters für den Vergleich mit den Baukosten
    let maker = eve.character(false).ok().map(|c| (c, settings(eve), eve.jobs().unwrap_or_default()));
    let mut assets = if me.card["expired"] == true || home.is_some() { Value::Null } else { all[at].stock().unwrap_or_default() };
    let stock_time = home.as_ref().map_or(assets["time"].clone(), |h| h.c["assets_time"].clone());
    let known = home.is_some() || assets["rows"].is_object();
    let mut stock = assets["rows"][station.to_string()].take();
    if home.is_none() {
        multi::reduce(&all[at], &me.card["id"], &stock_time, station, &mut stock);
    }
    let rows_of = |t: &Trader| list(&t.orders["rows"]).to_vec();
    let mut mine: HashMap<i64, String> = HashMap::new();
    let mut own: Vec<tip::Own> = vec![];
    let mut spots = BTreeSet::new();
    for t in &traders {
        for o in rows_of(t) {
            mine.insert(int(&o["order_id"]), t.card["name"].as_str().unwrap_or("?").into());
            own.push(tip::Own::read(&o, t.card["name"].as_str().unwrap_or("?")));
            spots.insert(int(&o["location_id"]));
        }
    }
    let places = eve.places(spots.clone()).unwrap_or_default();
    let t = eve.tables.as_ref().unwrap();

    let mut m = shared.lock();
    m.asked = now();
    let info = |progress: Value| json!({"who": me.id, "set": set, "share": share * 100.0, "hubs": HUBS.map(|h| h.0), "hub": HUBS[hub].0, "progress": progress,
        "fees": {"broker": fees.broker, "sales": fees.sales, "relist": fees.relist, "deal": (me.deals[hub] < 1.0).then(|| settings(eve)["amarr_until"].clone())}, "known": {"skills": me.levels.is_some(), "standings": me.standings.is_some()}});
    if m.books.is_empty() {
        let mut out = info(json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]));
        (out["state"], out["error"]) = (json!("prices"), json!(m.error));
        return Ok(out);
    }

    let build = maker.as_ref().map(|(c, set, jobs)| {
        let (terms, _) = super::terms(&m, set, c, t);
        let makers = cost::Makers::new(t, own_prints(&m, t, &terms, c, jobs, &|_| false));
        (terms, makers)
    });
    let makes = |kind: i64| build.as_ref().is_some_and(|b| b.1.makes(kind));
    // Baukosten je Stück, nur für Items mit eigenem Blueprint. `net`: was von einem Stück übrig bleibt
    let built = |m: &Market, kind: i64, count: i64, net: Option<f64>| {
        let (terms, makers) = build.as_ref().filter(|b| b.1.makes(kind))?;
        Some(makers.json(&makers.unit(m, terms, kind, count), count, net.map(|n| n * count as f64)))
    };

    // Ware, die in der Station bereitliegt, und was davon aus eigener Fertigung stammt
    let (goods, made, uses) = match &home {
        Some(h) => h.goods(&m, t, station),
        None => (stock.as_object().into_iter().flatten().filter_map(|(k, n)| Some((k.parse().ok()?, int(n)))).collect(), vec![], HashSet::new()),
    };
    let here = |k: i64| goods.get(&k).copied().unwrap_or(0);

    // Kauforders des Hubs erneuern
    if m.trade.deals.get(&hub).is_none_or(|d| now() - d.0 > DEALS_AGE) && m.trade.part.as_ref().is_none_or(|p| p.0 != hub) {
        m.trade.wish = Some(hub);
    }
    m.trade.pairs.retain(|_, p| now() - p.0 < 3.0 * PAIR_AGE);
    let mut pairs: Vec<(i64, i64)> = vec![];

    // Empfehlungen
    let mut rows: Vec<Row> = vec![];
    let (mut open, mut total) = (0, 0);
    let mut wanted = vec![];
    let ready = m.trade.deals.contains_key(&hub);
    if let Some((_, deals)) = m.trade.deals.get(&hub) {
        let mut kinds: Vec<(usize, i64)> = deals.iter().filter(|(k, _)| t.tradable.contains(k)).filter_map(|(k, b)| {
            let asks = m.books[hub].get(k)?;
            // Schon die offene Spanne muss die Gebühren decken, sonst braucht es keine Verkaufszahlen.
            let (buy, sell) = (above(b.first()?.0), below(asks.first()?.0));
            (sell * (1.0 - fees.broker - fees.sales) > buy * (1.0 + fees.broker)).then_some((b.len().min(asks.len()), *k))
        }).collect();
        kinds.sort_by(|a, b| b.cmp(a));
        kinds.truncate(LOAD);
        total = kinds.len();
        for (_, k) in kinds {
            let stats = m.history.get(&(hub, k));
            if stats.is_none_or(|s| now() - s.at > HISTORY_AGE) {
                wanted.push((stats.is_some(), k));
            }
            let Some(s) = stats else {
                open += 1;
                continue;
            };
            // Einzeln geprüfte Orders sind genauer, eigene zählen dort nicht als Konkurrenz.
            let (bids, asks) = match m.trade.pairs.get(&(region as usize, k)) {
                Some(p) => {
                    let near = near(hub);
                    let pick = |buy: bool| {
                        let mut v: Vec<(f64, i64)> = p.2.iter().filter(|o| o.buy == buy && !mine.contains_key(&o.id)
                            && if buy { o.reaches(station, SYSTEMS[hub], near) } else { o.place == station }).map(|o| (o.price, o.left)).collect();
                        v.sort_by(|a, b| if buy { b.0.total_cmp(&a.0) } else { a.0.total_cmp(&b.0) });
                        v
                    };
                    (pick(true), pick(false))
                }
                None => (deals[&k].iter().filter(|o| !mine.contains_key(&o.2)).map(|o| (o.0, o.1)).collect(), m.books[hub][&k].clone()),
            };
            rows.extend(judge(k, &bids, &asks, s, &fees, &limits));
        }
    }
    wanted.sort_by_key(|w| w.0);
    let lying: Vec<i64> = goods.iter().filter(|(k, n)| **n > 0 && t.tradable.contains(k)).map(|(k, _)| *k).collect();
    let first = lying.iter().filter(|k| m.books[hub].contains_key(k) && !m.history.contains_key(&(hub, **k))).map(|k| (hub, *k, false));
    let queue = first.chain(wanted.into_iter().map(|w| (hub, w.1, false))).collect();
    m.side_wanted.insert("trade".into(), queue);

    let busy: HashSet<i64> = rows_of(me).iter().filter(|o| int(&o["location_id"]) == station).map(|o| int(&o["type_id"])).collect();
    let (picked, rest) = spread(&mut rows, &limits, &fees, me.free(), &busy);
    let good = rows.iter().filter(|r| r.why.is_empty()).count();
    let used: f64 = rows[..picked].iter().map(|r| r.need).sum();
    let daily: f64 = rows[..picked].iter().map(|r| r.daily).sum();
    pairs.extend(rows[..picked].iter().map(|r| (region, r.kind)));

    let search = q.get("q").map(|s| s.to_lowercase()).filter(|s| !s.is_empty());
    let (full, only) = (q.contains_key("all") || search.is_some(), q.get("only").map_or("", |s| s.as_str()));
    let row = |r: &Row, top: bool| {
        let s = &m.history[&(hub, r.kind)];
        // Zum Kopieren: beide Seiten eine Stufe besser als die beste fremde Order
        let ((buy, buy_time), (sell, sell_time)) = (tip::tip(&m, &own, hub, r.kind, true, true), tip::tip(&m, &own, hub, r.kind, false, true));
        let (b, a) = (buy.as_ref().map_or(r.buy, |b| b.price), sell.as_ref().map_or(r.sell, |a| a.price));
        let warn = if a * (1.0 - fees.broker - fees.sales) <= b * (1.0 + fees.broker) {
            vec!["Verlust: Zu diesen Preisen bleibt nach Gebühren kein Gewinn".to_string()]
        } else if r.round.profit <= 0.0 {
            vec![format!("Verlust: Mit {} Preisänderungen je Order bleibt nach Gebühren kein Gewinn", changes.to_string().replace('.', ","))]
        } else {
            vec![]
        };
        let show = |t: Option<tip::Tip>, price: f64, time: f64| json!({"price": price, "best": t.as_ref().map(|t| t.best), "own": t.and_then(|t| t.own), "time": time, "warn": warn});
        json!({"id": r.kind, "name": t.name(r.kind), "en": t.en(r.kind), "region": region, "tips": {"buy": show(buy, b, buy_time), "sell": show(sell, a, sell_time)}, "hub": HUBS[hub].0, "top": top, "bid": r.bid, "ask": r.ask, "buy": r.buy, "sell": r.sell,
            "profit": r.round.profit / r.count as f64, "margin": r.round.profit / (r.buy * r.count as f64), "daily": r.daily, "count": r.count, "days": if r.days.is_finite() { json!(r.days) } else { Value::Null },
            "need": r.need, "rivals": [r.rivals.0, r.rivals.1], "volume": s.volume, "side": split(s.price, r.bid, r.ask), "per_day": r.per_day, "factor": s.volume_factor,
            "average": s.price, "median": s.median, "high": s.high, "trend": s.trend, "sure": s.confidence(), "traded": s.days,
            "broker": r.round.broker, "tax": r.round.tax, "changes": r.round.changes, "round": r.round.profit,
            "why": r.why.iter().map(|w| w.1.clone()).collect::<Vec<_>>(), "running": busy.contains(&r.kind), "stock": here(r.kind),
            "checked": m.trade.pairs.get(&(region as usize, r.kind)).map(|p| p.1)})
    };
    let fits = |r: &&Row| (match only { "" => true, "gut" => r.why.is_empty(), w => r.why.iter().any(|y| y.0 == w) })
        && search.as_ref().is_none_or(|s| t.name(r.kind).to_lowercase().contains(s) || t.english.get(&r.kind).is_some_and(|e| e.to_lowercase().contains(s)));
    let top: Vec<Value> = rows[..picked].iter().map(|r| row(r, true)).collect();
    // Ware zum Verkaufen. Zum Handel gehört sicher, wofür dieser Charakter hier eine Order hat oder eine Kauforder hatte.
    let selling: HashMap<i64, i64> = rows_of(me).iter().filter(|o| o["is_buy_order"] != true && int(&o["location_id"]) == station).fold(HashMap::new(), |mut a, o| {
        *a.entry(int(&o["type_id"])).or_default() += int(&o["volume_remain"]);
        a
    });
    let ware = |kind: i64| {
        let (count, source, own_) = (here(kind), me.bought(station, kind), makes(kind));
        let paid = source.as_ref().and_then(|p| p.price(own_));
        let (tip, time) = tip::tip(&m, &own, hub, kind, false, true);
        let s = m.history.get(&(hub, kind));
        let price = tip.as_ref().map(|t| t.price).or(s.filter(|s| s.median > 0.0).map(|s| valid(s.median)));
        let net = price.map(|p| p * count as f64 * (1.0 - fees.sales) - fees.place(p * count as f64));
        let gain = net.zip(paid).map(|(n, b)| n - b * count as f64 - fees.place(b * count as f64));
        let mut warn = price.zip(s).map_or(vec![], |(p, s)| tip::doubts(p, s, &tip::Sale { count, fees: fees.broker + fees.sales, haul: 0.0, cost: None, quick: None }));
        if gain.is_some_and(|g| g < 0.0) {
            warn.insert(0, "Verlust: Nach Gebühren bleibt weniger, als du beim Einkauf bezahlt hast".into());
        }
        json!({"id": kind, "name": t.name(kind), "en": t.en(kind), "region": region, "hub": HUBS[hub].0, "count": count, "paid": paid, "source": source.map(|p| p.json(own_)), "price": price, "best": tip.as_ref().map(|t| t.best),
            "own": tip.and_then(|t| t.own), "time": time, "warn": warn, "net": net, "gain": gain, "volume": s.map(|s| s.volume), "median": s.map(|s| s.median), "selling": selling.get(&kind), "material": uses.contains(&kind),
            "build": if paid.is_none() { built(&m, kind, count, price.map(|p| p * (1.0 - fees.broker - fees.sales))) } else { None }})
    };
    let sorted = |mut v: Vec<Value>| {
        v.sort_by(|a, b| b["net"].as_f64().unwrap_or(0.0).total_cmp(&a["net"].as_f64().unwrap_or(0.0)).then(int(&a["id"]).cmp(&int(&b["id"]))));
        v
    };
    let (mut ready_rows, mut other): (Vec<i64>, Vec<i64>) = lying.iter().filter(|k| !made.iter().any(|x| x.0 == **k))
        .partition(|k| busy.contains(k) || me.bought(station, **k).is_some_and(|p| p.price(makes(**k)).is_some()));
    ready_rows.sort();
    other.retain(|k| m.books[hub].contains_key(k));
    pairs.extend(ready_rows.iter().map(|k| (region, *k)));
    let (ready_rows, mut other) = (sorted(ready_rows.into_iter().map(ware).collect()), sorted(other.into_iter().map(ware).collect()));
    let others = other.len();
    other.truncate(100);
    let made: Vec<Value> = made.iter().map(|(k, n)| json!({"id": k, "name": t.name(*k), "count": n})).collect();
    let hits = if full { rows.iter().filter(fits).count() } else { 0 };
    let every: Vec<Value> = if full { rows.iter().enumerate().filter(|(_, r)| fits(r)).take(200).map(|(i, r)| row(r, i < picked)).collect() } else { vec![] };

    // Eigene Orders aller Charaktere
    let mut people = vec![];
    for tr in &traders {
        let mut out = vec![];
        let (mut escrow, mut goods) = (0.0, 0.0);
        let own = rows_of(tr);
        for o in &own {
            let (region, kind) = (int(&o["region_id"]), int(&o["type_id"]));
            let mut me = Order::read(o);
            let value = me.price * me.left as f64;
            if me.buy {
                escrow += o["escrow"].as_f64().unwrap_or(value);
            } else {
                goods += value;
            }
            // PLEX hat einen eigenen Markt über alle Orte, das rechnet seine eigene Seite.
            let own_market = kind == plex::KIND;
            if !own_market {
                pairs.push((region, kind));
            }
            let ends = me.issued + int(&o["duration"]) as f64 * DAY;
            let mut v = json!({"id": me.id, "type": kind, "name": t.name(kind), "en": t.en(kind), "region": region, "buy": me.buy, "price": me.price, "left": me.left, "total": int(&o["volume_total"]),
                "value": value, "place": place(&Value::Object(places.clone()), me.place), "issued": me.issued, "ends": ends, "corporation": o["is_corporation"] == true, "range": me.range, "player": me.place >= 100_000_000, "plex": own_market});
            if let Some((_, stand, book)) = m.trade.pairs.get(&(region as usize, kind)).filter(|_| !own_market) {
                v["stand"] = json!(stand);
                let live = book.iter().find(|x| x.id == me.id);
                v["gone"] = json!(live.is_none() && *stand > me.issued);
                if let Some(l) = live {
                    // Der Markt ist oft frischer als die Liste der eigenen Orders.
                    (me.price, me.left, me.system, me.issued) = (l.price, l.left, l.system, l.issued);
                    (v["price"], v["left"], v["value"]) = (json!(l.price), json!(l.left), json!(l.price * l.left as f64));
                }
                let near = jumps(me.system);
                let f = tr.fees(me.place, changes);
                let (units, count, spot) = position(&me, book, &mine, &near);
                // Beste fremde Orders beider Seiten an diesem Ort
                let foreign = |buy: bool| -> Vec<f64> { book.iter().filter(|x| x.buy == buy && !mine.contains_key(&x.id) && if buy { x.reaches(me.place, me.system, &near) } else { x.place == me.place }).map(|x| x.price).collect() };
                let (bid, ask) = (foreign(true).into_iter().max_by(f64::total_cmp), foreign(false).into_iter().min_by(f64::total_cmp));
                // Einkauf: die eigene Kauforder hier, auch eine frühere, sonst der heutige Preis für eine neue
                let source = tr.bought(me.place, kind).filter(|_| !me.buy);
                let paid = source.as_ref().and_then(|p| p.price(makes(kind)));
                let base = paid.or(bid.map(above)).map(|b| b * (1.0 + f.broker));
                let resale = ask.map(|a| below(a) * (1.0 - f.broker - f.sales));
                let gain = |price: f64| if me.buy { resale.map(|r| (r - price) * me.left as f64) } else { base.map(|b| (price * (1.0 - f.sales) - b) * me.left as f64) };
                let stats = HUBS.iter().position(|h| h.1 == region).and_then(|h| m.history.get(&(h, kind)));
                let flow = stats.zip(bid.zip(ask)).map(|(s, (b, a))| { let x = split(s.price, b, a); s.volume * if me.buy { 1.0 - x } else { x } }).filter(|f| *f > 0.0);
                let wait = flow.map(|f| units as f64 / f);
                let (state, best, by) = match &spot {
                    Place::First => ("first", None, None),
                    Place::Foreign(p) => ("beaten", Some(*p), None),
                    Place::Own(n, p) => ("own", Some(*p), Some(n.clone())),
                };
                if !me.buy && paid.is_none() {
                    v["build"] = json!(built(&m, kind, me.left, Some(me.price * (1.0 - f.broker - f.sales))));
                }
                let (advice, why, new) = advise(&me, &spot, wait, &gain, &f, paid.is_some());
                v.as_object_mut().unwrap().extend(json!({"state": state, "best": best, "by": by, "ahead": units, "orders": count, "wait": wait, "gain": gain(me.price), "paid": paid, "source": source.map(|p| p.json(makes(kind))), "against": if me.buy { ask.map(below) } else { base },
                    "advice": advice, "why": why, "new": new.map(|n| n.0), "cost": new.map(|n| n.1), "after": new.and_then(|n| n.2)}).as_object().unwrap().clone());
            }
            out.push(v);
        }
        out.sort_by(|a, b| (b["advice"] == "fix").cmp(&(a["advice"] == "fix")).then(b["value"].as_f64().unwrap_or(0.0).total_cmp(&a["value"].as_f64().unwrap_or(0.0))));
        let mut c = tr.card.clone();
        c.as_object_mut().unwrap().extend(json!({"rows": out, "known": tr.orders["rows"].is_array(), "time": tr.orders["time"], "next": tr.orders["asked"].as_f64().map(|a| a + 1200.0), "error": tr.error,
            "escrow": escrow, "goods": goods, "slots": tr.levels.as_ref().map(|_| slots(&|i| tr.skill(i))), "free": tr.free()}).as_object().unwrap().clone());
        people.push(c);
    }

    pairs.dedup();
    let mut seen: HashSet<(i64, i64)> = HashSet::new();
    pairs.retain(|p| seen.insert(*p) && m.trade.pairs.get(&(p.0 as usize, p.1)).is_none_or(|x| now() - x.0 > PAIR_AGE));
    let checking = pairs.len();
    m.trade.pair_wanted = pairs.into();
    let mut out = info(match &m.trade.part { Some(p) if p.0 == hub => json!([p.1 - 1, p.2]), _ => json!([0, 0]) });
    out.as_object_mut().unwrap().extend(json!({"state": if !ready { "orders" } else if open > 0 { "loading" } else { "ready" }, "open": open, "checked": total, "checking": checking,
        "time": m.trade.deals.get(&hub).map(|d| d.0.min(m.time)), "error": m.trade.error.clone().or(m.error.clone()), "good": good, "rest": rest, "budget": room.map(|r| json!({"total": r.0, "free": r.1})), "found": rows.len(), "used": used, "daily": daily,
        "top": top, "ready": ready_rows, "other": other, "others": others, "made": made, "stock_known": known, "stock_time": stock_time, "rows": every, "hits": hits, "people": people, "limit": LOAD}).as_object().unwrap().clone());
    Ok(out)
}
/// Sprünge vom Hub aus, einmal berechnet
fn near(hub: usize) -> &'static HashMap<i64, i64> {
    static NEAR: [OnceLock<HashMap<i64, i64>>; 5] = [const { OnceLock::new() }; 5];
    static EMPTY: OnceLock<HashMap<i64, i64>> = OnceLock::new();
    if GATES.get().is_none() {
        return EMPTY.get_or_init(HashMap::new);
    }
    NEAR[hub].get_or_init(|| jumps(SYSTEMS[hub]))
}

/// Nachbessern oder lassen: Urteil, Grund und beim Nachbessern neuer Preis, Kosten der Änderung und Gewinn danach.
type Advice = (&'static str, String, Option<(f64, f64, Option<f64>)>);
fn advise(me: &Order, spot: &Place, wait: Option<f64>, gain: &dyn Fn(f64) -> Option<f64>, f: &Fees, paid: bool) -> Advice {
    let price = match spot {
        Place::First => return ("leave", "Deine Order ist vorn".into(), None),
        Place::Own(name, _) => return ("leave", format!("Vorn liegt dein eigener Charakter {name}"), None),
        Place::Foreign(p) => if me.buy { above(*p) } else { below(*p) },
    };
    let left = me.left as f64;
    let cost = f.change(price * left, me.price * left);
    let after = gain(price).map(|g| g - cost);
    let new = Some((price, cost, after));
    match after {
        None => ("leave", "Ohne Gegenpreis lässt sich nicht sagen, ob sich das Nachbessern lohnt".into(), new),
        Some(g) if g <= 0.0 => ("leave", if me.buy { "Zum neuen Preis bliebe nach Gebühren kein Gewinn".into() } else if paid { "Zum neuen Preis läge der Erlös unter deinem Einkaufspreis".into() } else { "Zum neuen Preis läge der Erlös unter dem heutigen Einkauf".into() }, new),
        Some(_) if wait.is_some_and(|w| w <= 1.0) => ("leave", "Die Orders davor sind bei üblichem Handel in weniger als einem Tag weg".into(), new),
        Some(_) => ("fix", "Lohnt sich auch nach den Kosten der Änderung".into(), new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAW: Fees = Fees { broker: 0.03, sales: 0.075, relist: 0.5, changes: 0.0 };
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} statt {b}");
    }
    fn order(id: i64, buy: bool, price: f64, issued: f64) -> Order {
        Order { id, buy, price, left: 10, place: 1, system: 5, range: -1, issued, least: 1 }
    }
    fn stats() -> Stats {
        Stats { volume: 1000.0, price: 110.0, median: 110.0, high: 125.0, days: 30, price_factor: 1.0, volume_factor: 1.0, ..Default::default() }
    }

    #[test]
    fn price_steps() {
        for (p, up, down) in [(1000.0, 1001.0, 999.9), (1234.0, 1235.0, 1233.0), (0.05, 0.06, 0.04), (999.9, 1000.0, 999.8), (12340000.0, 12350000.0, 12330000.0), (5.0, 5.01, 4.99), (1234.5, 1235.0, 1234.0)] {
            near(above(p), up);
            near(below(p), down);
        }
        near(valid(20.495), 20.49);
        near(valid(1000.0), 1000.0);
    }
    #[test]
    fn fees_per_character() {
        let f = Fees::new(&|_| 0, 0.0, 0.0, 1.0);
        near(f.broker, 0.03);
        near(f.sales, 0.075);
        near(f.relist, 0.5);
        let f = Fees::new(&|_| 5, 5.0, 10.0, 1.0);
        near(f.broker, 0.03 - 0.015 - 0.003 - 0.001);
        near(f.sales, 0.03375);
        near(f.relist, 0.2);
        // Schlechtes Ansehen macht es teurer
        near(Fees::new(&|_| 0, -10.0, -10.0, 1.0).broker, 0.035);
        // Erhöhung: halbe Gebühr auf den neuen Wert und volle auf den Unterschied. Senkung: nur die halbe. Mindestens 100 ISK.
        near(RAW.change(1_100_000.0, 1_000_000.0), 16_500.0 + 3_000.0);
        near(RAW.change(900_000.0, 1_000_000.0), 13_500.0);
        near(RAW.change(10.0, 5.0), 100.0);
    }
    #[test]
    fn half_fees_by_hand() {
        // Verkaufsfenster in Amarr: 1 zu 40.140 ISK mit 0,975 und 3,375 %, beides halbiert: 195,68 und 677,36.
        // Das Spiel zeigt 195,77 Maklergebühr, dort zählt das Ansehen genauer als in diesem Beispiel.
        let (broker, sales) = rates(&|_| 5, &|id| if id == OWNERS[1].1 { 17.5 } else { 0.0 }, 1, 0.5);
        near(broker, 0.004875);
        near(sales, 0.016875);
        near((40_140.0 * sales * 100.0).round() / 100.0, 677.36);
        near(rates(&|_| 5, &|_| 0.0, 1, 1.0).1, 0.03375);
        // Order ändern: 20 % der halben Gebühr
        let f = Fees { broker, sales, relist: 0.2, changes: 0.0 };
        near(f.change(1e7, 1e7), 9_750.0);
        near(f.place(1000.0), 100.0);
    }
    #[test]
    fn fees_in_both_directions() {
        let r = round(100_000.0, 120_000.0, 10.0, &RAW);
        near(r.broker, 30_000.0 + 36_000.0);
        near(r.tax, 90_000.0);
        near(r.profit, 200_000.0 - 66_000.0 - 90_000.0);
        let r = round(100_000.0, 120_000.0, 10.0, &Fees { changes: 2.0, ..RAW });
        // Schritt bei 100.000 ist 100, das kostet 3 % davon je Stück zusätzlich
        near(r.changes, 2.0 * (15_000.0 + 30.0 + 18_000.0));
    }
    #[test]
    fn slots_from_skills() {
        assert_eq!(slots(&|_| 0), 5);
        assert_eq!(slots(&|_| 5), 305);
    }
    #[test]
    fn cautious_volume_and_warnings() {
        let l = Limits { capital: None, left: None, part: 0.2, share: 0.1 };
        let (bids, asks) = ([(100.0, 5), (99.0, 5)], [(120.0, 5), (121.0, 5), (200.0, 1)]);
        let r = judge(1, &bids, &asks, &stats(), &RAW, &l).unwrap();
        // Durchschnitt in der Mitte: je die Hälfte des Handels
        near(r.per_day, 50.0);
        assert_eq!((r.count, r.rivals, r.why.len()), (50, (2, 2), 0), "{:?}", r.why);
        near(r.buy, 100.1);
        near(r.sell, 119.9);
        // Durchschnitt nah am Verkaufspreis: auf der Kaufseite läuft wenig
        near(judge(1, &bids, &asks, &Stats { price: 118.0, ..stats() }, &RAW, &l).unwrap().per_day, 10.0);
        let why = |b: &[(f64, i64)], a: &[(f64, i64)], s: Stats| judge(1, b, a, &s, &RAW, &l).unwrap().why.iter().map(|w| w.0).collect::<Vec<_>>();
        assert!(why(&bids, &asks[..1], stats()).contains(&"einzeln"));
        assert!(why(&bids, &asks, Stats { days: 4, ..stats() }).contains(&"ruhig"));
        assert!(why(&bids, &asks, Stats { trend: 0.3, ..stats() }).contains(&"sprung"));
        assert!(why(&bids, &[(500.0, 5), (501.0, 5)], stats()).contains(&"preis"));
        assert!(why(&[(20.0, 5), (19.0, 5)], &asks, stats()).contains(&"preis"));
        assert!(why(&[(115.0, 5), (114.0, 5)], &asks, stats()).contains(&"verlust"));
        // Ein Verkaufspreis über dem üblichen Tageshöchstwert zählt nur bis dorthin
        near(judge(1, &bids, &asks, &Stats { high: 115.0, ..stats() }, &RAW, &l).unwrap().sell, 115.0);
    }
    #[test]
    fn capital_is_split() {
        let l = Limits { capital: Some(10_000_000.0), left: Some(10_000_000.0), part: 0.2, share: 0.1 };
        let of = |k: i64, p: f64| judge(k, &[(p, 500), (p, 500)], &[(p * 1.3, 500), (p * 1.3, 500)], &Stats { price: p * 1.15, median: p * 1.15, high: p * 1.4, volume: 1e6, ..stats() }, &RAW, &l).unwrap();
        let mut rows: Vec<Row> = (1..=8).map(|k| of(k, 1000.0 * k as f64)).collect();
        assert!(rows.iter().all(|r| r.need <= 2_000_000.0 && r.need > 1_900_000.0));
        let n = spread(&mut rows, &l, &RAW, None, &HashSet::new());
        assert_eq!(n, (5, 3));
        let n = n.0;
        assert!(rows[..n].iter().map(|r| r.need).sum::<f64>() <= 10_000_000.0);
        // Zwei Orders je Item, und was schon läuft, kommt nicht noch einmal
        assert_eq!(spread(&mut rows, &l, &RAW, Some(5), &HashSet::new()).0, 2);
        assert_eq!(spread(&mut rows, &l, &RAW, Some(-3), &HashSet::new()).0, 0);
        let busy = HashSet::from([rows[0].kind]);
        let n = spread(&mut rows, &l, &RAW, None, &busy).0;
        assert!(n > 0 && rows[..n].iter().all(|r| !busy.contains(&r.kind)));
        // Nur ein Teil ist noch frei: Der erste passt ganz, der zweite wird kleiner, der Rest fällt weg.
        let mut rows: Vec<Row> = (1..=4).map(|k| of(k, 1000.0 * k as f64)).collect();
        let l2 = Limits { left: Some(3_000_000.0), capital: l.capital, part: l.part, share: l.share };
        let n = spread(&mut rows, &l2, &RAW, None, &HashSet::new());
        assert_eq!(n, (2, 2));
        let sum: f64 = rows[..2].iter().map(|r| r.need).sum();
        assert!(sum <= 3_000_000.0 && sum > 2_990_000.0 && rows[1].need < 1_100_000.0, "{sum}");
        near(rows[1].round.profit, round(rows[1].buy, rows[1].sell, rows[1].count as f64, &RAW).profit);
        // Überzogen: nichts Neues, die Vorschläge bleiben zählbar
        let l0 = Limits { left: Some(0.0), capital: l.capital, part: l.part, share: l.share };
        assert_eq!(spread(&mut rows, &l0, &RAW, None, &HashSet::new()), (0, 4));
        // Ein Stück kostet schon mehr als der Anteil
        assert_eq!(of(9, 5_000_000.0).why[0].0, "teuer");
    }
    #[test]
    fn remembers_purchases() {
        let o = |kind: i64, buy: bool, price: f64, issued: &str| json!({"type_id": kind, "location_id": 60, "is_buy_order": buy, "price": price, "issued": issued});
        let mut b = json!({"60-9": {"price": 5.0, "at": 0}, "60-8": {"price": 6.0, "at": now() - 100.0}});
        assert!(remember(&mut b, &[o(1, true, 10.0, "2026-02"), o(1, true, 9.0, "2026-01"), o(2, false, 20.0, "2026-01")]));
        // Alte Einträge verfallen, Verkaufsorders zählen nicht, die jüngste Kauforder gilt
        assert_eq!((b["60-1"]["price"].as_f64(), b["60-8"]["price"].as_f64(), b.as_object().unwrap().len()), (Some(10.0), Some(6.0), 2));
        // Eine erfüllte Order verschwindet bei CCP, der Preis bleibt
        assert!(!remember(&mut b, &[]) && b["60-1"]["price"] == 10.0);
        assert!(!remember(&mut b, &[o(1, true, 10.0, "2026-02")]) && remember(&mut b, &[o(1, true, 11.0, "2026-03")]));
    }
    #[test]
    fn range_of_buy_orders() {
        let jumps = HashMap::from([(5, 0), (6, 1), (7, 3)]);
        let o = |range, place, system| Order { range, place, system, ..order(1, true, 1.0, 0.0) };
        assert!(o(-1, 1, 5).reaches(1, 5, &jumps) && !o(-1, 2, 5).reaches(1, 5, &jumps));
        assert!(o(0, 2, 5).reaches(1, 5, &jumps) && !o(0, 2, 6).reaches(1, 5, &jumps));
        assert!(o(1, 2, 6).reaches(1, 5, &jumps) && !o(2, 2, 7).reaches(1, 5, &jumps) && o(3, 2, 7).reaches(1, 5, &jumps));
        assert!(o(REGION, 2, 99).reaches(1, 5, &jumps));
    }
    #[test]
    fn own_character_is_no_rival() {
        let (mine, none) = (HashMap::from([(2, "Alt".to_string()), (1, "Ich".to_string())]), HashMap::new());
        let me = order(1, false, 100.0, 50.0);
        assert_eq!(position(&me, &[me.clone(), order(3, false, 101.0, 1.0)], &mine, &none).2, Place::First);
        // Gleicher Preis: Die ältere Order kommt zuerst
        assert_eq!(position(&me, &[me.clone(), order(3, false, 100.0, 60.0)], &mine, &none).2, Place::First);
        assert_eq!(position(&me, &[me.clone(), order(3, false, 100.0, 40.0)], &mine, &none).2, Place::Foreign(100.0));
        let (units, count, spot) = position(&me, &[me.clone(), order(2, false, 98.0, 1.0), order(3, false, 99.0, 1.0)], &mine, &none);
        assert_eq!((units, count), (20, 2));
        assert_eq!(spot, Place::Own("Alt".into(), 98.0));
        assert_eq!(advise(&me, &spot, None, &|_| Some(1e9), &RAW, false).0, "leave");
        let b = order(1, true, 100.0, 50.0);
        assert_eq!(position(&b, &[order(3, true, 101.0, 60.0), order(4, false, 1.0, 1.0)], &mine, &none).2, Place::Foreign(101.0));
    }
    #[test]
    fn buyers_in_reach() {
        let o = |id, price, place, range, least| Order { place, system: SYSTEMS[0], range, least, ..order(id, true, price, 0.0) };
        // Eigene Order 3, eine nur für eine andere Station (4) und eine Verkaufsorder zählen nicht
        let all = [o(1, 90.0, HUBS[0].2, -1, 1), o(2, 95.0, 7, REGION, 50), o(3, 99.0, HUBS[0].2, -1, 1), o(4, 98.0, 7, -1, 1), order(5, false, 100.0, 0.0)];
        assert_eq!(bids_at(&all, 0, &HashSet::from([3])), [(95.0, 10, 50), (90.0, 10, 1)]);
    }
    #[test]
    fn worth_changing() {
        let me = Order { left: 1000, ..order(1, false, 1000.0, 5.0) };
        let gain = |p: f64| Some((p * 0.925 - 800.0) * 1000.0);
        let (what, _, new) = advise(&me, &Place::Foreign(990.0), None, &gain, &RAW, true);
        let (price, cost, after) = new.unwrap();
        assert_eq!(what, "fix");
        near(price, 989.9);
        near(cost, 0.5 * 0.03 * 989_900.0);
        near(after.unwrap(), (989.9 * 0.925 - 800.0) * 1000.0 - cost);
        assert_eq!(advise(&me, &Place::Foreign(990.0), Some(0.5), &gain, &RAW, true).0, "leave");
        assert!(advise(&me, &Place::Foreign(870.0), None, &gain, &RAW, true).1.contains("deinem Einkaufspreis"));
        assert!(advise(&me, &Place::Foreign(870.0), None, &gain, &RAW, false).1.contains("heutigen Einkauf"));
        assert_eq!(advise(&me, &Place::Foreign(990.0), None, &|_| None, &RAW, false).0, "leave");
    }
}
