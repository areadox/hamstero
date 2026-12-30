//! „Forschungsagenten“: Punkte, Datacores und ob sich das Abholen lohnt. Nur lesend.
use super::*;
use crate::eve::moment;

/// So viel kostet ein Datacore beim Agenten, in jedem Gebiet gleich: Punkte und ISK. Laut wiki.eveuniversity.org/Datacore_farming,
/// das sich auf einen Devblog von CCP beruft.
const POINTS: f64 = 100.0;
const FEE: f64 = 10_000.0;
/// Ab so viel unter dem üblichen Preis lohnt Warten, wie bei „Container verkaufen“.
const GAP: f64 = 0.10;
const NEGOTIATION: i64 = 3356;

/// Punkte bis zum Zeitpunkt `at`. Die Formel steht in der ESI-Beschreibung.
fn points(a: &Value, at: f64) -> f64 {
    let n = |k: &str| a[k].as_f64().unwrap_or(0.0);
    n("remainder_points") + n("points_per_day") * ((at - moment(&a["started_at"]).unwrap_or(at)) / 86400.0).max(0.0)
}
/// Punkte pro Tag: (Skill + Stufe des Agenten)² mal Bonus. Beim selben Agenten ändert ein anderes Gebiet nur den Skill.
fn switched(per_day: f64, now: i64, other: i64, level: i64) -> f64 {
    per_day * ((other + level) as f64 / (now + level).max(1) as f64).powi(2)
}
/// Dieselbe Formel für einen neuen Agenten, vorsichtig ohne Ansehen.
fn fresh(skill: i64, level: i64, negotiation: i64) -> f64 {
    (1.0 + (20.0 + 5.0 * negotiation as f64) / 100.0) * ((skill + level) as f64).powi(2)
}

/// Datacores, die sich mit den gesammelten Punkten abholen lassen: jetzt und pro Tag. Leer ohne Zugriff.
pub(super) fn cores(eve: &Eve) -> HashMap<i64, (f64, f64)> {
    let mut out: HashMap<i64, (f64, f64)> = HashMap::new();
    let (Ok(rows), Some(t)) = (eve.agents(), eve.tables.as_ref()) else { return out };
    for a in list(&rows["rows"]) {
        if let Some(core) = t.datacore.get(&int(&a["skill_type_id"])) {
            let x = out.entry(*core).or_default();
            // Jeder Agent hat sein eigenes Konto, also je Agent abrunden
            *x = (x.0 + (points(a, now()) / POINTS).floor(), x.1 + a["points_per_day"].as_f64().unwrap_or(0.0) / POINTS);
        }
    }
    out
}

#[derive(PartialEq, Debug)]
enum Verdict {
    Fetch,
    Wait,
    Keep,
    Loss,
    None,
    Unknown,
}
/// `net`: Erlös pro Stück nach Gebühren, `own`: so viele brauchen die eigenen Projekte.
fn judge(cores: f64, own: f64, sale: Option<(f64, f64, f64)>) -> Verdict {
    match sale {
        _ if cores < 1.0 => Verdict::None,
        _ if own > 0.0 => Verdict::Keep,
        None => Verdict::Unknown,
        Some((net, ..)) if net <= FEE => Verdict::Loss,
        Some((_, now, median)) if median > 0.0 && now <= median * (1.0 - GAP) => Verdict::Wait,
        _ => Verdict::Fetch,
    }
}

