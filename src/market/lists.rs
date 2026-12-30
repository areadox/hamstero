//! Aus dem Bauplan die Einkaufs- und Verkaufslisten. Es entstehen nur Listen, keine Orders.
use super::cost::Makers;
use super::*;

/// Länger soll ein Verkauf nicht dauern, wenn es einen schnelleren Hub gibt.
pub(super) const PATIENCE: f64 = 30.0;

/// Ein Eintrag im Bauplan. Kopien mit gleicher Forschung zählen zusammen.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct Entry {
    pub blueprint: i64,
    pub me: i64,
    pub te: i64,
    pub copy: bool,
}
impl Entry {
    pub fn read(v: &Value) -> Entry {
        Entry { blueprint: int(&v["blueprint"]), me: int(&v["me"]), te: int(&v["te"]), copy: v["copy"] == true }
    }
    /// Ein Blueprint aus dem Bestand
    pub fn owned(b: &Value) -> Entry {
        Entry { blueprint: int(&b["type_id"]), me: int(&b["material_efficiency"]), te: int(&b["time_efficiency"]), copy: int(&b["quantity"]) == -2 }
    }
    pub fn json(&self, runs: i64) -> Value {
        json!({"blueprint": self.blueprint, "me": self.me, "te": self.te, "copy": self.copy, "runs": runs})
    }
}

/// Gleiche Blueprints des Charakters.
#[derive(Default)]
pub(super) struct Owned {
    /// Läufe der einzelnen freien Kopien, bei Originalen leer
    pub runs: Vec<i64>,
    count: i64,
    /// Davon gerade in einem Job
    busy: i64,
    /// Davon frei und am erlaubten Ort. Bei Kopien dazu deren Läufe.
    ready: i64,
    near: Vec<i64>,
}
/// Alle eigenen Blueprints und was der Bauplan davon schon belegt.
pub(super) struct Shelf {
    pub own: HashMap<Entry, Owned>,
    pub used: HashMap<Entry, i64>,
    /// Stand des Bestands
    stand: f64,
}
impl Shelf {
    pub fn new(c: &Value, open_jobs: &Value, plan: &Value, site: &Site) -> Shelf {
        let (busy, root) = (industry::busy(open_jobs), crate::eve::root(c));
        let mut own: HashMap<Entry, Owned> = HashMap::new();
        for b in list(&c["blueprints"]) {
            let e = Entry::owned(b);
            let copy = e.copy;
            let (o, used) = (own.entry(e).or_default(), busy.contains_key(&int(&b["item_id"])));
            o.count += int(&b["quantity"]).max(1);
            o.busy += used as i64;
            let here = !used && site.here(root(int(&b["location_id"])));
            o.ready += here as i64;
            if copy && !used {
                o.runs.push(int(&b["runs"]));
            }
            if copy && here {
                o.near.push(int(&b["runs"]));
            }
        }
        Shelf { own, stand: industry::stand(c), used: list(plan).iter().map(|p| (Entry::read(p), int(&p["runs"]))).collect() }
    }
    /// Kosten der Kopie je Lauf und woher sie stammt. Es zählt die Kopie mit den meisten Läufen.
    pub fn extra(&self, m: &Market, t: &Tables, terms: &Terms, e: &Entry) -> (f64, Origin) {
        let runs = e.copy.then(|| self.own.get(e).and_then(|o| o.runs.iter().max().copied()).unwrap_or(0));
        terms.labs.copy(m, t, terms, e.blueprint, e.me, e.te, runs)
    }
    /// Ein nutzbarer Blueprint für so viele Läufe, der mit dem wenigsten Material. Dazu die Aufteilung auf Jobs.
    fn maker(&self, blueprint: i64, runs: i64) -> Option<(Entry, Vec<i64>)> {
        let left = |e: &Entry, o: &Owned| o.near.iter().sum::<i64>() - self.used.get(e).copied().unwrap_or(0);
        let (e, o) = self.own.iter().filter(|(e, o)| e.blueprint == blueprint && o.ready > 0 && (!e.copy || left(e, o) >= runs)).max_by_key(|(e, _)| (e.me, !e.copy, e.te))?;
        Some((*e, jobs(runs, e.copy.then_some(&o.near[..]))))
    }
}

/// Läufe auf Jobs verteilen: ein Original schafft alle in einem, jede Kopie nur ihre eigenen.
pub(super) fn jobs(mut runs: i64, copies: Option<&[i64]>) -> Vec<i64> {
    let Some(copies) = copies else { return vec![runs] };
    let mut copies = copies.to_vec();
    copies.sort_by(|a, b| b.cmp(a));
    let mut out = vec![];
    for c in copies {
        let n = c.min(runs);
        if n > 0 {
            out.push(n);
            runs -= n;
        }
    }
    out
}

/// Materialbedarf aller Jobs zusammen. Gerundet wird pro Job.
fn demand<'a>(jobs: impl Iterator<Item = (&'a Value, i64, i64)>, plant: f64) -> BTreeMap<i64, i64> {
    let mut need = BTreeMap::new();
    for (bp, runs, me) in jobs {
        for x in list(&bp["materials"]) {
            *need.entry(int(&x["typeID"])).or_insert(0) += material(int(&x["quantity"]), runs, me, plant);
        }
    }
    need
}

