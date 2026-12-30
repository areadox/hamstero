//! „Container verkaufen“: was in den Lagern für fertige Sachen liegt und ob sich der Verkauf gerade lohnt.
use super::depot::{assign, marks, Mark};
use super::lists::{Shelf, Works, PATIENCE};
use super::*;

/// Ab so viel unter dem üblichen Preis (Median der letzten 30 Tage) heißt es „Warten“.
const GAP: f64 = 0.10;
/// Mit weniger Handelstagen in 30 Tagen gilt ein Hub als zu ruhig, wie bei der Verlässlichkeit „niedrig“.
const TRADED: usize = 10;
/// So lange gelten geladene Kauforders.
pub(super) const BUY_AGE: f64 = 1800.0;
pub(super) const FILE: &str = "sale.json";

/// Kauforder: Preis, Restmenge, Mindestmenge
pub type Bid = (f64, i64, i64);

/// Kauforders, die ein Verkäufer in der Station sicher erreicht: dort aufgegeben oder für die ganze Region.
/// Orders mit Reichweite in Sprüngen aus anderen Systemen bleiben vorsichtshalber weg. Die beste zuerst.
pub(super) fn bids(rows: &Value, station: i64) -> Vec<Bid> {
    let mut out: Vec<Bid> = list(rows).iter()
        .filter(|r| r["is_buy_order"] == true && (int(&r["location_id"]) == station || r["range"] == "region"))
        .map(|r| (r["price"].as_f64().unwrap_or(0.0), int(&r["volume_remain"]), int(&r["min_volume"]))).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}
/// Verkauft sofort an Kauforders und nimmt ihnen die Menge weg: (verkaufte Stück, Erlös vor Steuer, niedrigster nötiger Preis).
/// Orders, deren Mindestmenge nicht erreicht wird, entfallen.
pub(super) fn fill(bids: &mut [Bid], count: i64) -> (i64, f64, f64) {
    let (mut left, mut isk, mut low) = (count, 0.0, 0.0);
    for (price, volume, least) in bids {
        let n = left.min(*volume);
        if n > 0 && n >= *least.min(volume) {
            isk += *price * n as f64;
            left -= n;
            low = *price;
            *volume -= n;
        }
    }
    (count - left, isk, low)
}
/// Sofortverkauf: (verkaufte Stück, Erlös vor Steuer)
pub(super) fn dump(bids: &[Bid], count: i64) -> (i64, f64) {
    let f = fill(&mut bids.to_vec(), count);
    (f.0, f.1)
}

