//! „Wiederaufbereiten“: wo ein Item weniger kostet als die Materialien, die bei der Aufbereitung herauskommen.
use super::sale::{dump, view, Bid, BUY_AGE};
use super::scratch::ore_rate;
use super::*;

/// Einziger Skill für Module, Schiffe, Munition und alles andere, was kein Erz oder Eis ist: +2 % je Stufe.
const SCRAP: i64 = 12196;
/// So oft darf ein einzelnes Item geprüft werden. ESI erneuert Orders alle fünf Minuten.
const CHECK_AGE: f64 = 300.0;
/// So viele Zeilen gehen höchstens an die Oberfläche.
const ROWS: usize = 300;

/// Ausbeute und Steuer der Aufbereitung.
pub(super) struct Rates {
    base: f64,
    scrap: f64,
    tax: f64,
}
impl Rates {
    pub(super) fn new(set: &Value, level: &HashMap<i64, i64>) -> Rates {
        let base = set["yield"].as_f64().unwrap_or(50.0) / 100.0;
        Rates { base, scrap: (base * (1.0 + 0.02 * level.get(&SCRAP).copied().unwrap_or(0) as f64)).min(1.0), tax: set["melt_tax"].as_f64().unwrap_or(5.0) / 100.0 }
    }
    /// Losgröße und Materialien je Los nach Ausbeute, noch nicht gerundet.
    fn gives(&self, t: &Tables, level: &HashMap<i64, i64>, kind: i64) -> Option<(i64, Vec<(i64, f64)>)> {
        let (portion, all) = t.melts.get(&kind)?;
        let rate = t.ore_skill.get(&kind).map_or(self.scrap, |s| ore_rate(self.base, &|i| level.get(&i).copied().unwrap_or(0), *s));
        Some((*portion, all.iter().map(|(k, n)| (*k, *n as f64 * rate)).collect()))
    }
}
/// Ganze Stücke aus so vielen Losen, je Material abgerundet.
fn yields(gives: &[(i64, f64)], lots: i64) -> Vec<(i64, i64)> {
    gives.iter().map(|(k, g)| (*k, (g * lots as f64 + 1e-6).floor() as i64)).filter(|g| g.1 > 0).collect()
}

/// Die Materialien aus `lots` Losen sofort an Kauforders verkauft.
#[derive(Clone, Debug, Default)]
struct Melted {
    /// Material, erhalten, davon verkauft, Erlös vor Steuer
    parts: Vec<(i64, i64, i64, f64)>,
    /// Erlös nach Verkaufssteuer
    net: f64,
    /// Aufbereitungssteuer, vorsichtig auf den höheren aus Rechenwert und Kauforder
    tax: f64,
}
fn melted<'a>(gives: &[(i64, f64)], lots: i64, orders: &dyn Fn(i64) -> &'a [Bid], adjusted: &dyn Fn(i64) -> f64, sales: f64, tax: f64) -> Melted {
    let mut out = Melted::default();
    for (k, n) in yields(gives, lots) {
        let bids = orders(k);
        let (sold, isk) = dump(bids, n);
        out.net += isk * (1.0 - sales);
        out.tax += tax * n as f64 * adjusted(k).max(bids.first().map_or(0.0, |b| b.0));
        out.parts.push((k, n, sold, isk));
    }
    out
}

