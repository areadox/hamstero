//! Industriejobs des Charakters: Zustand, Restzeit und Slots. Nur lesend.
use crate::eve::{int, list, moment, now, Eve, Res, Tables, STRUCTURES};
use crate::market::material;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Ready,
    Running,
    Paused,
    Over,
}

/// ESI meldet abgelaufene Jobs oft weiter als „active“, deshalb zählt die Uhrzeit.
pub fn state(j: &Value, now: f64) -> State {
    match j["status"].as_str().unwrap_or("") {
        "ready" => State::Ready,
        "paused" => State::Paused,
        "active" if left(j, now) <= 0.0 => State::Ready,
        "active" => State::Running,
        _ => State::Over,
    }
}
/// Restzeit in Sekunden. Bei pausierten Jobs steht die Uhr seit der Pause.
pub fn left(j: &Value, now: f64) -> f64 {
    let at = if j["status"] == "paused" { moment(&j["pause_date"]).unwrap_or(now) } else { now };
    moment(&j["end_date"]).map_or(0.0, |e| (e - at).max(0.0))
}

/// Fertigung, Wissenschaft, Reaktion. Die neue Schnittstelle nennt Reaktionen 9, die alte 11.
fn pool(activity: i64) -> Option<usize> {
    match activity {
        1 => Some(0),
        3 | 4 | 5 | 7 | 8 => Some(1),
        9 | 11 => Some(2),
        _ => None,
    }
}
const POOLS: [&str; 3] = ["Fertigung", "Wissenschaft", "Reaktion"];
/// Je Level ein Slot zusätzlich zum ersten: Mass Production, Laboratory Operation, Mass Reactions und die „Advanced“-Stufen.
const SLOT_SKILLS: [[i64; 2]; 3] = [[3387, 24625], [3406, 24624], [45748, 45749]];

/// Belegte und vorhandene Slots. Ein fertiger Job belegt seinen Slot, bis er abgeholt ist.
pub fn slots(c: &Value, jobs: &Value, now: f64) -> [(i64, i64); 3] {
    let level = |id: i64| list(&c["skills"]["skills"]).iter().find(|s| int(&s["skill_id"]) == id).map_or(0, |s| int(&s["active_skill_level"]));
    let mut out = SLOT_SKILLS.map(|s| (0, 1 + s.iter().map(|i| level(*i)).sum::<i64>()));
    for j in list(&jobs["rows"]).iter().filter(|j| state(j, now) != State::Over) {
        if let Some(p) = pool(int(&j["activity_id"])) {
            out[p].0 += 1;
        }
    }
    out
}
/// Slots für die Oberfläche, null ohne Zugriff auf die Jobs.
pub fn slots_json(c: &Value, jobs: &Value) -> Value {
    if jobs["rows"].is_null() {
        return Value::Null;
    }
    json!(slots(c, jobs, now()).iter().zip(POOLS).map(|((used, all), n)| json!({"name": n, "used": used, "all": all})).collect::<Vec<_>>())
}

/// Blueprints, die gerade in einem Job stecken (Item-Nummer), mit dem Ende des Jobs.
pub fn busy(jobs: &Value) -> HashMap<i64, f64> {
    list(&jobs["rows"]).iter().filter(|j| state(j, now()) != State::Over)
        .map(|j| (int(&j["blueprint_id"]), moment(&j["end_date"]).unwrap_or(0.0))).collect()
}

fn recipe<'a>(t: &'a Tables, j: &Value) -> Option<&'a Value> {
    match pool(int(&j["activity_id"]))? {
        0 => t.blueprints.get(&int(&j["blueprint_type_id"])),
        2 => t.reactions.get(&int(&j["blueprint_type_id"])),
        _ => None,
    }
}

