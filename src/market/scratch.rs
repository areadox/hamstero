//! „Von Grund auf“: zerlegt ein Item bis zu den Rohstoffen, ganz ohne Marktkäufe. Auch hier entstehen nur Listen.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Build,
    React,
    Planet,
}
/// Rezept für ein Produkt. `source`: Blueprint oder Planeten-Schaltplan, `time`: Sekunden pro Lauf.
pub struct Recipe {
    kind: Kind,
    source: i64,
    out: i64,
    materials: Vec<(i64, i64)>,
    time: f64,
    skills: Vec<(i64, i64)>,
}
type Book = HashMap<i64, Recipe>;

/// Ein eigener Blueprint, `runs` None beim Original.
#[derive(Clone)]
struct Own {
    me: i64,
    te: i64,
    runs: Option<i64>,
}
/// Invention eines Blueprints. Eine Kopie hat ohne Decryptor immer ME 2 und TE 4.
pub(super) struct Invention {
    pub(super) source: i64,
    chance: f64,
    pub(super) runs: i64,
    pub(super) materials: Vec<(i64, i64)>,
    pub(super) skills: Vec<(i64, i64)>,
    /// Weitere mögliche Ausgangsstücke, bei T3 mehrere Relikte
    others: usize,
}

#[derive(Clone, PartialEq, Debug)]
struct Job {
    runs: i64,
    me: i64,
    te: i64,
    owned: bool,
}
impl Invention {
    #[cfg(test)]
    pub(super) fn new(source: i64, chance: f64, runs: i64, materials: Vec<(i64, i64)>) -> Invention {
        Invention { source, chance, runs, materials, skills: vec![], others: 0 }
    }
    /// Erfolgschance mit den vorhandenen Skills, mindestens mit denen, ohne die der Versuch gar nicht erlaubt ist.
    pub(super) fn odds(&self, t: &Tables, skill: &dyn Fn(i64) -> i64) -> f64 {
        let have = |x: &&(i64, i64)| skill(x.0).max(x.1);
        let code = |x: &&(i64, i64)| t.english.get(&x.0).unwrap_or(&t.name(x.0)).ends_with("Encryption Methods");
        let encryption: i64 = self.skills.iter().filter(code).map(|x| have(&x)).sum();
        let science: i64 = self.skills.iter().filter(|x| !code(x)).map(|x| have(&x)).sum();
        chance(self.chance, science, encryption)
    }
}
/// Läufe auf Blueprints verteilen: ein eigenes Original schafft alles, Kopien nur ihre Läufe. Für den Rest fehlt ein
/// Blueprint. Lässt er sich erfinden, dann in Kopien zu `invented` Läufen mit ME 2 und TE 4, sonst mit ME 0 und TE 0.
fn split(mut runs: i64, own: &[Own], invented: Option<i64>) -> Vec<Job> {
    if runs <= 0 {
        return vec![];
    }
    if let Some(o) = own.iter().filter(|o| o.runs.is_none()).max_by_key(|o| (o.me, o.te)) {
        return vec![Job { runs, me: o.me, te: o.te, owned: true }];
    }
    let mut copies: Vec<&Own> = own.iter().collect();
    copies.sort_by_key(|o| std::cmp::Reverse((o.me, o.te, o.runs)));
    let mut out = vec![];
    for o in copies {
        let n = o.runs.unwrap_or(0).min(runs);
        if n > 0 {
            out.push(Job { runs: n, me: o.me, te: o.te, owned: true });
            runs -= n;
        }
    }
    while let Some(n) = invented.filter(|n| *n > 0 && runs > 0) {
        out.push(Job { runs: n.min(runs), me: 2, te: 4, owned: false });
        runs -= n.min(runs);
    }
    if runs > 0 {
        out.push(Job { runs, me: 0, te: 0, owned: false });
    }
    out
}

/// Alle Zwischenprodukte, jedes nach allem, was es braucht. Dazu Kanten, die einen Kreis schlössen: Dort muss das
/// Material schon vorhanden sein, denn es entsteht nur aus sich selbst.
fn order(book: &Book, target: i64) -> (Vec<i64>, HashSet<(i64, i64)>) {
    fn visit(book: &Book, i: i64, open: &mut Vec<i64>, done: &mut Vec<i64>, seen: &mut HashSet<i64>, cut: &mut HashSet<(i64, i64)>) {
        seen.insert(i);
        open.push(i);
        for (m, _) in &book[&i].materials {
            if open.contains(m) {
                cut.insert((i, *m));
            } else if book.contains_key(m) && !seen.contains(m) {
                visit(book, *m, open, done, seen, cut);
            }
        }
        open.pop();
        done.push(i);
    }
    let (mut done, mut cut) = (vec![], HashSet::new());
    if book.contains_key(&target) {
        visit(book, target, &mut vec![], &mut done, &mut HashSet::new(), &mut cut);
    }
    done.reverse();
    (done, cut)
}

