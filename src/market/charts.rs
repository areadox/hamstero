//! Daten für die Grafen, nur aus der lokalen Datenbank.
use super::*;
use crate::store::compared;

fn open(eve: &Eve) -> Res<Store> {
    Store::reader(&eve.path("markt.db")).or_else(|_| err(404, "Es gibt noch keine Marktdatenbank."))
}
fn failed<T>(e: impl std::fmt::Display) -> Res<T> {
    err(0, format!("Die Marktdatenbank ist nicht lesbar: {e}"))
}

/// Verlauf eines Items in einem Hub. Tage als Tage seit 1970, Tage ohne Handel fehlen.
pub fn history(eve: &Eve, hub: usize, kind: i64, span: i64) -> Res<Value> {
    if hub >= HUBS.len() || ![30, 90, 365].contains(&span) {
        return err(400, "Diesen Verlauf gibt es nicht.");
    }
    let (s, today) = (open(eve)?, (now() / DAY) as i64);
    let (days, old) = match (s.days((hub, kind), today - 365), s.forecasts((hub, kind))) {
        (Ok(d), Ok(f)) => (d, f),
        (Err(e), _) | (_, Err(e)) => return failed(e),
    };
    Ok(json!({"from": today - span, "to": today,
        "days": days.iter().filter(|d| d.date >= today - span).map(|d| json!([d.date, d.average, d.volume])).collect::<Vec<_>>(),
        "forecasts": compared(&days, &old)}))
}

/// Durchschnittspreise der letzten 30 Tage für viele Zeilen auf einmal: "Hub-Typ,Hub-Typ"
pub fn sparks(eve: &Eve, keys: &str) -> Res<Value> {
    let (s, from) = (open(eve)?, (now() / DAY) as i64 - 30);
    let mut out = serde_json::Map::new();
    for k in keys.split(',').take(100) {
        let Some((hub, kind)) = k.split_once('-').and_then(|(h, t)| Some((h.parse().ok()?, t.parse().ok()?))) else { continue };
        match s.days((hub, kind), from) {
            Ok(d) => out.insert(k.into(), d.iter().map(|d| json!([d.date - from, d.average])).collect()),
            Err(e) => return failed(e),
        };
    }
    Ok(Value::Object(out))
}
