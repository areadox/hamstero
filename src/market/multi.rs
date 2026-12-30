//! „Mehrere verkaufen“: angehakte Items durchrechnen, für den Verkauf an einem Hub nach dem anderen.
//! Das Tool stellt keine Orders ein. Was als verkauft abgehakt ist, zählt bis zum nächsten Bestandsabruf nicht mehr als vorhanden.
use super::depot::{assign, marks, Mark};
use super::lists::{Shelf, Works};
use super::sale::{fill, Bid, Stock};
use super::trade::Trader;
use super::*;

const FILE: &str = "sold.json";
/// So viele Items passen in eine Auswahl.
const MOST: usize = 300;
/// Älter dürfen Preise beim Verkaufen nicht sein.
const AGE: f64 = 600.0;
/// Kleinste Maklergebühr je Order
const LEAST: f64 = 100.0;

// --- Als verkauft abgehakt ---
/// Noch gültige Einträge: Der Bestand ist älter als der Verkauf, die Ware steht dort also noch.
fn sold(e: &Eve, owner: &Value, stand: f64) -> Vec<Value> {
    let f = e.load(FILE);
    if f["id"] != *owner { return vec![] }
    list(&f["rows"]).iter().filter(|r| r["at"].as_f64().unwrap_or(0.0) > stand).cloned().collect()
}
/// Der Bestand des Charakters ohne das, was er seit dem letzten Abruf verkauft hat
pub(super) fn character(eve: &mut Eve) -> Res<Value> {
    let mut c = eve.character(false)?;
    let rows = sold(eve, &c["id"], industry::stand(&c));
    if rows.is_empty() || !eve.is_main() {
        return Ok(c);
    }
    eve.load_tables()?;
    let categories = eve.categories()?;
    let t = eve.tables.as_ref().unwrap();
    let boxes = |kind: i64| t.group.get(&kind).is_some_and(|g| categories[g.to_string()] == 2);
    let marks = marks(&eve.load(sale::FILE), &c["id"]);
    without(&mut c, &rows, &marks, &boxes);
    Ok(c)
}
/// Nimmt Verkauftes aus dem Bestand: zuerst im Hub, dort zuerst aus Lagern für fertige Sachen. Materiallager bleiben unberührt.
fn without(c: &mut Value, rows: &[Value], marks: &HashMap<String, Mark>, boxes: &dyn Fn(i64) -> bool) {
    let mut take: HashMap<usize, i64> = HashMap::new();
    {
        let (s, root) = (Stock::new(c, boxes), crate::eve::root(c));
        for r in rows {
            let (kind, station) = (int(&r["type"]), int(&r["place"]));
            let mut left = int(&r["count"]);
            let mut piles: Vec<(bool, bool, usize, i64)> = list(&c["assets"]).iter().enumerate().filter_map(|(i, a)| {
                let up = int(&a["location_id"]);
                if int(&a["type_id"]) != kind || a["is_singleton"] == true || a["is_blueprint_copy"] == true {
                    return None;
                }
                let path = s.path(a);
                let mark = assign(&path, marks);
                (!(path.is_empty() && s.assets.contains_key(&up)) && !matches!(mark, Some(Mark::Material | Mark::Inside)))
                    .then(|| (root(up) != station, mark != Some(Mark::Sell), i, int(&a["quantity"])))
            }).collect();
            piles.sort();
            for (_, _, i, n) in piles {
                let gone = take.entry(i).or_default();
                let x = left.min(n - *gone);
                *gone += x;
                left -= x;
            }
        }
    }
    let Some(assets) = c["assets"].as_array_mut() else { return };
    for (i, n) in &take {
        assets[*i]["quantity"] = json!(int(&assets[*i]["quantity"]) - n);
    }
    assets.retain(|a| int(&a["quantity"]) > 0);
}
/// Dasselbe für einen weiteren Charakter und den Bestand einer Station: Item -> Menge
pub(super) fn reduce(e: &Eve, owner: &Value, stand: &Value, place: i64, stock: &mut Value) {
    for r in sold(e, owner, stand.as_f64().unwrap_or(0.0)).iter().filter(|r| int(&r["place"]) == place) {
        let n = &mut stock[r["type"].to_string()];
        if n.is_number() {
            *n = json!((int(n) - int(&r["count"])).max(0));
        }
    }
}
/// Hakt einen Verkauf ab oder nimmt das zurück.
pub fn done(eve: &Eve, v: &Value) -> Res<Value> {
    let Some(e) = eve.everyone().into_iter().find(|e| e.card()["id"] == v["who"]) else { return err(400, "Diesen Charakter kennt das Tool nicht.") };
    let owner = e.card()["id"].clone();
    let mut rows = sold(&e, &owner, now() - 7.0 * DAY);
    let number = if v["back"].is_null() {
        let (kind, hub, count) = (int(&v["type"]), int(&v["hub"]), int(&v["count"]));
        if kind < 1 || count < 1 || !(0..HUBS.len() as i64).contains(&hub) {
            return err(400, "Dieser Verkauf lässt sich nicht abhaken.");
        }
        let n = rows.iter().map(|r| int(&r["n"])).max().unwrap_or(0) + 1;
        rows.push(json!({"n": n, "type": kind, "hub": hub, "place": HUBS[hub as usize].2, "count": count, "at": now()}));
        let over = rows.len().saturating_sub(1000);
        rows.drain(..over);
        n
    } else {
        let before = rows.len();
        rows.retain(|r| r["n"] != v["back"]);
        if rows.len() == before {
            return err(400, "Dieser Verkauf ist schon zurückgenommen oder zu lange her.");
        }
        int(&v["back"])
    };
    e.save(FILE, &json!({"id": owner, "rows": rows}))?;
    Ok(json!({"n": number}))
}

