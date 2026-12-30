//! „Wallet“: Kontostand, Käufe und Verkäufe jedes Charakters, was sie gebracht haben, und Meldungen dazu.
//! Nur lesend und nur das eigene Wallet, nie das der Corporation. Wer der Handelspartner war, speichert und zeigt das Tool nicht.
use super::*;
use crate::eve::moment;
use crate::ledger::{fifo, newest, Booking, Deal, Ledger, Lot, Note, Open};
use std::cell::OnceCell;

/// Kassenbuch aller Charaktere und Zwischenstand je Charakter
pub const BOOK: &str = "wallet.db";
const FILE: &str = "wallet.json";
/// So oft hat CCP neue Zahlen, falls die Antwort nichts anderes sagt.
const BALANCE: f64 = 120.0;
const HOURLY: f64 = 3600.0;
/// So viele Seiten holt ein Abruf höchstens.
const PAGES: i64 = 40;
/// So viele Käufe und Verkäufe und so viele Meldungen je Charakter gehen an die Oberfläche.
const ROWS: usize = 300;
const NOTES: i64 = 200;
/// Buchungen, die schon als Kauf, Verkauf, Steuer oder Maklergebühr zählen oder nur Geld für Kauforders zurücklegen
const MARKET: [&str; 4] = ["market_transaction", "transaction_tax", "brokers_fee", "market_escrow"];

