//! Handelskontingent: So viel ISK soll höchstens im Handel stecken. Gerechnet wird mit dem, was in Kauforders und in Ware
//! gebunden ist. PLEX hat einen eigenen Betrag. Ohne Eingabe gibt es keine Grenze. Hier wird nur gerechnet, nie gehandelt.
use super::*;
use crate::eve::{list, moment, now, Eve};
use trade::Trader;

/// {mode: all|each, all, each: {Nummer: ISK}, plex, reinvest, since, holds: [{who, kind, place, price, count, at}]}
const STATE: &str = "budget.json";
const MOST: f64 = 1e15;
/// So lange nach dem Kopieren zählt eine neue Kauforder vorläufig mit, wenn CCP sie noch nicht liefert.
const WAIT: f64 = 1800.0;
const HOLDS: usize = 200;

fn amount(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| (0.0..=MOST).contains(x))
}
fn state(eve: &Eve) -> Value {
    if let Some(s) = clean(&eve.load(STATE)) {
        return s;
    }
    // Bis 0.24 hatte jeder Charakter ein „freies Kapital“ im Station-Trading.
    let each: serde_json::Map<String, Value> = eve.everyone().iter().filter_map(|e| Some((int(&e.card()["id"]).to_string(), json!(trade::capital(e)?)))).collect();
    json!({"mode": if each.is_empty() { "all" } else { "each" }, "all": null, "each": each, "plex": null, "reinvest": false, "since": null, "holds": []})
}
/// Prüft den gespeicherten Stand, auch aus einer Sicherung.
pub fn clean(v: &Value) -> Option<Value> {
    let mode = v["mode"].as_str().filter(|m| ["all", "each"].contains(m))?;
    let isk = |x: &Value| if x.is_null() { Some(Value::Null) } else { amount(x).map(|x| json!(x)) };
    let mut each = json!({});
    for (id, x) in v["each"].as_object().filter(|o| o.len() <= 200)? {
        each[id.parse::<i64>().ok().filter(|i| *i > 0)?.to_string()] = json!(amount(x)?);
    }
    let mut holds = vec![];
    for h in list(&v["holds"]).iter().take(HOLDS) {
        let id = |k: &str| h[k].as_i64().filter(|n| *n > 0);
        holds.push(json!({"who": id("who")?, "kind": id("kind")?, "place": id("place")?, "price": amount(&h["price"])?, "count": id("count")?, "at": h["at"].as_f64()?}));
    }
    Some(json!({"mode": mode, "all": isk(&v["all"])?, "each": each, "plex": isk(&v["plex"])?, "reinvest": v["reinvest"] == true, "since": v["since"].as_i64(), "holds": holds}))
}
/// Ein entfernter Charakter hinterlässt hier nichts.
pub fn forget(eve: &Eve, id: i64) -> Res<()> {
    let Some(mut s) = clean(&eve.load(STATE)) else { return Ok(()) };
    let before = s.clone();
    s["each"].as_object_mut().unwrap().remove(&id.to_string());
    s["holds"].as_array_mut().unwrap().retain(|h| h["who"] != id);
    if s == before { Ok(()) } else { eve.save(STATE, &s) }
}
pub(super) fn plex(eve: &Eve) -> Option<f64> {
    state(eve)["plex"].as_f64()
}

/// Was ein Charakter im Handel gebunden hat
#[derive(Default, Debug, PartialEq)]
pub(super) struct Bound {
    orders: f64,
    goods: f64,
    /// Ware ohne bekannten Einkaufspreis: Items und Stück
    blind: (usize, i64),
    /// Kauforders für Material: Anzahl und Wert
    material: (usize, f64),
    /// Eigene Produkte
    own: usize,
}
/// Eine Ware: Stück und Preis je Stück für die ersten `known`
pub(super) struct Ware {
    pub count: i64,
    pub price: Option<f64>,
    pub known: i64,
}
/// Zählt zusammen. `buys`: (Item, Wert) je Kauforder, `skip`: Material, `own`: aus eigener Fertigung
fn bound(buys: &[(i64, f64)], wares: &[(i64, Ware)], skip: &dyn Fn(i64) -> bool, own: &dyn Fn(i64) -> bool) -> Bound {
    let mut b = Bound::default();
    for (kind, value) in buys {
        if skip(*kind) {
            b.material = (b.material.0 + 1, b.material.1 + value);
        } else {
            b.orders += value;
        }
    }
    for (kind, w) in wares.iter().filter(|(k, w)| w.count > 0 && !skip(*k)) {
        match w.price {
            Some(p) => {
                let n = w.known.clamp(0, w.count);
                b.goods += p * n as f64;
                if n < w.count {
                    b.blind = (b.blind.0 + 1, b.blind.1 + w.count - n);
                }
            }
            None if own(*kind) => b.own += 1,
            None => b.blind = (b.blind.0 + 1, b.blind.1 + w.count),
        }
    }
    b
}
/// Rest einer Kauforder. Seit März 2020 hinterlegt man immer den vollen Wert, `escrow` ist also genau das.
pub(super) fn value(o: &Value) -> f64 {
    (o["price"].as_f64().unwrap_or(0.0) * int(&o["volume_remain"]) as f64).max(o["escrow"].as_f64().unwrap_or(0.0))
}
fn waits(h: &Value, orders: &Value, allowed: bool) -> bool {
    let at = h["at"].as_f64().unwrap_or(0.0);
    let there = list(&orders["rows"]).iter().any(|o| o["is_buy_order"] == true && o["type_id"] == h["kind"] && o["location_id"] == h["place"] && moment(&o["issued"]).is_some_and(|i| i > at - 300.0));
    // Kommt die Order nicht, wurde sie wohl nie eingestellt.
    !there && now() - at < 4.0 * WAIT && !(allowed && orders["time"].as_f64().is_some_and(|t| t > at + WAIT))
}
fn held(h: &Value) -> f64 {
    h["price"].as_f64().unwrap_or(0.0) * int(&h["count"]) as f64
}

