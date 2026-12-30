//! Einstellungen: Standards, erlaubte Werte und Gruppen. Dieselben Regeln gelten für die Oberfläche, für alte Dateien
//! und für Sicherungen.
use super::*;

/// Angaben zum Bauort, sie hängen voneinander ab und werden zusammen geprüft.
const PLACE: [&str; 5] = ["plant", "tax", "system", "system_id", "station_id"];
/// So viele Items lassen sich ausblenden oder einzeln auf „kaufen“ und „bauen“ festlegen.
const IDS: usize = 2000;
/// Woher das Material kommen darf: aus dem Bausystem, aus dem ganzen Bestand, oder es wird gekauft.
const MATERIAL: [&str; 3] = ["here", "all", "buy"];

/// CCP hat zum Start von Fractured Skies am 10.11.2026 um 11 Uhr UTC Verkaufssteuer und Maklergebühr in Amarr für sechs Monate halbiert.
/// Ein genaues Ende nennt CCP nicht, deshalb lässt es sich in den Einstellungen ändern.
const AMARR_UNTIL: &str = "2027-05-10";
const AMARR: usize = 1;
/// Faktor auf Verkaufssteuer und berechnete Maklergebühr in einem Hub
pub fn deal(set: &Value, hub: usize, at: f64) -> f64 {
    let end = set["amarr_until"].as_str().and_then(super::days).map_or(0.0, |d| d as f64 * DAY + 11.0 * 3600.0);
    if hub == AMARR && set["amarr_deal"] == true && at < end { 0.5 } else { 1.0 }
}

/// Gruppe, Name, Standard, Beschriftung in Fehlermeldungen
fn fields() -> Vec<(&'static str, &'static str, Value, &'static str)> {
    let hubs = HUBS.len();
    vec![
        ("advice", "top", json!(10), "Die Anzahl der Vorschläge muss eine ganze Zahl von 1 bis 50 sein."),
        ("advice", "min_day", json!(0), "Der Mindestgewinn muss zwischen 0 und 1 Billion ISK liegen."),
        ("advice", "min_margin", json!(0), "Die Mindestmarge muss zwischen 0 und 1.000 % liegen."),
        ("advice", "max_material", Value::Null, "Die Materialkosten müssen mindestens 1 ISK sein, leer heißt ohne Grenze."),
        ("advice", "max_hours", Value::Null, "Die längste Bauzeit muss zwischen 0,1 und 8.760 Stunden liegen, leer heißt ohne Grenze."),
        ("advice", "only_here", json!(true), "Bitte prüfe die Angabe zu den Blueprints."),
        ("advice", "material", json!("here"), "Bitte wähle aus, welches Material zählt."),
        ("advice", "hide_running", json!(false), "Bitte prüfe die Angabe zu laufenden Items."),
        ("advice", "next", json!(false), "Bitte prüfe die Angabe zur Übersicht."),
        ("build", "source", json!(0), "Bitte wähle, wo du Material kaufst."),
        ("build", "tax", json!(NPC_TAX), "Die Steuer der Anlage muss zwischen 0 und 10 % liegen."),
        ("build", "rig_me", json!(0), "Der Materialbonus der Rigs muss zwischen 0 und 10 % liegen."),
        ("build", "rig_te", json!(0), "Der Zeitbonus der Rigs muss zwischen 0 und 60 % liegen."),
        ("build", "rig_cost", json!(0), "Der Kostenbonus der Rigs muss zwischen 0 und 50 % liegen."),
        ("build", "invent", json!(true), "Bitte prüfe die Angabe zur Invention."),
        ("build", "tick", json!(true), "Bitte prüfe die Angabe zum Bauplan."),
        ("sell", "share", json!(10), "Der Marktanteil muss zwischen 1 und 100 % liegen."),
        ("sell", "markets", json!((0..hubs).collect::<Vec<_>>()), "Bitte wähle mindestens einen Hub zum Verkaufen."),
        ("sell", "brokers", json!(vec![Value::Null; hubs]), "Die Maklergebühr muss zwischen 0 und 100 % liegen, leer heißt berechnet."),
        ("sell", "freight", json!(vec![0; hubs]), "Die Transportkosten müssen zwischen 0 und 1 Million ISK je m³ liegen."),
        ("sell", "amarr_deal", json!(true), "Bitte prüfe die Angabe zum Rabatt in Amarr."),
        ("sell", "amarr_until", json!(AMARR_UNTIL), "Bitte gib das Ende des Rabatts in Amarr als Datum an."),
        ("melt", "yield", json!(50), "Die Grundausbeute muss zwischen 1 und 100 % liegen."),
        ("melt", "melt_tax", json!(5), "Die Aufbereitungssteuer muss zwischen 0 und 100 % liegen."),
        ("melt", "melt_least", json!(1e6), "Der kleinste Gewinn muss zwischen 0 und 1 Billion ISK liegen."),
        ("income", "poco", json!(10), "Der Zoll muss zwischen 0 und 100 % liegen."),
        ("income", "cores_least", json!(1e7), "Der Betrag muss zwischen 0 und 1 Billion ISK liegen."),
        ("need", "need_days", json!(14), "Der Zeitraum muss zwischen 1 und 90 Tagen liegen."),
        // Ohne Gruppe: „Standard wiederherstellen“ lässt das stehen
        ("", "plant", json!(0), "Bitte wähle Station oder Anlage neu aus."),
        ("", "system", Value::Null, "Bitte wähle das Bausystem neu aus."),
        ("", "system_id", Value::Null, "Bitte wähle das Bausystem neu aus."),
        ("", "station_id", Value::Null, "Bitte wähle die Station neu aus."),
        ("", "hidden", json!([]), "Bitte prüfe die ausgeblendeten Items."),
        ("", "make", json!([]), "Bitte prüfe die Vorprodukte."),
        ("", "purchase", json!([]), "Bitte prüfe die Vorprodukte."),
    ]
}