/// Ein Vorprodukt, das zuerst gebaut werden kann.
pub(super) struct Step {
    pub kind: i64,
    pub entry: Entry,
    pub runs: i64,
    units: i64,
    split: Vec<i64>,
    /// So viele Stück fehlen
    missing: i64,
    /// Kosten für die fehlenden Stück: gekauft und selbst gebaut, jeweils zum Marktpreis
    buy: Option<f64>,
    build: Option<f64>,
    pub job: f64,
    /// Kosten der erfundenen Kopien
    pub extra: f64,
    /// Sekunden bis zum Ende des längsten Jobs
    time: f64,
    pub own: bool,
    /// Von Hand festgelegt
    fixed: bool,
}
impl Step {
    fn new(kind: i64, missing: i64, shelf: &Shelf, t: &Tables, terms: &Terms, depot: &Depot, site: &Site) -> Option<Step> {
        let blueprint = *depot.maker.get(&kind)?;
        let bp = &t.blueprints[&blueprint];
        if !site.skilled(bp) || site.forbidden(t, kind).is_some() {
            return None;
        }
        let amount = int(&bp["products"][0]["quantity"]).max(1);
        let runs = (missing + amount - 1) / amount;
        let (entry, split) = shelf.maker(blueprint, runs)?;
        let time = split.iter().max().copied().unwrap_or(0) as f64 * terms.seconds(bp, entry.te);
        Some(Step { kind, entry, runs, units: runs * amount, split, missing, buy: None, build: None, job: 0.0, extra: 0.0, time, own: true, fixed: false })
    }
    fn demand(&self, t: &Tables, plant: f64) -> BTreeMap<i64, i64> {
        let bp = &t.blueprints[&self.entry.blueprint];
        demand(self.split.iter().map(|r| (bp, *r, self.entry.me)), plant)
    }
    pub fn json(&self, t: &Tables) -> Value {
        json!({"id": self.kind, "name": t.name(self.kind), "blueprint": self.entry.blueprint, "me": self.entry.me, "te": self.entry.te, "copy": self.entry.copy,
               "runs": self.runs, "units": self.units, "jobs": self.split.len(), "missing": self.missing, "buy": self.buy, "build": self.build,
               "job": self.job, "time": self.time, "own": self.own, "fixed": self.fixed})
    }
}
/// Reicht das freie Material für so viele Läufe, wenn fehlende Vorprodukte vorher selbst gebaut werden? Dann diese.
#[allow(clippy::too_many_arguments)]
pub(super) fn parts(bp: &Value, me: i64, runs: i64, shelf: &Shelf, t: &Tables, terms: &Terms, depot: &Depot, site: &Site, free: &dyn Fn(i64) -> i64) -> Option<Vec<Step>> {
    let mut left: HashMap<i64, i64> = HashMap::new();
    let mut take = |k: i64, n: i64| {
        let x = left.entry(k).or_insert_with(|| free(k));
        let missing = (n - *x).max(0);
        *x = (*x - n).max(0);
        missing
    };
    let mut open = vec![];
    for (k, n) in demand([(bp, runs, me)].into_iter(), terms.plant.2) {
        let missing = take(k, n);
        if missing > 0 {
            open.push((k, missing));
        }
    }
    let steps: Vec<Step> = open.into_iter().map(|(k, n)| Step::new(k, n, shelf, t, terms, depot, site)).collect::<Option<_>>()?;
    let need: Vec<(i64, i64)> = steps.iter().flat_map(|s| s.demand(t, terms.plant.2)).collect();
    need.into_iter().all(|(k, n)| take(k, n) == 0).then_some(steps)
}

/// Was der Bauplan insgesamt braucht, samt Vorprodukten, die er selbst herstellt.
#[derive(Default)]
pub(super) struct Works {
    pub need: BTreeMap<i64, i64>,
    /// Bedarf je Blueprint im Plan, ohne Vorprodukte
    by: HashMap<i64, BTreeMap<i64, i64>>,
    /// Produkte der Einträge
    pub made: HashMap<i64, i64>,
    /// Aus laufenden Jobs
    soon: HashMap<i64, i64>,
    /// Vorprodukte, die Einkauf oder Bau brauchen. Was andere brauchen, steht vor diesen.
    pub steps: Vec<Step>,
    /// Sekunden, bis ein Produkt des Plans samt seinen Vorprodukten fertig ist, wenn genug Slots frei sind
    ready: HashMap<i64, f64>,
}
/// Stufe in der Fertigung: 0 für Rohstoffe, sonst eins mehr als das höchste Material
pub(super) fn rank(kind: i64, t: &Tables, depot: &Depot, known: &mut HashMap<i64, i64>) -> i64 {
    if let Some(r) = known.get(&kind) {
        return *r;
    }
    known.insert(kind, 0); // ein Kreis in den Daten endet hier
    let r = depot.maker.get(&kind).map_or(0, |b| 1 + list(&t.blueprints[b]["materials"]).iter().map(|x| rank(int(&x["typeID"]), t, depot, known)).max().unwrap_or(0));
    known.insert(kind, r);
    r
}
impl Works {
    /// `have`: vorhandenes Material. `running`: Zählt mit, was aus laufenden Jobs noch kommt?
    #[allow(clippy::too_many_arguments)]
    pub fn new(plan: &Value, shelf: &Shelf, open_jobs: &Value, t: &Tables, m: &Market, terms: &Terms, depot: &Depot, site: &Site, set: &Value, have: &dyn Fn(i64) -> i64, running: bool) -> Works {
        let mut out = Works::default();
        let (mut ranks, mut queue, mut times) = (HashMap::new(), BTreeSet::new(), HashMap::<i64, f64>::new());
        let mut uses: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        for p in list(plan) {
            let e = Entry::read(p);
            let Some(bp) = t.blueprints.get(&e.blueprint) else { continue };
            let copies = e.copy.then(|| shelf.own.get(&e).map_or(&[][..], |o| &o.runs));
            // Läufe in Jobs brauchen kein Material mehr. Ihre Stücke zählen über die Jobs, ohne Abzug des Bestands hier.
            if !running && int(&p["running"]) > 0 {
                let product = int(&bp["products"][0]["typeID"]);
                *out.soon.entry(product).or_default() += int(&p["running"]) * int(&bp["products"][0]["quantity"]).max(1);
            }
            let runs = copies.map_or(int(&p["runs"]), |c| int(&p["runs"]).min(c.iter().sum()));
            if runs < 1 {
                continue;
            }
            let split = jobs(runs, copies);
            let product = int(&bp["products"][0]["typeID"]);
            *out.made.entry(product).or_default() += runs * int(&bp["products"][0]["quantity"]).max(1);
            let time = split.iter().max().copied().unwrap_or(0) as f64 * terms.seconds(bp, e.te);
            times.entry(product).and_modify(|x| *x = x.max(time)).or_insert(time);
            let by = out.by.entry(e.blueprint).or_default();
            for (k, n) in demand(split.into_iter().map(|r| (bp, r, e.me)), terms.plant.2) {
                *by.entry(k).or_default() += n;
                *out.need.entry(k).or_default() += n;
                uses.entry(product).or_default().insert(k);
                queue.insert((rank(k, t, depot, &mut ranks), k));
            }
        }
        if running {
            out.soon = industry::work(t, open_jobs, shelf.stand, now()).into_iter().filter(|w| depot.maker.contains_key(&w.0)).map(|(k, w)| (k, w.count)).collect();
        }
        let (make, purchase) = (list(&set["make"]), list(&set["purchase"]));
        // Von oben nach unten: Wenn ein Vorprodukt an der Reihe ist, steht sein ganzer Bedarf fest.
        while let Some((_, k)) = queue.pop_last() {
            let missing = out.need[&k] - have(k) - out.soon.get(&k).unwrap_or(&0) - out.made.get(&k).unwrap_or(&0);
            if missing < 1 {
                continue;
            }
            let Some(mut s) = Step::new(k, missing, shelf, t, terms, depot, site) else { continue };
            let materials = s.demand(t, terms.plant.2);
            let price = |k: i64, n: i64| buy(m.books[terms.source].get(&k), n);
            s.buy = price(k, missing);
            s.job = value(m, &t.blueprints[&s.entry.blueprint]) * s.runs as f64 * terms.job_rate();
            let (extra, origin) = shelf.extra(m, t, terms, &s.entry);
            s.extra = extra * s.runs as f64;
            s.build = materials.iter().map(|(k, n)| price(*k, *n)).sum::<Option<f64>>().filter(|_| origin != Origin::Missing).map(|c| c + s.job + s.extra);
            s.fixed = make.contains(&json!(k)) || purchase.contains(&json!(k));
            s.own = if s.fixed { make.contains(&json!(k)) } else { s.build.is_some_and(|b| s.buy.is_none_or(|c| b < c)) };
            if s.own {
                times.insert(k, s.time);
                for (x, n) in materials {
                    *out.need.entry(x).or_default() += n;
                    uses.entry(k).or_default().insert(x);
                    queue.insert((rank(x, t, depot, &mut ranks), x));
                }
            }
            out.steps.push(s);
        }
        let mut order: Vec<i64> = times.keys().copied().collect();
        order.sort_by_key(|k| (rank(*k, t, depot, &mut ranks), *k));
        for k in order {
            let before = uses.get(&k).into_iter().flatten().filter_map(|x| out.ready.get(x)).fold(0.0, |a: f64, b| a.max(*b));
            out.ready.insert(k, before + times[&k]);
        }
        out
    }
    /// Bedarf aller anderen Einträge
    pub fn others(&self, blueprint: i64, kind: i64) -> i64 {
        self.need.get(&kind).copied().unwrap_or(0) - self.by.get(&blueprint).and_then(|b| b.get(&kind)).copied().unwrap_or(0)
    }
    fn built(&self, kind: i64) -> i64 {
        self.steps.iter().filter(|s| s.own && s.kind == kind).map(|s| s.units).sum()
    }
    /// Was nicht gekauft werden muss, weil es noch gebaut wird
    pub fn coming(&self, kind: i64) -> i64 {
        self.soon.get(&kind).copied().unwrap_or(0) + self.made.get(&kind).copied().unwrap_or(0) + self.built(kind)
    }
    /// Für den Plan zurückgelegt: (aus dem verkäuflichen Bestand, aus laufenden Jobs, aus dem Plan selbst)
    pub fn kept(&self, kind: i64, depot: &Depot) -> (i64, i64, i64) {
        let need = self.need.get(&kind).copied().unwrap_or(0);
        let left = (need - depot.have(kind)).max(0);
        let soon = left.min(self.soon.get(&kind).copied().unwrap_or(0));
        (depot.kept(kind, need), soon, (left - soon).min(self.made.get(&kind).copied().unwrap_or(0)))
    }
}