/// Was aus offenen Fertigungs- und Reaktionsjobs kommt, je Item zusammengefasst.
#[derive(Default, PartialEq, Debug)]
pub struct Work {
    pub count: i64,
    /// Davon fertig und noch nicht abgeholt
    pub ready: i64,
    /// Ende des letzten Jobs
    pub until: f64,
    pub paused: bool,
    /// Davon schon abgeholt, im Bestand aber noch nicht zu sehen: Der ist älter
    pub landed: i64,
}
impl Work {
    pub fn json(&self) -> Value {
        json!({"count": self.count, "ready": self.ready, "until": self.until, "paused": self.paused, "landed": self.landed})
    }
}
/// Stand des Bestands
pub fn stand(c: &Value) -> f64 {
    c["assets_time"].as_f64().or(c["time"].as_f64()).unwrap_or(0.0)
}
/// Abgeholtes zählt mit, bis es im Bestand steht. So fehlt es zwischendurch nirgends und zählt nie doppelt.
pub fn work(t: &Tables, jobs: &Value, stand: f64, now: f64) -> BTreeMap<i64, Work> {
    let mut out: BTreeMap<i64, Work> = BTreeMap::new();
    for j in list(&jobs["rows"]) {
        let (state, Some(r)) = (state(j, now), recipe(t, j)) else { continue };
        let landed = j["status"] == "delivered" && moment(&j["completed_date"]).is_some_and(|d| d > stand);
        if state == State::Over && !landed {
            continue;
        }
        let units = int(&j["runs"]) * int(&r["products"][0]["quantity"]).max(1);
        let w = out.entry(int(&r["products"][0]["typeID"])).or_default();
        w.count += units;
        w.ready += if state == State::Ready || landed { units } else { 0 };
        w.landed += if landed { units } else { 0 };
        w.until = w.until.max(moment(&j["end_date"]).unwrap_or(0.0));
        w.paused |= state == State::Paused;
    }
    out
}

/// Material von Jobs, die erst nach dem Stand der Assets gestartet sind. Es liegt dort noch, ist aber schon verbaut.
/// Dazu die Zahl dieser Jobs.
pub fn spent(t: &Tables, c: &Value, jobs: &Value, plant: f64) -> (HashMap<i64, i64>, i64) {
    let since = stand(c);
    let me: HashMap<i64, i64> = list(&c["blueprints"]).iter().map(|b| (int(&b["item_id"]), int(&b["material_efficiency"]))).collect();
    let (mut out, mut count) = (HashMap::new(), 0);
    for j in list(&jobs["rows"]) {
        if moment(&j["start_date"]).is_none_or(|s| s <= since) || j["status"] == "reverted" {
            continue;
        }
        let Some(r) = recipe(t, j) else { continue };
        let build = int(&j["activity_id"]) == 1;
        let (me, plant) = if build { (me.get(&int(&j["blueprint_id"])).copied().unwrap_or(0), plant) } else { (0, 0.0) };
        count += 1;
        for x in list(&r["materials"]) {
            *out.entry(int(&x["typeID"])).or_insert(0) += material(int(&x["quantity"]), int(&j["runs"]), me, plant);
        }
    }
    (out, count)
}

