//! „Bedarf“: wie viel der Markt abnimmt, wie viel schon angeboten wird und welche Stückzahl sich daraus zu bauen lohnt.
//! Verkaufszahlen und Angebot gelten beide für die ganze Region eines Hubs. Neue Abfragen bei CCP braucht das nicht.
use super::lists::{jobs as split_jobs, rank, Entry, Shelf, Works};
use super::*;

/// Teurer als das 1,25-Fache des üblichen Preises: zählt nicht als echtes Angebot.
const FAR: f64 = 1.25;
/// Reicht das Angebot kürzer als so viele Tage, ist ein Item knapp, länger als so viele, ist es überversorgt.
const SCARCE: f64 = 7.0;
const PLENTY: f64 = 30.0;
/// So viele Items lassen sich auf einmal auswählen.
const PICKS: usize = 100;

/// Üblicher Preis: Median der letzten 30 Tage, bei steigenden Preisen der Durchschnitt der letzten 7 Handelstage.
fn usual(s: &Stats) -> f64 {
    s.median.max(s.price)
}
/// Angebot der Region: (zum üblichen Preis, weit darüber)
fn offer(book: Option<&Book>, usual: f64) -> (i64, i64) {
    book.into_iter().flatten().fold((0, 0), |(near, far), o| if usual <= 0.0 || o.0 <= usual * FAR { (near + o.1, far) } else { (near, far + o.1) })
}
fn class(reach: f64) -> &'static str {
    if reach < SCARCE { "scarce" } else if reach > PLENTY { "plenty" } else { "even" }
}

/// Was von einem Item schon da ist oder kommt.
#[derive(Clone, Copy, Default, Debug)]
struct Supply {
    /// Eigene Verkaufsorders in der Region
    orders: i64,
    /// Fertige Bestände, die verkauft werden dürfen
    stock: i64,
    /// Liegt nur als Material bereit und dient zuerst dem eigenen Bedarf
    aside: i64,
    /// Aus laufenden Jobs
    running: i64,
    /// Steht schon im Bauplan
    planned: i64,
}
/// Gesuchte Stückzahl: was der Markt im Zeitraum noch abnimmt und was eigene Jobs als Vorprodukt brauchen.
/// Bestand, Jobs und Bauplan zählen für beides zusammen nur einmal. Zurück: (alles, davon mindestens für eigene Jobs)
fn wanted(market: f64, own: i64, s: Supply) -> (f64, i64) {
    let have = s.stock + s.running + s.planned;
    let own = (own - s.aside).max(0);
    (((market - s.orders as f64).max(0.0) + own as f64 - have as f64).max(0.0), (own - have).max(0))
}
/// Auf volle Läufe gerundet, für eigene Jobs immer genug.
fn rounded(want: (f64, i64), amount: i64) -> i64 {
    ((want.0 / amount as f64).round() as i64).max((want.1 + amount - 1) / amount)
}
/// So viele Läufe schafft ein Blueprint im Zeitraum: ein Original nacheinander, jede Kopie ihre eigenen.
fn room(copies: Option<&[i64]>, used: i64, days: i64, seconds: f64) -> i64 {
    let fit = ((days * 86400) as f64 / seconds + 1e-9).floor().max(1.0) as i64;
    (copies.map_or(fit, |c| c.iter().map(|r| fit.min(*r)).sum()) - used).max(0)
}

/// Jobs für ein Produkt: Stufe in der Fertigung, Dauer der Jobs in Sekunden und die Vorprodukte, auf die sie warten.
struct Task {
    kind: i64,
    rank: i64,
    times: Vec<f64>,
    after: Vec<i64>,
}
/// Zeit, bis alles fertig ist, wenn sich die Jobs die Slots teilen. Vorprodukte zuerst, sonst lange Jobs zuerst.
fn schedule(mut tasks: Vec<Task>, slots: usize) -> f64 {
    let longest = |t: &Task| t.times.iter().copied().fold(0.0, f64::max);
    tasks.sort_by(|a, b| a.rank.cmp(&b.rank).then(longest(b).total_cmp(&longest(a))));
    let (mut free, mut done) = (vec![0.0f64; slots.max(1)], HashMap::<i64, f64>::new());
    for t in tasks {
        let ready = t.after.iter().filter_map(|k| done.get(k)).copied().fold(0.0, f64::max);
        let mut times = t.times;
        times.sort_by(|a, b| b.total_cmp(a));
        for time in times {
            let slot = free.iter_mut().min_by(|a, b| a.total_cmp(b)).unwrap();
            *slot = slot.max(ready) + time;
            let end = done.entry(t.kind).or_default();
            *end = end.max(*slot);
        }
    }
    free.into_iter().fold(0.0, f64::max)
}

