//! Lager und Bauort: welches Material da ist, was verkauft werden darf und welcher Blueprint sich nutzen lässt.
//! Vorschläge, Bauplan, Einkaufsliste, Verkauf und „Von Grund auf“ fragen alle hier.
use super::sale::{Stock, FILE};
use super::*;

/// Wofür ein Lager vorgesehen ist.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Mark {
    Material,
    /// Fertige Sachen, bis 0.13 „Container verkaufen“
    Sell,
    /// Container in einem Materiallager, der selbst nicht markiert ist: weder Material noch Ware
    Inside,
}
/// Die Lager dieses Charakters. Einträge ohne Angabe stammen aus älteren Versionen und sind zum Verkaufen.
pub(super) fn marks(saved: &Value, owner: &Value) -> HashMap<String, Mark> {
    list(saved).iter().filter(|x| x["owner"] == *owner)
        .filter_map(|x| Some((x["key"].as_str()?.to_string(), if x["use"] == "material" { Mark::Material } else { Mark::Sell }))).collect()
}
/// Das innerste markierte Lager entscheidet. Fertiglager gelten samt Containern darin, Materiallager nur für das, was direkt darin liegt.
pub(super) fn assign(path: &[String], marks: &HashMap<String, Mark>) -> Option<Mark> {
    path.iter().enumerate().find_map(|(i, k)| marks.get(k).map(|m| if *m == Mark::Material && i > 0 { Mark::Inside } else { *m }))
}

