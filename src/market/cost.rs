//! Was ein Blueprint und ein fertiges Stück heute kosten: Invention und Kopien je Lauf und die Baukosten je Stück.
use super::scratch::{inventions, Invention};
use super::whole::{research, Research};
use super::*;

/// Decryptoren aus dem SDE: Typ, Faktor der Chance, Läufe, ME und TE gegenüber einer Invention ohne.
const DECRYPTORS: [(i64, f64, i64, i64, i64); 8] = [
    (34201, 1.2, 1, 2, 10),
    (34202, 1.8, 4, -1, 4),
    (34203, 0.6, 9, -2, 2),
    (34204, 1.5, 3, 1, -2),
    (34205, 1.1, 0, 3, 6),
    (34206, 1.0, 2, 1, 8),
    (34207, 1.9, 2, 1, -2),
    (34208, 0.9, 7, 2, 0),
];
/// Eine erfundene Kopie hat ohne Decryptor immer ME 2 und TE 4.
const PLAIN: (i64, i64) = (2, 4);

/// Was über die Kosten eines eigenen Blueprints bekannt ist.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Origin {
    /// Es gibt nichts zu sagen: T1 oder noch nicht im Besitz
    #[default]
    Plain,
    /// Aus Invention, die Kosten sind eingerechnet. Decryptor und ob er nur angenommen ist.
    Invented(Option<i64>, bool),
    /// Aus Invention, laut Einstellung nicht eingerechnet
    Off,
    /// Aus Invention, aber der Hub bietet nicht alles an
    Missing,
    /// T2-Original oder eine Kopie davon, der Preis des Originals ist unbekannt
    Original,
    /// Diese Kopie gibt es nicht als Blueprint am Markt, etwa von einer Fraktion
    Special,
}
impl Origin {
    pub fn json(self, t: &Tables) -> Value {
        match self {
            Origin::Plain => Value::Null,
            Origin::Invented(d, guess) => json!({"kind": "invented", "decryptor": d.map(|d| t.name(d)), "guess": guess}),
            Origin::Off => json!({"kind": "off"}),
            Origin::Missing => json!({"kind": "missing"}),
            Origin::Original => json!({"kind": "original"}),
            Origin::Special => json!({"kind": "special"}),
        }
    }
}

/// Alles, was die Kosten einer erfundenen Kopie bestimmt.
#[derive(Default)]
pub(super) struct Labs {
    on: bool,
    pub inventions: HashMap<i64, Invention>,
    /// Kostenindex für Kopieren und Invention im Bausystem
    pub science: Option<(f64, f64)>,
    level: HashMap<i64, i64>,
}
impl Labs {
    pub fn new(m: &Market, set: &Value, c: &Value, t: &Tables) -> Labs {
        Labs { on: set["invent"] != false, inventions: inventions(t), science: set["system_id"].as_i64().and_then(|i| m.science.get(&i).copied()), level: levels(c) }
    }
    #[cfg(test)]
    pub fn test(on: bool, inventions: HashMap<i64, Invention>, science: Option<(f64, f64)>) -> Labs {
        Labs { on, inventions, science, level: HashMap::new() }
    }
    /// Kosten je Lauf für einen eigenen Blueprint und woher er stammt. `runs`: Läufe der Kopie, None beim Original.
    pub fn copy(&self, m: &Market, t: &Tables, terms: &Terms, id: i64, me: i64, te: i64, runs: Option<i64>) -> (f64, Origin) {
        let Some(i) = self.inventions.get(&id) else {
            return (0.0, if runs.is_some() && !t.tradable.contains(&id) { Origin::Special } else { Origin::Plain });
        };
        let Some(runs) = runs else { return (0.0, Origin::Original) };
        let Some((decryptor, guess)) = origin(i.runs, me, te, runs) else { return (0.0, Origin::Original) };
        if !self.on {
            return (0.0, Origin::Off);
        }
        let Some(bp) = t.blueprints.get(&id) else { return (0.0, Origin::Missing) };
        let (factor, more) = decryptor.map_or((1.0, 0), |d| (d.1, d.2));
        let chance = (i.odds(t, &|s| self.level.get(&s).copied().unwrap_or(0)) * factor).min(1.0);
        match research(m, t, i, bp, terms, self.science, chance, decryptor.map(|d| d.0)) {
            Some(r) => (per_run(&r, i.runs + more), Origin::Invented(decryptor.map(|d| d.0), guess)),
            None => (0.0, Origin::Missing),
        }
    }
}
pub(super) fn per_run(r: &Research, runs: i64) -> f64 {
    (r.materials + r.jobs) / runs.max(1) as f64
}
type Decryptor = (i64, f64, i64, i64, i64);
/// Welcher Decryptor passt zu dieser Kopie? None, wenn sie aus keiner Invention stammen kann. Dazu, ob es nur eine Annahme ist:
/// Zwei Decryptoren ergeben dieselbe ME und TE, und nur eine Kopie mit vielen Läufen verrät, welcher es war.
fn origin(base: i64, me: i64, te: i64, runs: i64) -> Option<(Option<Decryptor>, bool)> {
    if (me, te) == PLAIN {
        return (runs <= base).then_some((None, false));
    }
    let mut fit: Vec<Decryptor> = DECRYPTORS.into_iter().filter(|d| (PLAIN.0 + d.3, PLAIN.1 + d.4) == (me, te) && runs <= base + d.2).collect();
    fit.sort_by_key(|d| d.2);
    fit.first().map(|d| (Some(*d), fit.len() > 1))
}