impl Shared {
    /// Lädt Kauforders für die gewünschten Items, höchstens fünf Abfragen pro Sekunde (ESI erlaubt gut sechs).
    pub(super) fn bid(&self, agent: &ureq::Agent, esi: &str, busy: bool) {
        let next = {
            let mut m = self.lock();
            if now() - m.asked < 900.0 { m.bid_wanted.pop_front().or_else(|| m.melt_wanted.pop_front()) } else { None }
        };
        let Some((hub, kind)) = next else { return if !busy { thread::sleep(Duration::from_millis(300)) } };
        let (_, region, station) = HUBS[hub];
        let start = now();
        let (mut rows, mut page) = (vec![], 1);
        let result = loop {
            match get(agent, &format!("{esi}/markets/{region}/orders?order_type=buy&type_id={kind}&page={page}")) {
                Ok((v, pages)) => {
                    rows.extend_from_slice(list(&v));
                    if page >= pages {
                        break Ok(());
                    }
                    page += 1;
                }
                Err(e) if e.status == 400 || e.status == 404 => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        match result {
            Ok(()) => {
                let mut m = self.lock();
                m.bids.insert((hub, kind), (now(), bids(&json!(rows), station)));
                // Während des Abrufs kann die Seite dasselbe noch einmal verlangt haben.
                m.bid_wanted.retain(|k| *k != (hub, kind));
                m.melt_wanted.retain(|k| *k != (hub, kind));
                m.bid_error = None;
            }
            Err(e) => {
                self.lock().bid_error = Some(e.text);
                thread::sleep(Duration::from_secs(30));
            }
        }
        thread::sleep(Duration::from_secs_f64((0.2 * page as f64 - (now() - start)).max(0.0)));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Sell,
    Wait,
    Hard,
}
/// Urteil aus Listenpreis, üblichem Preis, Handelstagen der letzten 30 und geschätzter Verkaufsdauer.
fn judge(price: f64, median: f64, traded: usize, days: f64) -> Verdict {
    if traded < TRADED || days > PATIENCE {
        Verdict::Hard
    } else if median > 0.0 && price <= median * (1.0 - GAP) {
        Verdict::Wait
    } else {
        Verdict::Sell
    }
}

/// Bereiche eines Schiffs, die Fracht enthalten. Ausgerüstetes, Drohnen und Treibstoff gehören zum Schiff.
fn cargo(flag: &str) -> bool {
    ["Cargo", "FleetHangar", "ExpeditionHold", "MobileDepotHold", "MoonMaterialBay", "QuafeBay"].contains(&flag)
        || (flag.starts_with("Specialized") && flag != "SpecializedFuelBay")
}
/// Mögliche Verkaufsquellen: c = Container oder Schiff (Item-Nummer), h = Hangar (Station oder Struktur).
pub(super) struct Stock<'a> {
    pub assets: HashMap<i64, &'a Value>,
    /// Ist dieser Typ ein Container? Alles andere mit Inhalt behandeln wir wie ein Schiff.
    boxes: &'a dyn Fn(i64) -> bool,
}
impl<'a> Stock<'a> {
    pub fn new(c: &'a Value, boxes: &'a dyn Fn(i64) -> bool) -> Stock<'a> {
        Stock { assets: list(&c["assets"]).iter().map(|a| (int(&a["item_id"]), a)).collect(), boxes }
    }
    /// Alle Quellen, in denen ein Gegenstand liegt, die innerste zuerst. Schiffsinhalt zählt nicht zum Hangar.
    pub fn path(&self, a: &'a Value) -> Vec<String> {
        let (mut out, mut at, mut seen) = (vec![], a, HashSet::new());
        loop {
            let up = int(&at["location_id"]);
            let flag = at["location_flag"].as_str().unwrap_or("");
            let Some(parent) = self.assets.get(&up).filter(|_| seen.insert(up)) else {
                if !self.assets.contains_key(&up) && flag == "Hangar" {
                    out.push(format!("h{up}"));
                }
                return out;
            };
            if (self.boxes)(int(&parent["type_id"])) {
                out.push(format!("c{up}"));
            } else {
                if cargo(flag) {
                    out.push(format!("c{up}"));
                }
                return out;
            }
            at = parent;
        }
    }
}

/// Alles, was Lager sein kann, und wofür es gewählt ist. `use`: material oder sell.
pub fn sources(eve: &mut Eve) -> Res<Value> {
    let c = eve.character(false)?;
    eve.load_tables()?;
    let categories = eve.categories()?;
    let t = eve.tables.as_ref().unwrap();
    let places = eve.load("places-v2.json");
    let boxes = |kind: i64| t.group.get(&kind).is_some_and(|g| categories[g.to_string()] == 2);
    let s = Stock::new(&c, &boxes);
    let mut count: BTreeMap<String, i64> = BTreeMap::new();
    let mut inside: HashMap<String, HashMap<i64, i64>> = HashMap::new();
    for a in list(&c["assets"]) {
        for key in s.path(a) {
            *inside.entry(key.clone()).or_default().entry(int(&a["type_id"])).or_default() += int(&a["quantity"]).max(1);
            *count.entry(key).or_default() += 1;
        }
    }
    // Kurzer Inhalt: die drei größten Mengen
    let content = |key: &String| {
        let mut l: Vec<(i64, i64)> = inside[key].iter().map(|(k, n)| (*n, *k)).collect();
        l.sort_by(|a, b| b.cmp(a));
        l.iter().take(3).map(|(n, k)| json!({"name": t.name(*k), "count": n})).collect::<Vec<_>>()
    };
    let set = settings(eve);
    let system = set["system"].as_str().filter(|_| set["material"] == "here");
    let ids: Vec<i64> = count.keys().filter_map(|k| k.strip_prefix('c')?.parse().ok()).collect();
    let names = eve.asset_names(&c, &ids);
    let root = crate::eve::root(&c);
    let place = |i: i64| places[i.to_string()].as_str().map_or_else(|| format!("Struktur {i}"), String::from);
    let saved = eve.load(FILE);
    let marks = marks(&saved, &c["id"]);
    let word = |key: &str| marks.get(key).map(|m| if *m == Mark::Material { "material" } else { "sell" });
    let mut rows: Vec<Value> = count.iter().map(|(key, n)| {
        let id: i64 = key[1..].parse().unwrap_or(0);
        if key.starts_with('h') {
            return json!({"key": key, "kind": "hangar", "name": place(id), "place": place(id), "count": n, "use": word(key), "inside": content(key), "far": system.is_some() && !near(&places, system, id)});
        }
        let kind = int(&s.assets[&id]["type_id"]);
        let own = names[id.to_string()].as_str();
        json!({"key": key, "kind": if boxes(kind) { "box" } else { "ship" }, "name": own.map_or_else(|| t.name(kind), String::from),
               "type": own.map(|_| t.name(kind)), "id": kind, "place": place(root(id)), "count": n, "use": word(key), "inside": content(key), "far": system.is_some() && !near(&places, system, root(id))})
    }).collect();
    rows.sort_by_key(|r| (r["place"].as_str().unwrap_or("").to_string(), r["name"].as_str().unwrap_or("").to_lowercase(), r["key"].to_string()));
    // Ausgewähltes, das es nicht mehr gibt oder das jetzt leer ist
    let missing: Vec<Value> = list(&saved).iter().filter(|x| x["owner"] == c["id"] && !count.contains_key(x["key"].as_str().unwrap_or("")))
        .map(|x| {
            let key = x["key"].as_str().unwrap_or("");
            // Ein Hangar verschwindet nicht, er ist höchstens leer
            let empty = key.starts_with('h') || key.strip_prefix('c').and_then(|k| k.parse().ok()).is_some_and(|i: i64| s.assets.contains_key(&i));
            json!({"key": key, "name": x["name"], "place": x["place"], "empty": empty, "use": word(key)})
        }).collect();
    Ok(json!({"rows": rows, "missing": missing, "time": c["assets_time"].as_f64().or(c["time"].as_f64())}))
}

/// Festlegen, wofür ein Lager da ist: material, sell oder nichts.
pub fn choose(eve: &mut Eve, v: &Value) -> Res<()> {
    let (key, all) = (v["key"].as_str().unwrap_or(""), sources(eve)?);
    let owner = eve.character(false)?["id"].clone();
    let mut saved: Vec<Value> = list(&eve.load(FILE)).to_vec();
    saved.retain(|x| x["key"] != key || x["owner"] != owner);
    if !v["use"].is_null() {
        if v["use"] != "material" && v["use"] != "sell" {
            return err(400, "Ein Lager ist für Material oder für fertige Sachen.");
        }
        let Some(r) = list(&all["rows"]).iter().find(|r| r["key"] == key) else {
            return err(400, "Dieses Lager gibt es in deinen Assets nicht mehr.");
        };
        if saved.len() >= 300 {
            return err(400, "Mehr als 300 Lager lassen sich nicht festlegen.");
        }
        saved.push(json!({"key": key, "owner": owner, "name": r["name"], "place": r["place"], "use": v["use"]}));
    }
    eve.save(FILE, &json!(saved))
}

/// Die Seite „Container verkaufen“.
/// Ohne `quick` werden keine Kauforders nachgeladen, das reicht der Übersicht.
pub fn view(eve: &mut Eve, shared: &Shared, quick: bool) -> Res<Value> {
    let all = sources(eve)?;
    let c = multi::character(eve)?;
    let categories = eve.categories()?;
    let (set, jobs) = (settings(eve), eve.jobs()?);
    let plan = plan::open(eve, &c, &jobs)?;
    let places = eve.load("places-v2.json");
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let depot = Depot::new(eve, &c, &set, &jobs, &places)?;
    let (own_orders, paid) = (tip::own(eve), wallet::paid(eve));
    let t = eve.tables.as_ref().unwrap();
    let chosen: HashMap<&str, &Value> = list(&all["rows"]).iter().filter(|r| r["use"] == "sell").filter_map(|r| Some((r["key"].as_str()?, r))).collect();
    let boxes = |kind: i64| t.group.get(&kind).is_some_and(|g| categories[g.to_string()] == 2);
    let s = Stock::new(&c, &boxes);

    let marks = marks(&eve.load(FILE), &c["id"]);
    // Jeder Stapel zählt nur zum innersten Lager, also nie doppelt.
    let mut items: BTreeMap<i64, BTreeMap<String, i64>> = BTreeMap::new();
    let mut out: [BTreeMap<i64, i64>; 3] = Default::default();
    let mut plexes = 0;
    for a in list(&c["assets"]) {
        let path = s.path(a);
        if assign(&path, &marks) != Some(Mark::Sell) {
            continue;
        }
        let Some(key) = path.into_iter().find(|k| chosen.contains_key(k.as_str())) else { continue };
        let (kind, n) = (int(&a["type_id"]), int(&a["quantity"]));
        if kind == plex::KIND {
            plexes += n; // eigener Markt, eigene Seite
        } else if a["is_blueprint_copy"] == true {
            *out[0].entry(kind).or_default() += n.max(1);
        } else if a["is_singleton"] == true {
            *out[1].entry(kind).or_default() += 1;
        } else if !t.tradable.contains(&kind) {
            *out[2].entry(kind).or_default() += n;
        } else {
            *items.entry(kind).or_default().entry(key).or_default() += n;
        }
    }
    let names = |m: &BTreeMap<i64, i64>| m.iter().map(|(i, n)| json!({"name": t.name(*i), "count": n})).collect::<Vec<_>>();
    let excluded = json!({"copies": names(&out[0]), "assembled": names(&out[1]), "untradable": names(&out[2])});

    let mut m = shared.lock();
    m.asked = now();
    let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
    let head = json!({"missing": list(&all["missing"]).iter().filter(|x| x["use"] == "sell").collect::<Vec<_>>(), "stock_time": all["time"], "chosen": chosen.len(), "excluded": excluded, "plex": plexes, "progress": progress,
                      "error": m.error.clone().or(m.bid_error.clone())});
    let with = |mut v: Value| {
        v.as_object_mut().unwrap().extend(head.as_object().unwrap().clone());
        v
    };
    if chosen.is_empty() {
        m.sale_wanted.clear();
        m.bid_wanted.clear();
        return Ok(with(json!({"state": "empty"})));
    }
    if m.books.is_empty() {
        return Ok(with(json!({"state": "prices"})));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let works = Works::new(&plan, &Shelf::new(&c, &jobs, &plan, &site), &jobs, t, &m, &terms, &depot, &site, &set, &|k| depot.have(k), true);
    let makers = cost::Makers::new(t, own_prints(&m, t, &terms, &c, &jobs, &|i| near(&places, set["system"].as_str(), i)));
    // Vorprodukte für den Bauplan bleiben liegen, angeboten wird nur der Rest.
    let mut kept: Vec<Value> = vec![];
    items.retain(|kind, from| {
        let mut left = works.kept(*kind, &depot).0;
        if left > 0 {
            kept.push(json!({"id": kind, "name": t.name(*kind), "count": left}));
        }
        for n in from.values_mut() {
            let take = left.min(*n);
            *n -= take;
            left -= take;
        }
        from.retain(|_, n| *n > 0);
        !from.is_empty()
    });

    let (mut history, mut orders) = (vec![], vec![]);
    let level = levels(&c);
    let rates = melt::Rates::new(&set, &level);
    // Was der Vergleich mit dem Wiederaufbereiten braucht, kommt erst danach an die Reihe
    let (mut melt_history, mut melt_orders) = (HashSet::new(), HashSet::new());
    let mut rows = vec![];
    // (Hub, Netto, Volumen, Zahl der Items) für „Jetzt verkaufen“ und Netto je Quelle: (jetzt, alles)
    let mut hubs: BTreeMap<usize, (f64, f64, usize)> = BTreeMap::new();
    let mut per_box: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    for (&kind, from) in &items {
        let count: i64 = from.values().sum();
        let mut waiting = false;
        let mut best: Option<(bool, f64, usize, f64, f64)> = None; // (gut handelbar, Rang, Hub, Preis, Tage)
        let mut quick: Option<(usize, i64, f64, f64)> = None; // (Hub, Stück, Erlös, Netto)
        let mut quick_open = false;
        for &hub in &terms.markets {
            let ask = m.books[hub].get(&kind).and_then(|b| b.first()).map(|o| o.0);
            match m.history.get(&(hub, kind)) {
                None => {
                    waiting = true;
                    history.push((hub, kind, true));
                }
                Some(s) => {
                    if now() - s.at > HISTORY_AGE {
                        history.push((hub, kind, true));
                    }
                    let (price, sold) = (quote(ask, s) * s.price_factor, s.volume * s.volume_factor * terms.share);
                    if price > 0.0 && sold > 0.0 {
                        let days = count as f64 / sold;
                        let good = s.days >= TRADED && days <= PATIENCE;
                        // Unter guten Hubs zählt, was übrig bleibt, höchstens zum üblichen Preis. Sonst der schnellste Verkauf.
                        let rank = if good { terms.net(hub, kind, cautious(price, s.median)) } else { -days };
                        if best.is_none_or(|b| (good, rank) > (b.0, b.1)) {
                            best = Some((good, rank, hub, price, days));
                        }
                    }
                }
            }
            match m.bids.get(&(hub, kind)) {
                Some((at, bids)) => {
                    let (n, isk) = dump(bids, count);
                    let net = isk * (1.0 - terms.sales[hub]) - terms.haul(hub, kind) * n as f64;
                    if n > 0 && quick.is_none_or(|q| net > q.3) {
                        quick = Some((hub, n, isk, net));
                    }
                    if now() - at > BUY_AGE {
                        orders.push((hub, kind));
                    }
                }
                None => {
                    quick_open = true;
                    orders.push((hub, kind));
                }
            }
        }
        let volume = t.size.get(&kind).map(|s| s * count as f64);
        let mut row = json!({"id": kind, "name": t.name(kind), "en": t.en(kind), "count": count, "volume": volume, "needed": works.need.get(&kind).filter(|_| !depot.maker.contains_key(&kind)), "kept": works.kept(kind, &depot).0,
            "boxes": from.iter().map(|(k, n)| json!({"name": chosen[k.as_str()]["name"], "count": n})).collect::<Vec<_>>(),
            "quick": quick.map(|(h, n, isk, net)| json!({"hub": HUBS[h].0, "count": n, "net": net, "price": isk / n as f64})),
            "quick_open": quick_open, "verdict": if waiting { "loading" } else { "none" }});
        if let Some((_, _, hub, price, days)) = best.filter(|_| !waiting) {
            let s = &m.history[&(hub, kind)];
            let net = terms.net(hub, kind, price) * count as f64;
            // Frisst der Transport den Erlös auf, lohnt sich der Verkauf nicht
            let verdict = if net > 0.0 { judge(price, s.median, s.days, days) } else { Verdict::Hard };
            // Heutige Baukosten. Sie ändern nichts am Urteil, denn die Ware ist schon da.
            let unit = makers.unit(&m, &terms, kind, count);
            let (own, source) = (makers.makes(kind), paid.get(&kind));
            let paid = source.and_then(|p| p.price(own)).map(|p| p * (1.0 + terms.brokers[hub]));
            let cost = paid.map(tip::Cost::Paid).or(unit.as_ref().ok().map(|u| tip::Cost::Build(u.cost())));
            row["build"] = makers.json(&unit, count, Some(net));
            row["paid"] = json!(paid);
            row["source"] = json!(source.map(|p| p.json(own)));
            let at_once = quick.filter(|q| q.1 == count).map(|q| q.3);
            row.as_object_mut().unwrap().extend(json!({"region": HUBS[hub].1,
                "tip": tip::sale(&m, &own_orders, hub, kind, &tip::Sale { count, fees: terms.fees(hub), haul: terms.haul(hub, kind), cost, quick: at_once }),
                "verdict": match verdict { Verdict::Sell => "sell", Verdict::Wait => "wait", Verdict::Hard => "hard" },
                "hub": HUBS[hub].0, "price": price, "net": net, "fees": price * count as f64 * terms.fees(hub), "haul": terms.haul(hub, kind) * count as f64, "days": days, "median": s.median,
                "gap": if s.median > 0.0 { price / s.median - 1.0 } else { 0.0 }, "trend": s.trend, "traded": s.days}).as_object().unwrap().clone());
            for (k, n) in from {
                let b = per_box.entry(k.as_str()).or_default();
                let part = net * *n as f64 / count as f64;
                *b = (b.0 + if verdict == Verdict::Sell { part } else { 0.0 }, b.1 + part);
            }
            if verdict == Verdict::Sell {
                let h = hubs.entry(hub).or_default();
                *h = (h.0 + net, h.1 + volume.unwrap_or(0.0), h.2 + 1);
            }
        }
        let order = row["net"].as_f64();
        if let Some(v) = melt::versus(&m, t, &rates, &terms, &level, kind, count, order, &mut melt_history, &mut melt_orders) {
            let mut v = v.json(t);
            if waiting {
                v["open"] = json!(true);
                v["better"] = json!(false);
            }
            row["melt"] = v;
        }
        rows.push(row);
    }
    let rank = |v: &Value| ["sell", "wait", "hard", "none", "loading"].iter().position(|k| v["verdict"] == *k);
    let net = |v: &Value| v["net"].as_f64().unwrap_or(0.0);
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(net(b).total_cmp(&net(a))));
    let waiting = history.iter().map(|h| h.1).collect::<BTreeSet<_>>().len();
    // Wertvolles zuerst laden
    let worth = |k: &i64| m.adjusted.get(k).copied().unwrap_or(0.0) * items[k].values().sum::<i64>() as f64;
    history.sort_by(|a, b| worth(&b.1).total_cmp(&worth(&a.1)).then((a.1, a.0).cmp(&(b.1, b.0))));
    orders.sort_by(|a, b| worth(&b.1).total_cmp(&worth(&a.1)).then((a.1, a.0).cmp(&(b.1, b.0))));
    let known: HashSet<Key> = history.iter().map(|h| (h.0, h.1)).collect();
    let mut more: Vec<Key> = melt_history.into_iter().filter(|k| !known.contains(k)).collect();
    more.sort();
    history.extend(more.into_iter().map(|k| (k.0, k.1, false)));
    let known: HashSet<Key> = orders.iter().copied().collect();
    let mut more: Vec<Key> = melt_orders.into_iter().filter(|k| !known.contains(k)).collect();
    more.sort();
    orders.extend(more);
    let (open, open_orders) = (history.len(), orders.len());
    m.sale_wanted = history.into();
    if quick {
        m.bid_wanted = orders.into();
    }

    let boxes: Vec<Value> = list(&all["rows"]).iter().filter(|r| r["use"] == "sell").map(|r| {
        let (now, total) = per_box.get(r["key"].as_str().unwrap_or("")).copied().unwrap_or_default();
        json!({"key": r["key"], "kind": r["kind"], "id": r["id"], "name": r["name"], "place": r["place"], "now": now, "total": total})
    }).collect();
    Ok(with(json!({"state": if open == 0 && (open_orders == 0 || !quick) { "ready" } else { "loading" }, "open": open, "open_items": waiting, "open_orders": open_orders,
        "time": m.time, "sum": cost::sum(&rows), "rows": rows, "boxes": boxes, "share": terms.share * 100.0, "costs": terms.costs(), "sales": terms.sales, "kept": kept,
        "hubs": hubs.iter().map(|(h, (net, vol, count))| json!({"hub": HUBS[*h].0, "net": net, "volume": vol, "count": count})).collect::<Vec<_>>()})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        let v = |price, traded, days| match judge(price, 100.0, traded, days) { Verdict::Sell => "sell", Verdict::Wait => "wait", Verdict::Hard => "hard" };
        assert_eq!([v(120.0, 30, 1.0), v(100.0, 10, 30.0), v(91.0, 30, 1.0)], ["sell"; 3]);
        assert_eq!([v(90.0, 30, 1.0), v(50.0, 30, 1.0)], ["wait"; 2]);
        // Kaum Handel oder zu langer Verkauf geht vor dem Preis
        assert_eq!([v(120.0, 9, 1.0), v(120.0, 30, 31.0), v(50.0, 3, 1.0)], ["hard"; 3]);
    }
    #[test]
    fn instant_sale() {
        let o = |price: f64, volume, least, at, range: &str| json!({"is_buy_order": true, "price": price, "volume_remain": volume,
            "min_volume": least, "location_id": at, "range": range});
        let b = bids(&json!([o(5.0, 10, 1, 1, "station"), o(9.0, 5, 1, 2, "region"), o(99.0, 5, 1, 2, "5"), o(8.0, 100, 50, 1, "10"),
                             {"is_buy_order": false, "price": 500.0, "volume_remain": 9, "min_volume": 1, "location_id": 1, "range": "region"}]), 1);
        assert_eq!(b, [(9.0, 5, 1), (8.0, 100, 50), (5.0, 10, 1)]);
        // 5 zu 9, die Mindestmenge 50 ist mit 7 übrigen nicht erreicht, also 7 zu 5
        assert_eq!(dump(&b, 12), (12, 80.0));
        assert_eq!(dump(&b, 60), (60, 45.0 + 55.0 * 8.0));
        // Es bleibt etwas übrig
        assert_eq!(dump(&b, 30), (15, 95.0));
        assert_eq!(dump(&[(5.0, 3, 10)], 9), (3, 15.0)); // Rest unter der Mindestmenge wird noch ganz bedient
        assert_eq!(dump(&[], 5), (0, 0.0));
        // Der niedrigste nötige Preis, und eine zweite Zeile bekommt nur den Rest
        let mut b = b;
        assert_eq!(fill(&mut b, 12), (12, 80.0, 5.0));
        assert_eq!(fill(&mut b, 60), (60, 480.0, 8.0));
        assert_eq!(fill(&mut b, 60), (43, 335.0, 5.0));
    }
    #[test]
    fn nested_sources() {
        let a = |id, kind, at, flag| json!({"item_id": id, "type_id": kind, "location_id": at, "location_flag": flag, "quantity": 1});
        // Station 60: Container 1 mit Container 2 darin, Schiff 3 mit Fracht, Waffe, Drohne und Container 4
        let c = json!({"assets": [a(1, 17, 60, "Hangar"), a(2, 17, 1, "Unlocked"), a(20, 34, 2, "Unlocked"), a(10, 34, 1, "Unlocked"), a(3, 587, 60, "Hangar"),
            a(30, 34, 3, "Cargo"), a(31, 99, 3, "HiSlot0"), a(32, 98, 3, "DroneBay"), a(4, 17, 3, "Cargo"), a(40, 34, 4, "Unlocked"),
            a(50, 34, 60, "Hangar"), a(51, 34, 60, "AssetSafety")]});
        let boxes = |t: i64| t == 17;
        let s = Stock::new(&c, &boxes);
        let path = |id: i64| s.path(s.assets[&id]).join(" ");
        assert_eq!([path(20), path(10), path(50)], ["c2 c1 h60", "c1 h60", "h60"]);
        // Fracht zählt zum Schiff, aber nicht zum Hangar. Ausgerüstetes und Drohnen zählen nirgends.
        assert_eq!([path(30), path(40), path(31), path(32), path(51)], ["c3", "c4 c3", "", "", ""]);
        // Eine Schleife in den Daten hängt nicht
        let c = json!({"assets": [a(1, 17, 2, "Unlocked"), a(2, 17, 1, "Unlocked")]});
        let s = Stock::new(&c, &boxes);
        assert!(s.path(s.assets[&1]).len() <= 3);
    }
}
