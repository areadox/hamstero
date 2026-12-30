//! „Planeten“: was die eigenen Kolonien liefern, was es wert ist und was die nächste Verarbeitungsstufe brächte. Nur lesend.
//! ESI rechnet Kolonien nicht weiter. Was Extraktoren und Fabriken seit dem letzten Öffnen im Spiel getan haben, ist
//! deshalb überall geschätzt.
use super::*;
use crate::eve::moment;

const DAY_S: f64 = 86400.0;
/// Weniger gilt als nichts, damit Rundungsreste keine Zeile ergeben.
const LITTLE: f64 = 0.01;

/// Rezept einer Planeten-Fabrik für einen Durchlauf.
struct Schematic {
    out: (i64, f64),
    inputs: Vec<(i64, f64)>,
    /// Sekunden
    cycle: f64,
}
type Book = BTreeMap<i64, Schematic>;
fn book(v: &Value) -> Book {
    let pair = |x: &Value| (int(&x["typeID"]), int(&x["quantity"]) as f64);
    v.as_object().into_iter().flatten().filter(|(_, s)| s["products"][0]["typeID"].is_i64())
        .map(|(k, s)| (k.parse().unwrap_or(0), Schematic { out: pair(&s["products"][0]), inputs: list(&s["materials"]).iter().map(pair).collect(),
            cycle: s["time"].as_f64().unwrap_or(3600.0).max(1.0) })).collect()
}

/// Ein laufendes oder abgelaufenes Extraktor-Programm.
struct Program {
    kind: i64,
    qty: f64,
    cycle: f64,
    start: f64,
    end: f64,
}
impl Program {
    fn read(pin: &Value) -> Option<Program> {
        let x = &pin["extractor_details"];
        Some(Program { kind: x["product_type_id"].as_i64()?, qty: x["qty_per_cycle"].as_f64()?, cycle: x["cycle_time"].as_f64().filter(|c| *c > 0.0)?,
                       start: moment(&pin["install_time"])?, end: moment(&pin["expiry_time"])? })
    }
    /// Ausbeute der ersten `n` Zyklen. Formel und Werte (0,012 und 0,8, im SDE 1683 und 1687) nennt CCP unter
    /// developers.eveonline.com/docs/guides/pi.
    fn yields(&self, n: i64) -> f64 {
        let (width, phase) = (self.cycle / 900.0, self.qty.powf(0.7));
        (0..n.max(0)).map(|i| {
            let t = (i as f64 + 0.5) * width;
            let noise = ((phase + t / 12.0).cos() + (phase / 2.0 + t * 0.2).cos() + (t * 0.5).cos()) / 3.0;
            (width * self.qty / (1.0 + t * 0.012) * (1.0 + 0.8 * noise.max(0.0))).floor()
        }).sum()
    }
    fn cycles(&self, until: f64) -> i64 {
        ((until.min(self.end) - self.start) / self.cycle + 1e-6).floor() as i64
    }
    fn total(&self) -> f64 {
        self.yields(self.cycles(self.end))
    }
    /// Im Mittel über das ganze Programm
    fn per_day(&self) -> f64 {
        self.total() / ((self.end - self.start) / DAY_S).max(self.cycle / DAY_S)
    }
}