struct Purchase {
    kind: i64,
    need: i64,
    have: i64,
    buy: i64,
    /// Kosten im gewählten Hub, None bei zu wenig Angebot
    cost: Option<f64>,
    offered: i64,
    /// Günstigster anderer Hub mit genug Angebot
    other: Option<(usize, f64)>,
}
/// Der Bestand wird vom Gesamtbedarf abgezogen, zählt also über alle Einträge nur einmal.
fn purchases(books: &[HashMap<i64, Book>], source: usize, need: &BTreeMap<i64, i64>, stock: &HashMap<i64, i64>, coming: &dyn Fn(i64) -> i64, deduct: bool) -> Vec<Purchase> {
    need.iter().map(|(&kind, &need)| {
        let have = stock.get(&kind).copied().unwrap_or(0);
        let n = (need - coming(kind) - if deduct { have } else { 0 }).max(0);
        let cost = if n == 0 { Some(0.0) } else { buy(books[source].get(&kind), n) };
        let other = if cost.is_some() { None } else {
            (0..books.len()).filter_map(|h| Some((h, buy(books[h].get(&kind), n)?))).min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let offered = books[source].get(&kind).map_or(0, |b| b.iter().map(|o| o.1).sum());
        Purchase { kind, need, have, buy: n, cost, offered, other }
    }).collect()
}

/// Liste für Multibuy und zum Einfügen in EVE: Name, Tabulator, Menge.
fn multibuy<'a>(rows: impl Iterator<Item = (&'a str, i64)>) -> String {
    rows.filter(|r| r.1 > 0).map(|(name, n)| format!("{name}\t{n}")).collect::<Vec<_>>().join("\n")
}

struct Offer {
    hub: usize,
    price: f64,
    net: f64,
    days: f64,
}
/// Verkaufsmöglichkeiten in allen Hubs mit bekannten Verkaufszahlen, Preise wie in den Vorschlägen.
fn offers(m: &Market, kind: i64, count: i64, t: &Terms) -> Vec<Offer> {
    t.markets.iter().filter_map(|&hub| {
        let s = m.history.get(&(hub, kind))?;
        let ask = m.books[hub].get(&kind).and_then(|b| b.first()).map(|o| o.0);
        let (price, sold) = (quote(ask, s) * s.price_factor, s.volume * s.volume_factor * t.share);
        (price > 0.0 && sold > 0.0).then(|| Offer { hub, price, net: t.net(hub, kind, price) * count as f64, days: count as f64 / sold })
    }).collect()
}
/// Höchster Nettoerlös unter den Hubs, in denen der Verkauf nicht ewig dauert, sonst der schnellste.
fn best(offers: Vec<Offer>) -> Option<Offer> {
    if offers.iter().any(|o| o.days <= PATIENCE) {
        offers.into_iter().filter(|o| o.days <= PATIENCE).max_by(|a, b| a.net.total_cmp(&b.net))
    } else {
        offers.into_iter().min_by(|a, b| a.days.total_cmp(&b.days))
    }
}

