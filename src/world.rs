//! Bausysteme und NPC-Stationen mit Fertigung für die Auswahl in den Einstellungen.
use crate::eve::{err, http, int, json, list, now, Eve, Res, COMPAT};
use crate::lang::{self, name as text};
use crate::market::get;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

const AGE: f64 = 3600.0;
/// Dienst „Factory“ einer Station. ESI listet auch reine Forschungsstationen.
const FACTORY: i64 = 14;

pub struct System {
    pub name: String,
    region: i64,
    /// Wie EVE ihn anzeigt, ab 0,5 Highsec
    pub security: f64,
    index: f64,
}
pub struct World {
    time: f64,
    /// Sprache der Namen
    english: bool,
    pub regions: BTreeMap<i64, String>,
    pub systems: BTreeMap<i64, System>,
    /// Station -> System
    pub stations: BTreeMap<i64, i64>,
}
#[derive(Clone, Default)]
pub struct Cache {
    world: Arc<Mutex<Option<Arc<World>>>>,
    names: Arc<Mutex<HashMap<i64, String>>>,
}

/// So zeigt EVE den Sicherheitsstatus: eine Stelle, knapp über 0 gilt als 0,1.
fn security(s: f64) -> f64 {
    if s > 0.0 && s < 0.05 { 0.1 } else { (s * 10.0).round() / 10.0 + 0.0 }
}

impl World {
    fn load(eve: &Eve) -> Res<World> {
        let key = |r: &Value, k: &str| r[k].as_i64().or_else(|| r["_key"].as_i64());
        let id = |k: &String| k.parse::<i64>().unwrap_or(0);
        let regions = eve.table("mapRegions", |r| Some((key(r, "regionID")?, json!(text(&r["name"])?))))?;
        let systems = eve.table("mapSolarSystems", |r| {
            Some((key(r, "solarSystemID")?, json!([text(&r["name"])?, r["regionID"], r["securityStatus"]])))
        })?;
        let operations = eve.table("stationOperations", |r| {
            Some((key(r, "operationID")?, json!(list(&r["services"]).contains(&json!(FACTORY)))))
        })?;
        let stations = eve.table("npcStations", |r| Some((key(r, "stationID")?, r["operationID"].clone())))?;
        let index: HashMap<i64, f64> = list(&get(&eve.agent, &format!("{}/industry/systems", eve.esi))?.0).iter()
            .filter_map(manufacturing).collect();
        let facilities = get(&eve.agent, &format!("{}/industry/facilities", eve.esi))?.0;
        Ok(World {
            time: now(),
            english: lang::english(),
            regions: regions.as_object().unwrap().iter().map(|(k, v)| (id(k), v.as_str().unwrap_or("").into())).collect(),
            systems: systems.as_object().unwrap().iter().filter_map(|(k, v)| {
                Some((id(k), System { name: v[0].as_str()?.into(), region: int(&v[1]),
                    security: security(v[2].as_f64().unwrap_or(0.0)), index: *index.get(&id(k))? }))
            }).collect(),
            stations: list(&facilities).iter().map(|f| (int(&f["facility_id"]), int(&f["solar_system_id"])))
                .filter(|(s, _)| operations[stations[s.to_string()].to_string()] == true).collect(),
        })
    }
}

/// System und Kostenindex einer Tätigkeit aus einer Zeile von /industry/systems.
pub fn index(s: &Value, activity: &str) -> Option<(i64, f64)> {
    let i = list(&s["cost_indices"]).iter().find(|c| c["activity"] == activity)?;
    Some((int(&s["solar_system_id"]), i["cost_index"].as_f64()?))
}
pub fn manufacturing(s: &Value) -> Option<(i64, f64)> {
    index(s, "manufacturing")
}

impl Cache {
    pub fn world(&self, eve: &Eve) -> Res<Arc<World>> {
        let mut w = self.world.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = w.as_ref().filter(|w| now() - w.time < AGE && w.english == lang::english()) {
            return Ok(old.clone());
        }
        match (World::load(eve), w.as_ref()) {
            (Ok(new), _) => Ok(w.insert(Arc::new(new)).clone()),
            (Err(_), Some(old)) => Ok(old.clone()),
            (Err(e), None) => Err(e),
        }
    }

    /// Alle Regionen mit ihren Systemen: [ID, Name, Sicherheit, Kostenindex]
    pub fn systems(&self, eve: &Eve) -> Res<Value> {
        let w = self.world(eve)?;
        let mut by: HashMap<i64, Vec<(&String, Value)>> = HashMap::new();
        for (id, s) in &w.systems {
            by.entry(s.region).or_default().push((&s.name, json!([id, s.name, s.security, s.index])));
        }
        let mut regions: Vec<_> = by.into_iter().map(|(r, mut s)| {
            s.sort_by(|a, b| a.0.cmp(b.0));
            (w.regions.get(&r).cloned().unwrap_or_else(|| format!("Region {r}")), r, s)
        }).collect();
        regions.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(json!({"regions": regions.into_iter().map(|(name, id, s)|
            json!({"id": id, "name": name, "systems": s.into_iter().map(|x| x.1).collect::<Vec<_>>()})).collect::<Vec<_>>()}))
    }

    /// NPC-Stationen mit Fertigung in einem System: [ID, Name]
    pub fn stations(&self, eve: &Eve, system: i64) -> Res<Value> {
        let w = self.world(eve)?;
        if !w.systems.contains_key(&system) {
            return err(400, "Dieses System kennt das Tool nicht.");
        }
        let ids: Vec<i64> = w.stations.iter().filter(|(_, s)| **s == system).map(|(i, _)| *i).collect();
        let known = || self.names.lock().unwrap_or_else(|e| e.into_inner());
        let todo: HashSet<i64> = { let k = known(); ids.iter().filter(|i| !k.contains_key(i)).copied().collect() };
        if !todo.is_empty() {
            let rows = json(http(&eve.agent, &format!("{}/universe/names", eve.esi),
                Some(("application/json", json!(todo).to_string().as_bytes())), &[("X-Compatibility-Date", COMPAT.into())])?)?;
            known().extend(list(&rows).iter().filter_map(|r| Some((int(&r["id"]), r["name"].as_str()?.to_string()))));
        }
        let k = known();
        let mut out: Vec<(String, i64)> =
            ids.into_iter().map(|i| (k.get(&i).cloned().unwrap_or_else(|| format!("Station {i}")), i)).collect();
        out.sort();
        Ok(json!({"stations": out.iter().map(|(n, i)| json!([i, n])).collect::<Vec<_>>()}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_like_eve() {
        assert_eq!([0.945913, 0.45, 0.02, 0.0, -0.02, -0.38].map(security), [0.9, 0.5, 0.1, 0.0, 0.0, -0.4]);
        assert!(security(-0.02).is_sign_positive());
    }
}
