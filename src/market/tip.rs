//! Werte zum Einfügen ins Spiel: ein Preis, der eine Stufe besser ist als die beste fremde Order, und was dagegen spricht.
//! Das Tool stellt sie nur bereit. In EVE eingeben musst du sie selbst.
use super::trade::{above, below, valid};
use super::*;

/// So lange gilt ein einzeln geprüftes Item als genauer als die Preise des ganzen Hubs.
const EXACT: f64 = 1800.0;
/// Ab so viel unter dem Üblichen wird beim Verkaufen gewarnt.
const CHEAP: f64 = 0.1;

/// Eine offene Order eines eigenen Charakters
pub struct Own {
    pub id: i64,
    pub name: String,
    pub kind: i64,
    pub place: i64,
    pub region: i64,
    /// Noch offene Stück
    pub left: i64,
    pub buy: bool,
    pub price: f64,
    pub issued: f64,
}
impl Own {
    pub fn read(o: &Value, name: &str) -> Own {
        Own { id: int(&o["order_id"]), name: name.into(), kind: int(&o["type_id"]), place: int(&o["location_id"]), region: int(&o["region_id"]), left: int(&o["volume_remain"]), buy: o["is_buy_order"] == true,
              price: o["price"].as_f64().unwrap_or(0.0), issued: crate::eve::moment(&o["issued"]).unwrap_or(0.0) }
    }
}
/// Offene Orders aller Charaktere, soweit das Tool sie lesen darf
pub fn own(eve: &Eve) -> Vec<Own> {
    eve.everyone().iter().flat_map(|e| {
        let card = e.card();
        let rows = if card["orders"] == true { e.orders().unwrap_or_default() } else { Value::Null };
        list(&rows["rows"]).iter().map(|o| Own::read(o, card["name"].as_str().unwrap_or("?"))).collect::<Vec<_>>()
    }).collect()
}

/// Eine Order auf einer Seite des Marktes: Preis, Alter und der eigene Charakter, dem sie gehört
pub(super) type Line = (f64, f64, Option<String>);
#[derive(Debug)]
pub struct Tip {
    pub price: f64,
    /// Beste Order am Markt, auch eine eigene
    pub best: f64,
    /// Dieser eigene Charakter liegt vorn, sein Preis wird übernommen.
    pub own: Option<String>,
}
/// Eine Stufe besser als die beste fremde Order. Liegt ein eigener Charakter vorn, derselbe Preis wie er.
pub(super) fn step(lines: &[Line], buy: bool) -> Option<Tip> {
    let first = lines.iter().min_by(|a, b| if buy { b.0.total_cmp(&a.0) } else { a.0.total_cmp(&b.0) }.then(a.1.total_cmp(&b.1)))?;
    let price = if first.2.is_some() { first.0 } else if buy { above(first.0) } else { below(first.0) };
    Some(Tip { price, best: first.0, own: first.2.clone() })
}
/// Orders ohne Nummern: Eigene erkennt das Tool am Preis. Eigene, die jünger sind als die Preise, kommen dazu.
fn guess(prices: impl Iterator<Item = f64>, mine: &[&Own], stand: f64) -> Vec<Line> {
    let mut out: Vec<Line> = prices.map(|p| (p, 0.0, mine.iter().find(|o| (o.price - p).abs() < 0.005).map(|o| o.name.clone()))).collect();
    out.extend(mine.iter().filter(|o| o.issued > stand).map(|o| (o.price, o.issued, Some(o.name.clone()))));
    out
}
/// Preis zum Einstellen in einem Hub und Stand der Marktdaten. `exact` nimmt einzeln geprüfte Orders auch dann, wenn die übrigen neuer sind.
pub(super) fn tip(m: &Market, own: &[Own], hub: usize, kind: i64, buy: bool, exact: bool) -> (Option<Tip>, f64) {
    let (_, region, station) = HUBS[hub];
    let mine: Vec<&Own> = own.iter().filter(|o| o.kind == kind && o.place == station && o.buy == buy).collect();
    let stand = if buy { m.trade.deals_time(hub) } else { m.fresh.get(&(hub, kind)).map_or(m.time, |f| f.1) };
    if let Some(p) = m.trade.pair(region, kind).filter(|p| now() - p.0 < EXACT && (exact || p.1 >= stand)) {
        let lines: Vec<Line> = trade::at_hub(&p.2, hub, buy).map(|(id, price, issued)| (price, issued, own.iter().find(|o| o.id == id).map(|o| o.name.clone()))).collect();
        return (step(&lines, buy), p.1);
    }
    let prices: Vec<f64> = if buy { m.trade.deals_of(hub, kind) } else { m.books[hub].get(&kind).map(|b| b.iter().map(|o| o.0).collect()).unwrap_or_default() };
    (step(&guess(prices.into_iter(), &mine, stand), buy), stand)
}