// --- Abruf ---
/// Wann CCP frühestens etwas Neues hat
fn next(stand: Option<f64>, fresh: Option<f64>, usual: f64) -> f64 {
    let at = now();
    fresh.map(|f| at + f).or(stand.map(|s| s + usual)).unwrap_or(at + usual).clamp(at + 60.0, at + usual) + 3.0
}
fn deal(v: &Value) -> Option<Deal> {
    Some(Deal { id: v["transaction_id"].as_i64()?, at: moment(&v["date"])? as i64, kind: v["type_id"].as_i64()?, place: v["location_id"].as_i64()?, buy: v["is_buy"].as_bool()?,
                count: v["quantity"].as_i64().filter(|n| *n > 0)?, price: v["unit_price"].as_f64()?, ..Default::default() })
}
fn booking(v: &Value) -> Option<Booking> {
    Some(Booking { id: v["id"].as_i64()?, at: moment(&v["date"])? as i64, kind: v["ref_type"].as_str()?.into(), amount: v["amount"].as_f64().unwrap_or(0.0), balance: v["balance"].as_f64(),
                   context: v["context_id"].as_i64().filter(|_| v["context_id_type"] == "market_transaction_id") })
}
/// Alles seit dem letzten Abruf, erst wenn es lückenlos da ist
fn deals(e: &Eve, who: i64, known: Option<i64>) -> Res<(Vec<Deal>, f64, f64)> {
    let path = format!("/characters/{who}/wallet/transactions");
    let first = e.read(&path)?;
    let (stand, next) = (first.modified.unwrap_or(now()), next(first.modified, first.fresh, HOURLY));
    let (mut seen, mut out, mut rows) = (HashSet::new(), vec![], first.rows);
    for _ in 0..PAGES {
        let page: Vec<Deal> = list(&rows).iter().filter_map(deal).collect();
        let Some(least) = page.iter().map(|d| d.id).min() else { break };
        let before = seen.len();
        out.extend(page.into_iter().filter(|d| seen.insert(d.id)));
        if seen.len() == before || known.is_some_and(|k| least <= k) {
            break;
        }
        rows = e.read(&format!("{path}?from_id={least}"))?.rows;
    }
    Ok((out, stand, next))
}
fn bookings(e: &Eve, who: i64, known: Option<i64>) -> Res<(Vec<Booking>, f64, f64)> {
    let path = format!("/characters/{who}/wallet/journal");
    let first = e.read(&path)?;
    let (stand, next) = (first.modified.unwrap_or(now()), next(first.modified, first.fresh, HOURLY));
    let (pages, mut rows, mut out) = (first.pages.min(PAGES), first.rows, vec![]);
    for page in 1..=pages {
        if page > 1 {
            rows = match e.read(&format!("{path}?page={page}")) {
                Ok(p) => p.rows,
                Err(e) if e.status == 404 => break, // die letzte Seite ist inzwischen weggefallen
                Err(e) => return Err(e),
            };
        }
        let part: Vec<Booking> = list(&rows).iter().filter_map(booking).collect();
        let done = part.iter().map(|b| b.id).min().is_none_or(|m| known.is_some_and(|k| m <= k));
        out.extend(part);
        if done {
            break;
        }
    }
    Ok((out, stand, next))
}
fn open(o: &Value) -> Option<Open> {
    let issued = moment(&o["issued"])? as i64;
    (o["is_corporation"] != true).then(|| Open { id: int(&o["order_id"]), kind: int(&o["type_id"]), buy: o["is_buy_order"] == true, place: int(&o["location_id"]), total: int(&o["volume_total"]),
        left: int(&o["volume_remain"]), price: o["price"].as_f64().unwrap_or(0.0), issued, ends: issued + int(&o["duration"]) * DAY as i64 })
}
/// Holt für einen Charakter, was fällig ist. Fehler stehen im Zwischenstand und halten nichts anderes auf.
fn sync(e: &Eve, card: &Value, l: &mut Ledger) -> Res<()> {
    let who = int(&card["id"]);
    if card["expired"] == true {
        return Ok(());
    }
    if card["orders"] == true {
        let o = e.orders()?;
        if let (Some(rows), true) = (o["rows"].as_array(), o["error"].is_null()) {
            l.track(who, &rows.iter().filter_map(open).collect::<Vec<_>>(), int(&o["time"]))?;
        }
        if l.unsure(who) {
            let o = e.past_orders()?;
            if let (Some(rows), true) = (o["rows"].as_array(), o["error"].is_null()) {
                l.closed(who, &rows.iter().map(|r| (int(&r[0]), r[1] == true)).collect(), int(&o["time"]))?;
            }
        }
    }
    if card["wallet"] != true {
        return Ok(());
    }
    let mut s = e.load(FILE);
    if s["id"] != card["id"] {
        s = json!({"id": card["id"], "next": {}, "bad": 0});
    }
    let late = |s: &Value, k: &str| s["next"][k].as_f64().is_none_or(|n| n <= now());
    if !["balance", "trades", "journal"].iter().any(|k| late(&s, k)) {
        return Ok(());
    }
    let mut load = |s: &mut Value| -> Res<()> {
        if late(s, "balance") {
            let p = e.read(&format!("/characters/{who}/wallet"))?;
            let Some(b) = p.rows.as_f64() else { return err(0, "CCP hat keinen Kontostand geschickt.") };
            (s["balance"], s["balance_at"], s["next"]["balance"]) = (json!(b), json!(p.modified.unwrap_or(now())), json!(next(p.modified, p.fresh, BALANCE)));
        }
        if late(s, "journal") {
            let (rows, stand, next) = bookings(e, who, l.last(who, "journal"))?;
            l.add_bookings(who, &rows, stand as i64)?;
            s["next"]["journal"] = json!(next);
        }
        if late(s, "trades") {
            let (rows, stand, next) = deals(e, who, l.last(who, "trade"))?;
            l.add_deals(who, &rows, stand as i64)?;
            s["next"]["trades"] = json!(next);
        }
        Ok(())
    };
    match load(&mut s) {
        Ok(()) => (s["error"], s["bad"]) = (Value::Null, json!(0)),
        Err(e) => {
            // Der Abstand wächst von einer Minute auf eine Viertelstunde.
            let bad = int(&s["bad"]).min(4);
            let wait = now() + (60.0 * f64::from(1 << bad)).min(900.0);
            for k in ["balance", "trades", "journal"] {
                if late(&s, k) {
                    s["next"][k] = json!(wait);
                }
            }
            (s["error"], s["bad"]) = (json!(e.text), json!(bad + 1));
        }
    }
    e.save(FILE, &s)?;
    l.settle(who)?;
    l.trim(who, now() as i64)
}
/// Zugänge samt Karte, für die es hier etwas zu holen gibt
fn people(eve: &Eve) -> Vec<(Eve, Value)> {
    eve.everyone().into_iter().map(|e| { let c = e.card(); (e, c) }).collect()
}
fn useful(c: &Value) -> bool {
    c["wallet"] == true || c["orders"] == true
}
/// Damit auch ohne offene Seite nichts verloren geht: CCP zeigt Käufe und Verkäufe nur eine begrenzte Zeit.
pub fn background(eve: &Eve) {
    let all = people(eve);
    if all.iter().any(|p| useful(&p.1)) {
        if let Ok(mut l) = Ledger::open(&eve.path(BOOK)) {
            for (e, c) in &all {
                let _ = sync(e, c, &mut l);
            }
        }
    }
}