/// Auswahl aus der Adresse: Blueprint-ME-TE-Kopie-Läufe, durch Kommas getrennt. Jeder Blueprint zählt einmal.
fn picks(text: &str) -> Vec<(Entry, i64)> {
    let mut out: Vec<(Entry, i64)> = vec![];
    for p in text.split(',').take(PICKS) {
        let n: Vec<i64> = p.split('-').filter_map(|x| x.parse().ok()).collect();
        let [blueprint, me, te, copy, runs] = n[..] else { continue };
        let e = Entry { blueprint, me, te, copy: copy == 1 };
        if (1..=1_000_000).contains(&runs) && (0..=10).contains(&me) && (0..=20).contains(&te) && !out.iter().any(|o| o.0 == e) {
            out.push((e, runs));
        }
    }
    out
}
/// Bauplan samt Auswahl. Was schon darin steht, bekommt die Läufe dazu.
fn joined(plan: &Value, picks: &[(Entry, i64)]) -> Vec<Value> {
    let mut out = list(plan).to_vec();
    for (e, runs) in picks {
        match out.iter_mut().find(|p| Entry::read(p) == *e) {
            Some(p) => p["runs"] = json!(int(&p["runs"]) + runs),
            None => out.push(e.json(*runs)),
        }
    }
    out
}
/// Übernimmt die Auswahl in den Bauplan, alles oder nichts.
pub fn take(eve: &mut Eve, v: &Value) -> Res<()> {
    let new = list(&v["picks"]);
    if new.is_empty() || new.len() > PICKS {
        return err(400, format!("Bitte wähle 1 bis {PICKS} Items aus."));
    }
    let (c, jobs) = (multi::character(eve)?, eve.jobs()?);
    let mut plan = plan::load(eve, &c, &jobs)?;
    for p in new {
        let (e, runs) = (Entry::read(p), int(&p["runs"]));
        if runs < 1 {
            return err(400, "Bitte gib eine ganze Zahl von 1 bis 1.000.000 Läufen ein.");
        }
        let old = plan.runs(&e);
        lists::put(eve, &c, &jobs, &mut plan, e, old.saturating_add(runs))?;
    }
    plan::save(eve, &plan)
}