// --- Rechnung ---
/// Gebühren und Transport für eine Zeile. `away`: so viele Stück müssen erst in den Hub.
struct Cut {
    broker: f64,
    sales: f64,
    haul: f64,
    here: i64,
}
impl Cut {
    fn haul(&self, count: i64) -> f64 {
        self.haul * (count - self.here).max(0) as f64
    }
    /// Verkaufsorder: Gebühren und was übrig bleibt
    fn order(&self, price: f64, count: i64) -> (f64, f64) {
        let value = price * count as f64;
        let fees = value * self.sales + (value * self.broker).max(LEAST);
        (fees, value - fees - self.haul(count))
    }
    /// Sofortverkauf: nur Steuer
    fn quick(&self, isk: f64, count: i64) -> f64 {
        isk * (1.0 - self.sales) - self.haul(count)
    }
}
/// Verteilt eine Menge auf die Orte, zuerst den Hub. (Ort, Lager, Menge)
fn gather(spots: Vec<(i64, Option<String>, i64)>, station: i64, mut left: i64) -> Vec<(i64, Option<String>, i64)> {
    let mut sum: BTreeMap<(i64, Option<String>), i64> = BTreeMap::new();
    for (place, name, n) in spots {
        *sum.entry((place, name)).or_default() += n;
    }
    let mut out: Vec<_> = sum.into_iter().map(|((p, b), n)| (p, b, n)).collect();
    out.sort_by_key(|x| (x.0 != station, -x.2));
    out.retain_mut(|x| {
        x.2 = x.2.min(left);
        left -= x.2;
        x.2 > 0
    });
    out
}

