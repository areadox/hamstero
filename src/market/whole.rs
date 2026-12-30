//! „Ganzer Markt“: alle Produkte der Fertigung, auch ohne eigenen Blueprint oder Skill. Gerechnet wird wie bei den
//! Vorschlägen. Reaktionen fehlen, denn für sie gelten andere Anlagen, Indizes und Boni.
use super::scratch::Invention;
use super::*;

/// Verkaufszahlen höchstens einmal am Tag laden, für Items ohne Gewinn nur alle vier Tage.
const DAILY: f64 = 86400.0;
const RARELY: f64 = 4.0 * 86400.0;
/// So viele Zeilen pro Seite in „Alle anzeigen“.
const PAGE: usize = 50;
/// Empfohlen wird nur, was sich in einem halben Jahr bezahlt macht und in dieser Zeit lernen lässt.
const HORIZON: f64 = 180.0;
/// Angenommenes Training: Omega mit 20 Punkten in beiden Attributen, ohne Implantate, in Skillpunkten pro Stunde.
const SPEED: f64 = 1800.0;
/// Bringt ein Item selbst bei unbegrenztem Absatz weniger ISK pro Tag, lohnt sich nicht einmal die Abfrage.
const TINY: f64 = 1e6;
/// Kopieren und Invention kosten nach 2 % des Rechenwerts.
const SCIENCE: f64 = 0.02;

/// Skillpunkte für eine Stufe: 250, 1.415, 8.000, 45.255, 256.000 mal Trainingsfaktor.
fn points(rank: f64, level: i64) -> f64 {
    if level < 1 { 0.0 } else { (250.0 * rank * 32f64.powf((level - 1) as f64 / 2.0)).ceil() }
}
/// Fehlende Skills samt ihren Voraussetzungen: Skill -> (nötig, vorhanden, Skillpunkte)
fn training(t: &Tables, level: &HashMap<i64, i64>, sp: &HashMap<i64, f64>, wants: &[(i64, i64)]) -> BTreeMap<i64, (i64, i64, f64)> {
    let (mut out, mut open): (BTreeMap<i64, (i64, i64, f64)>, Vec<(i64, i64)>) = (BTreeMap::new(), wants.to_vec());
    while let Some((skill, need)) = open.pop() {
        let have = level.get(&skill).copied().unwrap_or(0);
        if have >= need || out.get(&skill).is_some_and(|o| o.0 >= need) {
            continue;
        }
        let (rank, before) = t.training.get(&skill).map_or((1.0, &[][..]), |x| (x.0, &x.1));
        let done = sp.get(&skill).copied().unwrap_or(0.0).max(points(rank, have));
        out.insert(skill, (need, have, (points(rank, need) - done).max(0.0)));
        if have == 0 {
            open.extend(before);
        }
    }
    out
}

/// Kosten einer erfundenen Kopie, auf die Läufe verteilt, mit allen erwarteten Fehlversuchen.
pub(super) struct Research {
    pub chance: f64,
    pub tries: f64,
    /// Datacores und bei T3 das Relikt, für eine gelungene Kopie
    pub materials: f64,
    pub jobs: f64,
}
/// None, wenn der Hub nicht alles anbietet. `decryptor`: einer je Versuch, die Chance enthält ihn schon.
#[allow(clippy::too_many_arguments)]
pub(super) fn research(m: &Market, t: &Tables, i: &Invention, bp: &Value, terms: &Terms, science: Option<(f64, f64)>, chance: f64, decryptor: Option<i64>) -> Option<Research> {
    let tries = 1.0 / chance.max(0.001);
    let price = |kind: i64, n: f64| {
        let whole = (n.ceil() as i64).max(1);
        buy(m.books[terms.source].get(&kind), whole).map(|c| c / whole as f64 * n)
    };
    let mut materials: f64 = i.materials.iter().copied().chain(decryptor.map(|d| (d, 1))).map(|(k, n)| price(k, tries * n as f64)).sum::<Option<f64>>()?;
    let rate = |index: f64| (index * (1.0 - terms.bonus) + terms.tax + SCC) * SCIENCE;
    let (copying, inventing) = science.unwrap_or((GUESSED_INDEX, GUESSED_INDEX));
    let mut job = value(m, bp) * rate(inventing);
    match t.blueprints.get(&i.source) {
        Some(source) => job += value(m, source) * rate(copying),
        None => materials += price(i.source, tries)?,
    }
    Some(Research { chance, tries, materials, jobs: job * tries })
}

