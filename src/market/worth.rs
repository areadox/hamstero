//! Was der handelbare Bestand eines Charakters gerade wert ist, für die Übersicht.
use super::*;

/// Ein Angebot über dem Zehnfachen des von CCP berechneten Preises gilt ohne Handel als Fantasiepreis.
const ABSURD: f64 = 10.0;

/// Günstigstes Angebot, höchstens der übliche Preis. None, wenn es keinen verlässlichen gibt.
fn price(ask: Option<f64>, usual: Option<f64>, adjusted: Option<f64>) -> Option<f64> {
    let ask = ask.filter(|a| *a > 0.0)?;
    match (usual.filter(|u| *u > 0.0), adjusted.filter(|a| *a > 0.0)) {
        (Some(u), _) => Some(ask.min(u)),
        (None, Some(a)) if ask <= a * ABSURD => Some(ask),
        _ => None,
    }
}

/// Marktpreis aller losen, handelbaren Gegenstände im Einkaufshub, ohne Gebühren. Lädt keine Verkaufszahlen nach.
pub fn view(eve: &mut Eve, shared: &Shared) -> Res<Value> {
    if !eve.card()["assets"].as_bool().unwrap_or(false) {
        return Ok(json!({"allowed": false}));
    }
    let c = eve.character(false)?;
    eve.load_tables()?;
    let t = eve.tables.as_ref().unwrap();
    let hub = settings(eve)["source"].as_u64().unwrap_or(0) as usize % HUBS.len();
    let (mut count, mut left_out): (BTreeMap<i64, i64>, i64) = Default::default();
    for a in list(&c["assets"]) {
        let kind = int(&a["type_id"]);
        if a["is_singleton"] == true || a["is_blueprint_copy"] == true || !t.tradable.contains(&kind) {
            left_out += 1;
        } else {
            *count.entry(kind).or_default() += int(&a["quantity"]).max(0);
        }
    }
    let mut m = shared.lock();
    m.asked = now();
    let head = json!({"allowed": true, "hub": HUBS[hub].0, "time": c["assets_time"].as_f64().or(c["time"].as_f64()), "left_out": left_out});
    let with = |v: Value| {
        let mut h = head.clone();
        h.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        h
    };
    if m.books.is_empty() {
        return Ok(with(json!({"state": "prices"})));
    }
    let (mut value, mut unknown) = (0.0, 0);
    for (kind, n) in &count {
        if let Some(p) = plex::ask(&m).filter(|_| *kind == plex::KIND) {
            value += p * *n as f64;
            continue;
        }
        let ask = m.books[hub].get(kind).and_then(|b| b.first()).map(|o| o.0);
        match price(ask, m.history.get(&(hub, *kind)).map(|s| s.median), m.adjusted.get(kind).copied()) {
            Some(p) => value += p * *n as f64,
            None => unknown += 1,
        }
    }
    Ok(with(json!({"state": "ready", "value": value, "items": count.len(), "unknown": unknown})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn careful_prices() {
        assert_eq!(price(Some(9.0), Some(10.0), None), Some(9.0));
        assert_eq!(price(Some(12.0), Some(10.0), Some(1.0)), Some(10.0));
        assert_eq!((price(Some(100.0), None, Some(10.0)), price(Some(101.0), None, Some(10.0))), (Some(100.0), None));
        assert_eq!((price(Some(5.0), None, None), price(None, Some(10.0), Some(10.0))), (None, None));
    }
}