/// Der Bestand, aufgeteilt nach dem, was damit geschehen darf. Montiertes, Eingebautes und Blueprint-Kopien fehlen.
#[derive(Default)]
pub(super) struct Depot {
    /// Produkt -> Blueprint. Was hier steht, ist als Material ein Vorprodukt.
    pub maker: HashMap<i64, i64>,
    /// Material, das nicht zum Verkauf steht
    only: HashMap<i64, i64>,
    /// Material, das auch verkauft werden dürfte
    both: HashMap<i64, i64>,
    /// Material aus Lagern für fertige Sachen, in `only` oder `both` enthalten
    finished: HashMap<i64, i64>,
    /// Wäre Material, liegt aber nicht im Bausystem
    pub away: HashMap<i64, i64>,
    /// Darf verkauft werden
    ware: HashMap<i64, i64>,
    /// Orte aller Stücke
    pub spots: HashMap<i64, Vec<(i64, i64)>>,
    /// Orte der verkäuflichen Stücke
    pub ware_spots: HashMap<i64, Vec<(i64, i64)>>,
    /// Alles außerhalb von Materiallagern, für das Station-Trading: Orte und Mengen
    loose: HashMap<i64, Vec<(i64, i64)>>,
    /// Zählt als Material und liegt außerhalb von Materiallagern, bevor laufende Jobs abgezogen sind
    lent: HashMap<i64, Vec<(i64, i64)>>,
    /// Der Teil von `lent`, der auch verkauft werden darf
    lent_ware: HashMap<i64, Vec<(i64, i64)>>,
    /// Material in Materiallagern, ebenso
    stored: HashMap<i64, i64>,
    /// In Jobs verbaut, steht aber noch im Bestand
    spent: HashMap<i64, i64>,
    /// Zahl der Jobs, deren Material im Bestand noch steht
    pub started: i64,
    info: Value,
}
fn get(m: &HashMap<i64, i64>, k: i64) -> i64 {
    m.get(&k).copied().unwrap_or(0)
}
impl Depot {
    pub fn new(eve: &Eve, c: &Value, set: &Value, jobs: &Value, places: &Value) -> Res<Depot> {
        let categories = eve.categories()?;
        let t = eve.tables.as_ref().unwrap();
        let boxes = |kind: i64| t.group.get(&kind).is_some_and(|g| categories[g.to_string()] == 2);
        let maker = t.blueprints.iter().map(|(id, bp)| (int(&bp["products"][0]["typeID"]), *id)).collect();
        let saved = eve.load(FILE);
        let marks = marks(&saved, &c["id"]);
        let system = set["system"].as_str().filter(|_| set["material"] == "here");
        let mut d = Depot::sort(c, &boxes, &marks, maker, &|place| system.is_none() || near(places, system, place));
        let (spent, started) = industry::spent(t, c, jobs, plant(set).2);
        d.started = started;
        spent.into_iter().for_each(|(k, n)| d.spend(k, n));
        let s = Stock::new(c, &boxes);
        let there: HashSet<String> = list(&c["assets"]).iter().flat_map(|a| s.path(a)).collect();
        let names = |m: Mark, gone: bool| list(&saved).iter().filter(|x| x["owner"] == c["id"]).filter_map(|x| {
            let key = x["key"].as_str()?;
            (marks.get(key) == Some(&m) && there.contains(key) != gone).then(|| x["name"].clone())
        }).collect::<Vec<_>>();
        d.info = json!({"material": names(Mark::Material, false), "gone": names(Mark::Material, true), "sell": names(Mark::Sell, false).len(), "system": system});
        Ok(d)
    }
    /// `here`: Zählt Material an diesem Ort?
    pub fn sort(c: &Value, boxes: &dyn Fn(i64) -> bool, marks: &HashMap<String, Mark>, maker: HashMap<i64, i64>, here: &dyn Fn(i64) -> bool) -> Depot {
        let mut d = Depot { maker, ..Default::default() };
        let (material, sell) = (marks.values().any(|m| *m == Mark::Material), marks.values().any(|m| *m == Mark::Sell));
        let (s, root) = (Stock::new(c, boxes), crate::eve::root(c));
        for a in list(&c["assets"]) {
            if a["is_singleton"] == true || a["is_blueprint_copy"] == true {
                continue;
            }
            let (path, up) = (s.path(a), int(&a["location_id"]));
            // Liegt in einem Schiff, aber nicht im Laderaum: eingebaut, Drohnen, Treibstoff
            if path.is_empty() && s.assets.contains_key(&up) {
                continue;
            }
            let (place, kind, n) = (root(up), int(&a["type_id"]), int(&a["quantity"]));
            d.spots.entry(kind).or_default().push((place, n));
            let mark = assign(&path, marks);
            // Vorprodukte zählen aus beiden Lagern, Rohstoffe nur aus Materiallagern, sobald es eins gibt
            let usable = match mark {
                Some(Mark::Material) => true,
                Some(Mark::Sell) => d.maker.contains_key(&kind),
                Some(Mark::Inside) => false,
                None => !material,
            };
            if !matches!(mark, Some(Mark::Material | Mark::Inside)) {
                d.loose.entry(kind).or_default().push((place, n));
            }
            let ware = mark == Some(Mark::Sell) || mark.is_none() && !sell;
            if ware {
                *d.ware.entry(kind).or_default() += n;
                d.ware_spots.entry(kind).or_default().push((place, n));
            }
            if usable && !here(place) {
                *d.away.entry(kind).or_default() += n;
            } else if usable {
                if mark == Some(Mark::Material) {
                    *d.stored.entry(kind).or_default() += n;
                } else {
                    d.lent.entry(kind).or_default().push((place, n));
                    if ware {
                        d.lent_ware.entry(kind).or_default().push((place, n));
                    }
                }
                *if ware { &mut d.both } else { &mut d.only }.entry(kind).or_default() += n;
                if mark == Some(Mark::Sell) {
                    *d.finished.entry(kind).or_default() += n;
                }
            }
        }
        d
    }
    /// Schon verbaut, steht aber noch im Bestand.
    fn spend(&mut self, kind: i64, n: i64) {
        *self.spent.entry(kind).or_default() += n;
        let only = get(&self.only, kind).min(n);
        let both = get(&self.both, kind).min(n - only);
        self.only.entry(kind).and_modify(|x| *x -= only);
        self.both.entry(kind).and_modify(|x| *x -= both);
        // Was nicht aus reinem Material kam, fehlt auch beim Verkaufen
        self.ware.entry(kind).and_modify(|x| *x = (*x - (n - only)).max(0));
        let all = get(&self.only, kind) + get(&self.both, kind);
        if let Some(x) = self.finished.get_mut(&kind) {
            *x = (*x).min(all);
        }
    }
    /// Vorhandenes Material
    pub fn have(&self, kind: i64) -> i64 {
        get(&self.only, kind) + get(&self.both, kind)
    }
    /// Material, das nicht zum Verkauf steht
    pub fn aside(&self, kind: i64) -> i64 {
        get(&self.only, kind)
    }
    /// Was verkauft werden darf, ohne Abzug für den Bauplan
    pub fn ware(&self, kind: i64) -> i64 {
        get(&self.ware, kind)
    }
    /// Ware für den Handel an diesem Ort: ohne Materiallager und ohne das, was laufende Jobs und der Bauplan (`need`) brauchen
    pub fn trade(&self, kind: i64, place: i64, need: i64) -> i64 {
        let sum = |m: &HashMap<i64, Vec<(i64, i64)>>, here: bool| m.get(&kind).into_iter().flatten().filter(|x| (x.0 == place) == here).map(|x| x.1).sum::<i64>();
        let used = get(&self.spent, kind) + need - get(&self.stored, kind) - sum(&self.lent, false);
        sum(&self.loose, true) - used.clamp(0, sum(&self.lent, true))
    }
    /// Ware an diesem Ort und alles, was sonst verkauft werden darf. Kein Stück zählt doppelt.
    pub fn union(&self, kind: i64, place: i64, need: i64) -> i64 {
        let sum = |m: &HashMap<i64, Vec<(i64, i64)>>, here: bool| m.get(&kind).into_iter().flatten().filter(|x| (x.0 == place) == here).map(|x| x.1).sum::<i64>();
        let lent = sum(&self.lent, true) + sum(&self.lent_ware, false);
        let used = get(&self.spent, kind) + need - get(&self.stored, kind) - (sum(&self.lent, false) - sum(&self.lent_ware, false));
        sum(&self.loose, true) + sum(&self.ware_spots, false) - used.clamp(0, lent)
    }
    /// Alles, was außerhalb von Materiallagern an diesem Ort liegt
    pub fn at(&self, place: i64) -> Vec<i64> {
        self.loose.iter().filter(|(_, v)| v.iter().any(|x| x.0 == place)).map(|(k, _)| *k).collect()
    }
    /// So viele der verkäuflichen Stücke braucht der Bauplan bei diesem Bedarf. Zuerst nimmt er, was nicht zum Verkauf steht.
    pub fn kept(&self, kind: i64, need: i64) -> i64 {
        if self.maker.contains_key(&kind) { (need - get(&self.only, kind)).clamp(0, get(&self.both, kind)) } else { 0 }
    }
    /// So viele von `n` Stück kommen aus einem Lager für fertige Sachen, wenn andere schon `taken` brauchen.
    pub fn from_finished(&self, kind: i64, n: i64, taken: i64) -> i64 {
        let f = get(&self.finished, kind);
        (n.min(self.have(kind)) - (self.have(kind) - f - taken).max(0)).clamp(0, f)
    }
    /// Für die Oberfläche: welche Lager zählen
    pub fn json(&self) -> Value {
        self.info.clone()
    }
}