/// Die gewinnbringendste Menge: (Lose, Einkauf, Aufbereitung). Der Gewinn je Los sinkt mit der Menge, weil der Einkauf
/// teurer und die Kauforders schlechter werden. Gesucht wird deshalb erst die beste Preisstufe, dann dazwischen genau.
fn deal(book: &Book, portion: i64, sell: &dyn Fn(i64) -> Melted) -> Option<(i64, f64, Melted)> {
    let profit = |lots: i64| buy(Some(book), lots * portion).map_or(f64::MIN, |c| {
        let x = sell(lots);
        x.net - x.tax - c
    });
    let mut volume = 0;
    let mut steps = vec![1];
    for (_, n) in book {
        volume += n;
        steps.push(volume / portion);
    }
    steps.retain(|n| *n > 0);
    steps.dedup();
    if volume < portion {
        return None;
    }
    // Bei Kleinstmengen frisst die Abrundung alles auf, deshalb nie nach den ersten Stufen aufgeben.
    let (mut at, mut best, mut worse) = (0, f64::MIN, 0);
    for (i, lots) in steps.iter().enumerate() {
        let p = profit(*lots);
        if p > best {
            (at, best, worse) = (i, p, 0);
        } else {
            worse += 1;
            if worse > 12 {
                break;
            }
        }
    }
    let (mut a, mut b) = (steps[at.saturating_sub(1)], steps[(at + 1).min(steps.len() - 1)]);
    let mut lots = steps[at];
    while b - a > 24 {
        let (x, y) = (a + (b - a) / 3, b - (b - a) / 3);
        if profit(x) < profit(y) { a = x } else { b = y }
    }
    for n in a..=b {
        let p = profit(n);
        if p > best {
            (lots, best) = (n, p);
        }
    }
    (best > 0.0).then(|| (lots, buy(Some(book), lots * portion).unwrap(), sell(lots)))
}

/// Aufbereiten gegen Verkaufen für etwas, das schon da ist: je Vergleichsart (Hub, Aufbereiten, Verkaufen).
pub(super) struct Versus {
    quick: Option<(usize, f64, f64)>,
    order: Option<(usize, f64, f64)>,
    pub(super) open: bool,
    lots: i64,
    units: i64,
    parts: Vec<(i64, i64)>,
}
impl Versus {
    /// Gewinnt das Aufbereiten in jeder Vergleichsart, für die es Zahlen gibt?
    fn better(&self) -> bool {
        let all: Vec<_> = self.quick.iter().chain(&self.order).collect();
        !self.open && !all.is_empty() && all.iter().all(|x| x.1 > x.2)
    }
    pub(super) fn json(&self, t: &Tables) -> Value {
        let one = |x: &Option<(usize, f64, f64)>| x.map(|(h, melt, sell)| json!({"hub": HUBS[h].0, "melt": melt, "sell": sell}));
        json!({"quick": one(&self.quick), "order": one(&self.order), "open": self.open, "better": self.better(), "lots": self.lots, "units": self.units,
               "parts": self.parts.iter().map(|(k, n)| json!({"id": k, "name": t.name(*k), "count": n})).collect::<Vec<_>>()})
    }
}
/// Vergleicht nur, was ganze Lose ergibt. `quick`: Erlös beim besten Sofortverkauf derselben Menge, `order`: als Verkaufsorder.
/// Fehlende Zahlen landen in `history` und `orders`.
#[allow(clippy::too_many_arguments)]
pub(super) fn versus(m: &Market, t: &Tables, rates: &Rates, terms: &Terms, level: &HashMap<i64, i64>, kind: i64, count: i64, order: Option<f64>,
                     history: &mut HashSet<Key>, orders: &mut HashSet<Key>) -> Option<Versus> {
    let (portion, gives) = rates.gives(t, level, kind)?;
    let lots = count / portion;
    let parts = yields(&gives, lots);
    if parts.is_empty() {
        return None;
    }
    let units = lots * portion;
    let mut out = Versus { quick: None, order: None, open: false, lots, units, parts };
    let adjusted = |k: i64| m.adjusted.get(&k).copied().unwrap_or(0.0);
    let mut sale: f64 = 0.0;
    let (mut quick, mut listed) = (None::<(usize, f64)>, None::<(usize, f64)>);
    // Was sich nicht verkaufen lässt, muss auch nicht zum Hub
    let quick_net = |hub: usize, b: &[Bid], kind: i64, n: i64| { let (sold, isk) = dump(b, n); isk * (1.0 - terms.sales[hub]) - terms.haul(hub, kind) * sold as f64 };
    for &hub in &terms.markets {
        match m.bids.get(&(hub, kind)) {
            Some((_, b)) => sale = sale.max(quick_net(hub, b, kind, units)),
            None => out.open = true,
        }
        let mut complete = true;
        // Als Verkaufsorder zählt nur ein Hub, der für alle Materialien einen Preis hat.
        let mut isk = Some(0.0);
        for (k, n) in &out.parts {
            if m.bids.get(&(hub, *k)).is_none_or(|b| now() - b.0 > BUY_AGE) {
                orders.insert((hub, *k));
                complete &= m.bids.contains_key(&(hub, *k));
            }
            match m.history.get(&(hub, *k)) {
                Some(s) => {
                    if now() - s.at > HISTORY_AGE {
                        history.insert((hub, *k));
                    }
                    let price = cautious(quote(m.books[hub].get(k).and_then(|b| b.first()).map(|o| o.0), s) * s.price_factor, s.median);
                    isk = isk.filter(|_| price > 0.0).map(|i| i + price * *n as f64);
                }
                None => {
                    history.insert((hub, *k));
                    out.open = true;
                }
            }
        }
        out.open |= !complete;
        let none: &[Bid] = &[];
        let x = melted(&gives, lots, &|k| m.bids.get(&(hub, k)).map_or(none, |b| &b.1), &adjusted, terms.sales[hub], rates.tax);
        let net = x.net - x.tax - x.parts.iter().map(|p| terms.haul(hub, p.0) * p.2 as f64).sum::<f64>();
        if quick.is_none_or(|q| net > q.1) {
            quick = Some((hub, net));
        }
        if let Some(i) = isk.map(|i| i * (1.0 - terms.fees(hub)) - x.tax - x.parts.iter().map(|p| terms.haul(hub, p.0) * p.1 as f64).sum::<f64>()) {
            if listed.is_none_or(|l| i > l.1) {
                listed = Some((hub, i));
            }
        }
    }
    out.quick = quick.filter(|q| q.1 > 0.0 || sale > 0.0).map(|q| (q.0, q.1, sale));
    out.order = listed.zip(order).map(|(l, o)| (l.0, l.1, o * units as f64 / count as f64));
    Some(out)
}