/// Die Seite „Industrie“.
pub fn view(eve: &mut Eve) -> Res<Value> {
    let c = eve.character(false)?;
    eve.load_tables()?;
    let jobs = eve.jobs()?;
    if jobs["allowed"] != true {
        return Ok(json!({"allowed": false, "structures": jobs["structures"]}));
    }
    let place = |j: &Value| int(if int(&j["facility_id"]) != 0 { &j["facility_id"] } else { &j["station_id"] });
    if eve.is_main() {
        crate::market::plan::sync(eve, &c, &jobs);
    }
    // Fehlende Ortsnamen sollen die Jobs nicht verdecken.
    let places = eve.places(list(&jobs["rows"]).iter().map(place).collect()).unwrap_or_default();
    let (t, now) = (eve.tables.as_ref().unwrap(), now());
    let (mut open, mut done) = (vec![], vec![]);
    for j in list(&jobs["rows"]) {
        let (state, at, activity) = (state(j, now), place(j), int(&j["activity_id"]));
        let bp = int(&j["blueprint_type_id"]);
        // Forschung verändert den Blueprint selbst.
        let product = j["product_type_id"].as_i64().filter(|p| *p != 0)
            .or_else(|| recipe(t, j).map(|r| int(&r["products"][0]["typeID"]))).unwrap_or(bp);
        let (left, duration) = (left(j, now), j["duration"].as_f64().unwrap_or(0.0).max(1.0));
        let row = json!({"id": j["job_id"], "activity": activity, "product": product, "name": t.name(product), "blueprint": t.name(bp),
            "image": match activity { 1 | 9 | 11 => "icon", 5 | 8 => "bpc", _ => "bp" },
            "state": match state { State::Ready => "ready", State::Running => "running", State::Paused => "paused", State::Over => j["status"].as_str().unwrap_or("") },
            "runs": j["runs"], "units": recipe(t, j).map(|r| int(&j["runs"]) * int(&r["products"][0]["quantity"]).max(1)),
            "licensed": j["licensed_runs"], "probability": j["probability"], "successful": j["successful_runs"], "cost": j["cost"],
            "place": places.get(&at.to_string()).and_then(|v| v.as_str()).map_or_else(|| format!("Ort {at}"), String::from),
            "left": left, "progress": (1.0 - left / duration).clamp(0.0, 1.0),
            "end": moment(&j["end_date"]), "over": moment(&j["completed_date"]).or(moment(&j["end_date"]))});
        if state == State::Over { done.push(row) } else { open.push(row) }
    }
    let number = |v: &Value| v.as_f64().unwrap_or(0.0);
    let rank = |v: &Value| match v["state"].as_str() { Some("ready") => 0, Some("running") => 1, _ => 2 };
    open.sort_by(|a, b| rank(a).cmp(&rank(b)).then(number(&a["end"]).total_cmp(&number(&b["end"]))));
    done.sort_by(|a, b| number(&b["over"]).total_cmp(&number(&a["over"])));
    Ok(json!({"allowed": true, "structures": jobs["structures"], "time": jobs["time"], "wait": jobs["wait"], "error": jobs["error"], "known": !jobs["rows"].is_null(),
              "slots": slots_json(&c, &jobs), "open": open, "done": done}))
}
/// Hat dieser Login auch die Namen von Spieler-Strukturen erlaubt?
pub fn structures(scopes: &Value) -> bool {
    list(scopes).contains(&json!(STRUCTURES))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: &str = "2026-12-29T12:00:00Z";
    fn at(time: &str) -> f64 {
        moment(&json!(time)).unwrap()
    }
    #[test]
    fn time_left() {
        assert_eq!(at("1970-01-02T01:02:03Z"), 90123.0);
        let j = json!({"status": "active", "end_date": NOON});
        assert_eq!((left(&j, at("2026-12-28T11:00:00Z")), state(&j, at("2026-12-28T11:00:00Z"))), (90000.0, State::Running));
        // Abgelaufen, aber von ESI noch als aktiv gemeldet
        assert_eq!((left(&j, at("2026-12-29T12:00:01Z")), state(&j, at("2026-12-29T12:00:01Z"))), (0.0, State::Ready));
        // Pausiert: die Restzeit bleibt stehen, auch nach dem geplanten Ende
        let j = json!({"status": "paused", "end_date": NOON, "pause_date": "2026-12-29T10:00:00Z"});
        assert_eq!((left(&j, at("2027-01-05T00:00:00Z")), state(&j, at("2027-01-05T00:00:00Z"))), (7200.0, State::Paused));
        assert_eq!(state(&json!({"status": "delivered", "end_date": NOON}), 0.0), State::Over);
    }
    #[test]
    fn slots_by_kind() {
        let skill = |i, l| json!({"skill_id": i, "active_skill_level": l});
        let c = json!({"skills": {"skills": [skill(3387, 5), skill(24625, 2), skill(3406, 3)]}});
        let job = |a, s| json!({"activity_id": a, "status": s, "end_date": NOON});
        // Fertige und pausierte belegen weiter, abgeholte nicht
        let jobs = json!({"rows": [job(1, "active"), job(1, "ready"), job(1, "delivered"), job(3, "active"), job(4, "paused"),
                                   job(5, "active"), job(8, "active"), job(9, "active"), job(11, "cancelled")]});
        assert_eq!(slots(&c, &jobs, 0.0), [(2, 8), (4, 4), (1, 1)]);
        assert_eq!(slots(&json!({}), &json!({}), 0.0), [(0, 1); 3]);
    }
    #[test]
    fn material_already_used() {
        let mut t = Tables::default();
        t.blueprints.insert(691, json!({"materials": [{"typeID": 34, "quantity": 100}], "products": [{"typeID": 587, "quantity": 2}]}));
        let c = json!({"time": 9e9, "assets_time": at(NOON), "blueprints": [{"item_id": 8, "material_efficiency": 10}]});
        let job = |start, status| json!({"activity_id": 1, "blueprint_id": 8, "blueprint_type_id": 691, "runs": 3, "status": status,
                                         "start_date": start, "end_date": "2026-12-31T00:00:00Z"});
        // Nur der Job nach dem Stand der Assets zählt, zurückgesetzte nicht
        let jobs = json!({"rows": [job("2026-12-29T11:00:00Z", "active"), job("2026-12-29T13:00:00Z", "active"), job("2026-12-29T13:00:00Z", "reverted")]});
        assert_eq!(spent(&t, &c, &jobs, 0.0), ([(34, 270)].into(), 1));
        let w = work(&t, &jobs, at(NOON), at(NOON));
        assert_eq!((w[&587].count, w[&587].ready, w[&587].until), (12, 0, at("2026-12-31T00:00:00Z")));
    }
}