/// Ist der Wert erlaubt? Gibt ihn zurück, bei Listen ohne Doppelte.
fn valid(key: &str, v: &Value) -> Option<Value> {
    let number = |v: &Value, a: f64, b: f64| v.as_f64().filter(|n| (a..=b).contains(n)).map(|_| v.clone());
    let whole = |v: &Value, a: i64, b: i64| v.as_i64().filter(|n| (a..=b).contains(n)).map(|n| json!(n));
    let maybe = |x: Option<Value>| if v.is_null() { Some(Value::Null) } else { x };
    let per_hub = |ok: &dyn Fn(&Value) -> bool| v.as_array().filter(|a| a.len() == HUBS.len() && a.iter().all(ok)).map(|_| v.clone());
    match key {
        "source" => whole(v, 0, HUBS.len() as i64 - 1),
        "plant" => whole(v, 0, PLANTS.len() as i64 - 1),
        "tax" | "rig_me" => number(v, 0.0, 10.0),
        "rig_te" => number(v, 0.0, 60.0),
        "rig_cost" => number(v, 0.0, 50.0),
        "share" | "yield" => number(v, 1.0, 100.0),
        "melt_tax" | "poco" => number(v, 0.0, 100.0),
        "melt_least" | "cores_least" | "min_day" => number(v, 0.0, 1e12),
        "min_margin" => number(v, 0.0, 1000.0),
        "top" => whole(v, 1, 50),
        "need_days" => whole(v, 1, 90),
        "max_material" => maybe(number(v, 1.0, 1e15)),
        "max_hours" => maybe(number(v, 0.1, 8760.0)),
        "only_here" | "hide_running" | "next" | "invent" | "tick" | "amarr_deal" => v.is_boolean().then(|| v.clone()),
        "material" => v.as_str().filter(|s| MATERIAL.contains(s)).map(|s| json!(s)),
        "system" => maybe(v.as_str().filter(|s| s.chars().count() <= 100 && !s.contains(char::is_control)).map(|s| json!(s))),
        "system_id" | "station_id" => maybe(whole(v, 1, i64::MAX)),
        "amarr_until" => v.as_str().filter(|s| s.len() == 10 && s.is_ascii() && super::days(s).is_some_and(|d| (20_000..60_000).contains(&d))).map(|s| json!(s)),
        "markets" => {
            let all: BTreeSet<i64> = v.as_array()?.iter().map(|x| x.as_i64().filter(|h| (0..HUBS.len() as i64).contains(h))).collect::<Option<_>>()?;
            (!all.is_empty()).then(|| json!(all))
        }
        "brokers" => per_hub(&|x| x.is_null() || number(x, 0.0, 100.0).is_some()),
        "freight" => per_hub(&|x| number(x, 0.0, 1e6).is_some()),
        "hidden" | "make" | "purchase" => {
            let all: BTreeSet<i64> = v.as_array().filter(|a| a.len() <= IDS)?.iter().map(|x| x.as_i64().filter(|i| *i > 0)).collect::<Option<_>>()?;
            Some(json!(all))
        }
        _ => None,
    }
}