struct Colony {
    programs: Vec<Program>,
    /// Schaltplan -> Zahl der Fabriken
    plants: BTreeMap<i64, i64>,
    /// Lager, Startrampe und Kommandozentrale
    store: BTreeMap<i64, i64>,
}
impl Colony {
    fn read(row: &Value) -> Colony {
        let mut c = Colony { programs: vec![], plants: BTreeMap::new(), store: BTreeMap::new() };
        for p in list(&row["pins"]) {
            let plan = p["factory_details"]["schematic_id"].as_i64().or(p["schematic_id"].as_i64());
            if let Some(s) = plan {
                *c.plants.entry(s).or_default() += 1;
            } else if p["extractor_details"].is_object() {
                c.programs.extend(Program::read(p));
            } else {
                for x in list(&p["contents"]) {
                    *c.store.entry(int(&x["type_id"])).or_default() += int(&x["amount"]);
                }
            }
        }
        c
    }
    /// Was pro Tag übrig bleibt (positiv) und was von außerhalb kommen muss (negativ), dazu die Auslastung je Schaltplan.
    /// `bring`: welcher Anteil des Bedarfs von außerhalb kommt, ohne Angabe alles.
    fn flow(&self, book: &Book, now: f64, bring: &HashMap<i64, f64>) -> (BTreeMap<i64, f64>, BTreeMap<i64, f64>) {
        let mut net: BTreeMap<i64, f64> = BTreeMap::new();
        for p in &self.programs {
            *net.entry(p.kind).or_default() += if p.end > now { p.per_day() } else { 0.0 };
        }
        let mut open: Vec<(i64, f64, &Schematic)> = self.plants.iter().filter_map(|(k, n)| Some((*k, *n as f64, book.get(k)?))).collect();
        let local: HashSet<i64> = self.programs.iter().map(|p| p.kind).chain(open.iter().map(|o| o.2.out.0)).collect();
        let most = |o: &(i64, f64, &Schematic)| o.1 * DAY_S / o.2.cycle;
        let mut busy = BTreeMap::new();
        // Erst die Fabriken, deren Zutaten keine andere hier mehr herstellt. Zu knappe Zutaten werden gleichmäßig verteilt.
        while !open.is_empty() {
            let waits = |o: &(i64, f64, &Schematic)| o.2.inputs.iter().any(|i| open.iter().any(|x| x.0 != o.0 && x.2.out.0 == i.0));
            let (mut ready, rest): (Vec<_>, Vec<_>) = open.iter().copied().partition(|o| !waits(o));
            if ready.is_empty() {
                ready = rest.clone(); // Kreise gibt es in den Daten nicht, das hier verhindert nur eine Endlosschleife
            }
            let mut want: HashMap<i64, f64> = HashMap::new();
            for o in ready.iter().chain(&rest) {
                for (k, n) in &o.2.inputs {
                    *want.entry(*k).or_default() += most(o) * n;
                }
            }
            let share: Vec<f64> = ready.iter().map(|o| o.2.inputs.iter().map(|(k, _)| if local.contains(k) {
                (net.get(k).copied().unwrap_or(0.0).max(0.0) / want[k]).min(1.0)
            } else {
                bring.get(k).copied().unwrap_or(1.0)
            }).fold(1.0, f64::min)).collect();
            for (o, s) in ready.iter().zip(share) {
                let runs = most(o) * s;
                busy.insert(o.0, s);
                for (k, n) in &o.2.inputs {
                    *net.entry(*k).or_default() -= runs * n;
                }
                *net.entry(o.2.out.0).or_default() += runs * o.2.out.1;
            }
            open.retain(|o| !busy.contains_key(&o.0));
        }
        net.retain(|_, n| n.abs() >= LITTLE);
        (net, busy)
    }
}
type Flow = (BTreeMap<i64, f64>, BTreeMap<i64, f64>);
/// Alle Kolonien zusammen. Was ein Planet braucht und ein anderer liefert, wird nur so weit verarbeitet, wie es reicht.
fn flows(all: &[Colony], book: &Book, now: f64) -> Vec<Flow> {
    let mut bring = HashMap::new();
    let mut out: Vec<Flow> = vec![];
    for _ in 0..5 {
        out = all.iter().map(|c| c.flow(book, now, &bring)).collect();
        let (mut made, mut need): (HashMap<i64, f64>, HashMap<i64, f64>) = Default::default();
        for (k, n) in out.iter().flat_map(|f| &f.0) {
            *if *n > 0.0 { made.entry(*k) } else { need.entry(*k) }.or_default() += n.abs();
        }
        let next: HashMap<i64, f64> = need.iter().filter_map(|(k, n)| {
            let old = bring.get(k).copied().unwrap_or(1.0);
            made.get(k).map(|m| (*k, (old * m / n).min(1.0)))
        }).collect();
        if next.iter().all(|(k, v)| (bring.get(k).copied().unwrap_or(1.0) - v).abs() < 1e-6) {
            break;
        }
        bring.extend(next);
    }
    out
}
fn total(flows: &[Flow]) -> BTreeMap<i64, f64> {
    let mut sum: BTreeMap<i64, f64> = BTreeMap::new();
    for (k, n) in flows.iter().flat_map(|f| &f.0) {
        *sum.entry(*k).or_default() += n;
    }
    sum.retain(|_, n| n.abs() >= LITTLE);
    sum
}