/// Name, Kosten-, Material- und Zeitbonus des Bauorts samt Rigs. Rigs gibt es nur in Spielerstrukturen.
pub(super) fn plant(set: &Value) -> (&'static str, f64, f64, f64) {
    let p = PLANTS[int(&set["plant"]) as usize % PLANTS.len()];
    if int(&set["plant"]) == 0 {
        return p;
    }
    let with = |bonus: f64, rig: &str| 1.0 - (1.0 - bonus) * (1.0 - set[rig].as_f64().unwrap_or(0.0) / 100.0);
    (p.0, with(p.1, "rig_cost"), with(p.2, "rig_me"), with(p.3, "rig_te"))
}
/// Sicherheitsstatus des Bausystems
pub(super) fn secure(eve: &Eve, shared: &Shared, set: &Value) -> Option<f64> {
    let i = set["system_id"].as_i64()?;
    Some(shared.places.world(eve).ok()?.systems.get(&i)?.security)
}

/// Bauort, Skills und Vorgaben: Was lässt sich jetzt wirklich bauen?
pub(super) struct Site<'a> {
    places: &'a Value,
    /// Nur Blueprints in diesem System zählen
    system: Option<&'a str>,
    plant: i64,
    secure: Option<f64>,
    hidden: HashSet<i64>,
    hide_running: bool,
    level: HashMap<i64, i64>,
}
impl<'a> Site<'a> {
    pub fn new(set: &'a Value, places: &'a Value, secure: Option<f64>, c: &Value) -> Site<'a> {
        Site { places, system: set["system"].as_str().filter(|_| set["only_here"] == true), plant: int(&set["plant"]), secure,
               hidden: list(&set["hidden"]).iter().map(int).collect(), hide_running: set["hide_running"] == true, level: levels(c) }
    }
    pub fn skilled(&self, bp: &Value) -> bool {
        list(&bp["skills"]).iter().all(|s| self.level.get(&int(&s["typeID"])).copied().unwrap_or(0) >= int(&s["level"]))
    }
    /// Liegt der Blueprint dort, wo er liegen soll?
    pub fn here(&self, place: i64) -> bool {
        self.system.is_none() || near(self.places, self.system, place)
    }
    pub fn usable(&self, p: &Print) -> bool {
        p.owned && p.busy.is_none() && p.runs.is_none_or(|r| r > 0) && self.here(p.place)
    }
    pub fn forbidden(&self, t: &Tables, product: i64) -> Option<&'static str> {
        forbidden(t.group.get(&product).copied().unwrap_or(0), self.plant, self.secure)
    }
    pub fn hidden(&self, product: i64) -> bool {
        self.hidden.contains(&product)
    }
    /// Warum sich ein Item mit den eigenen Blueprints gerade nicht bauen lässt. Material, Preis und Skills prüfen andere.
    pub fn blocked(&self, t: &Tables, product: i64, prints: &[Print], running: bool) -> Option<&'static str> {
        if self.hidden(product) {
            return Some("von dir ausgeblendet");
        }
        if !prints.iter().any(|p| self.usable(p)) {
            let free: Vec<&Print> = prints.iter().filter(|p| p.busy.is_none()).collect();
            return Some(if free.is_empty() {
                "Blueprint in Benutzung"
            } else if free.iter().all(|p| p.runs == Some(0)) {
                "Blueprint-Kopie ohne Läufe"
            } else if free.iter().all(|p| self.places[p.place.to_string()].is_null()) {
                "Ort des Blueprints unbekannt"
            } else {
                "Blueprint liegt nicht im Bausystem"
            });
        }
        self.forbidden(t, product).or((running && self.hide_running).then_some("läuft schon"))
    }
}

