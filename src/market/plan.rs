//! Der Bauplan (plan.json): was noch zu starten ist, welche Industriejobs dazu gehören und was schon gebaut wurde.
//! Grundlage sind die Jobs des Hauptcharakters, nicht der Bestand: Der kann zugekauft oder schon verkauft sein.
use super::lists::Entry;
use super::*;
use crate::eve::moment;
use crate::industry::State;

const FILE: &str = "plan.json";
/// So viele Einträge hat der Bauplan höchstens.
pub const LINES: usize = 200;
pub const RUNS: i64 = 1_000_000;
/// So lange steht Gebautes zum Zurückholen da.
const SHOWN: f64 = 7.0 * DAY as f64;
/// Abgeschlossene Jobs liefert CCP 90 Tage lang. Was danach fehlt, kommt nicht wieder.
const KNOWN: f64 = 90.0 * DAY as f64;

/// Läufe, die seit `at` im Plan stehen. Nur später gestartete Jobs zählen dafür.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Part {
    at: f64,
    runs: i64,
}
#[derive(Clone, PartialEq, Debug)]
struct Line {
    entry: Entry,
    /// Noch nicht gestartete Läufe, die ältesten zuerst
    parts: Vec<Part>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    /// Läuft oder wartet aufs Abholen
    Open,
    /// Abgeholt
    Done,
    /// Abgeholt, die Läufe stehen auf Wunsch wieder im Plan
    Back,
    /// Zählt nicht mehr: abgebrochen oder der Eintrag wurde gelöscht
    Off,
}
const STAGES: [(Stage, &str); 4] = [(Stage::Open, "open"), (Stage::Done, "done"), (Stage::Back, "back"), (Stage::Off, "off")];
/// Ein Job, der Läufe aus dem Plan übernommen hat. Jeder kommt nur einmal vor.
#[derive(Clone, PartialEq, Debug)]
struct Taken {
    job: i64,
    stage: Stage,
    end: f64,
    /// Aus welchem Eintrag und seit wann sie dort standen
    took: Vec<(Entry, Part)>,
}
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Plan {
    /// Charakter, dessen Jobs zuletzt zählten
    who: i64,
    lines: Vec<Line>,
    jobs: Vec<Taken>,
    /// War das Abhaken zuletzt ausgeschaltet?
    paused: bool,
}