/// Rechnet die Auswahl durch. Mit `load` werden alte Preise vorher neu geladen, das braucht nur die Ansicht zum Verkaufen.
pub fn view(eve: &mut Eve, shared: &Shared, v: &Value) -> Res<Value> {
    let wanted = list(&v["items"]);
    if wanted.len() > MOST {
        return err(400, "Mehr als 300 Items passen nicht in eine Auswahl.");
    }
    let all = eve.everyone();
    if all.is_empty() {
        return err(401, "Du bist nicht angemeldet.");
    }
    let c = character(eve)?;
    eve.load_tables()?;
    let categories = eve.categories()?;
    let (set, jobs, places) = (settings(eve), eve.jobs()?, eve.load("places-v2.json"));
    let plan = plan::open(eve, &c, &jobs)?;
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let depot = Depot::new(eve, &c, &set, &jobs, &places)?;
    let (own, paid) = (tip::own(eve), wallet::paid(eve));
    let mine: HashSet<i64> = own.iter().map(|o| o.id).collect();
    let saved = eve.load(sale::FILE);
    let marks = marks(&saved, &c["id"]);
    let label: HashMap<&str, &str> = list(&saved).iter().filter(|x| x["owner"] == c["id"]).filter_map(|x| Some((x["key"].as_str()?, x["name"].as_str()?))).collect();
    // Nur Charaktere, um die es geht, und solche mit frischen Verkäufen
    struct Seller {
        id: i64,
        trader: Trader,
        stock: Value,
        sold: Vec<Value>,
        known: bool,
    }
    let mut sellers = vec![];
    for e in &all {
        let card = e.card();
        let (id, main) = (int(&card["id"]), card["main"] == true);
        if !main && !wanted.iter().any(|w| int(&w["who"]) == id) && list(&e.load(FILE)["rows"]).is_empty() {
            continue;
        }
        let expired = card["expired"] == true;
        let stock = if main || expired { Value::Null } else { e.stock().unwrap_or_default() };
        let stand = if main { industry::stand(&c) } else { stock["time"].as_f64().unwrap_or(0.0) };
        sellers.push(Seller { id, trader: Trader::load(e), known: main || stock["rows"].is_object(), sold: sold(e, &card["id"], stand), stock });
    }
    let t = eve.tables.as_ref().unwrap();
    let boxes = |kind: i64| t.group.get(&kind).is_some_and(|g| categories[g.to_string()] == 2);
    // Wo die verkäuflichen Stücke des Hauptcharakters liegen: Ort, Lager, Menge und ob das Stück in einem Lager für fertige Sachen zählt
    let kinds: HashSet<i64> = wanted.iter().map(|w| int(&w["id"])).collect();
    let mut spots: HashMap<i64, Vec<(i64, Option<String>, i64, bool)>> = HashMap::new();
    {
        let (s, root, sell) = (Stock::new(&c, &boxes), crate::eve::root(&c), marks.values().any(|m| *m == Mark::Sell));
        for a in list(&c["assets"]).iter().filter(|a| kinds.contains(&int(&a["type_id"])) && a["is_singleton"] != true && a["is_blueprint_copy"] != true) {
            let (path, up) = (s.path(a), int(&a["location_id"]));
            let mark = assign(&path, &marks);
            if path.is_empty() && s.assets.contains_key(&up) || matches!(mark, Some(Mark::Material | Mark::Inside)) {
                continue;
            }
            let name = path.iter().find(|k| k.starts_with('c')).and_then(|k| label.get(k.as_str())).map(|n| n.to_string());
            spots.entry(int(&a["type_id"])).or_default().push((root(up), name, int(&a["quantity"]), mark == Some(Mark::Sell) || mark.is_none() && !sell));
        }
    }

    let mut m = shared.lock();
    m.asked = now();
    let sold: Vec<Value> = sellers.iter().flat_map(|s| s.sold.iter().map(|r| json!({"n": r["n"], "who": s.id, "id": r["type"], "name": t.name(int(&r["type"])), "en": t.en(int(&r["type"])), "hub": HUBS[int(&r["hub"]) as usize % HUBS.len()].0, "count": r["count"], "at": r["at"]}))).collect();
    let people: Vec<Value> = sellers.iter().map(|s| json!({"id": s.id, "name": s.trader.card["name"], "free": s.trader.free()})).collect();
    let head = json!({"sold": sold, "people": people, "hubs": HUBS.map(|h| h.0), "error": m.trade.error.clone().or(m.error.clone())});
    let with = |mut v: Value| {
        v.as_object_mut().unwrap().extend(head.as_object().unwrap().clone());
        v
    };
    if m.books.is_empty() {
        return Ok(with(json!({"state": "prices", "items": []})));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let works = Works::new(&plan, &Shelf::new(&c, &jobs, &plan, &site), &jobs, t, &m, &terms, &depot, &site, &set, &|k| depot.have(k), true);
    let makers = cost::Makers::new(t, own_prints(&m, t, &terms, &c, &jobs, &|i| near(&places, set["system"].as_str(), i)));

    let (mut items, mut seen, mut old) = (vec![], HashSet::new(), vec![]);
    // Was eine Zeile an Kauforders verbraucht, fehlt der nächsten
    let mut books: HashMap<Key, Vec<Bid>> = HashMap::new();
    for w in wanted {
        let (who, kind, hub) = (int(&w["who"]), int(&w["id"]), int(&w["hub"]) as usize);
        if hub >= HUBS.len() || !seen.insert((who, kind)) {
            continue;
        }
        let Some(s) = sellers.iter().find(|s| s.id == who) else {
            items.push(json!({"who": who, "id": kind, "gone": true}));
            continue;
        };
        let main = s.trader.card["main"] == true;
        let (listed, traded) = (main && w["listed"] == true, w["trade"].as_u64().map(|h| HUBS[h as usize % HUBS.len()].2));
        // Weitere Charaktere verkaufen dort, wo ihre Ware liegt
        let hub = if main { hub } else { w["trade"].as_u64().unwrap_or(0) as usize % HUBS.len() };
        let (_, region, station) = HUBS[hub];
        let kept = works.kept(kind, &depot).0;
        let free = if main {
            let need = works.need.get(&kind).copied().unwrap_or(0);
            match (listed, traded) {
                (true, None) => depot.ware(kind) - kept,
                (false, Some(p)) => depot.trade(kind, p, need),
                (true, Some(p)) => depot.union(kind, p, need),
                (false, None) => 0,
            }
        } else {
            let mut here = s.stock["rows"][station.to_string()].clone();
            all.iter().find(|e| int(&e.card()["id"]) == who).into_iter().for_each(|e| reduce(e, &json!(who), &s.stock["time"], station, &mut here));
            int(&here[kind.to_string()])
        }.max(0);
        let count = w["count"].as_i64().filter(|n| *n > 0).unwrap_or(free).min(free);
        let names = json!({"who": who, "id": kind, "name": t.name(kind), "en": t.en(kind), "hub": HUBS[hub].0, "hub_id": hub, "region": region, "free": free, "count": count,
            "kept": if listed { kept } else { 0 }, "fixed": !main, "gone": free < 1 && s.known, "blind": !s.known});
        if count < 1 {
            items.push(names);
            continue;
        }
        let from = if main {
            spots.get(&kind).into_iter().flatten().filter(|x| listed && x.3 || traded == Some(x.0)).map(|x| (x.0, x.1.clone(), x.2)).collect()
        } else {
            vec![(station, None, free)]
        };
        // Alles davon in der Hub-Station: Das Verkaufsfenster im Spiel nimmt immer den ganzen Stapel
        let stack = if main { spots.get(&kind).into_iter().flatten().filter(|x| x.0 == station).map(|x| x.2).sum::<i64>() } else { free };
        let from = gather(from, station, count);
        let here = from.iter().filter(|x| x.0 == station).map(|x| x.2).sum::<i64>();
        // Gebühren mit Skills und Ansehen dieses Charakters, wie im Station-Trading
        let (broker, sales) = s.trader.rates(station);
        let cut = Cut { broker, sales, haul: if main { terms.haul(hub, kind) } else { 0.0 }, here };
        // Einkaufspreis dieses Charakters in dieser Station, sonst für Eigenes und Gelagertes der letzte bekannte oder ein Neubau
        let (source, own_) = (s.trader.bought(station, kind).or(paid.get(&kind).cloned().filter(|_| listed)), makers.makes(kind));
        let bought = source.as_ref().and_then(|p| p.price(own_)).map(|p| p * (1.0 + broker));
        let unit = if listed && bought.is_none() { makers.unit(&m, &terms, kind, count).ok().map(|u| u.cost()) } else { None };
        let cost = bought.or(unit);

        let pair = m.trade.pair(region, kind);
        let stale = v["load"] == true && pair.is_none_or(|p| now() - p.0 > AGE);
        if stale {
            old.push((region, kind));
        }
        let bids = match books.remove(&(hub, kind)) {
            Some(b) => Some(b),
            None => pair.filter(|p| now() - p.0 < 3.0 * AGE).map(|p| trade::bids_at(&p.2, hub, &mine)).or_else(|| m.bids.get(&(hub, kind)).map(|b| b.1.clone())),
        };
        let quick = bids.map(|mut b| {
            let f = fill(&mut b, count);
            books.insert((hub, kind), b);
            f
        });
        let quick_net = quick.as_ref().filter(|q| q.0 > 0).map(|q| cut.quick(q.1, q.0));
        let (best, time) = tip::tip(&m, &own, hub, kind, false, true);
        let stats = m.history.get(&(hub, kind));
        let price = best.as_ref().map(|b| b.price).or(stats.filter(|s| s.median > 0.0).map(|s| trade::valid(s.median)));
        let gain = |net: f64, n: i64| cost.map(|c| net - c * n as f64);
        let order = price.map(|p| {
            let (fees, net) = cut.order(p, count);
            let known = match (bought, unit) { (Some(c), _) => Some(tip::Cost::Paid(c)), (_, Some(c)) => Some(tip::Cost::Build(c)), _ => None };
            let quick = quick.as_ref().zip(quick_net).filter(|q| q.0.0 == count).map(|q| q.1);
            let warn = stats.map_or(vec![], |s| tip::doubts(p, s, &tip::Sale { count, fees: fees / (p * count as f64), haul: cut.haul(count) / count as f64, cost: known, quick }));
            json!({"price": p, "best": best.as_ref().map(|b| b.best), "own": best.as_ref().and_then(|b| b.own.clone()), "fees": fees, "haul": cut.haul(count), "net": net, "gain": gain(net, count), "warn": warn})
        });
        let quick = quick.map(|(n, isk, low)| json!({"count": n, "price": (n > 0).then_some(low), "isk": isk, "tax": isk * cut.sales, "haul": cut.haul(n), "net": quick_net, "gain": quick_net.and_then(|q| gain(q, n))}));
        let mut row = names;
        row.as_object_mut().unwrap().extend(json!({"volume": t.size.get(&kind), "here": here, "stack": stack.max(count), "time": time, "old": stale, "order": order, "quick": quick, "cost": cost, "paid": bought.is_some(), "source": source.map(|p| p.json(own_)),
            "from": from.iter().map(|(p, b, n)| json!({"place": place(&places, *p), "box": b, "count": n, "here": *p == station})).collect::<Vec<_>>()}).as_object().unwrap().clone());
        items.push(row);
    }
    // Der Hintergrund lädt höchstens fünf Abfragen pro Sekunde, für alles zusammen.
    let mut seen = HashSet::new();
    old.retain(|k| seen.insert(*k));
    let open = old.len();
    m.trade.hurry(old);
    Ok(with(json!({"state": if open > 0 { "loading" } else { "ready" }, "open": open, "deal": terms.deal, "items": items})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pile(id: i64, kind: i64, n: i64, at: i64) -> Value {
        json!({"item_id": id, "type_id": kind, "quantity": n, "location_id": at, "location_flag": "Hangar"})
    }
    #[test]
    fn sold_goods_leave_the_stock() {
        // Kiste 1 zum Verkaufen und Kiste 2 mit Material in Station 60, dazu loses in 60 und 61
        let mut c = json!({"assets": [pile(1, 17, 1, 60), pile(2, 17, 1, 60), pile(10, 34, 5, 1), pile(11, 34, 100, 2), pile(12, 34, 7, 60), pile(13, 34, 9, 61), pile(14, 35, 3, 60)]});
        let marks = HashMap::from([("c1".to_string(), Mark::Sell), ("c2".to_string(), Mark::Material)]);
        let left = |c: &Value| list(&c["assets"]).iter().filter(|a| int(&a["type_id"]) != 17).map(|a| (int(&a["item_id"]), int(&a["quantity"]))).collect::<Vec<_>>();
        let sold = |n: i64| json!({"type": 34, "place": 60, "count": n});
        without(&mut c, &[sold(6)], &marks, &|k| k == 17);
        assert_eq!(left(&c), [(11, 100), (12, 6), (13, 9), (14, 3)]);
        // Zwei Verkäufe nacheinander, mehr als da ist: Das Materiallager bleibt unberührt
        without(&mut c, &[sold(4), sold(50)], &marks, &|k| k == 17);
        assert_eq!(left(&c), [(11, 100), (14, 3)]);
    }
    #[test]
    fn fees_by_hand() {
        let c = Cut { broker: 0.03, sales: 0.05, haul: 2.0, here: 4 };
        // 10 zu 1000: 500 Steuer, 300 Makler, 6 Stück zu 2 ISK holen
        assert_eq!(c.order(1000.0, 10), (800.0, 9188.0));
        assert_eq!(c.quick(10_000.0, 10), 9488.0);
        // Mindestens 100 ISK Maklergebühr. Was schon im Hub liegt, kostet keinen Transport.
        assert_eq!(c.order(100.0, 4), (120.0, 280.0));
    }
    #[test]
    fn hub_first() {
        let b = |s: &str| Some(s.to_string());
        let g = gather(vec![(61, None, 8), (60, b("Kiste"), 2), (60, None, 1), (61, None, 4), (62, None, 9)], 60, 14);
        assert_eq!(g, [(60, b("Kiste"), 2), (60, None, 1), (61, None, 11)]);
        assert!(gather(vec![(60, None, 5)], 60, 0).is_empty());
    }
}