/// Ein ausgewähltes Item mit seinem Preis nach Gebühren und Transport.
struct Pick {
    entry: Entry,
    runs: i64,
    net: Option<f64>,
    /// Kosten der Kopie je Lauf
    extra: f64,
}
/// Summen der Auswahl: der Unterschied zwischen dem Bauplan mit ihr und ohne sie. So zählt der Bestand nur einmal,
/// und was der Bauplan schon braucht, ist vergeben.
#[allow(clippy::too_many_arguments)]
fn totals(m: &Market, t: &Tables, terms: &Terms, depot: &Depot, before: &Works, after: &Works, shelf: &Shelf, picks: &[Pick], slots: usize) -> Value {
    let book = |k: i64| m.books[terms.source].get(&k);
    let cost = |k: i64, n: i64| if n > 0 { buy(book(k), n) } else { Some(0.0) };
    let split = |w: &Works, k: i64| {
        let open = (w.need.get(&k).copied().unwrap_or(0) - w.coming(k)).max(0);
        (open, (open - depot.have(k)).max(0))
    };
    let kinds: BTreeSet<i64> = after.need.keys().chain(before.need.keys()).copied().collect();
    let (mut rows, mut worth, mut spend, mut volume, mut short) = (vec![], 0.0, 0.0, 0.0, vec![]);
    for k in kinds {
        let ((a, buy_a), (b, buy_b)) = (split(after, k), split(before, k));
        if a == b {
            continue;
        }
        let value = cost(k, a).zip(cost(k, b)).map(|(x, y)| x - y);
        let pay = cost(k, buy_a).zip(cost(k, buy_b)).map(|(x, y)| x - y);
        match value {
            Some(v) => worth += v,
            None => short.push(t.name(k)),
        }
        spend += pay.unwrap_or(0.0);
        let get = buy_a - buy_b;
        volume += t.size.get(&k).copied().unwrap_or(0.0) * get as f64;
        // Baut die Auswahl etwas, das der Bauplan sonst kaufen müsste, sinken die Kosten. In der Liste steht nur, was dazukommt.
        if a > b {
            rows.push((value.unwrap_or(0.0), json!({"id": k, "name": t.name(k), "need": a - b, "have": a - b - get, "buy": get, "cost": pay})));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));

    let own_steps = |w: &Works| w.steps.iter().filter(|s| s.own).map(|s| s.job).sum::<f64>();
    let mut job = own_steps(after) - own_steps(before);
    let labs = |w: &Works| w.steps.iter().filter(|s| s.own).map(|s| s.extra).sum::<f64>();
    let extra = labs(after) - labs(before) + picks.iter().map(|p| p.extra * p.runs as f64).sum::<f64>();
    let (mut made, mut tasks, mut known) = (BTreeMap::<i64, (i64, Option<f64>)>::new(), vec![], HashMap::new());
    let mut task = |bp: &Value, e: &Entry, split: Vec<i64>| {
        let (kind, seconds) = (int(&bp["products"][0]["typeID"]), terms.seconds(bp, e.te));
        tasks.push(Task { kind, rank: rank(kind, t, depot, &mut known), times: split.iter().map(|r| *r as f64 * seconds).collect(),
                          after: list(&bp["materials"]).iter().map(|x| int(&x["typeID"])).collect() });
    };
    for p in picks {
        let bp = &t.blueprints[&p.entry.blueprint];
        job += value(m, bp) * p.runs as f64 * terms.job_rate();
        let x = made.entry(int(&bp["products"][0]["typeID"])).or_insert((0, p.net));
        x.0 += p.runs * int(&bp["products"][0]["quantity"]).max(1);
        task(bp, &p.entry, split_jobs(p.runs, p.entry.copy.then(|| shelf.own.get(&p.entry).map_or(&[][..], |o| &o.runs))));
    }
    for s in after.steps.iter().filter(|s| s.own) {
        let more = s.runs - before.steps.iter().filter(|b| b.own && b.kind == s.kind).map(|b| b.runs).sum::<i64>();
        if more > 0 {
            task(&t.blueprints[&s.entry.blueprint], &s.entry, vec![more]);
        }
    }
    // Was andere Einträge weiterverarbeiten, wird nicht verkauft
    let mut revenue = Some(0.0);
    for (k, (units, net)) in &made {
        let used = after.kept(*k, depot).2 - before.kept(*k, depot).2;
        revenue = revenue.zip(*net).map(|(r, n)| r + n * (units - used).max(0) as f64);
    }
    let (count, work) = (tasks.iter().map(|t| t.times.len()).sum::<usize>(), tasks.iter().flat_map(|t| &t.times).sum::<f64>());
    let profit = revenue.filter(|_| short.is_empty()).map(|r| r - worth - job - extra);
    json!({"materials": rows.into_iter().map(|r| r.1).collect::<Vec<_>>(), "worth": worth, "cost": spend, "volume": volume, "job": job, "extra": extra, "short": short,
           "revenue": revenue, "profit": profit, "jobs": count, "work": work, "time": schedule(tasks, slots)})
}

/// Eine Zeile, bevor sie zur Anzeige wird.
struct Row<'a> {
    id: i64,
    bp: &'a Value,
    product: i64,
    state: &'static str,
    note: Option<&'static str>,
    print: Print,
    hub: usize,
    price: f64,
    volume: f64,
    market: f64,
    own: i64,
    supply: Supply,
    want: f64,
    runs: i64,
    /// Höchstens so viele Läufe gehen mit diesem Blueprint
    most: Option<i64>,
    limit: Option<&'static str>,
    split: Vec<i64>,
    profit: f64,
    hubs: Vec<(usize, f64, f64, f64, f64)>,
}