/// Baukosten je Stück zu heutigen Preisen
#[derive(Debug, Clone, Copy)]
pub(super) struct Unit {
    pub material: f64,
    pub job: f64,
    pub extra: f64,
    pub runs: i64,
    pub me: i64,
    pub te: i64,
    pub copy: bool,
    pub origin: Origin,
}
impl Unit {
    pub fn cost(&self) -> f64 {
        self.material + self.job + self.extra
    }
    pub fn json(&self, t: &Tables) -> Value {
        json!({"unit": self.cost(), "material": self.material, "job": self.job, "extra": self.extra, "runs": self.runs,
               "me": self.me, "te": self.te, "copy": self.copy, "origin": self.origin.json(t)})
    }
}
/// So viele Läufe zählen mindestens als üblicher Job, wenn sie an einem Tag fertig werden.
const LOT: f64 = 10.0;
/// Heutige Baukosten mit dem günstigsten eigenen Blueprint. Gerechnet wird ein Job von etwa einem Tag, höchstens für
/// `count` Stück oder zehn Läufe, damit sich Rundungen nicht auf ein einzelnes Stück häufen. Err nennt, was fehlt.
pub(super) fn unit(m: &Market, bp: &Value, prints: &[Print], terms: &Terms, count: i64) -> Result<Unit, &'static str> {
    if value(m, bp) <= 0.0 {
        return Err("job");
    }
    let amount = int(&bp["products"][0]["quantity"]).max(1);
    let mut why = "blueprint";
    let mut best: Option<Unit> = None;
    for p in prints.iter().filter(|p| p.runs != Some(0)) {
        if p.origin == Origin::Missing {
            why = "invention";
            continue;
        }
        let day = 86400.0 / terms.seconds(bp, p.te);
        let mut runs = (day.min((count as f64 / amount as f64).ceil().max(LOT)) as i64).clamp(1, p.runs.unwrap_or(i64::MAX).max(1));
        let x = loop {
            match batch(m, bp, p, terms, terms.source, 0.0, 1.0, &[runs]) {
                Some(x) => break Some(x),
                None if runs > 1 => runs /= 2,
                None => break None,
            }
        };
        let Some(x) = x else {
            why = "material";
            continue;
        };
        let u = Unit { material: x.material / x.units, job: x.job / x.units, extra: x.extra / x.units, runs, me: p.me, te: p.te, copy: p.runs.is_some(), origin: p.origin };
        if best.as_ref().is_none_or(|b| u.cost() < b.cost()) {
            best = Some(u);
        }
    }
    best.ok_or(why)
}
/// Eigene Blueprints nach ihrem Produkt, für die Baukosten fertiger Ware
pub(super) struct Makers<'a> {
    t: &'a Tables,
    by: HashMap<i64, (&'a Value, Vec<Print>)>,
}
impl<'a> Makers<'a> {
    pub fn new(t: &'a Tables, own: HashMap<i64, Vec<Print>>) -> Makers<'a> {
        Makers { t, by: own.into_iter().filter_map(|(id, p)| { let bp = t.blueprints.get(&id)?; Some((int(&bp["products"][0]["typeID"]), (bp, p))) }).collect() }
    }
    pub fn unit(&self, m: &Market, terms: &Terms, kind: i64, count: i64) -> Result<Unit, &'static str> {
        self.by.get(&kind).map_or(Err("blueprint"), |(bp, p)| unit(m, bp, p, terms, count))
    }
    pub fn makes(&self, kind: i64) -> bool {
        self.by.contains_key(&kind)
    }
    /// Für die Oberfläche: je Stück und mit dem Netto für die ganze Menge der Gewinn gegenüber einem Neubau
    pub fn json(&self, u: &Result<Unit, &'static str>, count: i64, net: Option<f64>) -> Value {
        match u {
            Ok(u) => {
                let mut v = u.json(self.t);
                v["gain"] = json!(net.map(|n| n - u.cost() * count as f64));
                v
            }
            Err(why) => json!({"why": why}),
        }
    }
}
/// Summen für eine Verkaufsliste. Was keine bekannten Kosten hat, fehlt darin und wird gezählt. Zugekauftes zählt mit seinem Einkaufspreis.
pub(super) fn sum(rows: &[Value]) -> Value {
    let (mut cost, mut gain, mut known, mut unknown) = (0.0, 0.0, 0, 0);
    for r in rows {
        let Some(net) = r["net"].as_f64() else { continue };
        match r["paid"].as_f64().or(r["build"]["unit"].as_f64()).map(|u| u * int(&r["count"]) as f64) {
            Some(c) => (cost, gain, known) = (cost + c, gain + net - c, known + 1),
            None => unknown += 1,
        }
    }
    json!({"cost": cost, "gain": gain, "known": known, "unknown": unknown})
}