/// Die Seite: günstige Angebote je Hub und die eigenen Sachen aus den gewählten Containern.
pub fn melt(eve: &mut Eve, shared: &Shared) -> Res<Value> {
    let own = view(eve, shared, true)?;
    let c = multi::character(eve)?;
    let set = settings(eve);
    let own_orders = tip::own(eve);
    let t = eve.tables.as_ref().unwrap();
    let mut m = shared.lock();
    m.asked = now();
    let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
    let head = json!({"yield": set["yield"], "tax": set["melt_tax"], "least": set["melt_least"], "progress": progress, "error": m.error.clone().or(m.bid_error.clone()),
        "own": {"state": own["state"], "missing": own["missing"], "rows": list(&own["rows"]).iter()
            .filter(|r| r["melt"]["better"] == true || r["melt"]["quick"]["melt"].as_f64() > r["melt"]["quick"]["sell"].as_f64()
                || r["melt"]["order"]["melt"].as_f64() > r["melt"]["order"]["sell"].as_f64()).filter(|r| r["melt"]["open"] != true).collect::<Vec<_>>()}});
    let with = |mut v: Value| {
        v.as_object_mut().unwrap().extend(head.as_object().unwrap().clone());
        v
    };
    if m.books.is_empty() {
        return Ok(with(json!({"state": "prices"})));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let level = levels(&c);
    let rates = Rates::new(&set, &level);
    let least = set["melt_least"].as_f64().unwrap_or(1e6);
    let adjusted = |k: i64| m.adjusted.get(&k).copied().unwrap_or(0.0);

    let mut wanted: HashMap<Key, f64> = HashMap::new();
    let mut waiting: HashSet<Key> = HashSet::new();
    let (mut rows, mut checked) = (vec![], 0usize);
    let mut oldest = f64::MAX;
    for (hub, books) in m.books.iter().enumerate().filter(|(h, _)| terms.markets.contains(h)) {
        for (&kind, book) in books {
            if !t.tradable.contains(&kind) {
                continue;
            }
            let Some((portion, gives)) = rates.gives(t, &level, kind) else { continue };
            checked += 1;
            // Kauforders liegen nicht über der günstigsten Verkaufsorder. Damit fällt fast alles ohne weitere Abfrage weg.
            let most: f64 = gives.iter().map(|(k, g)| g * books.get(k).and_then(|b| b.first()).map_or(adjusted(*k) * 2.0, |o| o.0)).sum::<f64>() * (1.0 - terms.sales[hub]);
            let gap = most - book[0].0 * portion as f64;
            let units: i64 = book.iter().take_while(|o| o.0 * (portion as f64) < most).map(|o| o.1).sum();
            if gap <= 0.0 || gap * (units / portion) as f64 <= least {
                continue;
            }
            let mut complete = true;
            for (k, _) in &gives {
                let b = m.bids.get(&(hub, *k));
                if b.is_none_or(|b| now() - b.0 > BUY_AGE) {
                    let w = wanted.entry((hub, *k)).or_default();
                    *w = w.max(gap * (units / portion) as f64);
                }
                if b.is_none() {
                    complete = false;
                    waiting.insert((hub, *k));
                }
            }
            if !complete {
                continue;
            }
            let sell = |lots: i64| melted(&gives, lots, &|k| &m.bids[&(hub, k)].1, &adjusted, terms.sales[hub], rates.tax);
            let Some((lots, cost, x)) = deal(book, portion, &sell) else { continue };
            let profit = x.net - x.tax - cost;
            if profit < least {
                continue;
            }
            let units = lots * portion;
            let stand = m.fresh.get(&(hub, kind)).map_or(m.time, |f| f.1);
            let bought = gives.iter().map(|(k, _)| m.bids[&(hub, *k)].0).fold(f64::MAX, f64::min);
            oldest = oldest.min(bought);
            // Höchster Preis, der für diese Menge noch bezahlt wird
            let mut left = units;
            let limit = book.iter().find(|o| { left -= o.1; left <= 0 }).map_or(book[0].0, |o| o.0);
            let listed: Option<f64> = x.parts.iter().map(|p| books.get(&p.0).and_then(|b| b.first()).map(|o| o.0 * p.1 as f64)).sum();
            rows.push((profit, hub, x.parts.iter().filter(|p| p.2 > 0).map(|p| p.0).collect::<Vec<_>>(), json!({"id": kind, "name": t.name(kind), "en": t.en(kind), "region": HUBS[hub].1, "own": tip::seller(&own_orders, hub, kind, limit), "hub": HUBS[hub].0, "hub_id": hub, "units": units, "lots": lots, "portion": portion,
                "cost": cost, "low": book[0].0, "limit": limit, "net": x.net, "tax": x.tax, "profit": profit, "margin": profit / cost, "volume": t.size.get(&kind).map(|s| s * units as f64),
                "listed": listed.map(|l| l * (1.0 - terms.fees(hub)) - x.tax - cost), "time": stand, "bid_time": bought, "checked": m.fresh.contains_key(&(hub, kind)),
                "copy": {"de": format!("{}\t{units}", t.name(kind)), "en": format!("{}\t{units}", t.english.get(&kind).cloned().unwrap_or_else(|| t.name(kind)))},
                "parts": x.parts.iter().map(|(k, n, sold, isk)| json!({"id": k, "name": t.name(*k), "count": n, "sold": sold, "isk": isk})).collect::<Vec<_>>()})));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Ein besserer Fund am selben Hub braucht dieselben Kauforders
    let mut used: HashSet<Key> = HashSet::new();
    for (_, hub, parts, row) in rows.iter_mut() {
        let shares = parts.iter().filter(|k| used.contains(&(*hub, **k))).count() > 0;
        row["shared"] = json!(shares);
        used.extend(parts.iter().map(|k| (*hub, *k)));
    }
    let mut wanted: Vec<(Key, f64)> = wanted.into_iter().collect();
    wanted.sort_by(|a, b| waiting.contains(&b.0).cmp(&waiting.contains(&a.0)).then(b.1.total_cmp(&a.1)).then(a.0.cmp(&b.0)));
    m.melt_wanted = wanted.iter().map(|w| w.0).collect();
    Ok(with(json!({"state": if waiting.is_empty() { "ready" } else { "loading" }, "open": waiting.len(), "time": m.time, "bid_time": (oldest < f64::MAX).then_some(oldest),
        "checked": checked, "found": rows.len(), "scrap": rates.scrap * 100.0, "sales": terms.sales, "costs": terms.costs(),
        "rows": rows.into_iter().take(ROWS).map(|r| r.3).collect::<Vec<_>>()})))
}

/// Verkaufsorders eines einzelnen Items neu laden. Innerhalb von fünf Minuten hätte ESI nichts Neues.
pub fn check(eve: &Eve, shared: &Shared, hub: usize, kind: i64) -> Res<Value> {
    if hub >= HUBS.len() || kind < 1 {
        return err(400, "Dieses Item gibt es nicht.");
    }
    {
        let mut m = shared.lock();
        if m.books.is_empty() {
            return err(400, "Die Marktpreise werden noch geladen.");
        }
        if let Some((_, stand)) = m.fresh.get(&(hub, kind)).filter(|f| now() - f.0 < CHECK_AGE) {
            return Ok(json!({"time": stand, "again": false}));
        }
        // Gilt schon jetzt, damit mehrere Klicks nicht mehrere Abfragen auslösen
        let time = m.time;
        m.fresh.insert((hub, kind), (now(), time));
    }
    let load = || -> Res<(Book, f64)> {
        let (mut book, mut stand, mut page) = (vec![], now(), 1);
        loop {
            let r = http(&eve.agent, &format!("{}/markets/{}/orders?order_type=sell&type_id={kind}&page={page}", eve.esi, HUBS[hub].1), None, &[("X-Compatibility-Date", COMPAT.into())])?;
            let pages = r.pages;
            stand = r.modified.unwrap_or(stand).min(stand);
            for o in list(&json(r)?).iter().filter(|o| o["is_buy_order"] != true && int(&o["location_id"]) == HUBS[hub].2) {
                book.push((o["price"].as_f64().unwrap_or(f64::MAX), int(&o["volume_remain"])));
            }
            if page >= pages {
                book.sort_by(|a: &(f64, i64), b| a.0.total_cmp(&b.0));
                return Ok((book, stand));
            }
            page += 1;
        }
    };
    let result = load();
    let mut m = shared.lock();
    match result {
        Ok((book, stand)) => {
            if book.is_empty() {
                m.books[hub].remove(&kind);
            } else {
                m.books[hub].insert(kind, book);
            }
            m.fresh.insert((hub, kind), (now(), stand));
            Ok(json!({"time": stand, "again": true}))
        }
        Err(e) => {
            m.fresh.remove(&(hub, kind));
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(scrap: i64) -> Rates {
        Rates::new(&json!({"yield": 50, "melt_tax": 5}), &[(SCRAP, scrap)].into())
    }
    #[test]
    fn lots_and_rounding() {
        let t = Tables { melts: [(1, (1, vec![(34, 101), (35, 1)])), (2, (100, vec![(34, 400)])), (3, (100, vec![(34, 400)]))].into(), ore_skill: [(3, 60377)].into(), ..Default::default() };
        // Schrott: nur Scrapmetal Processing, 50 % * 1,1
        let level = [(3385, 5), (3389, 5), (60377, 5)].into();
        let (portion, g) = rates(5).gives(&t, &level, 1).unwrap();
        assert!(portion == 1 && (g[0].1 - 55.55).abs() < 1e-9);
        // Abgerundet wird je Material über alle Lose, ein einzelnes Stück geht verloren
        assert_eq!((yields(&g, 1), yields(&g, 2)), (vec![(34, 55)], vec![(34, 111), (35, 1)]));
        // Erz: Reprocessing, Reprocessing Efficiency und der Erzskill
        let (portion, g) = rates(5).gives(&t, &level, 3).unwrap();
        assert!(portion == 100 && (g[0].1 - 400.0 * 0.5 * 1.15 * 1.1 * 1.1).abs() < 1e-9);
        assert!((rates(0).gives(&t, &level, 2).unwrap().1[0].1 - 200.0).abs() < 1e-9 && rates(0).gives(&t, &level, 9).is_none());
    }
    #[test]
    fn both_order_books() {
        // Je Stück 10 Material. Kauforders: 100 zu 10, danach zu 6. Verkaufssteuer 10 %, Aufbereitungssteuer 5 % auf mindestens 8 ISK.
        let gives = [(34, 10.0)];
        let orders: Vec<Bid> = vec![(10.0, 100, 1), (6.0, 1000, 1)];
        let sell = |lots| melted(&gives, lots, &|_| &orders, &|_| 8.0, 0.1, 0.05);
        let x = sell(12);
        assert!((x.net - (1000.0 + 120.0) * 0.9).abs() < 1e-9 && (x.tax - 0.05 * 120.0 * 10.0).abs() < 1e-9);
        assert_eq!(x.parts, [(34, 120, 120, 1120.0)]);
        // Bis 10 Stück bringt eines 90 - 5 = 85, danach 54 - 5 = 49. Gekauft wird zu 40, zu 60 nur bis zur zehnten.
        let (lots, cost, x) = deal(&vec![(40.0, 4), (60.0, 50), (90.0, 9)], 1, &sell).unwrap();
        assert_eq!((lots, cost), (10, 160.0 + 360.0));
        assert!((x.net - x.tax - cost - (850.0 - 520.0)).abs() < 1e-9);
        // Billiger als 49 lohnt sich auch darüber hinaus
        assert_eq!(deal(&vec![(40.0, 30)], 1, &sell).unwrap().0, 30);
        // Kein Gewinn, zu wenig für ein Los, keine Kauforder
        assert!(deal(&vec![(85.0, 30)], 1, &sell).is_none() && deal(&vec![(1.0, 99)], 100, &sell).is_none());
        assert!(deal(&vec![(1.0, 99)], 1, &|l| melted(&gives, l, &|_| &[], &|_| 8.0, 0.1, 0.05)).is_none());
        // Nur volle Lose: 250 Stück sind zwei zu 100
        let (lots, cost, _) = deal(&vec![(0.1, 250)], 100, &sell).unwrap();
        assert_eq!((lots, cost), (2, 20.0));
        // Was die Kauforders nicht aufnehmen, zählt nichts, kostet aber Steuer
        let few: Vec<Bid> = vec![(10.0, 5, 1)];
        let x = melted(&gives, 1, &|_| &few, &|_| 8.0, 0.1, 0.05);
        assert!((x.net - 45.0).abs() < 1e-9 && (x.tax - 5.0).abs() < 1e-9 && x.parts[0].2 == 5);
    }
    #[test]
    fn exact_optimum() {
        // Gegen stures Durchprobieren aller Mengen
        let gives = [(34, 7.3), (35, 1.7)];
        let orders = [vec![(10.0, 90, 1), (8.0, 300, 1), (5.0, 900, 1)], vec![(40.0, 30, 1), (22.0, 200, 1)]];
        let sell = |lots| melted(&gives, lots, &|k| &orders[(k - 34) as usize], &|_| 1.0, 0.04, 0.05);
        for a in 20..60 {
            let book: Book = vec![(a as f64, 13), (a as f64 * 1.2, 40), (a as f64 * 1.5, 77), (a as f64 * 2.0, 500)];
            let best = (1..=315).map(|n| { let x = sell(n); x.net - x.tax - buy(Some(&book), n * 2).unwrap() }).fold(f64::MIN, f64::max);
            let got = deal(&book, 2, &sell).map_or(0.0, |d| d.2.net - d.2.tax - d.1);
            assert!((best.max(0.0) - got) <= best.abs() * 0.01, "{a}: {best} {got}");
        }
    }
    #[test]
    fn same_kind_of_comparison() {
        let v = |quick, order| Versus { quick, order, open: false, lots: 1, units: 1, parts: vec![] }.better();
        assert!(v(Some((0, 10.0, 5.0)), Some((0, 20.0, 15.0))) && v(Some((0, 10.0, 0.0)), None));
        // Sofort besser, als Order schlechter: kein klarer Rat
        assert!(!v(Some((0, 10.0, 5.0)), Some((0, 20.0, 25.0))) && !v(None, None) && !v(Some((0, 5.0, 5.0)), None));
    }
}