/// Prüft einen Eintrag und setzt seine Läufe. Gibt es ihn schon, ersetzt er den alten.
pub(super) fn put(eve: &mut Eve, c: &Value, jobs: &Value, plan: &mut plan::Plan, e: Entry, runs: i64) -> Res<()> {
    eve.load_tables()?;
    if !(1..=plan::RUNS).contains(&runs) || !(0..=10).contains(&e.me) || !(0..=20).contains(&e.te)
        || !eve.tables.as_ref().unwrap().blueprints.contains_key(&e.blueprint) {
        return err(400, "Bitte gib eine ganze Zahl von 1 bis 1.000.000 Läufen ein.");
    }
    if e.copy {
        let busy = industry::busy(jobs);
        let most: i64 = list(&c["blueprints"]).iter().filter(|b| int(&b["quantity"]) == -2 && int(&b["type_id"]) == e.blueprint
            && int(&b["material_efficiency"]) == e.me && int(&b["time_efficiency"]) == e.te && !busy.contains_key(&int(&b["item_id"]))).map(|b| int(&b["runs"])).sum();
        if runs > most {
            return err(400, format!("Deine freien Kopien reichen nur für {most} Läufe."));
        }
    }
    if plan.runs(&e) == 0 && plan.len() >= plan::LINES {
        return err(400, "Im Bauplan ist Platz für 200 Einträge.");
    }
    plan.set(e, runs, plan::clock());
    Ok(())
}