#[derive(Debug, Default)]
struct Step {
    item: i64,
    need: i64,
    /// Aus dem Bestand gedeckt
    have: i64,
    runs: i64,
    made: i64,
    jobs: Vec<Job>,
    /// Material über alle Jobs, schon gerundet
    uses: Vec<(i64, i64)>,
    /// Erst dran, wenn alle kleineren Stufen fertig sind
    level: usize,
}
/// Schritte in Baureihenfolge und Rohstoffe als (nötig, aus dem Bestand). Der Bedarf an einem Zwischenprodukt wird über
/// alle Zweige gesammelt und erst dann auf ganze Läufe gerundet. `stock` wird dabei verbraucht, zählt also nur einmal.
fn calculate(book: &Book, target: i64, count: i64, own: &HashMap<i64, Vec<Own>>, inventions: &HashMap<i64, Invention>,
             plant: f64, stock: &mut HashMap<i64, i64>) -> (Vec<Step>, BTreeMap<i64, (i64, i64)>) {
    let (order, cut) = order(book, target);
    let mut take = |kind: i64, need: i64| {
        let s = stock.entry(kind).or_default();
        let n = need.min(*s);
        *s -= n;
        n
    };
    let mut need: HashMap<i64, i64> = [(target, count)].into();
    let mut raw: BTreeMap<i64, i64> = BTreeMap::new();
    let mut steps = vec![];
    for &item in &order {
        let (r, need_here) = (&book[&item], need.get(&item).copied().unwrap_or(0));
        // Das Ziel selbst soll neu gebaut werden.
        let have = if item == target { 0 } else { take(item, need_here) };
        let runs = (need_here - have + r.out - 1) / r.out;
        let jobs = if r.kind == Kind::Build {
            split(runs, own.get(&r.source).map_or(&[], |o| o), inventions.get(&r.source).map(|i| i.runs))
        } else if runs > 0 {
            vec![Job { runs, me: 0, te: 0, owned: own.contains_key(&r.source) || r.kind == Kind::Planet }]
        } else {
            vec![]
        };
        let uses: Vec<(i64, i64)> = r.materials.iter().map(|(m, n)| (*m, jobs.iter().map(|j| {
            if r.kind == Kind::Build { material(*n, j.runs, j.me, plant) } else { n * j.runs }
        }).sum())).collect();
        for (m, n) in uses.iter().filter(|u| u.1 > 0) {
            *if book.contains_key(m) && !cut.contains(&(item, *m)) { need.entry(*m).or_default() } else { raw.entry(*m).or_default() } += n;
        }
        steps.push(Step { item, need: need_here, have, runs, made: runs * r.out, jobs, uses, level: 0 });
    }
    let raw = raw.into_iter().map(|(k, n)| (k, (n, take(k, n)))).collect();
    let mut level: HashMap<i64, usize> = HashMap::new();
    for s in steps.iter_mut().rev() {
        let below = s.uses.iter().filter(|(m, _)| !cut.contains(&(s.item, *m))).filter_map(|(m, _)| level.get(m)).max();
        s.level = if s.runs > 0 { 1 + below.unwrap_or(&0) } else { 0 };
        level.insert(s.item, s.level);
    }
    steps.reverse();
    steps.sort_by_key(|s| s.level);
    (steps, raw)
}

/// Standarderze mit ihrem Aufbereitungsskill aus dem SDE. Ergiebigere Sorten bringen etwas mehr.
const ORES: [(i64, i64); 28] = [
    (1230, 60377), (1228, 60377), (1224, 60377), (18, 60377), (1227, 60378), (20, 60378), (1226, 60378), (21, 60378), (1231, 60378),
    (1229, 60379), (1232, 60379), (1225, 60379), (1223, 60380), (22, 60380), (19, 60380), (11396, 12189), (81900, 60379), (82016, 60378),
    (82205, 60380), (82163, 60380), (81975, 60378), (74521, 60377), (74525, 60378), (74529, 60380), (74533, 60380),
    (52306, 60381), (52315, 60381), (52316, 60381),
];
/// Veldspar, Scordite, Pyroxeres, Plagioclase: die Erze gewöhnlicher Highsec-Gürtel.
const HIGHSEC: [i64; 4] = [1230, 1228, 1224, 18];
/// So viele Einheiten werden zusammen aufbereitet.
const PORTION: i64 = 100;