/// Woher der Blueprint kommt.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Source {
    Own,
    Original,
    Invent,
    /// Nur als Kopie über Verträge oder gerade nirgends angeboten
    Unknown,
}
/// Blueprint, Rezept, Produkt, Herkunft und die Blueprints, mit denen gerechnet wird
pub(super) type Entry<'a> = (i64, &'a Value, i64, Source, Vec<Print>);
/// Alle handelbaren Produkte der Fertigung: mit eigenem Blueprint, erfundener Kopie (ME 2, TE 4) oder Original ohne Forschung.
fn catalog<'a>(m: &Market, t: &'a Tables, terms: &Terms, skill: &dyn Fn(i64) -> i64, mut own: HashMap<i64, Vec<Print>>) -> (Vec<Entry<'a>>, HashMap<i64, Research>) {
    let Labs { inventions, science, .. } = &*terms.labs;
    let have: HashSet<i64> = own.keys().copied().collect();
    let (mut sources, mut invented) = (vec![], HashMap::new());
    let blank = |me, te, runs, extra| vec![Print { me, te, runs, owned: false, busy: None, place: 0, extra, origin: Origin::Plain }];
    for (id, bp) in &t.blueprints {
        let product = int(&bp["products"][0]["typeID"]);
        if !t.tradable.contains(&product) {
            continue;
        }
        let (source, variants) = if let Some(v) = own.remove(id) {
            (Source::Own, v)
        } else if let Some(i) = inventions.get(id) {
            let r = research(m, t, i, bp, terms, *science, i.odds(t, skill), None);
            let ready = !t.blueprints.contains_key(&i.source) || have.contains(&i.source) || m.offers.contains_key(&i.source);
            let extra = r.as_ref().map_or(0.0, |r| cost::per_run(r, i.runs));
            let known = r.is_some() && ready;
            if let Some(r) = r {
                invented.insert(*id, r);
            }
            (if known { Source::Invent } else { Source::Unknown }, blank(2, 4, Some(i.runs), extra))
        } else {
            (if t.tradable.contains(id) && m.offers.contains_key(id) { Source::Original } else { Source::Unknown }, blank(0, 0, None, 0.0))
        };
        sources.push((*id, bp, product, source, variants));
    }
    (sources, invented)
}
/// Was außer den eigenen Blueprints noch herstellbar wäre, dazu der Stand und ob dafür Skills fehlen. Für die Bedarfsanalyse.
pub(super) fn others<'a>(m: &Market, t: &'a Tables, terms: &Terms, level: &HashMap<i64, i64>, own: HashMap<i64, Vec<Print>>) -> Vec<(Entry<'a>, &'static str)> {
    let (inventions, skill) = (&terms.labs.inventions, |i: i64| level.get(&i).copied().unwrap_or(0));
    catalog(m, t, terms, &skill, own).0.into_iter().map(|e| {
        let mut needs = scratch::levels(&e.1["skills"]);
        if e.3 == Source::Invent {
            needs.extend(&inventions[&e.0].skills);
        }
        let state = match e.3 {
            Source::Unknown => "unknown",
            _ if needs.iter().any(|(s, n)| skill(*s) < *n) => "skill",
            Source::Own => "can",
            _ => "print",
        };
        (e, state)
    }).collect()
}

struct Found<'a> {
    id: i64,
    bp: &'a Value,
    product: i64,
    source: Source,
    state: &'static str,
    variants: usize,
    per_day: f64,
    hub: usize,
    skills: BTreeMap<i64, (i64, i64, f64)>,
    why: Option<&'static str>,
    /// Vorsichtig gerechneter Gewinn pro Tag
    safe: Option<f64>,
}
impl Found<'_> {
    fn sp(&self) -> f64 {
        self.skills.values().map(|s| s.2).sum::<f64>().max(0.0)
    }
}