impl Plan {
    /// Bis 0.19 stand in der Datei nur eine Liste ohne Zeiten. Die zählt ab jetzt.
    fn read(v: &Value, now: f64) -> Plan {
        let old = v.is_array();
        let part = |p: &Value| Part { at: p["at"].as_f64().unwrap_or(now), runs: int(&p["runs"]) };
        let lines = list(if old { v } else { &v["lines"] }).iter().map(|l| Line { entry: Entry::read(l), parts: if old { vec![part(l)] } else { list(&l["parts"]).iter().map(part).collect() } })
            .filter(|l| l.runs() > 0).collect();
        let jobs = list(&v["jobs"]).iter().map(|j| Taken {
            job: int(&j["job"]), end: j["end"].as_f64().unwrap_or(0.0), stage: STAGES.iter().find(|s| j["stage"] == s.1).map_or(Stage::Off, |s| s.0),
            took: list(&j["took"]).iter().map(|t| (Entry::read(t), part(t))).collect(),
        }).collect();
        Plan { who: int(&v["who"]), lines, jobs, paused: v["paused"] == true }
    }
    fn json(&self) -> Value {
        let row = |e: &Entry, p: &Part| { let mut v = e.json(p.runs); v["at"] = json!(p.at); v };
        json!({"who": self.who, "paused": self.paused,
            "lines": self.lines.iter().map(|l| { let mut v = l.entry.json(l.runs()); v["parts"] = l.parts.iter().map(|p| json!({"at": p.at, "runs": p.runs})).collect(); v }).collect::<Vec<_>>(),
            "jobs": self.jobs.iter().map(|j| json!({"job": j.job, "end": j.end, "stage": STAGES.iter().find(|s| s.0 == j.stage).unwrap().1,
                "took": j.took.iter().map(|(e, p)| row(e, p)).collect::<Vec<_>>()})).collect::<Vec<_>>()})
    }
    /// Noch zu startende Läufe eines Eintrags
    pub(super) fn runs(&self, e: &Entry) -> i64 {
        self.lines.iter().find(|l| l.entry == *e).map_or(0, Line::runs)
    }
    pub(super) fn len(&self) -> usize {
        self.lines.len()
    }
    /// Setzt die noch zu startenden Läufe. Mehr zählen erst ab jetzt, weniger fallen bei den neuesten weg.
    pub(super) fn set(&mut self, e: Entry, runs: i64, now: f64) {
        let more = runs - self.runs(&e);
        if more > 0 {
            self.add(e, Part { at: now, runs: more });
        } else if let Some(l) = self.lines.iter_mut().find(|l| l.entry == e) {
            let mut less = -more;
            for p in l.parts.iter_mut().rev() {
                let n = p.runs.min(less);
                p.runs -= n;
                less -= n;
            }
        }
        self.tidy();
    }
    /// Der Eintrag ist weg, seine laufenden Jobs gehören zu nichts mehr.
    fn remove(&mut self, e: &Entry) {
        self.lines.retain(|l| l.entry != *e);
        for j in self.jobs.iter_mut().filter(|j| j.stage == Stage::Open) {
            j.took.retain(|t| t.0 != *e);
            if j.took.is_empty() {
                j.stage = Stage::Off;
            }
        }
    }
    fn add(&mut self, e: Entry, p: Part) {
        let i = self.lines.iter().position(|l| l.entry == e).unwrap_or_else(|| {
            self.lines.push(Line { entry: e, parts: vec![] });
            self.lines.len() - 1
        });
        let parts = &mut self.lines[i].parts;
        match parts.iter_mut().find(|x| x.at == p.at) {
            Some(x) => x.runs += p.runs,
            None => parts.push(p),
        }
        parts.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    fn tidy(&mut self) {
        self.lines.iter_mut().for_each(|l| l.parts.retain(|p| p.runs > 0));
        self.lines.retain(|l| !l.parts.is_empty());
    }
    /// Gebautes noch einmal bauen. Es zählt ab jetzt, derselbe Job nimmt es also nicht wieder heraus.
    fn back(&mut self, job: i64, now: f64) -> bool {
        let Some(j) = self.jobs.iter_mut().find(|j| j.job == job && j.stage == Stage::Done) else { return false };
        j.stage = Stage::Back;
        for (e, p) in j.took.clone() {
            self.add(e, Part { at: now, runs: p.runs });
        }
        true
    }

    /// Gleicht den Plan mit den Jobs ab. `prints`: ME, TE und Kopie je Blueprint (Item-Nummer). `on`: neue Jobs zuordnen?
    fn update(&mut self, who: i64, rows: &[Value], prints: &HashMap<i64, Entry>, on: bool, now: f64) {
        if self.who != who {
            // Ein anderer Hauptcharakter: Die Jobs des früheren sieht das Tool nicht mehr
            self.jobs.iter_mut().filter(|j| j.stage == Stage::Open).for_each(|j| j.stage = Stage::Off);
            self.who = who;
        }
        let found: HashMap<i64, &Value> = rows.iter().map(|j| (int(&j["job_id"]), j)).collect();
        let mut free = vec![];
        for j in self.jobs.iter_mut().filter(|j| j.stage == Stage::Open) {
            match found.get(&j.job) {
                Some(r) => {
                    j.end = end(r, now);
                    match r["status"].as_str() {
                        Some("delivered") => j.stage = Stage::Done,
                        Some("cancelled" | "reverted") => {
                            j.stage = Stage::Off;
                            free.append(&mut j.took);
                        }
                        _ => {}
                    }
                }
                None if j.end < now - KNOWN => j.stage = Stage::Done,
                None => {}
            }
        }
        for (e, p) in free {
            self.add(e, p);
        }
        self.jobs.retain(|j| j.stage == Stage::Open || found.contains_key(&j.job) || j.end > now - KNOWN);

        if on && self.paused {
            // Was in der Pause gebaut wurde, hat jemand selbst abgehakt
            self.lines.iter_mut().for_each(|l| l.parts = vec![Part { at: now, runs: l.runs() }]);
        }
        self.paused = !on;
        if !on {
            return;
        }
        let known: HashSet<i64> = self.jobs.iter().map(|j| j.job).collect();
        let mut new: Vec<(f64, i64, &Value)> = rows.iter().filter(|r| int(&r["activity_id"]) == 1 && !matches!(r["status"].as_str(), Some("cancelled" | "reverted")))
            .filter_map(|r| Some((moment(&r["start_date"])?, int(&r["job_id"]), r))).filter(|r| !known.contains(&r.1)).collect();
        new.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (start, job, r) in new {
            let (blueprint, print) = (int(&r["blueprint_type_id"]), prints.get(&int(&r["blueprint_id"])));
            // Eine aufgebrauchte Kopie gibt es nicht mehr. Ist der Blueprint unbekannt, war es also eher eine Kopie.
            let rank = |e: &Entry| match print { Some(p) => (e != p) as i64, None => !e.copy as i64 };
            let mut fit: Vec<(i64, f64, usize, usize)> = self.lines.iter().enumerate().filter(|(_, l)| l.entry.blueprint == blueprint)
                .flat_map(|(i, l)| l.parts.iter().enumerate().filter(|(_, p)| p.at < start).map(move |(k, p)| (rank(&l.entry), p.at, i, k))).collect();
            fit.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then((a.2, a.3).cmp(&(b.2, b.3))));
            let (mut left, mut took) = (int(&r["runs"]), vec![]);
            for (_, at, i, k) in fit {
                let n = self.lines[i].parts[k].runs.min(left);
                if n > 0 {
                    self.lines[i].parts[k].runs -= n;
                    left -= n;
                    took.push((self.lines[i].entry, Part { at, runs: n }));
                }
            }
            if !took.is_empty() {
                self.jobs.push(Taken { job, stage: if r["status"] == "delivered" { Stage::Done } else { Stage::Open }, end: end(r, now), took });
            }
            self.tidy();
        }
    }