struct Ore {
    id: i64,
    /// Volumen einer Portion
    volume: f64,
    /// Mineralien aus einer Portion nach Ausbeute, noch nicht gerundet
    gives: Vec<(i64, f64)>,
}
/// Portionen je Erz mit möglichst wenig Abbauvolumen, dazu Mineralien, die keines der Erze enthält.
/// Beiprodukte zählen mit. Gelöst wird das duale Problem per Simplex, die Schattenpreise sind die Mengen.
fn mine(need: &[(i64, i64)], ores: &[Ore]) -> (Vec<i64>, Vec<i64>) {
    let from = |o: &Ore, k: i64| o.gives.iter().find(|g| g.0 == k).map_or(0.0, |g| g.1);
    let (can, missing): (Vec<&(i64, i64)>, Vec<&(i64, i64)>) = need.iter().filter(|n| n.1 > 0).partition(|n| ores.iter().any(|o| from(o, n.0) > 0.0));
    let missing = missing.into_iter().map(|n| n.0).collect();
    let (rows, cols) = (ores.len(), can.len());
    if cols == 0 {
        return (vec![0; rows], missing);
    }
    // Zeile je Erz: Summe(Ausbeute * Wert der Mineralien) <= Volumen. Danach die Zielzeile.
    let width = cols + rows + 1;
    let mut t: Vec<Vec<f64>> = ores.iter().enumerate().map(|(i, o)| {
        let mut r = vec![0.0; width];
        for (j, n) in can.iter().enumerate() {
            r[j] = from(o, n.0);
        }
        r[cols + i] = 1.0;
        r[width - 1] = o.volume;
        r
    }).collect();
    let mut goal = vec![0.0; width];
    let scale = can.iter().map(|n| n.1).max().unwrap() as f64;
    for (j, n) in can.iter().enumerate() {
        goal[j] = -(n.1 as f64) / scale;
    }
    t.push(goal);
    // Regel von Bland: immer die erste passende Spalte, damit es keine Endlosschleife gibt.
    while let Some(c) = (0..width - 1).find(|c| t[rows][*c] < -1e-12) {
        let Some(p) = (0..rows).filter(|r| t[*r][c] > 1e-12)
            .min_by(|a, b| (t[*a][width - 1] / t[*a][c]).total_cmp(&(t[*b][width - 1] / t[*b][c]))) else { break };
        let f = t[p][c];
        t[p].iter_mut().for_each(|x| *x /= f);
        let pivot = t[p].clone();
        for (_, r) in t.iter_mut().enumerate().filter(|(i, _)| *i != p) {
            let f = r[c];
            r.iter_mut().zip(&pivot).for_each(|(x, y)| *x -= f * y);
        }
    }
    let mut n: Vec<i64> = (0..rows).map(|i| (t[rows][cols + i].max(0.0) * scale - 1e-6).ceil() as i64).collect();
    let enough = |n: &[i64], k: i64, want: i64| yields(ores, n).get(&k).copied().unwrap_or(0) >= want;
    // Abrundung ausgleichen, dann überflüssige Portionen weglassen, die größten Erze zuerst
    for (k, want) in &can {
        while !enough(&n, *k, *want) {
            let i = (0..rows).filter(|i| from(&ores[*i], *k) > 0.0)
                .min_by(|a, b| (ores[*a].volume / from(&ores[*a], *k)).total_cmp(&(ores[*b].volume / from(&ores[*b], *k)))).unwrap();
            n[i] += 1;
        }
    }
    let mut by: Vec<usize> = (0..rows).collect();
    by.sort_by(|a, b| ores[*b].volume.total_cmp(&ores[*a].volume));
    for i in by {
        while n[i] > 0 {
            n[i] -= 1;
            if !can.iter().all(|(k, want)| enough(&n, *k, *want)) {
                n[i] += 1;
                break;
            }
        }
    }
    (n, missing)
}
/// Ausbeute von Erz und Eis: Grundausbeute, Reprocessing, Reprocessing Efficiency und der Skill für die Erzsorte.
pub(super) fn ore_rate(base: f64, skill: &dyn Fn(i64) -> i64, ore: i64) -> f64 {
    (base * (1.0 + 0.03 * skill(3385) as f64) * (1.0 + 0.02 * skill(3389) as f64) * (1.0 + 0.02 * skill(ore) as f64)).min(1.0)
}
/// Mineralien aus allen Portionen, je Erz und Mineral abgerundet.
fn yields(ores: &[Ore], n: &[i64]) -> BTreeMap<i64, i64> {
    let mut out = BTreeMap::new();
    for (o, n) in ores.iter().zip(n) {
        for (k, g) in &o.gives {
            *out.entry(*k).or_default() += (g * *n as f64 + 1e-6).floor() as i64;
        }
    }
    out
}

/// Erfolgschance: Grundwert, zwei Wissenschafts-Skills und ein Verschlüsselungs-Skill.
fn chance(base: f64, science: i64, encryption: i64) -> f64 {
    (base * (1.0 + science as f64 / 30.0 + encryption as f64 / 40.0)).min(1.0)
}

const GROUPS: [&str; 7] = ["Mineralien und Erze", "Eis", "Gas", "Mondmaterial", "Planeten", "Bergung", "Sonstiges"];
/// Herkunft nur nach Gruppe und Kategorie im SDE. Was sich so nicht belegen lässt, ist „Sonstiges“.
fn origin(group: i64, category: i64) -> usize {
    match (group, category) {
        (18, _) | (_, 25) if group != 465 => 0,
        (423 | 465, _) => 1,
        (711, _) => 2,
        (427, _) => 3,
        (_, 42 | 43) => 4,
        (754 | 966, _) => 5,
        _ => 6,
    }
}