pub fn lists(eve: &mut Eve, shared: &Shared, deduct: bool, with_planets: bool) -> Res<Value> {
    let c = multi::character(eve)?;
    eve.load_tables()?;
    let (set, places, open_jobs) = (settings(eve), eve.load("places-v2.json"), eve.jobs()?);
    let file = plan::load(eve, &c, &open_jobs)?;
    let plan = file.open(list(&open_jobs["rows"]), now());
    let (flow, on_planets, points) = (planets::supply(eve), planets::stored(eve), agents::cores(eve));
    let (own_orders, paid) = (tip::own(eve), wallet::paid(eve));
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let depot = Depot::new(eve, &c, &set, &open_jobs, &places)?;
    let tables = eve.tables.as_ref().unwrap();
    let blueprints = &tables.blueprints;
    let name = |i: i64| tables.name(i);
    let place = |i: i64| places[i.to_string()].as_str().map_or_else(|| format!("Struktur {i}"), String::from);

    let mut m = shared.lock();
    m.asked = now();
    let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
    if m.books.is_empty() {
        return Ok(json!({"state": "prices", "progress": progress, "error": m.error}));
    }
    let (t, _) = terms(&m, &set, &c, tables);
    let shelf = Shelf::new(&c, &open_jobs, &plan, &site);
    let own = &shelf.own;

    // Fürs Einkaufen zählt das Lager auf den Planeten nur auf Wunsch mit.
    let away = |kind: i64| on_planets.iter().filter_map(move |(p, s)| Some((p, *s.get(&kind)?)));
    let mut planets: HashMap<i64, i64> = HashMap::new();
    if with_planets {
        for (kind, n) in on_planets.iter().flat_map(|p| &p.1) {
            *planets.entry(*kind).or_default() += n;
        }
    }
    let usable = |k: i64| if deduct { depot.have(k) } else { 0 } + planets.get(&k).copied().unwrap_or(0);
    let works = Works::new(&plan, &shelf, &open_jobs, tables, &m, &t, &depot, &site, &set, &usable, deduct);
    let stored = |spots: &HashMap<i64, Vec<(i64, i64)>>, kind: i64| {
        let mut p: BTreeMap<i64, i64> = BTreeMap::new();
        spots.get(&kind).into_iter().flatten().for_each(|(at, n)| *p.entry(*at).or_default() += n);
        let mut p: Vec<(String, i64)> = p.into_iter().map(|(at, n)| (place(at), n)).collect();
        p.sort_by(|a, b| b.1.cmp(&a.1));
        p.iter().map(|(p, n)| json!({"place": p, "count": n})).collect::<Vec<_>>()
    };

    let (mut entries, mut made) = (vec![], BTreeMap::<i64, (i64, f64, bool)>::new());
    let (mut job_total, mut job_unknown, mut lab_total, mut lab_unknown) = (0.0, false, 0.0, false);
    for p in list(&plan) {
        let e = Entry::read(p);
        let Some(bp) = blueprints.get(&e.blueprint) else { continue };
        let copies = own.get(&e).filter(|_| e.copy);
        let most = e.copy.then(|| copies.map_or(0, |o| o.runs.iter().sum::<i64>()));
        let wanted = int(&p["runs"]);
        let runs = most.map_or(wanted, |x| wanted.min(x));
        let split = if runs > 0 { jobs(runs, copies.map(|o| o.runs.as_slice())) } else { vec![] };
        let (product, units) = (int(&bp["products"][0]["typeID"]), runs * int(&bp["products"][0]["quantity"]).max(1));
        let value = value(&m, bp);
        let job = value * runs as f64 * t.job_rate();
        job_total += job;
        job_unknown |= value <= 0.0 && runs > 0;
        let (extra, origin) = shelf.extra(&m, tables, &t, &e);
        let lab = extra * runs as f64;
        lab_total += lab;
        lab_unknown |= origin == Origin::Missing && runs > 0;
        // Eigenkosten, um den besten Hub zu bestimmen und vor Verlust zu warnen
        let costs: Vec<Option<f64>> = demand(split.iter().map(|r| (bp, *r, e.me)), t.plant.2).iter().map(|(k, n)| buy(m.books[t.source].get(k), *n)).collect();
        let alone: f64 = costs.iter().flatten().sum();
        let sure = costs.iter().all(Option::is_some) && value > 0.0 && origin != Origin::Missing;
        if units > 0 {
            let x = made.entry(product).or_default();
            *x = (x.0 + units, x.1 + alone + job + lab, x.2 || !sure);
        }
        entries.push(json!({"blueprint": e.blueprint, "me": e.me, "te": e.te, "copy": e.copy, "id": product, "name": name(product),
            "runs": runs, "wanted": wanted, "work": (int(&p["running"]) > 0).then(|| json!({"runs": p["running"], "ready": p["ready"], "until": p["until"]})), "max": most, "units": units, "jobs": split.len(), "job": (value > 0.0).then_some(job), "extra": lab, "origin": origin.json(tables),
            "time": split.iter().max().copied().unwrap_or(0) as f64 * t.seconds(bp, e.te), "ready": works.ready.get(&product),
            // Andere Einträge brauchen dieses Produkt als Material
            "first": works.need.contains_key(&product) && works.kept(product, &depot).2 > 0, "owned": own.contains_key(&e), "count": own.get(&e).map(|o| o.count), "busy": own.get(&e).map(|o| o.busy)}));
    }

    job_total += works.steps.iter().filter(|s| s.own).map(|s| s.job).sum::<f64>();
    lab_total += works.steps.iter().filter(|s| s.own).map(|s| s.extra).sum::<f64>();
    let need = &works.need;
    let shown: HashMap<i64, i64> = need.keys().map(|k| (*k, if deduct || with_planets { usable(*k) } else { depot.have(*k) })).collect();
    let bought = purchases(&m.books, t.source, need, &shown, &|k| works.coming(k), deduct || with_planets);
    let (mut cost, mut volume, mut short, mut no_size) = (0.0, 0.0, 0, 0);
    let buy_rows: Vec<Value> = bought.iter().map(|b| {
        let size = tables.size.get(&b.kind).map(|s| s * b.buy as f64);
        cost += b.cost.unwrap_or(0.0);
        volume += size.unwrap_or(0.0);
        short += b.cost.is_none() as i64;
        no_size += (size.is_none() && b.buy > 0) as i64;
        // Höchster Preis, der für die ganze Menge nötig ist, sonst in dem Hub, der genug hat
        let (at, top) = match b.other { Some((h, _)) => (h, tip::limit(m.books[h].get(&b.kind), b.buy)), None => (t.source, tip::limit(m.books[t.source].get(&b.kind), b.buy)) };
        let pay = top.filter(|_| b.buy > 0).map(|p| json!({"hub": HUBS[at].0, "price": p, "own": tip::seller(&own_orders, at, b.kind, p), "time": m.fresh.get(&(at, b.kind)).map_or(m.time, |f| f.1)}));
        json!({"id": b.kind, "name": name(b.kind), "en": tables.en(b.kind), "region": HUBS[at].1, "pay": pay, "need": b.need, "have": b.have, "buy": b.buy, "cost": b.cost, "volume": size,
               "offered": b.offered, "other": b.other.map(|(h, c)| json!({"hub": HUBS[h].0, "cost": c})),
               "made": made.get(&b.kind).map(|x| x.0).unwrap_or(0) + works.built(b.kind), "soon": works.soon.get(&b.kind), "places": stored(&depot.spots, b.kind),
               "finished": if deduct { depot.from_finished(b.kind, b.need, 0) } else { 0 }, "away": depot.away.get(&b.kind),
               "step": works.steps.iter().find(|s| s.kind == b.kind).map(|s| s.json(tables)),
               "planet": flow.get(&b.kind).map(|n| json!({"per_day": n, "days": b.buy as f64 / n})),
               "on_planets": away(b.kind).map(|(p, n)| json!({"place": p, "count": n})).collect::<Vec<_>>(),
               "points": points.get(&b.kind).map(|p| json!({"now": p.0, "per_day": p.1}))})
    }).collect();
    let copy = |rows: &[(i64, i64)]| json!({
        "de": multibuy(rows.iter().map(|(k, n)| (tables.names.get(k).map_or("", |s| s), *n))),
        "en": multibuy(rows.iter().map(|(k, n)| (tables.english.get(k).or(tables.names.get(k)).map_or("", |s| s), *n)))});
    let show = |kind: i64, count: i64, o: Option<&Offer>, cost: Option<tip::Cost>| json!({"id": kind, "name": name(kind), "en": tables.en(kind), "count": count,
        "region": o.map(|o| HUBS[o.hub].1), "tip": o.map(|o| tip::sale(&m, &own_orders, o.hub, kind, &tip::Sale { count, fees: t.fees(o.hub), haul: t.haul(o.hub, kind), cost, quick: None })),
        "hub": o.map(|o| HUBS[o.hub].0), "price": o.map(|o| o.price), "net": o.map(|o| o.net), "days": o.map(|o| o.days),
        "fees": o.map(|o| o.price * count as f64 * t.fees(o.hub)), "haul": o.map(|o| t.haul(o.hub, kind) * count as f64)});

    // Fertige Items des Plans, nach dem Hub mit dem höchsten Gewinn pro Tag wie in den Vorschlägen
    let mut groups: BTreeMap<usize, Vec<(i64, i64, Option<Offer>)>> = BTreeMap::new();
    let mut unknown = vec![];
    for (&kind, &(count, cost, _)) in &made {
        // Was der Plan selbst weiterverarbeitet, wird nicht verkauft
        let (count, cost) = { let left = count - works.kept(kind, &depot).2; (left, cost * left as f64 / count.max(1) as f64) };
        if count < 1 {
            continue;
        }
        let per_day = |o: &Offer| (o.net - cost) / o.days.max(1.0);
        match offers(&m, kind, count, &t).into_iter().max_by(|a, b| per_day(a).total_cmp(&per_day(b))) {
            Some(o) => groups.entry(o.hub).or_default().push((kind, count, Some(o))),
            None => unknown.push((kind, count, None)),
        }
    }
    let group = |hub: Option<usize>, rows: &[(i64, i64, Option<Offer>)]| json!({
        "hub": hub.map(|h| HUBS[h].0), "rows": rows.iter().map(|(k, n, o)| {
            let (total, cost, unsure) = made[k];
            let unit = cost / total.max(1) as f64;
            let mut v = show(*k, *n, o.as_ref(), (!unsure).then_some(tip::Cost::Build(unit)));
            v["build"] = if unsure { json!({"why": "part"}) } else { json!({"unit": unit, "planned": true, "gain": o.as_ref().map(|o| o.net - unit * *n as f64)}) };
            v
        }).collect::<Vec<_>>(),
        "net": rows.iter().filter_map(|r| r.2.as_ref()).map(|o| o.net).sum::<f64>()});
    let mut sell: Vec<Value> = groups.iter().map(|(h, r)| group(Some(*h), r)).collect();
    if !unknown.is_empty() {
        sell.push(group(None, &unknown));
    }

    // Schon fertig im Bestand: Produkte eigener Blueprints. Gibt es Lager für fertige Sachen, zählt nur deren Inhalt.
    // Was der Bauplan als Vorprodukt braucht, bleibt zurück.
    let products: BTreeSet<i64> = own.keys().filter_map(|e| blueprints.get(&e.blueprint)).map(|b| int(&b["products"][0]["typeID"]))
        .filter(|p| tables.tradable.contains(p)).collect();
    let makers = Makers::new(tables, own_prints(&m, tables, &t, &c, &open_jobs, &|i| near(&places, set["system"].as_str(), i)));
    // Heutige Baukosten zu einer Zeile. Wofür es einen Einkaufspreis gibt, das ist vielleicht zugekauft: Dann zählt der.
    let dress = |kind: i64, count: i64, o: Option<&Offer>| {
        let unit = makers.unit(&m, &t, kind, count);
        let (own, source) = (makers.makes(kind), paid.get(&kind));
        let paid = o.and_then(|o| Some(source?.price(own)? * (1.0 + t.brokers[o.hub])));
        let cost = paid.map(tip::Cost::Paid).or(unit.as_ref().ok().map(|u| tip::Cost::Build(u.cost())));
        let mut v = show(kind, count, o, cost);
        v["build"] = makers.json(&unit, count, o.map(|o| o.net));
        v["paid"] = json!(paid);
        v["source"] = json!(source.map(|p| p.json(own)));
        v
    };
    let kept_row = |k: i64, n: i64| json!({"id": k, "name": name(k), "count": n});
    let kept: Vec<Value> = products.iter().map(|p| (*p, works.kept(*p, &depot).0)).filter(|x| x.1 > 0).map(|(k, n)| kept_row(k, n)).collect();
    let mut done: Vec<(i64, i64, Option<Offer>)> = products.iter().filter_map(|p| {
        let n = depot.ware(*p) - works.kept(*p, &depot).0;
        (n > 0).then(|| (*p, n, best(offers(&m, *p, n, &t))))
    }).collect();
    done.sort_by(|a, b| b.2.as_ref().map_or(-1.0, |o| o.net).total_cmp(&a.2.as_ref().map_or(-1.0, |o| o.net)).then(a.0.cmp(&b.0)));
    let done_rows: Vec<Value> = done.iter().map(|(k, n, o)| {
        let mut v = dress(*k, *n, o.as_ref());
        v["places"] = json!(stored(&depot.ware_spots, *k));
        v["kept"] = json!(works.kept(*k, &depot).0);
        v
    }).collect();

    // Aus laufenden Jobs. Das zählt nirgends zum Bestand, dort steht es erst nach dem Abholen.
    let mut soon: Vec<_> = industry::work(tables, &open_jobs, shelf.stand, now()).into_iter().filter(|(k, _)| tables.tradable.contains(k)).collect();
    soon.sort_by(|a, b| a.1.until.total_cmp(&b.1.until));
    let soon_rows: Vec<Value> = soon.iter().map(|(k, w)| {
        let kept = works.kept(*k, &depot).1;
        let n = w.count - kept;
        let mut v = dress(*k, n, best(offers(&m, *k, n, &t)).as_ref().filter(|_| n > 0));
        v["work"] = w.json();
        v["kept"] = json!(kept);
        v
    }).collect();

    // Fehlende Verkaufszahlen nachladen, der Plan zuerst
    let mut open: Vec<(usize, i64, bool)> = vec![];
    for kind in made.keys().copied().chain(done.iter().map(|d| d.0)).chain(soon.iter().map(|s| s.0)) {
        for &hub in &t.markets {
            if m.books[hub].contains_key(&kind) && m.history.get(&(hub, kind)).is_none_or(|s| now() - s.at > HISTORY_AGE)
                && !open.contains(&(hub, kind, true)) {
                open.push((hub, kind, true));
            }
        }
    }
    let count = open.len();
    // Je Hub eine Liste für Multibuy. Was nur ein anderer Hub in dieser Menge hat, steht bei diesem.
    let mut shops: BTreeMap<usize, Vec<(i64, i64)>> = BTreeMap::new();
    for b in bought.iter().filter(|b| b.buy > 0) {
        shops.entry(b.other.map_or(t.source, |o| o.0)).or_default().push((b.kind, b.buy));
    }
    let multi: Vec<Value> = shops.iter().map(|(h, r)| json!({"hub": HUBS[*h].0, "count": r.len(), "copy": copy(r)})).collect();
    m.list_wanted = open.into();
    Ok(json!({"state": if count == 0 { "ready" } else { "history" }, "open": count, "error": m.error, "progress": progress,
        "time": m.time, "entries": entries, "tick": set["tick"], "jobs_known": open_jobs["allowed"] == true && open_jobs["error"].is_null(),
        "built": file.built(now()).into_iter().filter_map(|(job, b, runs, time)| {
            let p = &blueprints.get(&b)?["products"][0];
            Some(json!({"job": job, "id": p["typeID"], "name": name(int(&p["typeID"])), "units": runs * int(&p["quantity"]).max(1), "runs": runs, "time": time}))
        }).collect::<Vec<_>>(),
        "source": HUBS[t.source].0, "deduct": deduct, "with_planets": with_planets, "has_planets": on_planets.iter().any(|p| !p.1.is_empty()), "share": t.share * 100.0, "costs": t.costs(), "stores": depot.json(), "time_all": works.ready.values().copied().fold(0.0, f64::max),
        "job": job_total, "job_unknown": job_unknown, "extra": lab_total, "extra_unknown": lab_unknown, "invent": set["invent"],
        "buy": {"rows": buy_rows, "cost": cost, "volume": volume, "short": short, "no_size": no_size, "multi": multi,
                "copy": copy(&bought.iter().map(|b| (b.kind, b.buy)).collect::<Vec<_>>())},
        "slots": industry::slots_json(&c, &open_jobs), "started": depot.started, "soon": soon_rows,
        "steps": works.steps.iter().rev().map(|s| { let mut v = s.json(tables); v["ready"] = json!(works.ready.get(&s.kind)); v }).collect::<Vec<_>>(),
        "sell": sell, "done": {"sum": cost::sum(&done_rows), "rows": done_rows, "kept": kept}}))
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn bp(kind: i64, quantity: i64) -> Value {
        json!({"materials": [{"typeID": kind, "quantity": quantity}]})
    }
    #[test]
    fn stock_counts_once() {
        let (a, b) = (bp(34, 100), bp(34, 50));
        // ME 10: 90 + 45 = 135, davon sind 100 da
        let need = demand([(&a, 1, 10), (&b, 1, 10)].into_iter(), 0.0);
        let book: HashMap<i64, Book> = [(34, vec![(5.0, 30), (6.0, 100)])].into();
        let have = [(34, 100)].into();
        let p = &purchases(&[book.clone()], 0, &need, &have, &|_| 0, true)[0];
        // Orderbuch für die Gesamtmenge: 30 zu 5 und 5 zu 6
        assert_eq!((p.need, p.have, p.buy, p.cost), (135, 100, 35, Some(180.0)));
        let p = &purchases(&[book], 0, &need, &have, &|_| 0, false)[0];
        assert_eq!((p.buy, p.cost, p.offered), (135, None, 130));
    }
    #[test]
    fn too_little_supply_names_another_hub() {
        let books: Vec<HashMap<i64, Book>> =
            vec![[(34, vec![(5.0, 10)])].into(), [(34, vec![(9.0, 500)])].into(), [(34, vec![(7.0, 500)])].into()];
        let p = &purchases(&books, 0, &[(34, 100)].into(), &HashMap::new(), &|_| 0, true)[0];
        assert_eq!((p.cost, p.offered, p.other), (None, 10, Some((2, 700.0))));
        let p = &purchases(&books, 0, &[(34, 100)].into(), &[(34, 200)].into(), &|_| 0, true)[0];
        assert_eq!((p.buy, p.cost), (0, Some(0.0)));
    }
    #[test]
    fn copies_are_separate_jobs() {
        assert_eq!(jobs(25, None), [25]);
        assert_eq!(jobs(25, Some(&[5, 10, 10, 10])), [10, 10, 5]);
        // Jeder Job rundet für sich: 3 x 10 Läufe mit 0,9 * 1,05 statt einmal 30
        let b = bp(34, 1);
        assert_eq!(demand([(&b, 3, 10), (&b, 3, 10)].into_iter(), 0.0)[&34], 6);
    }
    #[test]
    fn copy_format() {
        assert_eq!(multibuy([("Tritanium", 1234567), ("Fertig", 0), ("Crystalline Isogen-10", 14)].into_iter()), "Tritanium\t1234567\nCrystalline Isogen-10\t14");
    }
    #[test]
    fn best_hub_sells_in_time() {
        let o = |hub, net, days| Offer { hub, price: 1.0, net, days };
        assert_eq!(best(vec![o(0, 10.0, 2.0), o(1, 90.0, 400.0), o(2, 12.0, 9.0)]).unwrap().hub, 2);
        assert_eq!(best(vec![o(0, 10.0, 60.0), o(1, 90.0, 400.0)]).unwrap().hub, 0);
        assert!(best(vec![]).is_none());
    }

    /// T2-Schiff 1000 (Blueprint 2000) braucht je Lauf ein T1-Schiff 587 und 100 Tritanium, das T1-Schiff (Blueprint 691) 1000 Tritanium.
    struct World { t: Tables, m: Market, size: HashMap<i64, f64>, c: Value, set: Value }
    fn world(t1_price: f64) -> World {
        let bp = |id: i64, product: i64, materials: Value| (id, json!({"time": 100, "products": [{"typeID": product, "quantity": 1}], "materials": materials, "skills": []}));
        let mut t = Tables::default();
        t.blueprints = [bp(2000, 1000, json!([{"typeID": 587, "quantity": 1}, {"typeID": 34, "quantity": 100}])), bp(691, 587, json!([{"typeID": 34, "quantity": 1000}]))].into();
        let mut m = Market::default();
        m.adjusted = [(34, 1.0), (587, 1000.0)].into();
        m.books = vec![[(34, vec![(5.0, 10_000_000)]), (587, vec![(t1_price, 100)])].into(); 5];
        let c = json!({"id": 1, "blueprints": [{"item_id": 1, "type_id": 2000, "location_id": 60, "quantity": -2, "runs": 10, "material_efficiency": 0, "time_efficiency": 0},
            {"item_id": 2, "type_id": 691, "location_id": 60, "quantity": -1, "runs": -1, "material_efficiency": 10, "time_efficiency": 20}]});
        World { t, m, size: HashMap::new(), c, set: json!({"make": [], "purchase": [], "hidden": []}) }
    }
    impl World {
        /// `stock`: (Typ, Stück, zum Verkauf?)
        fn depot(&self, stock: &[(i64, i64, bool)]) -> Depot {
            let assets: Vec<Value> = stock.iter().enumerate().map(|(i, s)| json!({"item_id": 100 + i, "type_id": s.0, "location_id": if s.2 { 61 } else { 60 }, "location_flag": "Hangar", "quantity": s.1})).collect();
            let marks = [("h60".to_string(), depot::Mark::Material), ("h61".to_string(), depot::Mark::Sell)].into();
            Depot::sort(&json!({"assets": assets}), &|_| false, &marks, [(587, 691), (1000, 2000)].into(), &|_| true)
        }
        fn works<R>(&self, plan: Value, stock: &[(i64, i64, bool)], jobs: Value, f: impl Fn(&Works, &Depot, &dyn Fn(i64, &dyn Fn(i64) -> i64) -> Option<Vec<Step>>) -> R) -> R {
            let (none, terms) = (Value::Null, Terms::plain(&self.size));
            let site = Site::new(&self.set, &none, None, &self.c);
            let (depot, shelf) = (self.depot(stock), Shelf::new(&self.c, &jobs, &plan, &site));
            let works = Works::new(&plan, &shelf, &jobs, &self.t, &self.m, &terms, &depot, &site, &self.set, &|k| depot.have(k), true);
            f(&works, &depot, &|runs, free| parts(&self.t.blueprints[&2000], 0, runs, &shelf, &self.t, &terms, &depot, &site, free))
        }
    }
    fn t2(runs: i64) -> Value {
        json!({"blueprint": 2000, "me": 0, "te": 0, "copy": true, "runs": runs})
    }
    fn t1(runs: i64) -> Value {
        json!({"blueprint": 691, "me": 10, "te": 20, "copy": false, "runs": runs})
    }

    #[test]
    fn buy_or_build() {
        // 3 T1-Schiffe selbst: 2700 Tritanium zu 5 = 13.500, dazu Jobkosten. Schätzwert 1000 je Lauf, 3 Läufe, 5 % + 0,25 % + 4 % = 277,50.
        // Zusammen 13.777,50, also 4592,50 je Schiff.
        for (price, own) in [(4600.0, true), (4592.0, false)] {
            world(price).works(json!([t2(3)]), &[], Value::Null, |w, _, _| {
                let s = &w.steps[0];
                assert_eq!((s.kind, s.missing, s.runs, s.own, s.buy, s.fixed), (587, 3, 3, own, Some(3.0 * price), false));
                assert!((s.build.unwrap() - 13777.5).abs() < 1e-6, "{:?}", s.build);
                // Selbst bauen: das Tritanium kommt auf die Liste, das Schiff nicht
                assert_eq!((w.need[&34], w.coming(587)), if own { (300 + 2700, 3) } else { (300, 0) });
                // Erst 3 T1-Läufe zu 80 s, danach 3 T2-Läufe zu 100 s
                assert!((w.ready[&1000] - if own { 540.0 } else { 300.0 }).abs() < 1e-9);
            });
        }
        // Von Hand umgestellt, in beide Richtungen
        for (key, price, own) in [("make", 1.0, true), ("purchase", 1e6, false)] {
            let mut x = world(price);
            x.set[key] = json!([587]);
            x.works(json!([t2(3)]), &[], Value::Null, |w, _, _| assert_eq!((w.steps[0].own, w.steps[0].fixed), (own, true)));
        }
        // Ohne eigenen Blueprint bleibt nur kaufen
        let mut x = world(1e6);
        x.c["blueprints"].as_array_mut().unwrap().pop();
        x.works(json!([t2(3)]), &[], Value::Null, |w, _, _| assert!(w.steps.is_empty() && w.need[&34] == 300));
    }
    #[test]
    fn t1_from_the_finished_store() {
        // 5 T1-Schiffe liegen nur im Fertiglager, der Plan braucht 3: die bleiben zurück, 2 dürfen verkauft werden
        world(9000.0).works(json!([t2(3)]), &[(587, 5, true)], Value::Null, |w, d, _| {
            assert!(w.steps.is_empty());
            assert_eq!((d.have(587), w.kept(587, d), d.ware(587) - w.kept(587, d).0), (5, (3, 0, 0), 2));
            // Für einen weiteren Eintrag sind nur 2 frei, für den eigenen alle
            assert_eq!((d.have(587) - w.others(9, 587), d.have(587) - w.others(2000, 587)), (2, 5));
        });
        // 2 von 3 sind da: eins fehlt, nichts bleibt zum Verkaufen
        world(9000.0).works(json!([t2(3)]), &[(587, 2, true)], Value::Null, |w, d, _| {
            assert_eq!((w.steps[0].missing, w.kept(587, d)), (1, (2, 0, 0)));
            assert_eq!(d.ware(587) - w.kept(587, d).0, 0);
        });
        // Eins im Materiallager geht vor, eins läuft als Job, eins ist geplant: kein weiterer Bau, 4 von 5 geplanten sind für den Verkauf
        let job = json!({"rows": [{"job_id": 1, "blueprint_id": 2, "blueprint_type_id": 691, "activity_id": 1, "runs": 1, "status": "active", "product_type_id": 587, "start_date": "2026-01-01T00:00:00Z", "end_date": "2099-01-01T00:00:00Z"}]});
        world(9000.0).works(json!([t2(3), t1(5)]), &[(587, 1, false)], job, |w, d, _| {
            assert_eq!((w.kept(587, d), w.steps.len(), w.made[&587]), ((0, 1, 1), 0, 5));
        });
    }
    /// 3 T1-Schiffe für 3 T2-Läufe: Auf dem Weg vom Plan über den Job ins Lager zählen sie immer genau einmal.
    #[test]
    fn from_plan_to_store() {
        let x = world(9000.0);
        let job = |status: &str, over: &str| json!({"rows": [{"job_id": 1, "blueprint_id": 2, "blueprint_type_id": 691, "activity_id": 1, "runs": 3, "status": status, "product_type_id": 587,
            "start_date": "2026-01-01T00:00:00Z", "end_date": "2026-01-02T00:00:00Z", "completed_date": over}]});
        let mut c = x.c.clone();
        c["assets_time"] = json!(crate::eve::moment(&json!("2026-01-05T00:00:00Z")));
        let x = World { c, ..x };
        let run = |plan: Value, stock: &[(i64, i64, bool)], jobs: Value| x.works(plan, stock, jobs, |w, d, _| {
            let (kept, made) = (w.kept(587, d), w.made.get(&587).copied().unwrap_or(0));
            // Nichts fehlt, also kein weiterer Bau und kein Kauf, und nichts davon ist zu verkaufen
            assert_eq!((w.steps.len(), kept.0 + kept.1 + kept.2, d.ware(587) - kept.0, made - kept.2), (0, 3, 0, 0));
            (kept, w.need[&34])
        });
        let started = json!({"blueprint": 691, "me": 10, "te": 20, "copy": false, "runs": 0, "running": 3});
        // Geplant: Das Material für die T1-Schiffe steht noch auf der Liste
        assert_eq!(run(json!([t2(3), t1(3)]), &[], Value::Null), ((0, 0, 3), 300 + 2700));
        // Im Job, fertig und abgeholt, aber noch nicht im Bestand
        assert_eq!(run(json!([t2(3), started]), &[], job("active", "")), ((0, 3, 0), 300));
        assert_eq!(run(json!([t2(3)]), &[], job("delivered", "2026-01-06T00:00:00Z")), ((0, 3, 0), 300));
        // Im Bestand, der Job zählt nicht mehr
        assert_eq!(run(json!([t2(3)]), &[(587, 3, true)], job("delivered", "2026-01-04T00:00:00Z")), ((3, 0, 0), 300));
        // Ohne Abzug des Bestands zählt der Job trotzdem: Sein Material ist schon verbaut
        let (none, terms) = (Value::Null, Terms::plain(&x.size));
        let site = Site::new(&x.set, &none, None, &x.c);
        let (jobs, plan) = (job("active", ""), json!([t2(3), started]));
        let (depot, shelf) = (x.depot(&[]), Shelf::new(&x.c, &jobs, &plan, &site));
        let w = Works::new(&plan, &shelf, &jobs, &x.t, &x.m, &terms, &depot, &site, &x.set, &|_| 0, false);
        assert_eq!((w.steps.len(), w.need[&34], w.coming(587)), (0, 300, 3));
    }
    #[test]
    fn intermediate_first() {
        let x = world(9000.0);
        // Tritanium für 2 T2-Läufe samt T1: 2 * 100 + 1800 = 2000
        x.works(json!([]), &[], Value::Null, |_, _, parts| {
            let free = |n: i64| move |k: i64| if k == 34 { n } else { 0 };
            assert_eq!(parts(2, &free(2000)).unwrap()[0].runs, 2);
            assert!(parts(2, &free(1999)).is_none());
            // Sind die T1-Schiffe da, braucht es keinen Schritt vorher
            assert!(parts(2, &|k| if k == 34 { 200 } else { 2 }).unwrap().is_empty());
        });
    }
}