#[cfg(test)]
mod tests {
    #[test]
    fn sums_name_what_is_missing() {
        let rows = [json!({"net": 100.0, "count": 2, "build": {"unit": 60.0}}), json!({"net": 50.0, "count": 1, "build": {"why": "blueprint"}}),
                    json!({"net": 90.0, "count": 3, "paid": 10.0, "build": {"unit": 99.0}}), json!({"count": 1, "build": {"unit": 5.0}})];
        // 120 gebaut und 30 eingekauft. Ohne Verkaufspreis zählt eine Zeile gar nicht.
        assert_eq!(sum(&rows), json!({"cost": 150.0, "gain": 40.0, "known": 2, "unknown": 1}));
    }
    use super::*;

    fn bp(kind: i64, quantity: i64, amount: i64, time: i64) -> Value {
        json!({"materials": [{"typeID": kind, "quantity": quantity}], "products": [{"typeID": 1, "quantity": amount}], "time": time})
    }
    fn print(me: i64, runs: Option<i64>) -> Print {
        Print { me, te: 0, runs, owned: true, busy: None, place: 0, extra: 0.0, origin: Origin::Plain }
    }
    fn market() -> Market {
        let mut m = Market { books: vec![HashMap::new(); 5], ..Default::default() };
        m.books[0].insert(34, vec![(5.0, 1_000_000)]);
        m.adjusted.insert(34, 4.0);
        m
    }
    #[test]
    fn t1_by_hand() {
        let (m, size) = (market(), HashMap::new());
        let terms = Terms::plain(&size);
        // 101 Einheiten je Lauf, ME 10, 2 Stück je Lauf. Zehn Läufe: 909 Einheiten zu 5 = 4.545 ISK für 20 Stück = 227,25.
        // Job: 101 * 4 * 9,25 % = 37,37 je Lauf, 18,685 je Stück.
        let b = bp(34, 101, 2, 60);
        let u = unit(&m, &b, &[print(0, None), print(10, None)], &terms, 1).unwrap();
        assert!((u.material - 227.25).abs() < 1e-9 && (u.job - 18.685).abs() < 1e-9 && u.extra == 0.0 && (u.runs, u.me) == (10, 10), "{u:?}");
        // Ein einzelner Lauf wäre durch das Aufrunden teurer: 91 Einheiten, 227,50 je Stück
        assert!((unit(&m, &b, &[print(10, Some(1))], &terms, 1).unwrap().material - 227.5).abs() < 1e-9);
        // Dauert ein Lauf länger als einen Tag, bleibt es bei einem. Mehr Ware heißt größere Lose.
        assert_eq!(unit(&m, &bp(34, 101, 2, 200_000), &[print(10, None)], &terms, 99).unwrap().runs, 1);
        assert_eq!(unit(&m, &b, &[print(10, None)], &terms, 99).unwrap().runs, 50);
    }
    #[test]
    fn unknown_costs() {
        let (mut m, size) = (market(), HashMap::new());
        let terms = Terms::plain(&size);
        let b = bp(34, 100, 1, 60);
        assert_eq!(unit(&m, &b, &[], &terms, 1).unwrap_err(), "blueprint");
        assert_eq!(unit(&m, &b, &[print(0, Some(0))], &terms, 1).unwrap_err(), "blueprint");
        assert_eq!(unit(&m, &b, &[Print { origin: Origin::Missing, ..print(0, Some(5)) }], &terms, 1).unwrap_err(), "invention");
        // Reicht das Angebot nur für weniger Läufe, zählen die. Sonst ist der Preis unbekannt, nicht 0.
        m.books[0].insert(34, vec![(5.0, 300)]);
        assert_eq!(unit(&m, &b, &[print(0, None)], &terms, 1).unwrap().runs, 2);
        m.books[0].insert(34, vec![(5.0, 99)]);
        assert_eq!(unit(&m, &b, &[print(0, None)], &terms, 1).unwrap_err(), "material");
        m.adjusted.clear();
        assert_eq!(unit(&m, &b, &[print(0, None)], &terms, 1).unwrap_err(), "job");
    }
    #[test]
    fn decryptors_from_research() {
        let of = |me, te, runs| origin(10, me, te, runs).map(|(d, guess)| (d.map(|d| d.0), guess));
        assert_eq!([of(2, 4, 10), of(2, 4, 3)], [Some((None, false)); 2]);
        assert_eq!([of(4, 14, 11), of(5, 10, 10), of(4, 4, 17)], [Some((Some(34201), false)), Some((Some(34205), false)), Some((Some(34208), false))]);
        // ME 3 und TE 2: Mit 13 Läufen war es Parity, mit weniger nur eine Annahme
        assert_eq!([of(3, 2, 13), of(3, 2, 12)], [Some((Some(34204), false)), Some((Some(34207), true))]);
        // So eine Kopie kann aus keiner Invention stammen
        assert_eq!([of(10, 20, 10), of(2, 4, 11), of(0, 0, 1)], [None; 3]);
    }
    #[test]
    fn t2_by_hand() {
        let (mut m, size) = (market(), HashMap::new());
        m.books[0].insert(80, vec![(100.0, 1000)]);
        m.books[0].insert(34204, vec![(1000.0, 50)]);
        m.books[0].insert(34207, vec![(1000.0, 50)]);
        let t = Tables { blueprints: [(691, bp(34, 100, 1, 60)), (900, bp(34, 1000, 1, 60))].into(), tradable: [691].into(), ..Default::default() };
        let labs = |on| Labs::test(on, [(900, Invention::new(691, 0.4, 10, vec![(80, 2)]))].into(), Some((0.01, 0.02)));
        let terms = Terms::plain(&size);
        // 2,5 Versuche: 5 Datacores = 500 ISK. Je Versuch Invention 4.000 * 2 % * 6,25 % = 5 und Kopie 400 * 2 % * 5,25 % = 0,42.
        // Zusammen 513,55 für zehn Läufe.
        let (extra, from) = labs(true).copy(&m, &t, &terms, 900, 2, 4, Some(10));
        assert!((extra - 51.355).abs() < 1e-9 && from == Origin::Invented(None, false), "{extra}");
        // Eine angebrochene Kopie hat je Lauf dasselbe gekostet
        assert_eq!(labs(true).copy(&m, &t, &terms, 900, 2, 4, Some(3)).0, extra);
        // Baukosten je Stück: 98 % von 1.000 zu 5 = 4.900, Job 4.000 * 9,25 % = 370, dazu die Kopie
        let p = Print { extra, origin: from, ..print(2, Some(10)) };
        let u = unit(&m, &t.blueprints[&900], &[p], &terms, 5).unwrap();
        assert!((u.cost() - (4900.0 + 370.0 + 51.355)).abs() < 1e-9, "{u:?}");
        // Parity Decryptor: Chance 60 %, 13 Läufe, je Versuch 200 Datacores, 1.000 Decryptor und 5,42 Jobkosten
        let (extra, from) = labs(true).copy(&m, &t, &terms, 900, 3, 2, Some(13));
        assert!((extra - 1205.42 / 0.6 / 13.0).abs() < 1e-9 && from == Origin::Invented(Some(34204), false), "{extra}");
        // Ausgeschaltet, Original, Kopie eines Originals, Fraktion, gewöhnliche Kopie
        assert_eq!(labs(false).copy(&m, &t, &terms, 900, 2, 4, Some(10)), (0.0, Origin::Off));
        assert_eq!(labs(true).copy(&m, &t, &terms, 900, 2, 4, None), (0.0, Origin::Original));
        assert_eq!(labs(true).copy(&m, &t, &terms, 900, 10, 20, Some(5)), (0.0, Origin::Original));
        assert_eq!(labs(true).copy(&m, &t, &terms, 901, 0, 0, Some(1)), (0.0, Origin::Special));
        assert_eq!(labs(true).copy(&m, &t, &terms, 691, 10, 20, Some(5)), (0.0, Origin::Plain));
        // Ohne Angebot an Datacores ist der Preis unbekannt
        m.books[0].remove(&80);
        assert_eq!(labs(true).copy(&m, &t, &terms, 900, 2, 4, Some(10)), (0.0, Origin::Missing));
    }
}