fn pairs(v: &Value) -> Vec<(i64, i64)> {
    list(v).iter().map(|m| (int(&m["typeID"]), int(&m["quantity"]))).collect()
}
pub(super) fn levels(v: &Value) -> Vec<(i64, i64)> {
    list(v).iter().map(|m| (int(&m["typeID"]), int(&m["level"]))).collect()
}
fn recipes(eve: &Eve, t: &Tables) -> Res<Book> {
    let mut book = Book::new();
    let planets = eve.schematics()?;
    let all = planets.as_object().unwrap().iter().map(|(k, v)| (Kind::Planet, k.parse().unwrap_or(0), v))
        .chain(t.reactions.iter().map(|(k, v)| (Kind::React, *k, v))).chain(t.blueprints.iter().map(|(k, v)| (Kind::Build, *k, v)));
    // Fertigung geht vor, falls es mehrere Wege gäbe
    for (kind, source, v) in all {
        book.insert(int(&v["products"][0]["typeID"]), Recipe { kind, source, out: int(&v["products"][0]["quantity"]).max(1),
            materials: pairs(&v["materials"]), time: v["time"].as_f64().unwrap_or(0.0), skills: levels(&v["skills"]) });
    }
    Ok(book)
}
pub(super) fn inventions(t: &Tables) -> HashMap<i64, Invention> {
    let mut out: HashMap<i64, Invention> = HashMap::new();
    for (source, v) in &t.inventions {
        for p in list(&v["products"]) {
            let (id, chance) = (int(&p["typeID"]), p["probability"].as_f64().unwrap_or(0.0));
            let old = out.remove(&id);
            let others = old.as_ref().map_or(0, |o| o.others + 1);
            out.insert(id, match old {
                Some(o) if o.chance >= chance => Invention { others, ..o },
                _ => Invention { source: *source, chance, runs: int(&p["quantity"]).max(1), materials: pairs(&v["materials"]),
                                 skills: levels(&v["skills"]), others },
            });
        }
    }
    out
}

/// Vorschläge für das Suchfeld: Fertigung und Reaktionen, deutsch oder englisch.
pub fn find(eve: &mut Eve, q: &str) -> Res<Value> {
    eve.load_tables()?;
    let t = eve.tables.as_ref().unwrap();
    let q = q.trim().to_lowercase();
    if q.chars().count() < 2 {
        return Ok(json!([]));
    }
    let ids: BTreeSet<i64> = t.blueprints.values().chain(t.reactions.values()).map(|v| int(&v["products"][0]["typeID"])).collect();
    let mut hits: Vec<(bool, usize, String, i64)> = ids.into_iter().filter(|i| t.published.contains(i)).filter_map(|i| {
        let (de, en) = (t.name(i).to_lowercase(), t.english.get(&i).map(|e| e.to_lowercase()).unwrap_or_default());
        (de.contains(&q) || en.contains(&q)).then(|| (!de.starts_with(&q) && !en.starts_with(&q), de.chars().count(), t.name(i), i))
    }).collect();
    hits.sort();
    Ok(json!(hits.into_iter().take(20).map(|h| json!({"id": h.3, "name": h.2, "english": t.english.get(&h.3)})).collect::<Vec<_>>()))
}

const FILE: &str = "projects.json";
/// Projekt anlegen, ändern oder löschen, oder einen Haken setzen.
pub fn change(eve: &mut Eve, v: &Value) -> Res<Value> {
    let mut all: Vec<Value> = list(&eve.load(FILE)).to_vec();
    let id = int(&v["id"]);
    let count = |v: &Value| v.as_i64().filter(|n| (1..=100_000).contains(n))
        .ok_or(Error { text: "Bitte gib eine ganze Zahl von 1 bis 100.000 Stück ein.".into(), status: 400 });
    if v["product"].is_i64() {
        eve.load_tables()?;
        let t = eve.tables.as_ref().unwrap();
        let product = int(&v["product"]);
        if !t.blueprints.values().chain(t.reactions.values()).any(|b| int(&b["products"][0]["typeID"]) == product) {
            return err(400, "Dieses Item lässt sich nicht herstellen. Bitte wähle eines aus der Liste.");
        }
        if all.len() >= 50 {
            return err(400, "Es ist Platz für 50 Projekte. Lösche bitte zuerst eines.");
        }
        let id = 1 + all.iter().map(|p| int(&p["id"])).max().unwrap_or(0);
        all.push(json!({"id": id, "product": product, "count": count(&v["count"])?, "stock": false, "planets": false, "base": 50.0, "ores": HIGHSEC, "ticks": []}));
        eve.save(FILE, &json!(all))?;
        return Ok(json!({ "id": id }));
    }
    let Some(at) = all.iter().position(|p| int(&p["id"]) == id) else {
        return err(400, "Dieses Projekt gibt es nicht mehr.");
    };
    if v["delete"] == true {
        all.remove(at);
    } else {
        let p = &mut all[at];
        if !v["count"].is_null() {
            p["count"] = json!(count(&v["count"])?);
        }
        if let Some(s) = v["stock"].as_bool() {
            p["stock"] = json!(s);
        }
        if let Some(s) = v["planets"].as_bool() {
            p["planets"] = json!(s);
        }
        if !v["base"].is_null() {
            p["base"] = match v["base"].as_f64() {
                Some(b) if (1.0..=100.0).contains(&b) => json!(b),
                _ => return err(400, "Die Grundausbeute muss zwischen 1 und 100 % liegen."),
            };
        }
        if let Some(o) = v["ores"].as_array() {
            p["ores"] = json!(ORES.iter().map(|x| x.0).filter(|i| o.contains(&json!(i))).collect::<Vec<_>>());
        }
        // Haken: m = Material beschafft, b = gebaut, dahinter die Item-Nummer
        if let Some(k) = v["tick"].as_str() {
            if !k.starts_with(['m', 'b', 'i']) || k[1..].parse::<i64>().is_err() {
                return err(400, "Dieser Haken ist unbekannt.");
            }
            let ticks = p["ticks"].as_array_mut().unwrap();
            ticks.retain(|t| t != k);
            if v["on"] == true && ticks.len() < 5000 {
                ticks.push(json!(k));
            }
        }
    }
    eve.save(FILE, &json!(all))?;
    Ok(json!({}))
}
pub fn projects(eve: &mut Eve) -> Res<Value> {
    eve.load_tables()?;
    let t = eve.tables.as_ref().unwrap();
    Ok(json!(list(&eve.load(FILE)).iter()
        .map(|p| json!({"id": p["id"], "product": p["product"], "count": p["count"], "name": t.name(int(&p["product"]))})).collect::<Vec<_>>()))
}