/// `q`: Zeitraum (days), Hub (hub), alle herstellbaren Items (all), Suche (q), Auswahl (picks).
pub fn view(eve: &mut Eve, shared: &Shared, q: &HashMap<String, String>) -> Res<Value> {
    let c = multi::character(eve)?;
    eve.load_tables()?;
    let (set, jobs, places, plan) = { let j = eve.jobs()?; (settings(eve), j.clone(), eve.load("places-v2.json"), plan::open(eve, &c, &j)?) };
    let site = Site::new(&set, &places, secure(eve, shared, &set), &c);
    let depot = Depot::new(eve, &c, &set, &jobs, &places)?;
    let (planets, orders) = (planets::supply(eve), tip::own(eve));
    // Charaktere, deren Orders das Tool nicht lesen darf
    let blind: Vec<Value> = eve.everyone().iter().map(|e| e.card()).filter(|c| c["orders"] != true).map(|c| c["name"].clone()).collect();
    let t = eve.tables.as_ref().unwrap();
    let level = levels(&c);
    let get = |k: &str| q.get(k).map_or("", |s| s.trim());
    let days = get("days").parse().ok().filter(|d| (1..=90).contains(d)).unwrap_or(int(&set["need_days"]));
    let (all, text) = (get("all") == "1", get("q").to_lowercase());

    let mut m = shared.lock();
    m.asked = now();
    if m.books.is_empty() {
        let progress = json!([shared.done.load(Ordering::Relaxed), shared.total.load(Ordering::Relaxed)]);
        return Ok(json!({"state": "prices", "progress": progress, "error": m.error, "days": days}));
    }
    let (base, _) = terms(&m, &set, &c, t);
    let hub = get("hub").parse::<usize>().ok().filter(|h| base.markets.contains(h));
    // Grenzen für einzelne Vorschläge gelten hier nicht, der Zeitraum bestimmt die Menge
    let mut terms = base.unlimited();
    if let Some(h) = hub {
        terms.markets = vec![h];
    }

    let chosen: Vec<(Entry, i64)> = picks(get("picks")).into_iter().filter(|(e, _)| t.blueprints.contains_key(&e.blueprint)).collect();
    let wide = json!(joined(&plan, &chosen));
    let (shelf, wide_shelf) = (Shelf::new(&c, &jobs, &plan, &site), Shelf::new(&c, &jobs, &wide, &site));
    let have = |k: i64| depot.have(k);
    let before = Works::new(&plan, &shelf, &jobs, t, &m, &terms, &depot, &site, &set, &have, true);
    let after = Works::new(&wide, &wide_shelf, &jobs, t, &m, &terms, &depot, &site, &set, &have, true);
    let work = industry::work(t, &jobs, industry::stand(&c), now());

    let own = own_prints(&m, t, &terms, &c, &jobs, &|i| near(&places, set["system"].as_str(), i));
    let mut sources: Vec<(i64, &Value, i64, &'static str, Option<&'static str>, Vec<Print>)> = vec![];
    let mut checked = 0;
    for (id, prints) in &own {
        let Some(bp) = t.blueprints.get(id) else { continue };
        let product = int(&bp["products"][0]["typeID"]);
        if !t.tradable.contains(&product) || !site.skilled(bp) || site.hidden(product) || site.forbidden(t, product).is_some() {
            continue;
        }
        checked += 1;
        // Zum Planen reicht ein Blueprint, der erst wieder frei oder zum Bauort gebracht werden muss
        let usable: Vec<Print> = prints.iter().filter(|p| site.usable(p)).copied().collect();
        let (note, prints) = if usable.is_empty() { (site.blocked(t, product, prints, false), prints.iter().filter(|p| p.runs != Some(0)).copied().collect()) } else { (None, usable) };
        sources.push((*id, bp, product, "can", note, prints));
    }
    if all {
        for ((id, bp, product, _, prints), state) in whole::others(&m, t, &terms, &level, own) {
            if state != "can" && !site.hidden(product) && site.forbidden(t, product).is_none() {
                sources.push((id, bp, product, state, None, prints));
            }
        }
    }

    let (mut rows, mut open) = (vec![], vec![]);
    for (id, bp, product, state, note, prints) in &sources {
        let choice = choose(&m, bp, *product, prints, &terms, None);
        if *state == "can" {
            // Dieselben Verkaufszahlen wie bei den Vorschlägen, nur für eigene Blueprints und höchstens einmal am Tag
            open.extend(choice.open.iter().map(|o| (false, o.0, *product)));
            open.extend(choice.known.iter().filter(|k| now() - k.1 > HISTORY_AGE).map(|k| (true, k.0, *product)));
        }
        let hubs = choice.hubs;
        let Some(pick) = choice.safe.map(|s| s.0).or(choice.best) else { continue };
        let pays = pick.plan.profit > 0.0;
        let need = after.need.get(product).copied().unwrap_or(0);
        if !pays && (need == 0 || *state != "can") {
            continue;
        }
        let print = *pick.print;
        let supply = Supply {
            orders: orders.iter().filter(|o| !o.buy && o.kind == *product && o.region == HUBS[pick.hub].1).map(|o| o.left).sum(),
            stock: depot.ware(*product), aside: depot.aside(*product),
            running: work.get(product).map_or(0, |w| w.count), planned: before.made.get(product).copied().unwrap_or(0),
        };
        // Ohne Gewinn wird nur für den eigenen Bedarf gebaut
        let market = if pays { pick.volume * terms.share * days as f64 } else { 0.0 };
        let want = wanted(market, need, supply);
        let amount = int(&bp["products"][0]["quantity"]).max(1);
        let (seconds, mut runs, mut limit) = (terms.seconds(bp, print.te), rounded(want, amount), None);
        let entry = Entry { blueprint: *id, me: print.me, te: print.te, copy: print.runs.is_some() };
        let copies = shelf.own.get(&entry).filter(|_| entry.copy).map(|o| &o.runs[..]);
        let (mut most_runs, used) = (None, shelf.used.get(&entry).copied().unwrap_or(0));
        if *state == "can" {
            let space = room(entry.copy.then_some(copies.unwrap_or(&[])), used, days, seconds);
            most_runs = copies.map(|c| (c.iter().sum::<i64>() - used).max(0));
            if runs > space {
                (runs, limit) = (space, Some(if most_runs.is_some_and(|x| x <= space) { "copy" } else { "time" }));
            }
        }
        // Eine Kopie schafft nur ihre Läufe. Erfundene Kopien gibt es beliebig viele.
        let split = |runs: i64| match (print.runs, print.owned) {
            (Some(n), false) => (0..runs).step_by(n.max(1) as usize).map(|i| n.max(1).min(runs - i)).collect(),
            _ => split_jobs(runs, copies),
        };
        let deal = |runs: i64| if runs > 0 { batch(&m, bp, &print, &terms, pick.hub, pick.price, pick.volume, &split(runs)) } else { None };
        if runs > 0 && deal(runs).is_none() {
            (runs, limit) = (most(runs, |r| r == 0 || deal(r).is_some()), Some("material"));
        }
        let profit = deal(runs).map_or(0.0, |d| d.profit);
        rows.push(Row { id: *id, bp, product: *product, state, note: *note, print, hub: pick.hub, price: pick.price, volume: pick.volume, market, own: need,
                        supply, want: want.0, runs, most: most_runs, limit, split: split(runs), profit, hubs });
    }
    // Zuerst, was etwas bringt, dann, was eigene Jobs brauchen, zuletzt, was gerade genug da ist
    // Ohne bekannten Blueprint-Preis fehlen Kosten, deshalb stehen diese hinten
    let rank = |r: &Row| (r.runs == 0, r.state == "unknown");
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.profit.total_cmp(&a.profit)).then(a.product.cmp(&b.product)));

    let picked: Vec<Pick> = chosen.iter().map(|(entry, runs)| {
        let row = rows.iter().find(|r| r.id == entry.blueprint);
        Pick { entry: *entry, runs: *runs, net: row.map(|r| terms.net(r.hub, r.product, r.price)),
               extra: row.map_or_else(|| shelf.extra(&m, t, &terms, entry).0, |r| r.print.extra) }
    }).collect();
    let slots = industry::slots(&c, &jobs, now())[0];
    let free = (slots.1 - slots.0).max(0);
    let sum = (!picked.is_empty()).then(|| totals(&m, t, &terms, &depot, &before, &after, &wide_shelf, &picked, free.max(1) as usize));

    // Angebot und Verkäufe je Hub
    let hubs = |kind: i64| -> Vec<Value> {
        base.markets.iter().filter_map(|&h| {
            let s = m.history.get(&(h, kind))?;
            let sold = s.volume * s.volume_factor;
            let (near, far) = offer(m.area.get(h).and_then(|a| a.get(&kind)), usual(s));
            let reach = (sold > 0.0).then(|| near as f64 / sold);
            let ask = m.books[h].get(&kind).and_then(|b| b.first()).map(|o| o.0);
            Some(json!({"hub": HUBS[h].0, "sold": sold, "offered": near, "far": far, "reach": reach, "class": reach.map(class), "flow": s.flow, "trend": s.trend,
                "confidence": s.confidence(), "days": s.days, "usual": usual(s), "ask": ask,
                "orders": orders.iter().filter(|o| !o.buy && o.kind == kind && o.region == HUBS[h].1).map(|o| o.left).sum::<i64>()}))
        }).collect()
    };
    let frame = Frame { m: &m, t, terms: &terms, places: &places, system: set["system"].as_str(), depot: &depot, works: &before, work, planets };
    if !text.is_empty() {
        rows.retain(|r| t.name(r.product).to_lowercase().contains(&text) || t.english.get(&r.product).is_some_and(|e| e.to_lowercase().contains(&text)));
    }
    let found = rows.len();
    let out: Vec<Value> = rows.iter().take(ROWS).map(|r| {
        // Ohne Bedarf steht zum Vergleich ein einzelner Lauf da
        let one = [r.split.clone(), vec![1]].into_iter().find(|s| !s.is_empty()).unwrap();
        let empty = Plan { runs: 1, units: int(&r.bp["products"][0]["quantity"]).max(1) as f64, material: 0.0, job: 0.0, extra: 0.0, revenue: 0.0, haul: 0.0, profit: 0.0, per_day: 0.0 };
        let deal = batch(&m, r.bp, &r.print, &terms, r.hub, r.price, r.volume, &one);
        let known = deal.is_some();
        let mut v = frame.row(r.id, r.bp, &super::Pick { hub: r.hub, print: &r.print, plan: deal.unwrap_or(empty), price: r.price, volume: r.volume }, &r.hubs);
        let list = hubs(r.product);
        let here = list.iter().find(|h| h["hub"] == HUBS[r.hub].0).cloned().unwrap_or_default();
        v["need"] = json!({"runs": r.runs, "units": r.runs * int(&r.bp["products"][0]["quantity"]).max(1), "amount": int(&r.bp["products"][0]["quantity"]).max(1), "want": r.want, "market": r.market, "own": r.own,
            "orders": r.supply.orders, "stock": r.supply.stock, "aside": r.supply.aside.min(r.own), "running": r.supply.running, "planned": r.supply.planned,
            "limit": r.limit, "most": r.most, "jobs": r.split.len(), "time": r.runs as f64 * terms.seconds(r.bp, r.print.te), "known": known, "here": here, "hubs": list});
        v["state"] = json!(r.state);
        v["note"] = json!(r.note);
        v
    }).collect();
    drop(frame);
    let costs = base.costs();
    let markets = base.markets.clone();
    let share = base.share * 100.0;
    open.sort_by_key(|o| o.0);
    let missing = open.iter().filter(|o| !o.0).count();
    m.side_wanted.insert("need".into(), open.into_iter().map(|o| (o.1, o.2, true)).collect());
    Ok(json!({"state": if missing == 0 { "ready" } else { "history" }, "open": missing, "error": m.error, "time": m.time, "days": days, "hub": hub, "all": all, "share": share,
        "rows": out, "found": found, "checked": checked, "considered": sources.len(), "sum": sum, "slots": {"free": free, "all": slots.1, "known": !jobs["rows"].is_null()},
        "stores": depot.json(), "blind": blind, "costs": costs, "source": HUBS[base.source].0, "markets": markets,
        "rules": {"far": FAR * 100.0 - 100.0, "scarce": SCARCE, "plenty": PLENTY}}))
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn stats(volume: f64, price: f64) -> Stats {
        Stats { volume, price, median: price, high: price, days: 30, price_factor: 1.0, volume_factor: 1.0, at: now(), ..Default::default() }
    }

    #[test]
    fn far_offers_do_not_count() {
        // Üblich 100, Grenze 125: 50 + 30 zählen, 1000 zu 126 nicht
        let book = vec![(90.0, 50), (125.0, 30), (126.0, 1000)];
        assert_eq!(offer(Some(&book), usual(&stats(10.0, 100.0))), (80, 1000));
        // 80 Stück bei 10 am Tag reichen 8 Tage
        assert_eq!((class(80.0 / 10.0), class(6.9), class(30.1), class(0.0)), ("even", "scarce", "plenty", "scarce"));
        assert_eq!(offer(None, 100.0), (0, 0));
    }
    #[test]
    fn the_whole_region_counts() {
        let mut p = Prices { books: vec![HashMap::new(); 5], area: vec![HashMap::new(); 5], adjusted: HashMap::new(), index: HashMap::new(), science: HashMap::new(), offers: HashMap::new() };
        collect(&mut p, 0, &json!([{"type_id": 587, "price": 5.0, "volume_remain": 3, "location_id": 60003760, "system_id": 1}, {"type_id": 587, "price": 4.0, "volume_remain": 7, "location_id": 1, "system_id": 2}]), 60003760);
        assert_eq!((p.books[0][&587].len(), p.area[0][&587].iter().map(|o| o.1).sum::<i64>()), (1, 10));
    }
    #[test]
    fn amount_by_hand() {
        // 40 Verkäufe am Tag, 14 Tage, 10 % Marktanteil: 56 Stück. Davon ab 12 in eigenen Orders, 9 fertig, 10 im Job, 5 geplant: 20.
        let market = 40.0 * 14.0 * 0.1;
        let s = Supply { orders: 12, stock: 9, aside: 0, running: 10, planned: 5 };
        assert_eq!(wanted(market, 0, s), (20.0, 0));
        assert_eq!((rounded((20.0, 0), 1), rounded((20.0, 0), 8), rounded((20.0, 0), 100)), (20, 3, 0));
        // Mehr da, als der Markt abnimmt: nie negativ
        assert_eq!(wanted(market, 0, Supply { stock: 500, ..s }), (0.0, 0));
        // Dazu 30 T1-Schiffe für T2-Jobs, 4 liegen im Materiallager: 44 + 26 - 24 = 46. Für die T2-Jobs fehlen davon mindestens 2.
        assert_eq!(wanted(market, 30, Supply { aside: 4, ..s }), (46.0, 2));
        // Eigene Orders decken den Markt, aber nicht den eigenen Bedarf
        assert_eq!(wanted(market, 30, Supply { orders: 900, stock: 25, ..Default::default() }), (5.0, 5));
        // Für eigene Jobs wird aufgerundet, auch wenn der Markt nichts braucht
        assert_eq!(rounded((5.0, 5), 100), 1);
    }
    #[test]
    fn blueprints_limit_the_runs() {
        // 6 Stunden je Lauf: ein Original schafft in 14 Tagen 56, minus 6 geplante
        assert_eq!(room(None, 6, 14, 21600.0), 50);
        // Kopien mit 10 und 100 Läufen: 10 + 56
        assert_eq!(room(Some(&[10, 100]), 0, 14, 21600.0), 66);
        // Ein Lauf, der länger dauert als der Zeitraum, geht trotzdem
        assert_eq!((room(None, 0, 1, 1e6), room(Some(&[]), 0, 14, 1.0)), (1, 0));
    }
    #[test]
    fn slots_are_shared() {
        let task = |kind, rank, times: &[f64], after: &[i64]| Task { kind, rank, times: times.to_vec(), after: after.to_vec() };
        // T1 (100 s) vor T2 (50 s), daneben ein Job mit 120 s
        let all = || vec![task(2, 2, &[50.0], &[1]), task(1, 1, &[100.0], &[34]), task(3, 1, &[120.0], &[34])];
        assert_eq!((schedule(all(), 2), schedule(all(), 1), schedule(all(), 9)), (150.0, 270.0, 150.0));
        // Zwei Kopien laufen gleichzeitig
        assert_eq!(schedule(vec![task(1, 1, &[30.0, 40.0], &[])], 2), 40.0);
    }
    #[test]
    fn selection_from_the_address() {
        let p = picks("691-10-20-0-5,2000-2-4-1-3,691-10-20-0-9,kaputt,1-2-3,5-99-0-0-1,6-0-0-0-0");
        assert_eq!(p, vec![(Entry { blueprint: 691, me: 10, te: 20, copy: false }, 5), (Entry { blueprint: 2000, me: 2, te: 4, copy: true }, 3)]);
        // Ein Eintrag, der schon im Bauplan steht, bekommt die Läufe dazu
        let plan = json!([{"blueprint": 691, "me": 10, "te": 20, "copy": false, "runs": 2}]);
        let j = joined(&plan, &p);
        assert_eq!((j.len(), &j[0]["runs"], &j[1]["runs"]), (2, &json!(7), &json!(3)));
    }
    /// T2 1000 braucht ein T1 587 und 100 Tritanium, ein anderes T1 588 nur Tritanium
    #[test]
    fn shared_material_counts_once() {
        let bp = |id: i64, product: i64, materials: Value| (id, json!({"time": 100, "products": [{"typeID": product, "quantity": 1}], "materials": materials, "skills": []}));
        let mut t = Tables::default();
        t.blueprints = [bp(2000, 1000, json!([{"typeID": 587, "quantity": 1}, {"typeID": 34, "quantity": 100}])), bp(691, 587, json!([{"typeID": 34, "quantity": 1000}])), bp(692, 588, json!([{"typeID": 34, "quantity": 500}]))].into();
        let mut m = Market::default();
        m.adjusted = [(34, 1.0), (587, 1000.0)].into();
        m.books = vec![[(34, vec![(5.0, 10_000_000)]), (587, vec![(9000.0, 100)])].into(); 5];
        let own = |i: i64, kind: i64| json!({"item_id": i, "type_id": kind, "location_id": 60, "quantity": -1, "runs": -1, "material_efficiency": 0, "time_efficiency": 0});
        let c = json!({"id": 1, "blueprints": [own(1, 2000), own(2, 691), own(3, 692)]});
        t.size = [(34, 0.01)].into();
        let (none, set) = (Value::Null, json!({"make": [], "purchase": [], "hidden": []}));
        let terms = Terms::plain(&t.size);
        let site = Site::new(&set, &none, None, &c);
        // 3.000 Tritanium im Materiallager
        let marks = [("h60".to_string(), depot::Mark::Material)].into();
        let depot = Depot::sort(&json!({"assets": [{"item_id": 100, "type_id": 34, "location_id": 60, "location_flag": "Hangar", "quantity": 3000}]}), &|_| false, &marks, [(587, 691), (588, 692), (1000, 2000)].into(), &|_| true);
        let run = |plan: Value, chosen: &[(i64, i64, f64)], slots: usize| {
            let chosen: Vec<Pick> = chosen.iter().map(|(b, runs, net)| Pick { extra: 0.0, entry: Entry { blueprint: *b, me: 0, te: 0, copy: false }, runs: *runs, net: Some(*net) }).collect();
            let wide = json!(joined(&plan, &chosen.iter().map(|p| (p.entry, p.runs)).collect::<Vec<_>>()));
            let works = |p: &Value, s: &Shelf| Works::new(p, s, &none, &t, &m, &terms, &depot, &site, &set, &|k| depot.have(k), true);
            let (a, b) = (Shelf::new(&c, &none, &plan, &site), Shelf::new(&c, &none, &wide, &site));
            totals(&m, &t, &terms, &depot, &works(&plan, &a), &works(&wide, &b), &b, &chosen, slots)
        };
        let near = |v: &Value, x: f64| assert!((v.as_f64().unwrap() - x).abs() < 1e-6, "{v} statt {x}");
        // 4 x 588 brauchen 2.000, 2 x 587 noch einmal 2.000 Tritanium: zusammen 4.000, 3.000 sind da, 1.000 fehlen.
        let s = run(json!([]), &[(692, 4, 4000.0), (691, 2, 9000.0)], 1);
        assert_eq!(s["materials"], json!([{"id": 34, "name": t.name(34), "need": 4000, "have": 3000, "buy": 1000, "cost": 5000.0}]));
        // Jobkosten 9,25 % vom Rechenwert 4.000 = 370. Gewinn 34.000 - 20.000 - 370
        near(&s["job"], 370.0);
        near(&s["profit"], 13630.0);
        near(&s["volume"], 10.0);
        assert_eq!((&s["jobs"], &s["time"], &s["work"]), (&json!(2), &json!(600.0), &json!(600.0)));
        // Braucht der Bauplan schon 2.500 davon, sind nur 500 frei
        let s = run(json!([{"blueprint": 692, "me": 0, "te": 0, "copy": false, "runs": 5}]), &[(691, 2, 9000.0)], 1);
        assert_eq!((&s["materials"][0]["need"], &s["materials"][0]["have"], &s["materials"][0]["buy"]), (&json!(2000), &json!(500), &json!(1500)));
        // 3 x T2: Das T1 selbst zu bauen ist billiger als 9.000, also 3.000 + 300 Tritanium und erst T1, dann T2.
        let s = run(json!([]), &[(2000, 3, 20000.0)], 4);
        assert_eq!((&s["materials"][0]["need"], &s["materials"][0]["buy"], &s["jobs"], &s["time"]), (&json!(3300), &json!(300), &json!(2), &json!(600.0)));
        // Wählt man das T1 dazu, ändert sich nichts, auch nicht am Gewinn: 60.000 - 16.500 - 9,25 % von 3.300 und 3.000
        let both = run(json!([]), &[(2000, 3, 20000.0), (691, 3, 8000.0)], 4);
        assert_eq!((&both["materials"], &both["time"], &both["jobs"]), (&s["materials"], &s["time"], &s["jobs"]));
        for x in [&s, &both] {
            near(&x["profit"], 60000.0 - 16500.0 - 0.0925 * (3300.0 + 3000.0));
        }
    }
    #[test]
    fn same_profit_as_the_suggestions() {
        let bp = json!({"time": 3600, "products": [{"typeID": 587, "quantity": 1}], "materials": [{"typeID": 34, "quantity": 1000}], "skills": []});
        let mut m = Market::default();
        m.adjusted = [(34, 1.0)].into();
        m.books = vec![[(34, vec![(5.0, 10_000_000)])].into(); 5];
        let size = HashMap::new();
        let (terms, print) = (Terms::plain(&size), Print { me: 0, te: 0, runs: None, owned: true, busy: None, place: 0, extra: 0.0, origin: Origin::Plain });
        let one = plan(&m, &bp, &print, &terms, 0, 9000.0, 1e6, None).unwrap();
        let same = batch(&m, &bp, &print, &terms, 0, 9000.0, 1e6, &[one.runs]).unwrap();
        assert_eq!((one.runs, one.profit, one.per_day), (24, same.profit, same.per_day));
    }
}