    /// Für die Rechnungen: je Eintrag, was noch zu starten ist (runs) und was in Jobs steckt (running, davon fertig: ready).
    pub(super) fn open(&self, rows: &[Value], now: f64) -> Value {
        let mut out: Vec<Value> = self.lines.iter().map(|l| l.entry.json(l.runs())).collect();
        for j in self.jobs.iter().filter(|j| j.stage == Stage::Open) {
            let ready = rows.iter().find(|r| int(&r["job_id"]) == j.job).is_some_and(|r| industry::state(r, now) == State::Ready);
            for (e, p) in &j.took {
                let i = out.iter().position(|v| Entry::read(v) == *e).unwrap_or_else(|| {
                    out.push(e.json(0));
                    out.len() - 1
                });
                let v = &mut out[i];
                v["running"] = json!(int(&v["running"]) + p.runs);
                v["ready"] = json!(int(&v["ready"]) + if ready { p.runs } else { 0 });
                v["until"] = json!(v["until"].as_f64().unwrap_or(0.0).max(j.end));
            }
        }
        json!(out)
    }
    /// In den letzten Tagen gebaut und aus dem Plan genommen, das Neueste zuerst: (Job, Blueprint, Läufe, Zeit)
    pub(super) fn built(&self, now: f64) -> Vec<(i64, i64, i64, f64)> {
        let mut out: Vec<_> = self.jobs.iter().filter(|j| j.stage == Stage::Done && j.end > now - SHOWN && !j.took.is_empty())
            .map(|j| (j.job, j.took[0].0.blueprint, j.took.iter().map(|t| t.1.runs).sum(), j.end)).collect();
        out.sort_by(|a, b| b.3.total_cmp(&a.3).then(b.0.cmp(&a.0)));
        out
    }
}
impl Line {
    fn runs(&self) -> i64 {
        self.parts.iter().map(|p| p.runs).sum()
    }
}
/// Abgeholt, sonst fertig
fn end(r: &Value, now: f64) -> f64 {
    moment(&r["completed_date"]).or(moment(&r["end_date"])).unwrap_or(now)
}