// --- Einkaufspreise ---
/// Was ein Item beim Einkauf je Stück gekostet hat, ohne Maklergebühr
#[derive(Clone, Debug)]
pub struct Paid {
    pub price: f64,
    /// Nur der Preis der letzten Kauforder, nicht der echte
    order: bool,
    /// Stück mit bekanntem Einkauf und wie viele es insgesamt sind, auch in Verkaufsorders
    known: i64,
    have: Option<i64>,
    /// In dieser Zeit auch selbst gebaut
    built: bool,
    /// Ein anderer Charakter hat eingekauft.
    name: Option<String>,
}
impl Paid {
    pub fn order(price: f64) -> Paid {
        Paid { price, order: true, known: 0, have: None, built: false, name: None }
    }
    /// Für so viele von `n` Stück ist der Einkaufspreis bekannt. Übrig sind die neuesten Einkäufe.
    pub fn sure(&self, n: i64) -> i64 {
        if self.order { n } else { (n - self.have.map_or(0, |h| (h - self.known).max(0))).clamp(0, n) }
    }
    /// Selbst Gebautes und Zugekauftes lässt sich nicht trennen. `own`: Dafür gibt es einen eigenen Blueprint.
    fn mixed(&self, own: bool) -> bool {
        !self.order && (self.built || own && self.have.is_none_or(|h| h > self.known))
    }
    /// Preis, mit dem gerechnet wird. None: Es zählen die Baukosten.
    pub fn price(&self, own: bool) -> Option<f64> {
        (!self.mixed(own)).then_some(self.price)
    }
    pub fn json(&self, own: bool) -> Value {
        json!({"from": if self.order { "order" } else if self.mixed(own) { "mixed" } else { "wallet" }, "price": self.price, "known": self.known, "have": self.have, "name": self.name})
    }
}
/// Kontostand, soweit bekannt
pub(super) fn balance(e: &Eve, card: &Value) -> Option<f64> {
    if card["wallet"] == true { e.load(FILE)["balance"].as_f64() } else { None }
}
/// Gewinn aus Verkäufen seit einem Zeitpunkt, soweit der Einkauf bekannt ist
pub(super) fn gains(e: &Eve, t: &trade::Trader, from: i64, skip: &dyn Fn(i64) -> bool) -> f64 {
    let (path, who) = (e.path(BOOK), int(&e.card()["id"]));
    let Some(l) = path.exists().then(|| Ledger::open(&path).ok()).flatten() else { return 0.0 };
    let (deals, fees) = (l.deals(who).unwrap_or_default(), l.fees(who).unwrap_or_default());
    let (sold, _) = fifo(&deals);
    deals.iter().filter(|d| !d.buy && d.at > from && !skip(d.kind)).filter_map(|d| {
        let (known, cost) = sold.get(&d.id).copied().filter(|s| s.0 > 0)?;
        let r = Result_ { tax: d.tax.unwrap_or_else(|| d.value() * t.rates(d.place).1), sure: true, fee: d.order.and_then(|o| fees.get(&o)).map(|f| f * d.count as f64), known, cost };
        Some(r.gain(d))
    }).sum()
}
/// Durchschnittspreis der Einkäufe, die noch da sein müssten
fn average(lots: &[Lot]) -> Option<(i64, f64)> {
    let n: i64 = lots.iter().map(|l| l.count).sum();
    (n > 0).then(|| (n, lots.iter().map(|l| l.count as f64 * l.price).sum::<f64>() / n as f64))
}
/// Bestand eines Charakters je Item samt offenen Verkaufsorders, aus dem Zwischenspeicher. None ohne Zugriff auf Assets.
pub(super) fn holding(e: &Eve, id: &Value) -> Option<HashMap<i64, i64>> {
    let mut out: HashMap<i64, i64> = HashMap::new();
    let c = e.load("character-v2.json");
    if c["id"] == *id && c["assets"].is_array() {
        for a in list(&c["assets"]).iter().filter(|a| a["is_blueprint_copy"] != true) {
            *out.entry(int(&a["type_id"])).or_default() += int(&a["quantity"]);
        }
    } else {
        let s = e.load("stock.json");
        for (k, n) in s["rows"].as_object().filter(|_| s["id"] == *id)?.values().flat_map(|p| p.as_object().into_iter().flatten()) {
            *out.entry(k.parse().ok()?).or_default() += int(n);
        }
    }
    let o = e.load("orders.json");
    for o in list(&o["rows"]).iter().filter(|x| o["id"] == *id && x["is_buy_order"] != true && x["is_corporation"] != true) {
        *out.entry(int(&o["type_id"])).or_default() += int(&o["volume_remain"]);
    }
    Some(out)
}
/// Echte Einkaufspreise eines Charakters je Item
pub fn held(e: &Eve) -> HashMap<i64, Paid> {
    let (path, id) = (e.path(BOOK), e.card()["id"].clone());
    let Some(deals) = path.exists().then(|| Ledger::open(&path).ok()?.deals(int(&id)).ok()).flatten().filter(|d| !d.is_empty()) else { return HashMap::new() };
    let (have, jobs) = (holding(e, &id), e.load("jobs.json"));
    let mut built: HashMap<i64, i64> = HashMap::new();
    for j in list(&jobs["rows"]).iter().filter(|j| jobs["id"] == id && j["status"] == "delivered" && [1, 9, 11].contains(&int(&j["activity_id"]))) {
        let at = moment(&j["completed_date"]).unwrap_or(0.0) as i64;
        let b = built.entry(int(&j["product_type_id"])).or_default();
        *b = at.max(*b);
    }
    fifo(&deals).1.into_iter().filter_map(|(kind, lots)| {
        // Noch nicht im Bestand zu sehen: Der ist bis zu einer Stunde älter als der Einkauf.
        let have = have.as_ref().and_then(|h| h.get(&kind).copied()).filter(|n| *n > 0);
        let lots = newest(&lots, have);
        let (known, price) = average(&lots)?;
        Some((kind, Paid { price, order: false, known, have, built: built.get(&kind).is_some_and(|b| *b >= lots[0].at), name: None }))
    }).collect()
}
/// Einkaufspreis je Item für `eve`: der eigene echte, sonst der eines anderen Charakters, sonst die letzte Kauforder
pub(super) fn paid(eve: &Eve) -> HashMap<i64, Paid> {
    let mut out: HashMap<i64, Paid> = trade::paid(eve).into_iter().map(|(k, p)| (k, Paid::order(p))).collect();
    let me = eve.card()["id"].clone();
    let mut all = people(eve);
    all.sort_by_key(|p| p.1["id"] == me);
    for (e, c) in &all {
        for (k, mut p) in held(e) {
            p.name = c["name"].as_str().filter(|_| c["id"] != me).map(String::from);
            out.insert(k, p);
        }
    }
    out
}