/// Was die Planeten gerade pro Tag über den eigenen Bedarf hinaus liefern. Leer ohne Zugriff.
pub(super) fn supply(eve: &Eve) -> HashMap<i64, f64> {
    let (Ok(rows), Ok(plans)) = (eve.planets(), eve.schematics()) else { return HashMap::new() };
    let all: Vec<Colony> = list(&rows["rows"]).iter().map(Colony::read).collect();
    total(&flows(&all, &book(&plans), now())).into_iter().filter(|x| x.1 > 0.0).collect()
}
/// Was auf den Planeten liegt, mit dem Namen des Planeten.
pub(super) fn stored(eve: &Eve) -> Vec<(String, BTreeMap<i64, i64>)> {
    let rows = eve.planets().unwrap_or_default();
    list(&rows["rows"]).iter().map(|r| (r["name"].as_str().unwrap_or("Planet").to_string(), Colony::read(r).store)).collect()
}

/// Weg vom eigenen Produkt zu einer höheren Stufe, alles pro Tag.
#[derive(Clone)]
struct Way {
    target: i64,
    units: f64,
    /// Zutaten, die dazukommen müssen
    others: BTreeMap<i64, f64>,
    /// Dauernd laufende Fabriken
    plants: f64,
}
/// Alle Produkte, zu denen sich `kind` weiterverarbeiten lässt, mit allem, was dafür fehlt.
fn ways(book: &Book, kind: i64, units: f64) -> Vec<Way> {
    let (mut out, mut open) = (vec![], vec![Way { target: kind, units, others: BTreeMap::new(), plants: 0.0 }]);
    while let Some(w) = open.pop() {
        for s in book.values() {
            let Some((_, n)) = s.inputs.iter().find(|i| i.0 == w.target) else { continue };
            let runs = w.units / n;
            let mut next = Way { target: s.out.0, units: runs * s.out.1, others: w.others.clone(), plants: w.plants + runs * s.cycle / DAY_S };
            for (k, m) in s.inputs.iter().filter(|i| i.0 != w.target) {
                *next.others.entry(*k).or_default() += runs * m;
            }
            // Vier Stufen, mehr gibt es nicht
            if out.len() < 500 {
                out.push(next.clone());
                open.push(next);
            }
        }
    }
    out
}

/// Bilder der Planetenarten
fn image(kind: &str) -> (i64, &'static str) {
    match kind {
        "temperate" => (11, "Gemäßigt"),
        "ice" => (12, "Eis"),
        "gas" => (13, "Gas"),
        "oceanic" => (2014, "Ozean"),
        "lava" => (2015, "Lava"),
        "barren" => (2016, "Karg"),
        "storm" => (2017, "Sturm"),
        "plasma" => (2063, "Plasma"),
        _ => (0, "Unbekannt"),
    }
}