/// Alle Kontingente mit ihrer Rechnung
pub(super) fn pools(eve: &Eve, all: &[Eve], traders: &[Trader]) -> Value {
    let mut s = state(eve);
    let role = |t: &Trader| list(&t.card["roles"]).is_empty() || list(&t.card["roles"]).contains(&json!("trade"));
    let mut who: Vec<usize> = (0..traders.len()).filter(|i| role(&traders[*i])).collect();
    if who.is_empty() {
        who = (0..traders.len()).collect();
    }
    let known = |id: &Value| traders.iter().position(|t| t.card["id"] == *id);
    let before = s["holds"].clone();
    s["holds"].as_array_mut().unwrap().retain(|h| known(&h["who"]).is_some_and(|i| waits(h, &traders[i].orders, traders[i].card["orders"] == true && traders[i].card["expired"] != true)));
    if s["holds"] != before {
        let _ = eve.save(STATE, &s);
    }
    let limits: Vec<(Value, Vec<usize>, f64)> = if s["mode"] == "each" {
        (0..traders.len()).filter_map(|i| { let id = &traders[i].card["id"]; Some((id.clone(), vec![i], s["each"][int(id).to_string()].as_f64()?)) }).collect()
    } else {
        s["all"].as_f64().map(|a| (Value::Null, who.clone(), a)).into_iter().collect()
    };
    // Was der Hauptcharakter selbst baut und wofür er Material braucht
    let (mut made, mut uses) = (HashSet::new(), wallet::plan_materials(eve));
    if let Some(t) = eve.tables.as_ref() {
        for bp in list(&eve.load("character-v2.json")["blueprints"]).iter().filter_map(|b| t.blueprints.get(&int(&b["type_id"]))) {
            uses.extend(list(&bp["materials"]).iter().map(|x| int(&x["typeID"])));
            made.extend(list(&bp["products"]).iter().map(|x| int(&x["typeID"])));
        }
    }
    let rows: Vec<Value> = limits.into_iter().map(|(id, members, limit)| {
        let (mut sum, mut gain, mut wait, mut balance, mut lacks) = (Bound::default(), 0.0, 0.0, Some(0.0), vec![]);
        for i in &members {
            let (t, e) = (&traders[*i], &all[*i]);
            let c = &t.card;
            let mine: Vec<&Value> = list(&t.orders["rows"]).iter().filter(|o| o["is_corporation"] != true && int(&o["type_id"]) != plex::KIND).collect();
            let sells: HashSet<i64> = mine.iter().filter(|o| o["is_buy_order"] != true).map(|o| int(&o["type_id"])).collect();
            let builds = list(&c["roles"]).contains(&json!("build")) || c["main"] == true && list(&c["roles"]).is_empty();
            let skip = |k: i64| builds && uses.contains(&k) && !sells.contains(&k);
            let own = |k: i64| made.contains(&k);
            let buys: Vec<(i64, f64)> = mine.iter().filter(|o| o["is_buy_order"] == true).map(|o| (int(&o["type_id"]), value(o))).collect();
            let stock = if c["assets"] == true && c["expired"] != true { e.stock().unwrap_or_default() } else { Value::Null };
            let b = bound(&buys, &t.wares(&mine, &stock["rows"], &own), &skip, &own);
            sum = Bound { orders: sum.orders + b.orders, goods: sum.goods + b.goods, blind: (sum.blind.0 + b.blind.0, sum.blind.1 + b.blind.1), material: (sum.material.0 + b.material.0, sum.material.1 + b.material.1), own: sum.own + b.own };
            wait += list(&s["holds"]).iter().filter(|h| h["who"] == c["id"]).map(held).sum::<f64>();
            if s["reinvest"] == true {
                gain += wallet::gains(e, t, s["since"].as_i64().unwrap_or(i64::MAX), &|k| k == plex::KIND);
            }
            balance = balance.zip(wallet::balance(e, c)).map(|(a, b)| a + b);
            let l: Vec<&str> = ["orders", "assets", "wallet"].into_iter().filter(|k| c["expired"] == true || c[*k] != true).collect();
            if !l.is_empty() {
                lacks.push(json!({"id": c["id"], "name": c["name"], "lacks": l}));
            }
        }
        let total = (limit + gain).max(0.0);
        let left = total - sum.orders - sum.goods - wait;
        let free = balance.map_or(left, |b: f64| left.min(b - wait)).max(0.0);
        json!({"who": id, "name": if id.is_null() { Value::Null } else { traders[members[0]].card["name"].clone() }, "members": members.iter().map(|i| traders[*i].card["id"].clone()).collect::<Vec<_>>(),
            "limit": limit, "gain": gain, "total": total, "orders": sum.orders, "goods": sum.goods, "wait": wait, "over": (-left).max(0.0), "left": left, "free": free, "balance": balance, "short": balance.is_some_and(|b| b - wait < left),
            "blind": [sum.blind.0, sum.blind.1], "material": [sum.material.0, sum.material.1], "own": sum.own, "lacks": lacks})
    }).collect();
    json!({"mode": s["mode"], "all": s["all"], "each": s["each"], "plex": s["plex"], "reinvest": s["reinvest"], "since": s["since"], "pools": rows,
        "holds": s["holds"], "people": traders.iter().enumerate().map(|(i, t)| json!({"id": t.card["id"], "name": t.card["name"], "trades": who.contains(&i)})).collect::<Vec<_>>()})
}
/// Für die Vorschläge eines Charakters in einer Station: (ganzes Kontingent, noch zu verteilen).
/// Was er dort selbst vorgemerkt hat, gehört zu diesen Vorschlägen und bleibt deshalb drin, sonst sprängen die übrigen nach jedem Kopieren.
pub(super) fn room(v: &Value, who: i64, balance: Option<f64>, place: i64) -> Option<(f64, f64)> {
    let p = list(&v["pools"]).iter().find(|p| list(&p["members"]).contains(&json!(who)))?;
    let holds = |here: bool| list(&v["holds"]).iter().filter(|h| h["who"] == who && (!here || h["place"] == place)).map(held).sum::<f64>();
    let left = p["left"].as_f64()? + holds(true);
    let free = balance.map_or(left, |b| left.min(b - holds(false) + holds(true)));
    Some((p["total"].as_f64()?, free.max(0.0)))
}
pub fn view(eve: &mut Eve) -> Res<Value> {
    let all = eve.everyone();
    if all.is_empty() {
        return err(401, "Du bist nicht angemeldet.");
    }
    eve.load_tables()?;
    let traders: Vec<Trader> = all.iter().map(Trader::load).collect();
    let mut v = pools(eve, &all, &traders);
    v["hubs"] = json!(HUBS.map(|h| h.2));
    Ok(v)
}
pub fn change(eve: &Eve, v: &Value) -> Res<()> {
    let mut s = state(eve);
    let known = |id: i64| eve.everyone().iter().any(|e| e.card()["id"] == id);
    let isk = |x: &Value| -> Res<Value> {
        if x.is_null() { return Ok(Value::Null); }
        amount(x).map_or_else(|| err(400, "Das Kontingent ist ungültig."), |x| Ok(json!(x)))
    };
    let who = int(&v["who"]);
    match v["do"].as_str() {
        Some("set") => {
            if let Some(m) = v.get("mode") {
                if m != "all" && m != "each" {
                    return err(400, "Das geht nicht.");
                }
                s["mode"] = m.clone();
            }
            for k in ["all", "plex"] {
                if let Some(x) = v.get(k) {
                    s[k] = isk(x)?;
                }
            }
            for (id, x) in v["each"].as_object().into_iter().flatten() {
                if !id.parse().is_ok_and(known) {
                    return err(400, "Diesen Charakter kennt das Tool nicht.");
                }
                match isk(x)? {
                    Value::Null => { s["each"].as_object_mut().unwrap().remove(id); }
                    x => s["each"][id] = x,
                }
            }
            if let Some(on) = v["reinvest"].as_bool().filter(|on| s["reinvest"] != *on) {
                (s["reinvest"], s["since"]) = (json!(on), if on { json!(now() as i64) } else { Value::Null });
            }
        }
        // Eine neue Kauforder ist kopiert oder abgehakt, dieselbe zählt nur einmal.
        Some(k @ ("hold" | "drop")) => {
            let Some(place) = v["hub"].as_u64().and_then(|h| HUBS.get(h as usize)).map(|h| h.2) else { return err(400, "Der Hub ist ungültig.") };
            let kind = int(&v["type"]);
            if !known(who) {
                return err(400, "Diesen Charakter kennt das Tool nicht.");
            }
            let l = s["holds"].as_array_mut().unwrap();
            l.retain(|h| (&h["who"], &h["kind"], &h["place"]) != (&json!(who), &json!(kind), &json!(place)));
            if k == "hold" {
                let (Some(price), Some(count)) = (amount(&v["price"]).filter(|p| *p > 0.0), v["count"].as_i64().filter(|n| (1..=1_000_000_000).contains(n))) else { return err(400, "Die Menge ist ungültig.") };
                if kind < 1 || l.len() >= HOLDS {
                    return err(400, "Das geht nicht.");
                }
                l.push(json!({"who": who, "kind": kind, "place": place, "price": price, "count": count, "at": now()}));
            }
        }
        _ => return err(400, "Das geht nicht."),
    }
    eve.save(STATE, &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_by_hand() {
        let ware = |count: i64, price: Option<f64>, known: i64| Ware { count, price, known };
        // Kauforder 1000, Material 500. Ware: 10 zu 20, 5 zu 8, davon 3 bekannt, eigenes Produkt, Unbekanntes
        let b = bound(&[(1, 1000.0), (2, 500.0)], &[(3, ware(10, Some(20.0), 10)), (4, ware(5, Some(8.0), 3)), (5, ware(7, None, 0)), (6, ware(9, None, 0)), (2, ware(99, Some(1.0), 99))], &|k| k == 2, &|k| k == 5);
        assert_eq!(b, Bound { orders: 1000.0, goods: 224.0, blind: (2, 11), material: (1, 500.0), own: 1 });
        // Hinterlegt ist der volle Wert, auch wenn CCP den Betrag nicht nennt
        assert_eq!(value(&json!({"price": 5.0, "volume_remain": 4, "escrow": 20.0})), 20.0);
        assert_eq!(value(&json!({"price": 5.0, "volume_remain": 4})), 20.0);
    }
    #[test]
    fn noted_orders_expire() {
        let h = |ago: f64| json!({"who": 1, "kind": 34, "place": 60, "price": 5.0, "count": 10, "at": now() - ago});
        let orders = |stand: f64, issued: &str| json!({"time": now() - stand, "rows": [{"is_buy_order": true, "type_id": 34, "location_id": 60, "issued": issued}]});
        assert!(waits(&h(60.0), &orders(600.0, "2020-01-01T00:00:00Z"), true));
        assert!(!waits(&h(60.0), &orders(0.0, "2999-01-01T00:00:00Z"), true), "Die Order ist da");
        assert!(!waits(&h(WAIT + 100.0), &orders(0.0, "2020-01-01T00:00:00Z"), true), "Sie kam nie");
        assert!(waits(&h(WAIT + 100.0), &Value::Null, false) && !waits(&h(5.0 * WAIT), &Value::Null, false));
    }
    #[test]
    fn room_for_suggestions() {
        let v = json!({"pools": [{"members": [1, 2], "total": 1000.0, "left": 300.0}], "holds": [{"who": 1, "place": 60, "price": 10.0, "count": 5}, {"who": 2, "place": 60, "price": 10.0, "count": 9}]});
        assert_eq!(room(&v, 1, None, 60), Some((1000.0, 350.0)));
        assert_eq!(room(&v, 1, None, 61), Some((1000.0, 300.0)));
        // Der Kontostand begrenzt, auch nach dem Vormerken anderswo
        assert_eq!((room(&v, 1, Some(200.0), 60), room(&v, 1, Some(200.0), 61), room(&v, 3, None, 60)), (Some((1000.0, 200.0)), Some((1000.0, 150.0)), None));
        let v = json!({"pools": [{"members": [1], "total": 1000.0, "left": -80.0}], "holds": []});
        assert_eq!(room(&v, 1, None, 60), Some((1000.0, 0.0)));
    }
    #[test]
    fn stored_state() {
        let good = json!({"mode": "each", "all": null, "each": {"5": 1e9}, "plex": 2e9, "reinvest": true, "since": 7, "holds": [], "x": 1});
        assert_eq!(clean(&good).unwrap()["each"], json!({"5": 1e9}));
        for bad in [json!(null), json!({"mode": "x", "each": {}}), json!({"mode": "all", "all": -1, "each": {}}), json!({"mode": "all", "each": {"../x": 5}}), json!({"mode": "all", "each": {"5": "x"}}), json!({"mode": "all", "each": {}, "holds": [{"who": 1}]})] {
            assert!(clean(&bad).is_none(), "{bad}");
        }
    }
}