/// `q`: Suche (q), Kategorie (cat), Hub (hub), Stand (state), Seite (page). `load`: Verkaufszahlen nachladen.
pub fn whole(eve: &mut Eve, shared: &Shared, q: &HashMap<String, String>, load: bool) -> Res<Value> {
    let c = multi::character(eve)?;
    eve.load_tables()?;
    let (set, jobs, places) = (settings(eve), eve.jobs()?, eve.load("places-v2.json"));
    let (world, plan_file) = (shared.places.world(eve).ok(), plan::open(eve, &c, &jobs)?);
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let depot = Depot::new(eve, &c, &set, &jobs, &places)?;
    let (category, titles) = (eve.categories()?, eve.category_names().unwrap_or_default());
    let (supply, points) = (planets::supply(eve), agents::cores(eve));
    let t = eve.tables.as_ref().unwrap();
    let level = levels(&c);
    let sp: HashMap<i64, f64> = list(&c["skills"]["skills"]).iter()
        .filter_map(|s| Some((int(&s["skill_id"]), s["skillpoints_in_skill"].as_f64()?))).collect();
    let skill = |i: i64| level.get(&i).copied().unwrap_or(0);
    let of = |i: i64| int(&category[t.group.get(&i).copied().unwrap_or(0).to_string()]);

    let mut m = shared.lock();
    m.asked = now();
    let today = m.today();
    if m.books.is_empty() {
        let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
        return Ok(json!({"state": "prices", "progress": progress, "error": m.error}));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let inventions = &terms.labs.inventions;
    let near = |i: i64| near(&places, set["system"].as_str(), i);
    let work = industry::work(t, &jobs, industry::stand(&c), now());
    let own = own_prints(&m, t, &terms, &c, &jobs, &near);
    let have: HashSet<i64> = own.keys().copied().collect();

    let mut prints: Vec<Vec<Print>> = vec![];
    let mut found: Vec<Found> = vec![];
    let (sources, invented) = catalog(&m, t, &terms, &skill, own);

    let least = least(&set);
    let (mut wanted, mut seen, mut forecasts) = (vec![], HashSet::new(), vec![]);
    let (mut total, mut missing, checked) = (0usize, 0usize, sources.len());
    for (id, bp, product, source, variants) in sources {
        // Eigene Blueprints, die gerade nicht zu gebrauchen sind: anderer Ort, laufender Job
        let stuck = (source == Source::Own).then(|| site.blocked(t, product, &variants, work.contains_key(&product))).flatten();
        let variants: Vec<Print> = if source == Source::Own && stuck.is_none() { variants.into_iter().filter(|p| site.usable(p)).collect() } else { variants };
        let choice = choose(&m, bp, product, &variants, &terms, None);
        for (hub, hope) in choice.open.iter().filter(|o| o.1 >= TINY) {
            if seen.insert((*hub, product)) {
                wanted.push((-hope, *hub, product));
                missing += 1;
            }
            total += 1;
        }
        total += choice.known.len();
        for &(hub, at, price, volume) in &choice.known {
            let pays = choice.hubs.iter().any(|h| h.0 == hub && h.4 > 0.0);
            if now() - at > if pays { DAILY } else { RARELY } && seen.insert((hub, product)) {
                wanted.push((0.0, hub, product));
            }
            if load && pays && price > 0.0 && volume > 0.0 && !m.forecast.contains(&(hub, product)) {
                forecasts.push(((hub, product), Forecast { date: today, price, volume }));
            }
        }
        let Some(best) = choice.best.filter(|b| b.plan.profit > 0.0) else { continue };
        let mut needs = scratch::levels(&bp["skills"]);
        if source == Source::Invent {
            needs.extend(&inventions[&id].skills);
        }
        let skills = training(t, &level, &sp, &needs);
        let safe = choice.safe.as_ref().map(|s| s.0.plan.per_day);
        let why = stuck.or_else(|| site.hidden(product).then_some("von dir ausgeblendet")).or_else(|| site.forbidden(t, product))
            .or_else(|| barred(value(&m, bp) > 0.0, choice.safe.as_ref().is_none_or(|s| s.0.print.origin != Origin::Missing), choice.safe.as_ref().map(|s| &s.0.plan), least));
        let state = match source {
            Source::Unknown => "unknown",
            _ if !skills.is_empty() => "skill",
            Source::Own if stuck.is_some() => "away",
            Source::Own => "can",
            _ => "print",
        };
        found.push(Found { id, bp, product, source, state, variants: prints.len(), per_day: best.plan.per_day, hub: best.hub, skills, why, safe });
        prints.push(variants);
    }
    // Laden nur, wenn die Seite offen ist oder das Tool im Hintergrund sammelt
    if load {
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        m.whole_wanted = wanted.iter().map(|w| (w.1, w.2, false)).collect();
        m.forecast(forecasts);
    }

    // Preis des Originals, das noch zu kaufen wäre, und wann es sich bezahlt hat
    let original = |f: &Found| match f.source {
        Source::Original => Some(f.id),
        Source::Invent => Some(inventions[&f.id].source).filter(|s| t.blueprints.contains_key(s) && !have.contains(s)),
        _ => None,
    };
    // Ohne Gewinn beim üblichen Preis bezahlt es sich nie
    let days = |f: &Found| original(f).and_then(|i| Some(m.offers[&i].0 / Some(f.safe.unwrap_or(f.per_day)).filter(|p| *p > 0.0)?));
    let shelf = lists::Shelf::new(&c, &jobs, &plan_file, &site);
    let works = lists::Works::new(&plan_file, &shelf, &jobs, t, &m, &terms, &depot, &site, &set, &|k| depot.have(k), true);
    let frame = Frame { m: &m, t, terms: &terms, places: &places, system: set["system"].as_str(), depot: &depot, works: &works, work, planets: supply };
    let full = |f: &Found, careful: bool| {
        let choice = choose(&m, f.bp, f.product, &prints[f.variants], &terms, None);
        let pick = if careful { choice.safe.map(|s| s.0) } else { choice.best };
        let mut v = frame.row(f.id, f.bp, &pick.unwrap(), &choice.hubs);
        let offer = original(f).map(|i| {
            let (price, system, hub) = m.offers[&i];
            let at = world.as_ref().and_then(|w| w.systems.get(&system));
            json!({"id": i, "name": t.name(i), "price": price, "days": days(f), "system": at.map(|s| &s.name), "security": at.map(|s| s.security),
                   "region": world.as_ref().and_then(|w| w.regions.get(&HUBS[hub].1))})
        });
        let invent = (f.source == Source::Invent).then(|| {
            let (i, r) = (&inventions[&f.id], &invented[&f.id]);
            json!({"from": t.name(i.source), "relic": !t.blueprints.contains_key(&i.source), "chance": r.chance, "tries": r.tries, "runs": i.runs,
                   "materials": r.materials, "jobs": r.jobs, "own": have.contains(&i.source),
                   "cores": i.materials.iter().filter_map(|(k, n)| Some(json!({"name": t.name(*k), "need": (r.tries * *n as f64).ceil(), "have": points.get(k)?.0}))).collect::<Vec<_>>()})
        });
        v.as_object_mut().unwrap().extend(json!({"state": f.state, "category": titles[of(f.product).to_string()], "offer": offer, "invent": invent,
            "barred": f.why, "sp": f.sp(), "hours": f.sp() / SPEED, "skills": f.skills.iter().map(|(i, (need, have, sp))|
                json!({"id": i, "name": t.name(*i), "need": need, "have": have, "sp": sp})).collect::<Vec<_>>()}).as_object().unwrap().clone());
        v
    };
    let mut best: Vec<&Found> = found.iter().filter(|f| f.why.is_none() && days(f).is_none_or(|d| d <= HORIZON) && f.sp() / SPEED / 24.0 <= HORIZON).collect();
    best.sort_by(|a, b| b.safe.unwrap_or(0.0).total_cmp(&a.safe.unwrap_or(0.0)));
    let top = |state: &str| best.iter().filter(|f| f.state == state).take(TOP).map(|f| full(f, true)).collect::<Vec<_>>();

    let count = |s: &str| found.iter().filter(|f| f.state == s).count();
    let counts = json!({"can": count("can"), "away": count("away"), "print": count("print"), "skill": count("skill"), "unknown": count("unknown")});
    let mut groups: BTreeMap<i64, usize> = BTreeMap::new();
    for f in &found {
        *groups.entry(of(f.product)).or_default() += 1;
    }
    let get = |k: &str| q.get(k).map_or("", |s| s.trim());
    let (text, cat, hub) = (get("q").to_lowercase(), get("cat").parse::<i64>().ok(), get("hub").parse::<usize>().ok());
    let mut hits: Vec<&Found> = found.iter().filter(|f| {
        let named = text.is_empty() || t.name(f.product).to_lowercase().contains(&text) || t.english.get(&f.product).is_some_and(|e| e.to_lowercase().contains(&text));
        named && cat.is_none_or(|c| of(f.product) == c) && hub.is_none_or(|h| f.hub == h) && (get("state").is_empty() || f.state == get("state"))
    }).collect();
    hits.sort_by(|a, b| b.per_day.total_cmp(&a.per_day));
    let page = get("page").parse::<usize>().unwrap_or(0);
    let rows: Vec<Value> = if q.contains_key("list") { hits.iter().skip(page.saturating_mul(PAGE)).take(PAGE).map(|f| full(f, false)).collect() } else { vec![] };
    Ok(json!({"state": if missing == 0 { "ready" } else { "loading" }, "open": missing, "progress": [total - missing, total], "checked": checked,
        "time": m.time, "error": m.error, "top": {"print": top("print"), "skill": top("skill")}, "counts": counts, "rows": rows, "hits": hits.len(),
        "page": page, "pages": hits.len().div_ceil(PAGE), "source": HUBS[terms.source].0, "horizon": HORIZON, "tiny": TINY, "speed": SPEED,
        "categories": groups.iter().map(|(i, n)| json!({"id": i, "name": titles[i.to_string()], "count": n})).collect::<Vec<_>>()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_points() {
        assert_eq!([1, 2, 3, 4, 5].map(|l| points(1.0, l)), [250.0, 1415.0, 8000.0, 45255.0, 256000.0]);
        assert_eq!((points(5.0, 1), points(5.0, 0)), (1250.0, 0.0));
        // 11 setzt 12 auf 5 voraus, 12 ist auf 4 mit angefangener Stufe 5. 13 gibt es schon.
        let t = Tables { training: [(11, (2.0, vec![(12, 5)])), (12, (1.0, vec![(13, 1)])), (13, (1.0, vec![]))].into(), ..Default::default() };
        let need = training(&t, &[(12, 4), (13, 1)].into(), &[(12, 100_000.0)].into(), &[(11, 1), (11, 2), (13, 1)]);
        assert_eq!(need, [(11, (2, 0, 2829.0)), (12, (5, 4, 156_000.0))].into());
        // Ein Kreis in den Daten hängt nicht
        let t = Tables { training: [(1, (1.0, vec![(2, 1)])), (2, (1.0, vec![(1, 1)]))].into(), ..Default::default() };
        assert_eq!(training(&t, &HashMap::new(), &HashMap::new(), &[(1, 1)]).len(), 2);
    }
    #[test]
    fn invented_copies() {
        // 2 Datacores zu 100 je Versuch, Chance 40 %: 2,5 Versuche, also 500 ISK für 10 Läufe
        let mut m = Market { books: vec![HashMap::new(); 5], ..Default::default() };
        m.books[0].insert(80, vec![(100.0, 1000)]);
        m.adjusted.insert(34, 10.0);
        let bp = |n| json!({"materials": [{"typeID": 34, "quantity": n}], "products": [{"typeID": 1, "quantity": 1}], "time": 8640});
        let t = Tables { blueprints: [(691, bp(100))].into(), ..Default::default() };
        let i = Invention::new(691, 0.4, 10, vec![(80, 2)]);
        let size = HashMap::new();
        let terms = Terms::plain(&size);
        let r = research(&m, &t, &i, &bp(1000), &terms, Some((0.01, 0.02)), 0.4, None).unwrap();
        assert!((r.tries - 2.5).abs() < 1e-9 && (r.materials - 500.0).abs() < 1e-9);
        // Je Versuch: Invention 10.000 * 2 % * 6,25 % und Kopie 1.000 * 2 % * 5,25 %
        assert!((r.jobs - 2.5 * (12.5 + 1.05)).abs() < 1e-9);
        // Die Kopie zählt je Lauf zu den Kosten
        m.books[0].insert(34, vec![(1.0, 1_000_000)]);
        let p = |extra| Print { me: 0, te: 0, runs: Some(10), owned: false, busy: None, place: 0, extra, origin: Origin::Plain };
        let (a, b) = (plan(&m, &bp(10), &p(0.0), &terms, 0, 1000.0, 1e6, None).unwrap(), plan(&m, &bp(10), &p(53.0), &terms, 0, 1000.0, 1e6, None).unwrap());
        assert!(a.runs == 10 && (a.profit - b.profit - 530.0).abs() < 1e-6 && b.extra == 530.0 && b.margin() < a.margin());
        // Fehlt das Angebot, ist der Preis unbekannt. Bei T3 zählt das Relikt mit.
        assert!(research(&m, &t, &Invention::new(691, 0.4, 10, vec![(81, 2)]), &bp(1), &terms, None, 0.4, None).is_none());
        m.books[0].insert(700, vec![(40.0, 100)]);
        assert!((research(&m, &t, &Invention::new(700, 0.4, 10, vec![(80, 2)]), &bp(1), &terms, None, 0.4, None).unwrap().materials - 600.0).abs() < 1e-9);
    }
}