/// Alle Einstellungen. Was in einer alten Datei fehlt oder nicht passt, bekommt den Standard.
pub fn settings(eve: &Eve) -> Value {
    complete(&eve.load("settings.json"))
}
fn complete(saved: &Value) -> Value {
    let mut out: serde_json::Map<String, Value> = fields().into_iter().map(|(_, k, default, _)| (k.into(), valid(k, &saved[k]).unwrap_or(default))).collect();
    if out["plant"] == 0 {
        out.insert("tax".into(), json!(NPC_TAX));
    }
    out.insert("hubs".into(), json!(HUBS.map(|h| h.0)));
    out.insert("plants".into(), json!(PLANTS.map(|p| p.0)));
    Value::Object(out)
}
/// Einzelne Angaben speichern, alles andere bleibt.
pub fn store(eve: &Eve, new: &Value) -> Res<()> {
    let mut set = settings(eve);
    let s = set.as_object_mut().unwrap();
    s.retain(|k, _| k != "hubs" && k != "plants");
    s.extend(new.as_object().cloned().unwrap_or_default());
    eve.save("settings.json", &set)
}

/// Prüft neue Einstellungen, einzelne oder alle, und gibt zurück, was sich ändert. `{"reset": Gruppe}` setzt eine
/// Gruppe auf den Standard. Bauort, Lager und ausgeblendete Items bleiben dabei.
pub fn check(eve: &Eve, shared: &Shared, v: &Value) -> Res<Value> {
    let mut new = serde_json::Map::new();
    if let Some(group) = v["reset"].as_str().filter(|g| !g.is_empty()) {
        new.extend(fields().into_iter().filter(|f| f.0 == group).map(|f| (f.1.to_string(), f.2)));
        return if new.is_empty() { err(400, "Diese Gruppe gibt es nicht.") } else { Ok(Value::Object(new)) };
    }
    for (_, key, _, text) in fields() {
        if key == "system" || v.get(key).is_none() {
            continue;
        }
        let Some(x) = valid(key, &v[key]) else { return err(400, text) };
        new.insert(key.into(), x);
    }
    if new.is_empty() {
        return err(400, "Bitte prüfe die Angaben in den Einstellungen.");
    }
    if PLACE.iter().any(|k| *k != "tax" && new.contains_key(*k)) {
        let now = settings(eve);
        let get = |k: &str| new.get(k).unwrap_or(&now[k]).clone();
        let (plant, system) = (int(&get("plant")), get("system_id").as_i64());
        let (mut name, mut station) = (Value::Null, Value::Null);
        if let Some(i) = system {
            let world = shared.places.world(eve)?;
            let Some(s) = world.systems.get(&i) else {
                return err(400, "Dieses System kennt das Tool nicht. Bitte wähle es neu aus.");
            };
            name = json!(s.name);
            if plant == 0 {
                match get("station_id").as_i64() {
                    Some(st) if world.stations.get(&st) == Some(&i) => station = json!(st),
                    _ => return err(400, format!("Bitte wähle eine Station mit Fertigung in {} oder eine Spielerstruktur.", s.name)),
                }
            }
        }
        new.extend([("plant".into(), json!(plant)), ("system".into(), name), ("system_id".into(), json!(system)), ("station_id".into(), station)]);
    }
    Ok(Value::Object(new))
}
/// Für Sicherungen: nur bekannte, gültige Angaben. Was in älteren Sicherungen noch fehlt, darf fehlen.
pub fn clean(v: &Value) -> Option<Value> {
    if !v.is_object() || ["source", "plant", "tax", "share"].iter().any(|k| v[*k].is_null()) {
        return None;
    }
    let mut out = serde_json::Map::new();
    for (_, key, _, _) in fields() {
        match (v.get(key), valid(key, &v[key])) {
            (Some(_), Some(x)) => _ = out.insert(key.into(), x),
            (None | Some(Value::Null), _) => {}
            _ => return None,
        }
    }
    Some(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_get_defaults() {
        // So sah die Datei bis 0.13 aus
        let old = json!({"source": 1, "plant": 0, "tax": 0.25, "share": 10.0, "system": "X", "system_id": 5, "station_id": 6, "yield": 52, "melt_tax": 3.5, "melt_least": 2e6, "poco": 7, "cores_least": 5e6});
        let s = complete(&old);
        for k in ["source", "share", "system", "system_id", "station_id", "yield", "melt_tax", "melt_least", "poco", "cores_least"] {
            assert_eq!(s[k], old[k], "{k}");
        }
        assert_eq!((&s["top"], &s["material"], &s["only_here"], &s["next"], &s["max_hours"]), (&json!(10), &json!("here"), &json!(true), &json!(false), &Value::Null));
        assert_eq!((&s["markets"], &s["brokers"], &s["freight"]), (&json!([0, 1, 2, 3, 4]), &json!([null, null, null, null, null]), &json!([0, 0, 0, 0, 0])));
        // Die Sicherung davon behält genau die alten Angaben, eine leere Datei ist keine
        assert_eq!(clean(&old).unwrap(), old);
        assert!(clean(&json!({})).is_none() && clean(&json!([1])).is_none());
        // Von Hand verdorbene Werte fallen auf den Standard zurück, eine Sicherung damit wird abgelehnt
        let bad = json!({"source": 99, "plant": 0, "tax": 1, "share": 10, "top": 0, "markets": [], "hidden": ["x"]});
        assert_eq!((&complete(&bad)["source"], &complete(&bad)["top"], &complete(&bad)["markets"]), (&json!(0), &json!(10), &json!([0, 1, 2, 3, 4])));
        assert!(clean(&bad).is_none());
    }
    #[test]
    fn half_fees_in_amarr() {
        let (set, end) = (complete(&json!({})), super::super::days("2027-05-10").unwrap() as f64 * DAY + 11.0 * 3600.0);
        assert_eq!([deal(&set, 1, end - 1.0), deal(&set, 1, end), deal(&set, 0, end - 1.0)], [0.5, 1.0, 1.0]);
        assert_eq!(deal(&complete(&json!({"amarr_deal": false})), 1, end - 1.0), 1.0);
        assert_eq!(deal(&complete(&json!({"amarr_until": "2027-06-01"})), 1, end), 0.5);
    }
    #[test]
    fn limits() {
        for (k, good, bad) in [
            ("top", vec![json!(1), json!(50)], vec![json!(0), json!(51), json!(2.5), json!("5"), Value::Null]),
            ("max_material", vec![Value::Null, json!(1e9)], vec![json!(0), json!(-1), json!("x")]),
            ("max_hours", vec![Value::Null, json!(0.5)], vec![json!(0), json!(9000)]),
            ("material", vec![json!("here"), json!("all"), json!("buy")], vec![json!("x"), json!(1), Value::Null]),
            ("markets", vec![json!([4, 0, 0])], vec![json!([]), json!([5]), json!([-1]), json!(3), json!([0.5])]),
            ("brokers", vec![json!([null, 1.5, 0, null, 100])], vec![json!([1, 2]), json!([null, null, null, null, 101]), json!(["1", null, null, null, null])]),
            ("freight", vec![json!([0, 500, 0, 0, 0])], vec![json!([null, 0, 0, 0, 0]), json!([-1, 0, 0, 0, 0])]),
            ("rig_me", vec![json!(4.2)], vec![json!(11), json!(-1)]),
            ("hidden", vec![json!([5, 5, 7])], vec![json!([0]), json!([1.5]), json!(vec![1; IDS + 1])]),
            ("amarr_until", vec![json!("2027-05-10")], vec![json!(""), json!("morgen"), json!("10.05.2027"), json!("0001-01-01"), Value::Null]),
            ("only_here", vec![json!(false)], vec![json!(0), json!("ja")]),
        ] {
            good.iter().for_each(|v| assert!(valid(k, v).is_some(), "{k} {v}"));
            bad.iter().for_each(|v| assert!(valid(k, v).is_none(), "{k} {v}"));
        }
        assert_eq!((valid("markets", &json!([4, 0, 0])), valid("hidden", &json!([7, 5, 5]))), (Some(json!([0, 4])), Some(json!([5, 7]))));
        // Jeder Standard ist selbst erlaubt
        for (_, k, d, _) in fields() {
            assert!(valid(k, &d).is_some(), "{k}");
        }
    }
}