// --- Anzeige ---
/// Ergebnis eines Verkaufs
struct Result_ {
    tax: f64,
    /// Steuer aus dem Journal, nicht berechnet
    sure: bool,
    fee: Option<f64>,
    known: i64,
    cost: f64,
}
impl Result_ {
    /// Gewinn der Stücke mit bekanntem Einkauf
    fn gain(&self, d: &Deal) -> f64 {
        (d.value() - self.tax - self.fee.unwrap_or(0.0)) * self.known as f64 / d.count as f64 - self.cost
    }
}
/// Tage seit 1970 in EVE-Zeit
fn day(at: i64) -> i64 {
    at.div_euclid(DAY as i64)
}
/// Kontostand am Ende jedes Tages laut Journal, heute der aktuelle
fn curve(rows: &[Booking], balance: Option<f64>, today: i64) -> Vec<(i64, f64)> {
    let mut ends: BTreeMap<i64, f64> = rows.iter().filter_map(|b| Some((day(b.at), b.balance?))).collect();
    if let Some(b) = balance {
        ends.insert(today, b);
    }
    let Some(first) = ends.keys().next().copied() else { return vec![] };
    let mut last = 0.0;
    (first..=today).map(|d| { last = ends.get(&d).copied().unwrap_or(last); (d, last) }).collect()
}