/// Größte Zahl bis `hi`, für die `ok` gilt. `ok` darf mit wachsender Zahl nur von ja auf nein wechseln.
pub(super) fn most(hi: i64, ok: impl Fn(i64) -> bool) -> i64 {
    let (mut a, mut b) = (0, hi.max(0));
    while a < b {
        let n = a + (b - a + 1) / 2;
        if ok(n) { a = n } else { b = n - 1 }
    }
    a
}
/// So viele Läufe gibt das Material her.
pub(super) fn runs_from(bp: &Value, me: i64, plant: f64, hi: i64, free: &dyn Fn(i64) -> i64) -> i64 {
    most(hi, |r| list(&bp["materials"]).iter().all(|x| material(int(&x["quantity"]), r, me, plant) <= free(int(&x["typeID"]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, kind: i64, at: i64, flag: &str, n: i64) -> Value {
        json!({"item_id": id, "type_id": kind, "location_id": at, "location_flag": flag, "quantity": n})
    }
    /// Station 60 im Bausystem, 61 anderswo. 34 ist Rohstoff, 587 ein Vorprodukt mit Blueprint 691.
    fn stock() -> Value {
        json!({"assets": [item(1, 17, 60, "Hangar", 1), item(2, 17, 60, "Hangar", 1), item(3, 17, 61, "Hangar", 1), item(4, 17, 1, "Unlocked", 1),
            item(10, 34, 60, "Hangar", 5), item(11, 34, 1, "Unlocked", 100), item(12, 34, 2, "Unlocked", 1000), item(13, 34, 3, "Unlocked", 10_000), item(14, 34, 4, "Unlocked", 100_000),
            item(20, 587, 60, "Hangar", 1), item(21, 587, 1, "Unlocked", 2), item(22, 587, 2, "Unlocked", 4), item(23, 587, 3, "Unlocked", 8),
            json!({"item_id": 30, "type_id": 587, "location_id": 60, "location_flag": "Hangar", "quantity": 1, "is_singleton": true}), item(31, 34, 30, "HiSlot0", 7), item(32, 34, 30, "Cargo", 3)]})
    }
    fn depot(marks: &[(&str, Mark)], only_here: bool) -> Depot {
        let marks = marks.iter().map(|(k, m)| (k.to_string(), *m)).collect();
        Depot::sort(&stock(), &|t| t == 17, &marks, [(587, 691)].into(), &|p| !only_here || p == 60)
    }
    /// (Material 34, Material 587, Ware 34, Ware 587)
    fn sums(d: &Depot) -> (i64, i64, i64, i64) {
        (d.have(34), d.have(587), d.ware(34), d.ware(587))
    }

    #[test]
    fn stores() {
        // Nichts markiert: der ganze Bestand nach der Ortsregel, mit Fracht (3), ohne Eingebautes (7) und Montiertes
        assert_eq!(sums(&depot(&[], false)), (111_108, 15, 111_108, 15));
        let d = depot(&[], true);
        assert_eq!((sums(&d), get(&d.away, 34), get(&d.away, 587)), ((101_108, 7, 111_108, 15), 10_000, 8));
        // Nur ein Materiallager: der Container darin zählt nicht mit, weder als Material noch als Ware
        assert_eq!(sums(&depot(&[("c1", Mark::Material)], true)), (100, 2, 11_008, 13));
        // Nur ein Fertiglager: seine Vorprodukte zählen als Material, seine Rohstoffe nicht
        let d = depot(&[("c2", Mark::Sell)], true);
        assert_eq!((sums(&d), get(&d.finished, 587)), ((100_108, 7, 1000, 4), 4));
        // Beides
        assert_eq!(sums(&depot(&[("c1", Mark::Material), ("c2", Mark::Sell)], true)), (100, 6, 1000, 4));
        // Ein Hangar zum Verkaufen enthält seine Container, ein Materiallager darin geht vor
        assert_eq!(sums(&depot(&[("h60", Mark::Sell), ("c1", Mark::Material)], true)), (100, 7, 1005, 5));
        // Materiallager anderswo zählt nur bei „irgendwo“, ein verschwundenes nie. Es gilt aber nicht wieder alles.
        assert_eq!((sums(&depot(&[("c3", Mark::Material)], true)).0, sums(&depot(&[("c3", Mark::Material)], false)).0), (0, 10_000));
        assert_eq!((sums(&depot(&[("c99", Mark::Material)], false)).0, sums(&depot(&[("c99", Mark::Material)], false)).1), (0, 0));
    }
    #[test]
    fn old_marks_are_for_selling() {
        let saved = json!([{"key": "c1", "owner": 5, "name": "a", "place": "b"}, {"key": "c2", "owner": 5, "use": "material"}, {"key": "c3", "owner": 6}]);
        assert_eq!(marks(&saved, &json!(5)), [("c1".to_string(), Mark::Sell), ("c2".to_string(), Mark::Material)].into());
    }
    #[test]
    fn nothing_is_planned_twice() {
        let mut d = depot(&[("c1", Mark::Material), ("c2", Mark::Sell)], true);
        // 2 im Materiallager, 4 im Fertiglager. Der Bauplan nimmt erst die 2.
        assert_eq!([0, 2, 3, 6, 99].map(|n| d.kept(587, n)), [0, 0, 1, 4, 4]);
        assert_eq!((d.from_finished(587, 1, 0), d.from_finished(587, 5, 0), d.from_finished(587, 3, 2)), (0, 3, 3));
        // Rohstoffe aus dem Fertiglager sind kein Material, also wird auch nichts zurückgelegt
        assert_eq!(d.kept(34, 5000), 0);
        // Ein neuer Job hat 3 verbraucht: 2 aus dem Material, 1 aus dem Fertiglager
        d.spend(587, 3);
        assert_eq!((d.have(587), d.ware(587)), (3, 3));
    }
    #[test]
    fn goods_for_trading() {
        // Ohne Lager: Der Bauplan und laufende Jobs nehmen sich ihren Teil. Gilt jeder Ort, zuerst von anderswo.
        let mut d = depot(&[], true);
        assert_eq!((d.trade(34, 60, 0), d.trade(34, 60, 101_000), d.trade(34, 60, 999_999)), (101_108, 108, 0));
        d.spend(587, 3);
        assert_eq!((d.trade(587, 60, 0), d.trade(587, 60, 1), depot(&[], false).trade(587, 60, 9)), (4, 3, 6));
        // Materiallager und der Container darin zählen nicht. Der Plan nimmt dann nur von dort.
        let d = depot(&[("c1", Mark::Material)], true);
        assert_eq!((d.trade(587, 60, 0), d.trade(587, 60, 9), d.trade(34, 60, 5000)), (5, 5, 1008));
        // Lager für fertige Sachen engen den Handel nicht ein: Gekauftes landet lose im Hangar
        assert_eq!(depot(&[("c2", Mark::Sell)], true).trade(587, 60, 0), 7);
        assert_eq!((d.trade(587, 61, 0), d.trade(1, 60, 5)), (8, 0));
    }
    #[test]
    fn two_sources_count_once() {
        // Fertiglager in Station 61 (8 Stück) und Handel in Station 60 (1 lose, 2 und 4 in Containern)
        let d = depot(&[("c3", Mark::Sell)], true);
        assert_eq!((d.ware(587), d.trade(587, 60, 0), d.union(587, 60, 0), d.union(587, 60, 3)), (8, 7, 15, 12));
        // Das Fertiglager liegt selbst in der Handelsstation: Seine 4 Stück zählen einmal. Der Plan braucht 3, 2 davon kommen aus dem Materiallager.
        let d = depot(&[("c1", Mark::Material), ("c2", Mark::Sell)], true);
        assert_eq!((d.ware(587), d.trade(587, 60, 0), d.union(587, 60, 0), d.union(587, 60, 3), d.union(587, 60, 99)), (4, 5, 5, 4, 1));
    }
    #[test]
    fn runs_the_stock_allows() {
        let bp = json!({"materials": [{"typeID": 34, "quantity": 100}, {"typeID": 587, "quantity": 1}]});
        let runs = |a: i64, b: i64| runs_from(&bp, 10, 0.0, 50, &move |k| if k == 34 { a } else { b });
        assert_eq!([runs(0, 9), runs(89, 9), runs(90, 9), runs(500, 9), runs(500, 2), runs(1_000_000, 99)], [0, 0, 1, 5, 2, 50]);
    }
    #[test]
    fn rigs() {
        let set = |plant: i64| json!({"plant": plant, "rig_me": 4.2, "rig_te": 20, "rig_cost": 10});
        // Azbel: 4 % Kosten, 1 % Material, 20 % Zeit
        let p = plant(&set(2));
        assert!((p.1 - (1.0 - 0.96 * 0.9)).abs() < 1e-12 && (p.2 - (1.0 - 0.99 * 0.958)).abs() < 1e-12 && (p.3 - 0.36).abs() < 1e-12);
        assert_eq!(plant(&set(0)), PLANTS[0]);
    }
    #[test]
    fn reasons() {
        let (set, places) = (json!({"system": "Ort", "only_here": true, "plant": 0, "hidden": [7], "hide_running": true}), json!({"60": "Ort 1 - Werk", "61": "Orten 1 - Werk"}));
        let c = json!({"skills": {"skills": [{"skill_id": 3380, "active_skill_level": 3}]}});
        let site = Site::new(&set, &places, Some(0.9), &c);
        let t = Tables { group: [(485, 485)].into(), ..Default::default() };
        let p = |place, busy, runs| Print { me: 0, te: 0, runs, owned: true, busy, place, extra: 0.0, origin: Origin::Plain };
        let why = |product, l: &[Print], running| site.blocked(&t, product, l, running);
        assert_eq!(why(1, &[p(60, None, None)], false), None);
        assert_eq!(why(1, &[p(60, Some(1.0), None)], false), Some("Blueprint in Benutzung"));
        assert_eq!(why(1, &[p(61, None, None), p(60, Some(1.0), None)], false), Some("Blueprint liegt nicht im Bausystem"));
        assert_eq!(why(1, &[p(62, None, None)], false), Some("Ort des Blueprints unbekannt"));
        assert_eq!(why(1, &[p(60, None, Some(0))], false), Some("Blueprint-Kopie ohne Läufe"));
        assert_eq!(why(485, &[p(60, None, None)], false), Some("nicht im Highsec baubar"));
        assert_eq!(why(7, &[p(60, None, None)], false), Some("von dir ausgeblendet"));
        assert_eq!(why(1, &[p(60, None, None)], true), Some("läuft schon"));
        let bp = |l: i64| json!({"skills": [{"typeID": 3380, "level": l}]});
        assert!(site.skilled(&bp(3)) && !site.skilled(&bp(4)));
        // Ohne Bausystem oder mit ausgeschalteter Prüfung zählt jeder Ort
        for s in [json!({"system": null, "only_here": true}), json!({"system": "Ort", "only_here": false})] {
            assert_eq!(Site::new(&s, &places, None, &c).blocked(&t, 1, &[p(62, None, None)], true), None);
        }
    }
}