/// Kosten je Stück: heute neu gebaut oder beim Einkauf bezahlt
#[derive(Clone, Copy)]
pub(super) enum Cost {
    Build(f64),
    Paid(f64),
}
/// Was beim Verkaufen zählt
pub(super) struct Sale {
    pub count: i64,
    pub fees: f64,
    /// Transport je Stück
    pub haul: f64,
    /// Bekannte Kosten je Stück
    pub cost: Option<Cost>,
    /// Netto, wenn alles sofort an Kauforders geht
    pub quick: Option<f64>,
}
pub(super) fn doubts(price: f64, s: &Stats, x: &Sale) -> Vec<String> {
    let mut out = vec![];
    let net = price * (1.0 - x.fees) - x.haul;
    match x.cost {
        Some(Cost::Build(c)) if net < c => out.push("Verlust: Nach Gebühren und Transport bleibt weniger, als der Bau heute kostet".to_string()),
        Some(Cost::Paid(c)) if net < c => out.push("Verlust: Nach Gebühren und Transport bleibt weniger, als du beim Einkauf bezahlt hast".into()),
        _ => {}
    }
    if s.median > 0.0 && price < s.median * (1.0 - CHEAP) {
        out.push(format!("Der Preis liegt {:.0} % unter dem üblichen", (1.0 - price / s.median) * 100.0));
    }
    if let Some(h) = s.too_high(price) {
        out.push(format!("Der Preis liegt {:.0} % über dem üblichen, der Verkauf kann dauern", h * 100.0));
    }
    if x.quick.is_some_and(|q| q >= net * x.count as f64) {
        out.push("Sofort an Kauforders zu verkaufen bringt gerade mehr".into());
    }
    out
}
/// Preis für eine Verkaufsorder in einem Hub. Gibt es dort keine, der übliche Preis.
pub(super) fn sale(m: &Market, own: &[Own], hub: usize, kind: i64, x: &Sale) -> Value {
    let (t, time) = tip(m, own, hub, kind, false, false);
    let Some(s) = m.history.get(&(hub, kind)) else { return Value::Null };
    let price = t.as_ref().map_or(valid(s.price), |t| t.price);
    json!({"price": price, "best": t.as_ref().map(|t| t.best), "own": t.and_then(|t| t.own), "time": time, "warn": doubts(price, s, x)})
}
/// Höchster Preis, den die günstigsten Orders für diese Menge verlangen
pub(super) fn limit(book: Option<&Book>, mut need: i64) -> Option<f64> {
    book?.iter().find(|o| { need -= o.1; need <= 0 }).map(|o| o.0)
}
/// Wer von den eigenen Charakteren verkauft hier zu höchstens diesem Preis? Sonst kauft man bei sich selbst.
pub(super) fn seller(own: &[Own], hub: usize, kind: i64, limit: f64) -> Option<String> {
    own.iter().find(|o| !o.buy && o.kind == kind && o.place == HUBS[hub].2 && o.price <= limit + 0.005).map(|o| o.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(price: f64, issued: f64, own: Option<&str>) -> Line {
        (price, issued, own.map(String::from))
    }
    /// Höchstens vier gültige Ziffern und nie feiner als ein Hundertstel
    fn allowed(p: f64) -> bool {
        let c = (p * 100.0).round() as i64;
        let digits = c.to_string();
        (p * 100.0 - c as f64).abs() < 1e-3 * (1.0 + p * 1e-6) && c > 0 && digits.trim_end_matches('0').len() <= 4
    }
    #[test]
    fn steps_in_every_magnitude() {
        for e in -2..13 {
            for d in [1.0, 1.001, 1.234, 2.5, 5.0, 9.99, 9.998, 9.999] {
                let p = valid(d * 10f64.powi(e)).max(0.01);
                assert!(allowed(p), "{p}");
                let up = step(&[line(p, 0.0, None)], true).unwrap().price;
                let down = step(&[line(p, 0.0, None)], false).unwrap().price;
                assert!(allowed(up) && allowed(down), "{down} {p} {up}");
                assert!(up > p && (down < p || p <= 0.01), "{down} {p} {up}");
                // Dazwischen gibt es keinen erlaubten Preis: Der Rückweg führt genau zurück.
                assert!((below(up) - p).abs() < 1e-9 * p.max(1.0), "{p} {up}");
                assert!(p <= 0.01 || (above(down) - p).abs() < 1e-9 * p.max(1.0), "{p} {down}");
            }
        }
        // Beispiele aus dem Artikel von CCP
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} statt {b}");
        near(above(1_111_000.0), 1_112_000.0);
        near(below(1_000_000.0), 999_900.0);
        near(below(999_900.0), 999_800.0);
        near(below(0.01), 0.01);
    }
    #[test]
    fn own_character_first() {
        let t = step(&[line(100.0, 5.0, None), line(99.0, 9.0, Some("Alt")), line(98.5, 1.0, None)], false).unwrap();
        assert_eq!((t.price, t.own), (98.49, None));
        let t = step(&[line(100.0, 5.0, None), line(99.0, 9.0, Some("Alt"))], false).unwrap();
        assert_eq!((t.price, t.own.as_deref()), (99.0, Some("Alt")));
        let t = step(&[line(100.0, 5.0, Some("Alt")), line(99.0, 1.0, None)], true).unwrap();
        assert_eq!((t.price, t.own.as_deref()), (100.0, Some("Alt")));
        // Gleicher Preis: Die ältere fremde Order kommt zuerst dran
        let t = step(&[line(99.0, 9.0, Some("Alt")), line(99.0, 1.0, None)], false).unwrap();
        assert_eq!((t.price, t.own), (98.99, None));
        assert!(step(&[], true).is_none());
    }
    #[test]
    fn own_orders_without_numbers() {
        let o = |price, issued| Own { id: 1, name: "Alt".into(), kind: 34, place: 1, region: 2, left: 3, buy: false, price, issued };
        let (known, young) = (o(99.0, 10.0), o(97.0, 500.0));
        assert_eq!(step(&guess([99.0, 100.0].into_iter(), &[&known], 100.0), false).unwrap().own.as_deref(), Some("Alt"));
        // Eben erst eingestellt, in den Marktdaten also noch nicht enthalten
        assert_eq!(step(&guess([99.0, 100.0].into_iter(), &[&young], 100.0), false).unwrap().price, 97.0);
        // Alt, aber nicht mehr am Markt: zählt nicht
        assert_eq!(step(&guess([99.0, 100.0].into_iter(), &[&o(90.0, 10.0)], 100.0), false).unwrap().price, 98.99);
    }
    #[test]
    fn warnings() {
        let s = Stats { volume: 100.0, price: 100.0, median: 100.0, days: 30, price_factor: 1.0, volume_factor: 1.0, ..Default::default() };
        let of = |price, cost: Option<f64>, quick| doubts(price, &s, &Sale { count: 10, fees: 0.1, haul: 0.0, cost: cost.map(Cost::Build), quick });
        assert!(of(100.0, Some(89.0), Some(899.0)).is_empty());
        assert!(of(100.0, Some(91.0), None)[0].starts_with("Verlust"));
        let paid = |c| doubts(100.0, &s, &Sale { count: 1, fees: 0.1, haul: 0.0, cost: Some(Cost::Paid(c)), quick: None });
        assert!(paid(91.0)[0].contains("Einkauf") && paid(90.0).is_empty());
        assert!(of(80.0, None, None)[0].contains("20 % unter"));
        assert!(of(100.0, None, Some(900.0))[0].starts_with("Sofort"));
        assert!(of(900.0, None, None)[0].contains("über dem üblichen"));
        assert_eq!((limit(Some(&vec![(5.0, 10), (6.0, 10)]), 11), limit(Some(&vec![(5.0, 10)]), 11), limit(None, 1)), (Some(6.0), None, None));
    }
}