/// Material, das der Bauplan des Hauptcharakters braucht
pub(super) fn plan_materials(eve: &Eve) -> HashSet<i64> {
    let Some(t) = eve.tables.as_ref() else { return HashSet::new() };
    let entries = plan::open(eve, &eve.load("character-v2.json"), &json!({ "allowed": false }));
    entries.iter().flat_map(|l| list(l)).filter_map(|e| t.blueprints.get(&int(&e["blueprint"])).or(t.reactions.get(&int(&e["blueprint"]))))
        .flat_map(|b| list(&b["materials"])).map(|m| int(&m["typeID"])).collect()
}

/// `peek`: für die Übersicht und den Zähler im Menü, ohne die einzelnen Käufe und Verkäufe
pub fn view(eve: &mut Eve, shared: &Shared, peek: bool) -> Res<Value> {
    let all = people(eve);
    if all.is_empty() {
        return err(401, "Du bist nicht angemeldet.");
    }
    let path = eve.path(BOOK);
    if !path.exists() && !all.iter().any(|p| useful(&p.1)) {
        return Ok(json!({"people": all.into_iter().map(|p| p.1).collect::<Vec<_>>(), "notes": plex::notes(eve, shared), "wait": 3600.0}));
    }
    let mut l = Ledger::open(&path)?;
    eve.load_tables()?;
    let (at, today) = (now(), day(now() as i64));
    let plan = plan_materials(eve);
    let (mut out, mut notes, mut wait) = (vec![], vec![], 1800.0_f64);
    let mut spots = BTreeSet::new();
    for (e, card) in &all {
        let who = int(&card["id"]);
        let failed = sync(e, card, &mut l).err().map(|e| e.text);
        let mut p = card.clone();
        let s = if card["wallet"] == true { e.load(FILE) } else { Value::Null };
        let deals = l.deals(who)?;
        let (sold, _) = fifo(&deals);
        let fees = l.fees(who)?;
        let trader = OnceCell::new();
        let result = |d: &Deal| {
            let (known, cost) = sold.get(&d.id).copied().unwrap_or((0, 0.0));
            // Ohne eindeutige Buchung: Steuersatz nach den heutigen Skills
            let tax = d.tax.unwrap_or_else(|| d.value() * trader.get_or_init(|| trade::Trader::load(e)).rates(d.place).1);
            Result_ { tax, sure: d.tax.is_some(), fee: d.order.and_then(|o| fees.get(&o)).map(|f| f * d.count as f64), known, cost }
        };
        let stock = holding(e, &card["id"]);
        let mine = l.notes(who, NOTES)?;
        let mut parts: HashMap<i64, Vec<&Deal>> = HashMap::new();
        for d in &deals {
            if let Some(n) = d.note {
                parts.entry(n).or_default().push(d);
            }
        }
        let ordered: HashSet<i64> = list(&e.load("orders.json")["rows"]).iter().filter(|o| o["is_buy_order"] == true).map(|o| int(&o["type_id"])).collect();
        for n in &mine {
            let x = match n.what.as_str() {
                "first" => summary(&deals, n.at),
                _ => {
                    spots.insert(n.place);
                    let own = parts.get(&n.id).map_or(&[][..], |v| v.as_slice());
                    let traded = own.iter().any(|d| d.order.is_some()) || n.open > 0 || ordered.contains(&n.kind);
                    let left = stock.as_ref().and_then(|s| s.get(&n.kind).copied()).unwrap_or(0) - selling(e, n.kind);
                    tell(n, own, &result, card["main"] == true && plan.contains(&n.kind), traded, left)
                }
            };
            let mut x = x;
            (x["who"], x["id"], x["read"]) = (json!(who), json!(n.id), json!(n.read));
            notes.push(x);
        }
        let due: Vec<f64> = ["balance", "trades", "journal"].iter().filter_map(|k| s["next"][k].as_f64()).collect();
        if let Some(d) = due.iter().copied().min_by(f64::total_cmp) {
            wait = wait.min(d - at);
        }
        if card["orders"] == true && card["expired"] != true {
            wait = wait.min(e.load("orders.json")["asked"].as_f64().map_or(60.0, |a| a + 1200.0 - at));
        }
        p.as_object_mut().unwrap().extend(json!({"balance": s["balance"], "balance_at": s["balance_at"], "error": s["error"].as_str().map(String::from).or(failed), "time": l.stand(who, "trades"), "journal_at": l.stand(who, "journal"),
            "next": s["next"]["trades"], "unread": l.unread(who), "stored": l.any(who), "sold": confirmed(e, &deals)}).as_object().unwrap().clone());
        if !peek && (card["wallet"] == true || !deals.is_empty()) {
            let books = l.bookings(who, (today - 60) * DAY as i64)?;
            let from = |days: i64| (today + 1 - days) * DAY as i64;
            p["sums"] = json!([1, 7, 30].map(|n| sums(&deals, &books, from(n), &result)));
            p["days"] = json!(curve(&books, s["balance"].as_f64(), today));
            p["since"] = json!(deals.first().map(|d| d.at));
            let recent: Vec<&Deal> = deals.iter().rev().filter(|d| d.at >= from(30)).take(ROWS + 1).collect();
            p["more"] = json!(recent.len() > ROWS);
            p["rows"] = recent.into_iter().take(ROWS).map(|d| {
                spots.insert(d.place);
                let mut v = json!({"id": d.id, "at": d.at, "buy": d.buy, "type": d.kind, "place": d.place, "count": d.count, "price": d.price, "value": d.value()});
                if !d.buy {
                    v.as_object_mut().unwrap().extend(json_of(d, &result(d)));
                }
                v
            }).collect();
        }
        out.push(p);
    }
    let places = Value::Object(eve.places(spots).unwrap_or_default());
    let t = eve.tables.as_ref().unwrap();
    let dress = |v: &mut Value| {
        if let Some(k) = v["type"].as_i64().filter(|k| *k > 0) {
            (v["name"], v["en"]) = (json!(t.name(k)), json!(t.en(k)));
            v["hub"] = json!(HUBS.iter().position(|h| v["place"] == h.2));
            v["place"] = json!(place(&places, int(&v["place"])));
        }
    };
    notes.iter_mut().for_each(dress);
    // PLEX rechnet mit den Käufen und Verkäufen, die eben dazugekommen sind.
    notes.extend(plex::notes(eve, shared));
    for p in &mut out {
        for r in p["rows"].as_array_mut().into_iter().flatten() {
            dress(r);
        }
    }
    notes.sort_by(|a, b| (a["read"] == true).cmp(&(b["read"] == true)).then(int(&b["at"]).cmp(&int(&a["at"]))).then(int(&b["id"]).cmp(&int(&a["id"]))));
    Ok(json!({"people": out, "notes": notes, "wait": wait.max(15.0), "peek": peek}))
}
/// Stück in offenen Verkaufsorders
fn selling(e: &Eve, kind: i64) -> i64 {
    list(&e.load("orders.json")["rows"]).iter().filter(|o| int(&o["type_id"]) == kind && o["is_buy_order"] != true && o["is_corporation"] != true).map(|o| int(&o["volume_remain"])).sum()
}
fn json_of(d: &Deal, r: &Result_) -> serde_json::Map<String, Value> {
    json!({"tax": r.tax, "sure": r.sure, "fee": r.fee, "known": r.known, "cost": r.cost, "gain": (r.known > 0).then(|| r.gain(d))}).as_object().unwrap().clone()
}
/// Was beim ersten Abruf schon da war
fn summary(deals: &[Deal], at: i64) -> Value {
    let part = |buy: bool| { let l: Vec<&Deal> = deals.iter().filter(|d| d.buy == buy && d.at <= at).collect(); json!([l.len(), l.iter().map(|d| d.value()).sum::<f64>()]) };
    json!({"kind": "first", "at": at, "sales": part(false), "buys": part(true)})
}
/// Eine Meldung mit allem, was das Wallet dazu sagt
fn tell(n: &Note, own: &[&Deal], result: &dyn Fn(&Deal) -> Result_, plan: bool, traded: bool, stock: i64) -> Value {
    let count = own.iter().map(|d| d.count).sum::<i64>() + n.open;
    let value = own.iter().map(|d| d.value()).sum::<f64>() + n.open_value;
    let mut v = json!({"kind": n.what, "at": n.at, "type": n.kind, "place": n.place, "count": count, "value": value, "deals": own.len(), "open": n.open, "unsure": n.unsure, "full": n.full});
    match n.what.as_str() {
        "sale" => {
            let (mut tax, mut fee, mut cost, mut gain, mut known, mut sure, mut fees) = (0.0, 0.0, 0.0, 0.0, 0, true, true);
            for d in own {
                let r = result(d);
                tax += r.tax;
                fee += r.fee.unwrap_or(0.0);
                cost += r.cost;
                known += r.known;
                sure &= r.sure;
                fees &= r.fee.is_some();
                gain += if r.known > 0 { r.gain(d) } else { 0.0 };
            }
            v.as_object_mut().unwrap().extend(json!({"tax": tax, "sure": sure, "fee": (fees && !own.is_empty()).then_some(fee), "cost": cost, "known": known, "gain": (known > 0).then_some(gain), "loss": known > 0 && gain < 0.0,
                "stock": if n.full && !n.unsure { stock.max(0) } else { 0 }}).as_object().unwrap().clone());
        }
        "buy" => v["use"] = json!(if plan { "plan" } else if traded { "trade" } else { "" }),
        _ => (v["left"], v["total"], v["price"]) = (json!(n.left), json!(n.total), json!(n.price)),
    }
    v
}
/// Summen ab einem Zeitpunkt. Der Gewinn enthält die Steuer, aber keine Maklergebühr, denn die steht als eigene Summe daneben.
fn sums(deals: &[Deal], books: &[Booking], from: i64, result: &dyn Fn(&Deal) -> Result_) -> Value {
    let books: Vec<&Booking> = books.iter().filter(|b| b.at >= from).collect();
    let paid = |kind: &str| -books.iter().filter(|b| b.kind == kind).map(|b| b.amount).sum::<f64>();
    let (mut income, mut spent, mut gain, mut known, mut unknown) = (0.0, 0.0, 0.0, 0, 0);
    for d in deals.iter().filter(|d| d.at >= from) {
        if d.buy {
            spent += d.value();
            continue;
        }
        income += d.value();
        let r = Result_ { fee: None, ..result(d) };
        (known, unknown) = (known + r.known, unknown + d.count - r.known);
        gain += r.gain(d);
    }
    let other = books.iter().filter(|b| !MARKET.contains(&b.kind.as_str())).map(|b| b.amount).sum::<f64>();
    json!({"income": income, "spent": spent, "tax": paid("transaction_tax"), "broker": paid("brokers_fee"), "other": other, "gain": (known > 0).then_some(gain), "known": known, "unknown": unknown})
}
/// Als verkauft Abgehaktes, das im Wallet steht: Nummer, Menge und davon verkauft. Jeder Verkauf zählt nur einmal.
fn confirmed(e: &Eve, deals: &[Deal]) -> Value {
    let f = e.load("sold.json");
    let mut left: Vec<(&Deal, i64)> = deals.iter().filter(|d| !d.buy).map(|d| (d, d.count)).collect();
    list(&f["rows"]).iter().map(|r| {
        let want = int(&r["count"]);
        let mut got = 0;
        // Ein Sofortverkauf steht kurz vor dem Abhaken im Wallet.
        for (d, n) in left.iter_mut().filter(|(d, _)| d.kind == int(&r["type"]) && d.place == int(&r["place"]) && d.at as f64 >= r["at"].as_f64().unwrap_or(0.0) - 900.0) {
            let x = (*n).min(want - got);
            *n -= x;
            got += x;
            let _ = d;
        }
        json!([r["n"], want, got])
    }).collect()
}
/// Meldungen als gelesen oder ungelesen merken oder gespeicherte Käufe und Verkäufe eines Charakters löschen
pub fn change(eve: &Eve, v: &Value) -> Res<()> {
    let known: Vec<i64> = people(eve).iter().map(|p| int(&p.1["id"])).collect();
    let whos: Vec<i64> = match v["who"].as_i64() {
        Some(w) if w > 0 => known.into_iter().filter(|k| *k == w).collect(),
        _ => known,
    };
    if whos.is_empty() {
        return err(400, "Diesen Charakter kennt das Tool nicht.");
    }
    match v["do"].as_str() {
        Some("read") => {
            let ids: Option<Vec<i64>> = v["ids"].as_array().map(|l| l.iter().filter_map(Value::as_i64).take(1000).collect());
            // Nummer 0: Meldungen zu PLEX, die keinem einzelnen Charakter gehören. Ohne Angabe alle.
            if v["who"].is_null() || v["who"] == 0 {
                plex::read(eve, ids.as_deref(), v["read"] != false)?;
                if v["who"] == 0 || !eve.path(BOOK).exists() {
                    return Ok(());
                }
            }
            Ledger::open(&eve.path(BOOK))?.read(&whos, ids.as_deref(), v["read"] != false)
        }
        Some("wipe") if v["who"].is_i64() => {
            // Mit erlaubtem Zugriff holt der nächste Abruf die letzten 30 Tage neu, das sagt auch die Oberfläche.
            eve.wipe(whos[0])
        }
        _ => err(400, "Das geht nicht."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(id: i64, buy: bool, count: i64, price: f64) -> Deal {
        Deal { id, at: id * 100, kind: 34, place: 60, buy, count, price, ..Default::default() }
    }
    #[test]
    fn sums_by_hand() {
        // 10 zu 100 gekauft, 4 zu 150 verkauft (Steuer 30), 8 zu 90 verkauft (Steuer 36, nur 6 davon mit bekanntem Einkauf)
        let deals = [d(1, true, 10, 100.0), d(2, false, 4, 150.0), d(3, false, 8, 90.0)];
        let (sold, _) = fifo(&deals);
        let result = |x: &Deal| Result_ { tax: x.value() * 0.05, sure: false, fee: Some(5.0), known: sold[&x.id].0, cost: sold[&x.id].1 };
        let b = |kind: &str, amount| Booking { id: 1, at: 300, kind: kind.into(), amount, balance: None, context: None };
        let s = sums(&deals, &[b("transaction_tax", -66.0), b("brokers_fee", -20.0), b("market_escrow", -500.0), b("bounty_prizes", 70.0)], 0, &result);
        assert_eq!((s["income"].as_f64(), s["spent"].as_f64(), s["tax"].as_f64(), s["broker"].as_f64(), s["other"].as_f64()), (Some(1320.0), Some(1000.0), Some(66.0), Some(20.0), Some(70.0)));
        // 600 - 30 - 400 = 170 und (720 - 36) * 6/8 - 600 = -87
        assert_eq!((s["gain"].as_f64(), s["known"].as_i64(), s["unknown"].as_i64()), (Some(83.0), Some(10), Some(2)));
        // Mit zugeordneter Maklergebühr ist der einzelne Verkauf um diese kleiner
        assert_eq!(result(&deals[1]).gain(&deals[1]), 165.0);
        assert!(sums(&deals, &[], 1000, &result)["gain"].is_null());
    }
    #[test]
    fn where_the_price_comes_from() {
        let p = |known, have, built| Paid { price: 5.0, order: false, known, have, built, name: None };
        assert_eq!(p(10, Some(10), false).price(true), Some(5.0));
        // 25 da, nur 10 gekauft: Mit eigenem Blueprint ist unklar, was wovon stammt
        assert_eq!((p(10, Some(25), false).price(true), p(10, Some(25), false).price(false)), (None, Some(5.0)));
        assert_eq!((p(10, Some(10), true).price(false), p(10, None, false).price(true)), (None, None));
        assert_eq!(p(10, Some(25), false).json(true)["from"], "mixed");
        assert_eq!((Paid::order(7.0).price(true), Paid::order(7.0).json(true)["from"].as_str()), (Some(7.0), Some("order")));
    }
    #[test]
    fn balance_curve() {
        let b = |at, x| Booking { id: at, at, kind: "x".into(), amount: 0.0, balance: Some(x), context: None };
        let t = DAY as i64;
        assert_eq!(curve(&[b(10, 5.0), b(20, 7.0), b(2 * t + 5, 9.0)], Some(11.0), 4), [(0, 7.0), (1, 7.0), (2, 9.0), (3, 9.0), (4, 11.0)]);
        assert!(curve(&[], None, 4).is_empty());
    }
}