/// Die Seite „Planeten“. `load`: Verkaufszahlen nachladen.
pub fn view(eve: &mut Eve, shared: &Shared, load: bool) -> Res<Value> {
    let c = eve.character(false)?;
    eve.load_tables()?;
    let (set, rows) = (settings(eve), eve.planets()?);
    let head = |v: Value| {
        let mut h = json!({"allowed": rows["allowed"], "time": rows["time"], "error": rows["error"], "known": !rows["rows"].is_null(), "tax": set["poco"]});
        h.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        h
    };
    if rows["rows"].is_null() {
        return Ok(head(json!({"state": "ready", "colonies": [], "products": [], "buys": []})));
    }
    let (book, world, now) = (book(&eve.schematics()?), shared.places.world(eve).ok(), now());
    let t = eve.tables.as_ref().unwrap();
    let all: Vec<Colony> = list(&rows["rows"]).iter().map(Colony::read).collect();
    let flow = flows(&all, &book, now);
    let sum = total(&flow);
    let tax = set["poco"].as_f64().unwrap_or(10.0) / 100.0;
    // Die Ausfuhr kostet den vollen Satz auf den festen Wert der Ware, die Einfuhr den halben.
    let toll = |k: i64, n: f64| t.planet_value.get(&k).copied().unwrap_or(0.0) * tax * if n > 0.0 { n } else { n.abs() / 2.0 };

    let mut m = shared.lock();
    if load {
        m.asked = now;
    }
    if m.books.is_empty() {
        return Ok(head(json!({"state": "prices", "colonies": [], "products": [], "buys": [],
            "progress": [shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]})));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let mine: Vec<(i64, f64)> = sum.iter().filter(|x| *x.1 > 0.0).map(|x| (*x.0, *x.1)).collect();
    let paths: HashMap<i64, Vec<Way>> = mine.iter().map(|(k, n)| (*k, ways(&book, *k, *n))).collect();
    let kinds: BTreeSet<i64> = flow.iter().flat_map(|f| f.0.keys().copied()).chain(paths.values().flatten().map(|w| w.target)).collect();
    let open = m.want(eve.queue("planets"), kinds.into_iter(), &terms.markets, load);

    let price = |k: i64, n: f64| outlet(&m, &terms, k, n);
    // Zukauf im eingestellten Material-Hub, Preis pro Stück
    let ask = |k: i64, n: f64| buy(m.books[terms.source].get(&k), (n.ceil() as i64).max(1)).map(|c| c / n.ceil().max(1.0));
    let tier = |k: i64| match t.planet_value.get(&k).copied().unwrap_or(0.0) as i64 { 5 => "P0", 400 => "P1", 7200 => "P2", 60000 => "P3", 1200000 => "P4", _ => "" };
    let products: Vec<Value> = mine.iter().map(|&(k, n)| {
        let s = price(k, n);
        let base = s.as_ref().map(|s| n * s.net - toll(k, n));
        // Weiterverarbeiten auf einem anderen Planeten: eigenes Produkt aus- und einführen, Zutaten einführen, Ergebnis ausführen
        let best = base.and_then(|base| paths[&k].iter().filter_map(|w| {
            let sale = price(w.target, w.units).filter(|s| s.enough)?;
            let mut costs = toll(k, n) + toll(k, -n) + toll(w.target, w.units);
            for (o, x) in &w.others {
                // Eigene Überschüsse kosten, was sie sonst brächten
                let own = sum.get(o).is_some_and(|s| *s >= *x);
                costs += x * if own { price(*o, *x)?.net } else { ask(*o, *x)? } + toll(*o, -x) + if own { toll(*o, *x) } else { 0.0 };
            }
            Some((w.units * sale.net - costs - base, w, sale))
        }).max_by(|a, b| a.0.total_cmp(&b.0)));
        json!({"id": k, "name": t.name(k), "tier": tier(k), "per_day": n, "hub": s.as_ref().map(|s| HUBS[s.hub].0), "price": s.as_ref().map(|s| s.price),
            "net": s.as_ref().map(|s| s.net), "enough": s.as_ref().map(|s| s.enough), "toll": toll(k, n), "value": base,
            "next": best.map(|(gain, w, sale)| json!({"id": w.target, "name": t.name(w.target), "tier": tier(w.target), "units": w.units, "gain": gain,
                "hub": HUBS[sale.hub].0, "price": sale.price, "plants": w.plants.ceil(),
                "others": w.others.iter().map(|(o, x)| json!({"id": o, "name": t.name(*o), "per_day": x, "own": sum.get(o).is_some_and(|s| *s >= *x)})).collect::<Vec<_>>()}))})
    }).collect();
    let buys: Vec<Value> = sum.iter().filter(|x| *x.1 < 0.0).map(|(k, n)| json!({"id": k, "name": t.name(*k), "tier": tier(*k), "per_day": -n, "cost": ask(*k, -n).map(|c| -c * n)})).collect();
    let tolls: f64 = flow.iter().flat_map(|f| &f.0).map(|(k, n)| toll(*k, *n)).sum();
    let revenue: f64 = products.iter().filter_map(|p| Some(p["net"].as_f64()? * p["per_day"].as_f64()?)).sum();
    let bought: f64 = buys.iter().filter_map(|b| b["cost"].as_f64()).sum();

    let mut colonies: Vec<Value> = list(&rows["rows"]).iter().zip(&all).zip(&flow).map(|((r, c), f)| {
        let (picture, kind) = image(r["planet_type"].as_str().unwrap_or(""));
        let system = world.as_ref().and_then(|w| w.systems.get(&int(&r["solar_system_id"])));
        let mut programs: Vec<&Program> = c.programs.iter().collect();
        programs.sort_by(|a, b| a.end.total_cmp(&b.end));
        let name = |k: i64| json!({"id": k, "name": t.name(k), "tier": tier(k)});
        let with = |mut v: Value, x: Value| {
            v.as_object_mut().unwrap().extend(x.as_object().unwrap().clone());
            v
        };
        json!({"id": r["planet_id"], "name": r["name"].as_str().map_or(format!("Planet {}", r["planet_id"]), String::from), "system": system.map(|s| &s.name), "security": system.map(|s| s.security), "kind": kind, "image": picture,
            "level": r["upgrade_level"], "seen": moment(&r["last_update"]), "end": programs.first().map(|p| p.end),
            "programs": programs.iter().map(|p| with(name(p.kind), json!({"start": p.start, "end": p.end, "running": p.end > now, "total": p.total(),
                "got": p.yields(p.cycles(now)), "per_day": p.per_day()}))).collect::<Vec<_>>(),
            "plants": c.plants.iter().filter_map(|(s, n)| Some(with(name(book.get(s)?.out.0), json!({"count": n, "busy": f.1.get(s),
                "most": *n as f64 * DAY_S / book[s].cycle * book[s].out.1})))).collect::<Vec<_>>(),
            "makes": f.0.iter().map(|(k, n)| with(name(*k), json!({"per_day": n}))).collect::<Vec<_>>(),
            "store": c.store.iter().filter(|x| *x.1 > 0).map(|(k, n)| with(name(*k), json!({"count": n, "volume": t.size.get(k).map(|s| s * *n as f64)}))).collect::<Vec<_>>(),
            "toll": f.0.iter().map(|(k, n)| toll(*k, *n)).sum::<f64>()})
    }).collect();
    // Abgelaufenes zuerst, dann was als Nächstes abläuft
    colonies.sort_by(|a, b| a["end"].as_f64().unwrap_or(f64::MAX).total_cmp(&b["end"].as_f64().unwrap_or(f64::MAX)));
    Ok(head(json!({"state": if open == 0 { "ready" } else { "loading" }, "open": open, "error": rows["error"].as_str().map(String::from).or(m.error.clone()),
        "colonies": colonies, "products": products, "buys": buys, "tolls": tolls, "revenue": revenue, "bought": bought, "value": revenue - tolls - bought,
        "prices": m.time, "source": HUBS[terms.source].0, "costs": terms.costs(), "share": terms.share * 100.0})))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 70 -> 20 von 71 je halbe Stunde, 71 (40) + 72 (40) -> 5 von 73 je Stunde
    fn plans() -> Book {
        book(&json!({"1": {"time": 1800, "materials": [{"typeID": 70, "quantity": 3000}], "products": [{"typeID": 71, "quantity": 20}]},
                     "2": {"time": 3600, "materials": [{"typeID": 71, "quantity": 40}, {"typeID": 72, "quantity": 40}], "products": [{"typeID": 73, "quantity": 5}]}}))
    }
    fn colony(plants: &[(i64, i64)], programs: Vec<Program>) -> Colony {
        Colony { programs, plants: plants.iter().copied().collect(), store: BTreeMap::new() }
    }
    /// Ein Zyklus pro Tag mit genau dieser Menge ist zu ungenau, daher wird die Menge aus dem Programm gelesen.
    fn drill(qty: f64) -> Program {
        Program { kind: 70, qty, cycle: 1800.0, start: 0.0, end: 95.0 * 1800.0 }
    }
    #[test]
    fn extractor() {
        // Beispiel aus der Anleitung von CCP: 6965 pro Zyklus, 30 Minuten, 95 Zyklen. Nachgerechnet mit deren Python-Fassung.
        let p = drill(6965.0);
        assert_eq!((p.cycles(p.end), p.cycles(0.0), p.cycles(1e9), p.cycles(3599.0)), (95, 0, 95, 1));
        let by_hand = |i: f64| {
            let (t, phase) = ((i + 0.5) * 2.0, 6965f64.powf(0.7));
            let s = ((phase + t / 12.0).cos() + (phase / 2.0 + t / 5.0).cos() + (t / 2.0).cos()) / 3.0;
            (2.0 * 6965.0 / (1.0 + t * 0.012) * (1.0 + 0.8 * s.max(0.0))).floor()
        };
        assert_eq!(p.yields(1), by_hand(0.0));
        assert_eq!(p.total(), (0..95).map(|i| by_hand(i as f64)).sum::<f64>());
        assert!((p.per_day() - p.total() / (95.0 / 48.0)).abs() < 1e-6);
    }
    #[test]
    fn factories() {
        let (b, none) = (plans(), HashMap::new());
        // Zwei Fabriken könnten 288.000 Rohstoff am Tag verarbeiten, da ist, was der Extraktor bringt
        let raw = drill(1000.0).per_day();
        let (net, busy) = colony(&[(1, 2)], vec![drill(1000.0)]).flow(&b, 1.0, &none);
        assert!((busy[&1] - raw / 288000.0).abs() < 1e-9 && (net[&71] - raw / 150.0).abs() < 1e-6 && !net.contains_key(&70));
        // Genug Rohstoff: volle Leistung, der Rest bleibt übrig
        let raw = drill(9000.0).per_day();
        let (net, busy) = colony(&[(1, 1)], vec![drill(9000.0)]).flow(&b, 1.0, &none);
        assert!(busy[&1] == 1.0 && (net[&71] - 960.0).abs() < 1e-9 && (net[&70] - (raw - 144000.0)).abs() < 1e-6);
        // Abgelaufen: nichts geht mehr
        assert!(colony(&[(1, 1)], vec![drill(9000.0)]).flow(&b, 1e9, &none).0.is_empty());
        // Leere Kolonie
        assert!(colony(&[], vec![]).flow(&b, 0.0, &none).0.is_empty());
        // Fabrikplanet: alles von außerhalb
        let (net, busy) = colony(&[(2, 1)], vec![]).flow(&b, 0.0, &none);
        assert!(busy[&2] == 1.0 && (net[&73] - 120.0).abs() < 1e-9 && (net[&71] + 960.0).abs() < 1e-9 && (net[&72] + 960.0).abs() < 1e-9);
    }
    #[test]
    fn between_planets() {
        // Ein Planet liefert 960 am Tag, der andere könnte 1920 davon verarbeiten: halbe Leistung, nur 72 wird zugekauft
        let all = [colony(&[(1, 1)], vec![drill(9000.0)]), colony(&[(2, 2)], vec![])];
        let f = flows(&all, &plans(), 1.0);
        let sum = total(&f);
        assert!((f[1].1[&2] - 0.5).abs() < 1e-6 && (sum[&73] - 120.0).abs() < 1e-3 && !sum.contains_key(&71) && (sum[&72] + 960.0).abs() < 1e-2, "{sum:?}");
    }
    #[test]
    fn refining() {
        let w = ways(&plans(), 70, 144000.0);
        assert_eq!(w.iter().map(|w| w.target).collect::<Vec<_>>(), [71, 73]);
        assert!((w[0].units - 960.0).abs() < 1e-9 && w[0].others.is_empty() && (w[0].plants - 1.0).abs() < 1e-9);
        assert!((w[1].units - 120.0).abs() < 1e-9 && w[1].others == [(72, 960.0)].into() && (w[1].plants - 2.0).abs() < 1e-9);
    }
    #[test]
    fn storage() {
        let c = Colony::read(&json!({"pins": [{"contents": [{"type_id": 71, "amount": 5}]}, {"contents": [{"type_id": 71, "amount": 7}, {"type_id": 70, "amount": 1}]},
            {"schematic_id": 1, "factory_details": {"schematic_id": 1}, "contents": [{"type_id": 70, "amount": 3000}]}, {"schematic_id": 1}, {"type_id": 5},
            {"extractor_details": {"heads": [], "product_type_id": 70}}]}));
        // Was in Fabriken steckt, zählt nicht. Ein Extraktor ohne Programm auch nicht.
        assert_eq!((c.store, c.plants, c.programs.len()), ([(70, 1), (71, 12)].into(), [(1, 2)].into(), 0));
    }
}