/// Die Seite „Forschungsagenten“. `load`: Verkaufszahlen nachladen.
pub fn view(eve: &mut Eve, shared: &Shared, load: bool) -> Res<Value> {
    let c = eve.character(false)?;
    eve.load_tables()?;
    let (set, rows) = (settings(eve), eve.agents()?);
    let head = |v: Value| {
        let mut h = json!({"allowed": rows["allowed"], "time": rows["time"], "error": rows["error"], "known": !rows["rows"].is_null(), "least": set["cores_least"],
                           "points": POINTS, "fee": FEE});
        h.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        h
    };
    let empty = |state: &str| json!({"state": state, "rows": [], "fields": [], "total": 0.0, "fetch": 0.0});
    if rows["rows"].is_null() {
        return Ok(head(empty("ready")));
    }
    // Was die eigenen Projekte für Inventions brauchen, im Mittel mit Fehlversuchen
    let mut own: HashMap<i64, f64> = HashMap::new();
    if load && eve.is_main() {
        for id in list(&eve.load("projects.json")).iter().rev().take(10).map(|p| int(&p["id"])).collect::<Vec<_>>() {
            let Ok(p) = scratch::project(eve, shared, id) else { continue };
            for r in list(&p["gather"]).iter().filter(|g| g["expected"] == true).flat_map(|g| list(&g["rows"])).filter(|r| r["done"] != true) {
                *own.entry(int(&r["id"])).or_default() += r["get"].as_f64().unwrap_or(0.0);
            }
        }
    }
    let staff = eve.researchers().unwrap_or_default();
    let ids = list(&rows["rows"]).iter().flat_map(|a| {
        let s = &staff[a["agent_id"].to_string()];
        [int(&a["agent_id"]), int(&s[1]), int(&s[2])]
    }).filter(|i| *i > 0).collect();
    let names = eve.places(ids).unwrap_or_default();
    let name = |v: &Value| names.get(&v.to_string()).and_then(|n| n.as_str());
    let (t, level, at) = (eve.tables.as_ref().unwrap(), levels(&c), now());
    let skill = |i: i64| level.get(&i).copied().unwrap_or(0);

    let mut m = shared.lock();
    if load {
        m.asked = at;
    }
    if m.books.is_empty() {
        return Ok(head(empty("prices")));
    }
    let (terms, _) = terms(&m, &set, &c, t);
    let known: Vec<(i64, i64)> = t.datacore.iter().filter(|(s, _)| skill(**s) > 0 || list(&rows["rows"]).iter().any(|a| int(&a["skill_type_id"]) == **s)).map(|(s, d)| (*s, *d)).collect();
    let open = m.want(eve.queue("agents"), known.iter().map(|k| k.1), &terms.markets, load);
    let worth = |core: i64, per_day: f64| outlet(&m, &terms, core, per_day / POINTS);
    // Gewinn pro Tag eines Agenten: Datacores verkaufen, abzüglich der Gebühr beim Abholen
    let gain = |field: i64, per_day: f64| Some(per_day / POINTS * (worth(*t.datacore.get(&field)?, per_day)?.net - FEE));

    let mut total = 0.0;
    let mut out: Vec<Value> = list(&rows["rows"]).iter().map(|a| {
        let (field, per_day, have) = (int(&a["skill_type_id"]), a["points_per_day"].as_f64().unwrap_or(0.0), points(a, at));
        let core = t.datacore.get(&field).copied();
        let s = &staff[a["agent_id"].to_string()];
        let cores = (have / POINTS).floor();
        let sale = core.and_then(|k| worth(k, per_day));
        let need = core.and_then(|k| own.get(&k)).copied().unwrap_or(0.0);
        let verdict = judge(cores, need, sale.as_ref().map(|s| (s.net, s.now, s.median)));
        let profit = sale.as_ref().map(|s| cores * (s.net - FEE));
        if verdict == Verdict::Fetch {
            total += profit.unwrap_or(0.0);
        }
        // Andere Gebiete desselben Agenten, für die der Skill schon da ist
        let rank = int(&s[0]);
        let mut fields: Vec<(i64, f64, f64)> = list(&s[3]).iter().map(int).filter(|f| *f != field && skill(*f) > 0 && rank > 0).filter_map(|f| {
            let p = switched(per_day, skill(field), skill(f), rank);
            Some((f, p, gain(f, p)?))
        }).collect();
        fields.sort_by(|a, b| b.2.total_cmp(&a.2));
        json!({"id": a["agent_id"], "name": name(&a["agent_id"]), "level": s[0], "corporation": name(&s[1]), "place": name(&s[2]),
            "field": t.name(field), "skill": skill(field), "core": core, "core_name": core.map(|k| t.name(k)), "points": have, "per_day": per_day, "cores": cores,
            "next": (POINTS - have % POINTS) / per_day.max(1e-9), "since": moment(&a["started_at"]),
            "hub": sale.as_ref().map(|s| HUBS[s.hub].0), "price": sale.as_ref().map(|s| s.price), "median": sale.as_ref().map(|s| s.median), "now": sale.as_ref().map(|s| s.now),
            "net": sale.as_ref().map(|s| s.net), "profit": profit, "daily": gain(field, per_day), "need": need, "enough": sale.as_ref().map(|s| s.enough),
            "verdict": match verdict { Verdict::Fetch => "fetch", Verdict::Wait => "wait", Verdict::Keep => "keep", Verdict::Loss => "loss", Verdict::None => "none", Verdict::Unknown => "unknown" },
            "others": fields.iter().map(|(f, p, g)| json!({"name": t.name(*f), "skill": skill(*f), "per_day": p, "daily": g})).collect::<Vec<_>>()})
    }).collect();
    let rank = |v: &Value| v["profit"].as_f64().unwrap_or(-1e18);
    out.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    // Alle Gebiete mit eigenem Skill bei einem neuen Agenten der Stufe 4
    let mut fields: Vec<Value> = known.iter().filter(|k| skill(k.0) > 0).map(|(f, core)| {
        let p = fresh(skill(*f), 4, skill(NEGOTIATION));
        let sale = worth(*core, p);
        json!({"id": core, "name": t.name(*f), "skill": skill(*f), "per_day": p, "daily": gain(*f, p), "hub": sale.as_ref().map(|s| HUBS[s.hub].0), "price": sale.as_ref().map(|s| s.price),
            "agents": staff.as_object().into_iter().flatten().filter(|(_, s)| s[0] == 4 && list(&s[3]).contains(&json!(f))).count()})
    }).collect();
    let daily = |v: &Value| v["daily"].as_f64().unwrap_or(-1e18);
    fields.sort_by(|a, b| daily(b).total_cmp(&daily(a)));
    Ok(head(json!({"state": if open == 0 { "ready" } else { "loading" }, "open": open, "error": rows["error"].as_str().map(String::from).or(m.error.clone()),
        "rows": out, "fields": fields, "fetch": total, "prices": m.time, "costs": terms.costs(),
        "daily": out.iter().filter_map(|r| r["daily"].as_f64()).sum::<f64>()})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_grow() {
        let a = json!({"remainder_points": 53.5, "points_per_day": 100.0, "started_at": "2026-12-01T00:00:00Z"});
        let start = moment(&a["started_at"]).unwrap();
        assert_eq!((points(&a, start), points(&a, start + 36.0 * 3600.0)), (53.5, 203.5));
        // Eine nachgehende Uhr zieht nichts ab
        assert_eq!(points(&a, start - 1e6), 53.5);
    }
    #[test]
    fn rates() {
        // Höchstwert laut Wiki: Skill 5, Stufe 4, Negotiation 5 und Ansehen 10 ergeben 125,55 Punkte
        assert!((fresh(5, 4, 5) + 0.1 * 81.0 - 125.55).abs() < 1e-9);
        assert!((switched(125.55, 5, 3, 4) - 1.55 * 49.0).abs() < 1e-9 && switched(100.0, 4, 4, 2) == 100.0);
    }
    #[test]
    fn verdicts() {
        use Verdict::*;
        let sale = |net, now, median| Some((net, now, median));
        assert_eq!(judge(0.0, 5.0, sale(9e4, 1e5, 1e5)), None);
        assert_eq!(judge(3.0, 5.0, sale(9e4, 1e5, 1e5)), Keep);
        assert_eq!(judge(3.0, 0.0, sale(9e4, 1e5, 1e5)), Fetch);
        assert_eq!(judge(3.0, 0.0, sale(8e4, 9e4, 1e5)), Wait);
        assert_eq!(judge(3.0, 0.0, sale(1e4, 1.1e4, 1e4)), Loss);
        assert_eq!(judge(3.0, 0.0, Option::None), Unknown);
    }
}