/// Ganze Sekunden, wie bei CCP. So steht in der Datei genau die Zeit, mit der gerechnet wird.
pub(super) fn clock() -> f64 {
    now().floor()
}
/// Liest den Bauplan und gleicht ihn mit den Jobs ab. Ohne Zugriff auf die Jobs oder nach einem fehlgeschlagenen Abruf
/// bleibt alles, wie es ist.
pub(super) fn load(eve: &Eve, c: &Value, jobs: &Value) -> Res<Plan> {
    let file = eve.load(FILE);
    let mut plan = Plan::read(&file, clock());
    // Der Bauplan gehört dem Hauptcharakter
    if eve.is_main() && jobs["allowed"] == true && jobs["error"].is_null() {
        if let Some(rows) = jobs["rows"].as_array() {
            let prints = list(&c["blueprints"]).iter().map(|b| (int(&b["item_id"]), Entry::owned(b))).collect();
            plan.update(int(&c["id"]), rows, &prints, settings(eve)["tick"] == true, clock());
        }
    }
    let new = plan.json();
    if new != file && !(file.is_null() && plan.lines.is_empty()) {
        eve.save(FILE, &new)?;
    }
    Ok(plan)
}
/// Bauplan für die Rechnungen
pub(super) fn open(eve: &Eve, c: &Value, jobs: &Value) -> Res<Value> {
    Ok(load(eve, c, jobs)?.open(list(&jobs["rows"]), clock()))
}
/// Nur abgleichen, etwa wenn die Jobs auf einer anderen Seite geladen wurden
pub fn sync(eve: &Eve, c: &Value, jobs: &Value) {
    let _ = load(eve, c, jobs);
}
pub(super) fn save(eve: &Eve, plan: &Plan) -> Res<()> {
    eve.save(FILE, &plan.json())
}
/// Einen Eintrag setzen, mit 0 Läufen entfernen oder Gebautes zurückholen (`back`: Job).
pub fn change(eve: &mut Eve, v: &Value) -> Res<()> {
    let (c, jobs) = (eve.character(false)?, eve.jobs()?);
    let mut plan = load(eve, &c, &jobs)?;
    if let Some(job) = v["back"].as_i64() {
        if !plan.back(job, clock()) {
            return err(400, "Das steht schon wieder im Bauplan oder ist zu lange her.");
        }
    } else if v["runs"] == 0 {
        plan.remove(&Entry::read(v));
    } else {
        lists::put(eve, &c, &jobs, &mut plan, Entry::read(v), v["runs"].as_i64().unwrap_or(-1))?;
    }
    save(eve, &plan)
}
/// Für Sicherungen: nur bekannte, gültige Angaben. Bis 0.19 war es eine Liste ohne Zeiten.
pub fn clean(v: &Value) -> Option<Value> {
    let within = |v: &Value, a: i64, b: i64| v.as_i64().filter(|n| (a..=b).contains(n));
    let entry = |v: &Value| Some(json!({"blueprint": within(&v["blueprint"], 1, i64::MAX)?, "me": within(&v["me"], 0, 10)?, "te": within(&v["te"], 0, 20)?,
        "copy": v["copy"].as_bool()?, "runs": within(&v["runs"], 1, i64::MAX / 1_000_000)?}));
    if let Some(a) = v.as_array() {
        return a.iter().take(LINES + 1).map(|e| entry(e).filter(|e| int(&e["runs"]) <= RUNS)).collect::<Option<Vec<_>>>().filter(|a| a.len() <= LINES).map(|a| json!(a));
    }
    let rows = |v: &Value, max: usize| v.as_array().filter(|a| a.len() <= max).cloned();
    let time = |v: &Value| v.as_f64().filter(|t| (0.0..1e11).contains(t));
    // Zurückgeholtes darf über die übliche Zahl hinausgehen
    for l in rows(&v["lines"], 5 * LINES)? {
        entry(&l)?;
        for p in rows(&l["parts"], 10_000)? {
            time(&p["at"]).zip(within(&p["runs"], 1, i64::MAX / 1_000_000))?;
        }
    }
    for j in rows(&v["jobs"], 20_000)? {
        within(&j["job"], 1, i64::MAX).zip(time(&j["end"]))?;
        STAGES.iter().find(|s| j["stage"] == s.1)?;
        for t in rows(&j["took"], 1000)? {
            entry(&t).zip(time(&t["at"]))?;
        }
    }
    within(&v["who"], 0, i64::MAX)?;
    v["paused"].as_bool()?;
    // Neu geschrieben fällt alles Unbekannte weg
    Some(Plan::read(v, 0.0).json())
}
/// Zahl der Einträge in einer geprüften Datei
pub fn count(v: &Value) -> usize {
    list(if v.is_array() { v } else { &v["lines"] }).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIFTER: Entry = Entry { blueprint: 691, me: 10, te: 20, copy: false };
    const COPY: Entry = Entry { blueprint: 691, me: 2, te: 4, copy: true };
    const T0: f64 = 1_800_000_000.0;
    /// Job `id` mit Start `start` Sekunden nach T0. Blueprint 1 ist das Original, 2 die Kopie, 3 unbekannt.
    fn job(id: i64, print: i64, runs: i64, start: i64, status: &str) -> Value {
        let at = |s: i64| {
            let (d, s) = ((T0 as i64 + s).div_euclid(86400), (T0 as i64 + s).rem_euclid(86400));
            // 2027-01-15 ist der Tag von T0
            format!("2027-01-{:02}T{:02}:{:02}:{:02}Z", 15 + d - T0 as i64 / 86400, s / 3600, s / 60 % 60, s % 60)
        };
        let mut j = json!({"job_id": id, "activity_id": 1, "blueprint_id": print, "blueprint_type_id": 691, "runs": runs, "status": status, "start_date": at(start), "end_date": at(start + 1000)});
        if status == "delivered" {
            j["completed_date"] = json!(at(start + 2000));
        }
        j
    }
    fn plan(x: &[(Entry, i64, f64)]) -> Plan {
        let mut p = Plan { who: 1, ..Default::default() };
        x.iter().for_each(|(e, runs, at)| p.set(*e, p.runs(e) + runs, T0 + at));
        p
    }
    fn run(p: &mut Plan, rows: &[Value]) {
        p.update(1, rows, &[(1, RIFTER), (2, COPY)].into(), true, T0 + 5000.0);
        // Der Abgleich ändert beim zweiten Mal nichts, und die Datei gibt alles wieder
        let same = p.clone();
        p.update(1, rows, &[(1, RIFTER), (2, COPY)].into(), true, T0 + 5000.0);
        assert_eq!(*p, same);
        assert_eq!(Plan::read(&p.json(), 0.0), *p);
        assert_eq!(clean(&p.json()), Some(p.json()));
    }
    fn running(p: &Plan) -> i64 {
        list(&p.open(&[], T0)).iter().map(|v| int(&v["running"])).sum()
    }

    #[test]
    fn runs_then_done() {
        let mut p = plan(&[(RIFTER, 10, 0.0)]);
        // Ohne Job bleibt alles, auch wenn der Bestand voll ist: Den sieht der Abgleich gar nicht
        run(&mut p, &[]);
        assert_eq!((p.runs(&RIFTER), running(&p)), (10, 0));
        run(&mut p, &[job(5, 1, 4, 10, "active")]);
        assert_eq!((p.runs(&RIFTER), running(&p), p.built(T0 + 5000.0).len()), (6, 4, 0));
        run(&mut p, &[job(5, 1, 4, 10, "delivered")]);
        assert_eq!((p.runs(&RIFTER), running(&p), p.built(T0 + 5000.0)), (6, 0, vec![(5, 691, 4, T0 + 2010.0)]));
        // Rest, von einem zu großen Job: Die übrigen Läufe verfallen, der Eintrag ist weg
        run(&mut p, &[job(5, 1, 4, 10, "delivered"), job(6, 1, 50, 20, "delivered")]);
        assert_eq!((p.len(), running(&p), p.built(T0 + 5000.0)[0]), (0, 0, (6, 691, 6, T0 + 2020.0)));
        // Nach sieben Tagen steht es nicht mehr da, nach 90 Tagen ist der Job vergessen
        assert!(p.built(T0 + 8.0 * DAY as f64).is_empty());
        p.update(1, &[], &HashMap::new(), true, T0 + 100.0 * DAY as f64);
        assert!(p.jobs.is_empty());
    }
    #[test]
    fn only_later_jobs() {
        let mut p = plan(&[(RIFTER, 10, 100.0)]);
        run(&mut p, &[job(1, 1, 5, 99, "active"), job(2, 1, 5, 100, "delivered")]);
        assert_eq!((p.runs(&RIFTER), running(&p)), (10, 0));
        // 5 Läufe später dazu: Ein Job von vorher nimmt nur die ersten 10
        let mut p = plan(&[(RIFTER, 10, 0.0), (RIFTER, 5, 100.0)]);
        run(&mut p, &[job(1, 1, 15, 50, "active")]);
        assert_eq!((p.runs(&RIFTER), running(&p)), (5, 10));
        // Weniger Läufe nehmen zuerst die neuesten weg
        let mut p = plan(&[(RIFTER, 10, 0.0), (RIFTER, 5, 100.0), (RIFTER, -5, 200.0)]);
        run(&mut p, &[job(1, 1, 15, 50, "active")]);
        assert_eq!((p.len(), running(&p)), (0, 10));
    }
    #[test]
    fn cancelled_gives_back() {
        for status in ["cancelled", "reverted"] {
            let mut p = plan(&[(RIFTER, 10, 0.0)]);
            run(&mut p, &[job(1, 1, 10, 10, "active")]);
            assert_eq!((p.runs(&RIFTER), running(&p)), (0, 10));
            run(&mut p, &[job(1, 1, 10, 10, status)]);
            assert_eq!((p.runs(&RIFTER), running(&p), p.built(T0 + 5000.0).len()), (10, 0, 0));
            // Der Ersatz dafür zählt wieder
            run(&mut p, &[job(1, 1, 10, 10, status), job(2, 1, 10, 20, "delivered")]);
            assert_eq!((p.len(), p.built(T0 + 5000.0).len()), (0, 1));
        }
        // Schon abgebrochen, bevor das Tool ihn sah
        let mut p = plan(&[(RIFTER, 10, 0.0)]);
        run(&mut p, &[job(1, 1, 10, 10, "cancelled")]);
        assert_eq!((p.runs(&RIFTER), p.jobs.len()), (10, 0));
    }
    #[test]
    fn two_lines_same_blueprint() {
        // Die Kopie steht länger da, der Job nutzt aber das Original
        let start = plan(&[(COPY, 3, 0.0), (RIFTER, 10, 5.0)]);
        let left = |p: &Plan| (p.runs(&COPY), p.runs(&RIFTER));
        let mut p = start.clone();
        run(&mut p, &[job(1, 1, 4, 10, "active")]);
        assert_eq!(left(&p), (3, 6));
        // Mehr Läufe als dort geplant: der Rest geht an den anderen Eintrag
        let mut p = start.clone();
        run(&mut p, &[job(1, 1, 12, 10, "active")]);
        assert_eq!(left(&p), (1, 0));
        // Aufgebrauchte Kopie, die es nicht mehr gibt
        let mut p = start.clone();
        run(&mut p, &[job(1, 3, 3, 10, "delivered")]);
        assert_eq!(left(&p), (0, 10));
        // Andere Forschung als geplant zählt trotzdem, ein anderer Blueprint oder eine andere Tätigkeit nicht
        let other = Entry { me: 9, ..RIFTER };
        let mut p = plan(&[(other, 4, 0.0)]);
        let (mut a, mut b) = (job(1, 1, 4, 10, "active"), job(2, 1, 4, 10, "active"));
        (a["blueprint_type_id"], b["activity_id"]) = (json!(900), json!(5));
        run(&mut p, &[a.clone(), b.clone()]);
        assert_eq!(p.runs(&other), 4);
        run(&mut p, &[a, b, job(3, 1, 4, 10, "active")]);
        assert_eq!((p.runs(&other), running(&p)), (0, 4));
    }
    #[test]
    fn bring_back() {
        let rows = [job(1, 1, 4, 10, "delivered")];
        let mut p = plan(&[(RIFTER, 4, 0.0)]);
        run(&mut p, &rows);
        assert_eq!(p.len(), 0);
        assert!(p.back(1, T0 + 3000.0) && !p.back(1, T0 + 3000.0) && !p.back(2, T0));
        run(&mut p, &rows);
        assert_eq!((p.runs(&RIFTER), p.built(T0 + 5000.0).len()), (4, 0));
        // Ein neuer Job nimmt es wieder heraus
        run(&mut p, &[rows[0].clone(), job(2, 1, 4, 3500, "active")]);
        assert_eq!((p.len(), running(&p)), (0, 4));
        // Entfernt: Der laufende Job gehört zu nichts mehr und greift auch später nicht
        p.remove(&RIFTER);
        p.set(RIFTER, 7, T0 + 4000.0);
        run(&mut p, &[rows[0].clone(), job(2, 1, 4, 3500, "cancelled")]);
        assert_eq!((p.runs(&RIFTER), running(&p)), (7, 0));
    }
    #[test]
    fn old_file_and_switch() {
        // Alter Plan ohne Zeit: ab jetzt
        let old = json!([RIFTER.json(10)]);
        let mut p = Plan::read(&old, T0 + 100.0);
        run(&mut p, &[job(1, 1, 3, 50, "delivered"), job(2, 1, 4, 150, "active")]);
        assert_eq!((p.runs(&RIFTER), running(&p)), (6, 4));
        assert_eq!((clean(&old), count(&old), count(&p.json())), (Some(old.clone()), 1, 1));
        // Ausgeschaltet: Zugeordnetes läuft zu Ende, Neues zählt nicht, auch nicht nach dem Einschalten
        let rows = [job(2, 1, 4, 150, "delivered"), job(3, 1, 5, 200, "active")];
        p.update(1, &rows, &HashMap::new(), false, T0 + 300.0);
        assert_eq!((p.runs(&RIFTER), running(&p), p.built(T0 + 5000.0).len()), (6, 0, 1));
        p.update(1, &rows, &HashMap::new(), true, T0 + 400.0);
        assert_eq!((p.runs(&RIFTER), running(&p)), (6, 0));
        // Anderer Hauptcharakter: Offenes des früheren zählt nicht mehr
        let mut p = plan(&[(RIFTER, 10, 0.0)]);
        run(&mut p, &[job(1, 1, 4, 10, "active")]);
        p.update(2, &[], &HashMap::new(), true, T0);
        assert_eq!((p.runs(&RIFTER), running(&p)), (6, 0));
        for bad in [json!({}), json!({"who": 1, "paused": false, "lines": [], "jobs": [{"job": 1, "end": 1, "stage": "x", "took": []}]}), json!({"who": 1, "paused": false, "lines": [{"blueprint": -1}], "jobs": []})] {
            assert!(clean(&bad).is_none());
        }
    }
}