/// Ein Projekt ausrechnen.
pub fn project(eve: &mut Eve, shared: &Shared, id: i64) -> Res<Value> {
    let c = multi::character(eve)?;
    eve.load_tables()?;
    let (file, set, jobs) = (eve.load(FILE), settings(eve), eve.jobs()?);
    let Some(p) = list(&file).iter().find(|p| int(&p["id"]) == id) else {
        return err(400, "Dieses Projekt gibt es nicht mehr.");
    };
    let (flow, stored, points) = (planets::supply(eve), planets::stored(eve), agents::cores(eve));
    let t = eve.tables.as_ref().unwrap();
    let book = recipes(eve, t)?;
    let category = eve.categories()?;
    let (secure, plant) = (secure(eve, shared, &set), plant(&set));
    let depot = Depot::new(eve, &c, &set, &jobs, &eve.load("places-v2.json"))?;
    let level: HashMap<i64, i64> =
        list(&c["skills"]["skills"]).iter().map(|s| (int(&s["skill_id"]), int(&s["active_skill_level"]))).collect();
    let skill = |i: i64| level.get(&i).copied().unwrap_or(0);

    let busy = industry::busy(&jobs);
    let mut own: HashMap<i64, Vec<Own>> = HashMap::new();
    for b in list(&c["blueprints"]) {
        let copy = int(&b["quantity"]) == -2;
        // Ein belegtes Original wird wieder frei, eine belegte Kopie ist danach verbraucht.
        if copy && busy.contains_key(&int(&b["item_id"])) {
            continue;
        }
        own.entry(int(&b["type_id"])).or_default().push(Own { me: int(&b["material_efficiency"]), te: int(&b["time_efficiency"]),
            runs: copy.then(|| int(&b["runs"])) });
    }
    let mut left: HashMap<i64, i64> = HashMap::new();
    if p["stock"] == true {
        left.extend(depot.spots.keys().map(|k| (*k, depot.have(*k))));
    }
    // Das Lager auf den Planeten zählt nur mit eigenem Schalter
    let mut on_planets: HashMap<i64, i64> = HashMap::new();
    for (kind, n) in stored.iter().flat_map(|s| &s.1) {
        *on_planets.entry(*kind).or_default() += n;
    }
    if p["planets"] == true {
        for (kind, n) in &on_planets {
            *left.entry(*kind).or_default() += n;
        }
    }
    let (target, count) = (int(&p["product"]), int(&p["count"]));
    let inventions = inventions(t);
    let (steps, raw) = calculate(&book, target, count, &own, &inventions, plant.2, &mut left);

    let group = |i: i64| t.group.get(&i).copied().unwrap_or(0);
    let from = |i: i64| origin(group(i), int(&category[group(i).to_string()]));
    let size = |i: i64, n: i64| t.size.get(&i).map(|s| s * n as f64);
    let ticks: HashSet<&str> = list(&p["ticks"]).iter().filter_map(|x| x.as_str()).collect();

    // Bauschritte, dazu fehlende Blueprints, Skills und Invention
    let speed = (1.0 - 0.04 * skill(3380) as f64) * (1.0 - 0.03 * skill(3388) as f64);
    let reacting = 1.0 - 0.04 * skill(45746) as f64;
    let (mut wanted, mut prints, mut research) = (BTreeMap::<i64, i64>::new(), vec![], vec![]);
    let mut lab: BTreeMap<i64, f64> = BTreeMap::new();
    let mut ask = |skills: &[(i64, i64)]| for (s, l) in skills {
        let w = wanted.entry(*s).or_default();
        *w = (*w).max(*l);
    };
    let mut build_time = 0.0;
    let rows: Vec<Value> = steps.iter().map(|s| {
        let r = &book[&s.item];
        let time: f64 = s.jobs.iter().map(|j| r.time * j.runs as f64 * match r.kind {
            Kind::Build => (1.0 - j.te as f64 / 100.0) * speed * (1.0 - plant.3),
            Kind::React => reacting,
            Kind::Planet => 1.0,
        }).sum();
        if s.runs > 0 {
            ask(&r.skills);
        }
        if r.kind != Kind::Planet {
            build_time += time;
        }
        let missing: Vec<&Job> = s.jobs.iter().filter(|j| !j.owned).collect();
        if !missing.is_empty() {
            let runs: i64 = missing.iter().map(|j| j.runs).sum();
            let invented = inventions.get(&r.source).filter(|_| r.kind == Kind::Build);
            prints.push(json!({"id": r.source, "name": t.name(r.source), "product": t.name(s.item), "runs": runs, "copies": missing.len(),
                "market": t.tradable.contains(&r.source), "invent": invented.map(|i| t.name(i.source))}));
            if let Some(i) = invented {
                let chance = i.odds(t, &skill);
                let tries = missing.len() as f64 / chance.max(0.001);
                ask(&i.skills);
                let relic = !t.blueprints.contains_key(&i.source);
                for (m, n) in &i.materials {
                    *lab.entry(*m).or_default() += tries * *n as f64;
                }
                if relic {
                    *lab.entry(i.source).or_default() += tries;
                }
                research.push(json!({"id": i.source, "name": t.name(i.source), "blueprint": t.name(r.source), "copies": missing.len(), "runs": i.runs,
                    "chance": chance, "tries": tries, "relic": relic, "others": i.others,
                    "own": relic || own.contains_key(&i.source), "market": t.tradable.contains(&i.source),
                    "materials": i.materials.iter().map(|(m, n)| json!({"id": m, "name": t.name(*m), "count": (tries * *n as f64).ceil()})).collect::<Vec<_>>()}));
            }
        }
        json!({"id": s.item, "name": t.name(s.item), "level": s.level, "kind": match r.kind { Kind::Build => "build", Kind::React => "react", Kind::Planet => "planet" },
            "need": s.need, "have": s.have, "runs": s.runs, "made": s.made, "surplus": s.made + s.have - s.need, "time": time,
            "jobs": s.jobs.iter().map(|j| json!({"runs": j.runs, "me": j.me, "te": j.te, "owned": j.owned})).collect::<Vec<_>>(),
            "site": (r.kind == Kind::Build && s.runs > 0).then(|| forbidden(group(s.item), int(&set["plant"]), secure)).flatten(),
            "done": ticks.contains(format!("b{}", s.item).as_str()),
            "uses": s.uses.iter().map(|(m, n)| json!([m, n])).collect::<Vec<_>>()})
    }).collect();
    let skills: Vec<Value> = wanted.iter().filter(|(s, l)| skill(**s) < **l)
        .map(|(s, l)| json!({"id": s, "name": t.name(*s), "need": l, "have": skill(*s)})).collect();

    // Was die eigenen Planeten davon liefern und wie lange das dauert
    let from_planets: Vec<Value> = steps.iter().filter(|s| book[&s.item].kind == Kind::Planet).map(|s| (s.item, s.need - s.have)).chain(raw.iter().map(|(k, n)| (*k, n.0 - n.1)))
        .filter(|(k, n)| *n > 0 && (flow.contains_key(k) || on_planets.contains_key(k)))
        .map(|(k, n)| { let per_day = flow.get(&k).copied().unwrap_or(0.0);
            json!({"id": k, "name": t.name(k), "need": n, "per_day": per_day, "days": (per_day > 0.0).then(|| n as f64 / per_day), "stored": on_planets.get(&k)}) }).collect();

    // Rohstoffe nach Herkunft
    let mut groups: Vec<Vec<Value>> = vec![vec![]; GROUPS.len()];
    for (&i, &(need, have)) in &raw {
        groups[from(i)].push(json!({"id": i, "name": t.name(i), "need": need, "have": have, "get": need - have, "volume": size(i, need - have),
            "loop": book.contains_key(&i), "done": need == have || ticks.contains(format!("m{i}").as_str())}));
    }
    let text = |rows: &[(i64, i64)], english: bool| rows.iter().filter(|r| r.1 > 0)
        .map(|(i, n)| format!("{}\t{n}", t.english.get(i).filter(|_| english).cloned().unwrap_or_else(|| t.name(*i)))).collect::<Vec<_>>().join("\n");
    let copy = |rows: &[(i64, i64)]| json!({"de": text(rows, false), "en": text(rows, true)});
    let mut gather: Vec<Value> = groups.into_iter().enumerate().filter(|(_, r)| !r.is_empty()).map(|(g, mut r)| {
        r.sort_by(|a, b| int(&b["get"]).cmp(&int(&a["get"])));
        let list: Vec<(i64, i64)> = r.iter().map(|x| (int(&x["id"]), int(&x["get"]))).collect();
        json!({"name": GROUPS[g], "rows": r, "copy": copy(&list), "tick": "m"})
    }).collect();
    if !lab.is_empty() {
        let list: Vec<(i64, i64)> = lab.iter().map(|(i, n)| (*i, (n - 1e-9).ceil() as i64)).collect();
        gather.push(json!({"name": "Für die Invention (Erwartungswert)", "expected": true, "copy": copy(&list), "tick": "i",
            "rows": list.iter().map(|(i, n)| json!({"id": i, "name": t.name(*i), "need": n, "have": 0, "get": n, "volume": size(*i, *n), "loop": false,
                "points": points.get(i).map(|p| json!({"now": p.0, "per_day": p.1})),
                "done": ticks.contains(format!("i{i}").as_str())})).collect::<Vec<_>>()}));
    }

    // Erze für die Mineralien, die ein Standarderz enthält
    let base = p["base"].as_f64().unwrap_or(50.0) / 100.0;
    let rate = |s: i64| ore_rate(base, &skill, s);
    let mut all: Vec<Ore> = ORES.iter().map(|(id, s)| Ore { id: *id, volume: size(*id, PORTION).unwrap_or(1e9),
        gives: t.melts.get(id).map_or(vec![], |m| m.1.iter().map(|g| (g.0, g.1 as f64 * rate(*s))).collect()) }).collect();
    let minerals: Vec<(i64, i64)> = raw.iter().filter(|(i, _)| group(**i) == 18).map(|(i, n)| (*i, n.0 - n.1)).collect();
    let sources = |k: i64, ores: &[Ore]| ores.iter().filter(|o| o.gives.iter().any(|g| g.0 == k)).map(|o| t.name(o.id)).collect::<Vec<_>>();
    let hints: HashMap<i64, Vec<String>> = minerals.iter().map(|(k, _)| (*k, sources(*k, &all))).collect();
    let choice: Vec<Value> = ORES.iter().map(|(i, s)| json!({"id": i, "name": t.name(*i), "on": list(&p["ores"]).contains(&json!(i)), "rate": rate(*s)})).collect();
    all.retain(|o| list(&p["ores"]).contains(&json!(o.id)));
    let (n, missing) = mine(&minerals, &all);
    let got = yields(&all, &n);
    let ore_rows: Vec<(i64, i64)> = all.iter().zip(&n).filter(|x| *x.1 > 0).map(|(o, n)| (o.id, n * PORTION)).collect();
    let ore = json!({"choice": choice, "base": base * 100.0, "copy": copy(&ore_rows),
        "rows": ore_rows.iter().map(|(i, n)| json!({"id": i, "name": t.name(*i), "count": n, "volume": size(*i, *n)})).collect::<Vec<_>>(),
        "minerals": minerals.iter().filter(|m| m.1 > 0).map(|(i, n)| { let g = got.get(i).copied().unwrap_or(0);
            json!({"id": i, "name": t.name(*i), "need": n, "got": g, "missing": missing.contains(i), "ores": hints[i]}) }).collect::<Vec<_>>(),
        "extra": got.iter().filter(|(i, _)| !minerals.iter().any(|m| m.0 == **i && m.1 > 0)).map(|(i, n)| json!({"id": i, "name": t.name(*i), "count": n})).collect::<Vec<_>>()});

    // Namen für die Baumansicht
    let names: serde_json::Map<String, Value> = steps.iter().flat_map(|s| s.uses.iter().map(|u| u.0)).chain([target]).map(|i| (i.to_string(), json!(t.name(i)))).collect();
    Ok(json!({"id": id, "product": target, "name": t.name(target), "count": count, "stock": p["stock"] == true, "stores": depot.json(), "planet_stock": p["planets"] == true, "planets": from_planets, "plant": plant.0, "time": build_time,
        "steps": rows, "gather": gather, "ore": ore, "blueprints": prints, "skills": skills, "research": research, "names": names}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(kind: Kind, source: i64, out: i64, materials: &[(i64, i64)]) -> Recipe {
        Recipe { kind, source, out, materials: materials.to_vec(), time: 60.0, skills: vec![] }
    }
    fn run(book: &Book, target: i64, count: i64, own: &HashMap<i64, Vec<Own>>, stock: &mut HashMap<i64, i64>) -> (Vec<Step>, BTreeMap<i64, (i64, i64)>) {
        calculate(book, target, count, own, &HashMap::new(), 0.0, stock)
    }
    #[test]
    fn shared_parts_are_rounded_once() {
        // 1 braucht 2 und 3, beide brauchen je 30 von 4. 4 entsteht zu 100 Stück: ein Lauf reicht für beide Zweige.
        let book: Book = [(1, make(Kind::Build, 101, 1, &[(2, 1), (3, 1)])), (2, make(Kind::Build, 102, 1, &[(4, 30)])),
                          (3, make(Kind::Build, 103, 1, &[(4, 30)])), (4, make(Kind::Build, 104, 100, &[(34, 10)]))].into();
        let (steps, raw) = run(&book, 1, 1, &HashMap::new(), &mut HashMap::new());
        let s = steps.iter().find(|s| s.item == 4).unwrap();
        assert_eq!((s.need, s.runs, s.made, s.level), (60, 1, 100, 1));
        assert_eq!((steps.last().unwrap().item, steps.last().unwrap().level), (1, 3));
        assert_eq!(raw, [(34, (10, 0))].into());
    }
    #[test]
    fn reactions_ignore_research_and_plant() {
        let book: Book = [(1, make(Kind::React, 101, 200, &[(5, 100), (6, 5)])), (6, make(Kind::Planet, 7, 40, &[(8, 3000)]))].into();
        let own = [(101, vec![Own { me: 10, te: 20, runs: None }])].into();
        let (steps, raw) = calculate(&book, 1, 450, &own, &HashMap::new(), 0.01, &mut HashMap::new());
        let s = steps.last().unwrap();
        assert_eq!((s.runs, s.made), (3, 600));
        assert_eq!(raw, [(5, (300, 0)), (8, (3000, 0))].into()); // 15 von 6 brauchen einen Zyklus zu 40
    }
    #[test]
    fn loops_end() {
        let book: Book = [(1, make(Kind::Build, 101, 1, &[(1, 1), (2, 2)])), (2, make(Kind::Build, 102, 1, &[(1, 1), (34, 5)]))].into();
        let (steps, raw) = run(&book, 1, 1, &HashMap::new(), &mut HashMap::new());
        assert_eq!(steps.len(), 2);
        // Eines direkt und zwei für die beiden Teile müssen schon da sein
        assert_eq!(raw, [(1, (3, 0)), (34, (10, 0))].into());
    }
    #[test]
    fn stock_counts_once() {
        let book: Book = [(1, make(Kind::Build, 101, 1, &[(2, 10), (3, 1), (34, 50)])), (2, make(Kind::Build, 102, 1, &[(34, 10)])),
                          (3, make(Kind::Build, 103, 1, &[(2, 10)]))].into();
        let mut stock = [(1, 5), (2, 15), (34, 60)].into();
        let (steps, raw) = run(&book, 1, 1, &HashMap::new(), &mut stock);
        let s = steps.iter().find(|s| s.item == 2).unwrap();
        // 20 nötig, 15 da, das Ziel selbst wird trotz Bestand gebaut
        assert_eq!((s.need, s.have, s.runs), (20, 15, 5));
        assert_eq!((steps.last().unwrap().runs, raw[&34]), (1, (100, 60)));
        assert_eq!(stock, [(1, 5), (2, 0), (3, 0), (34, 0)].into());
    }
    #[test]
    fn blueprints_and_copies() {
        let own = |me, runs| Own { me, te: 0, runs };
        let show = |j: Vec<Job>| j.iter().map(|j| (j.runs, j.me, j.owned)).collect::<Vec<_>>();
        assert_eq!(show(split(50, &[own(8, None), own(10, Some(9))], None)), [(50, 8, true)]);
        assert_eq!(show(split(25, &[own(2, Some(10)), own(4, Some(5))], None)), [(5, 4, true), (10, 2, true), (10, 0, false)]);
        assert_eq!(show(split(25, &[], Some(10))), [(10, 2, false), (10, 2, false), (5, 2, false)]);
        assert!(split(0, &[], Some(10)).is_empty());
    }
    #[test]
    fn ore_with_by_products() {
        let ore = |id, volume, gives: &[(i64, f64)]| Ore { id, volume, gives: gives.to_vec() };
        // Ausbeute 50 %: Veldspar 200 Tritanium zu 10 m³, Scordite 75 Tritanium und 55 Pyerite zu 15 m³
        let ores = [ore(1230, 10.0, &[(34, 200.0)]), ore(1228, 15.0, &[(34, 75.0), (35, 55.0)])];
        // 10 Portionen Scordite geben 550 Pyerite und 750 Tritanium, es fehlen 250, also 2 Portionen Veldspar
        let (n, missing) = mine(&[(34, 1000), (35, 550), (40, 7)], &ores);
        assert_eq!((n.clone(), missing), (vec![2, 10], vec![40]));
        assert_eq!(yields(&ores, &n), [(34, 1150), (35, 550)].into());
        assert_eq!(mine(&[(34, 0)], &ores), (vec![0, 0], vec![]));
        assert_eq!(mine(&[(34, 5)], &[]), (vec![], vec![34]));
        // Reicht das Beiprodukt allein, wird kein Veldspar abgebaut
        assert_eq!(mine(&[(34, 700), (35, 550)], &ores).0, [0, 10]);
    }
    #[test]
    fn invention_and_origin() {
        assert!((chance(0.34, 8, 4) - 0.34 * (1.0 + 8.0 / 30.0 + 0.1)).abs() < 1e-12);
        assert_eq!([origin(18, 4), origin(450, 25), origin(465, 25), origin(423, 4), origin(711, 2), origin(427, 4), origin(1034, 43), origin(754, 4), origin(333, 17)],
                   [0, 0, 1, 1, 2, 3, 4, 5, 6]);
    }
}
