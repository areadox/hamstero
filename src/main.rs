//! Hamstero: läuft im Hintergrund und zeigt seine Oberfläche im Browser unter http://localhost:8635.
//! Nur von diesem PC aus erreichbar. Mit `--server` läuft es als Dienst im Heimnetz, dann hinter einem Passwort.
#![recursion_limit = "256"]
#![cfg_attr(windows, windows_subsystem = "windows")]
mod backup;
mod eve;
mod industry;
mod lang;
mod ledger;
mod market;
mod platform;
mod server;
mod store;
mod world;

use eve::{err, port, Error, Eve, Res};
use server::Guard;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, process, thread, time::Duration};
use tiny_http::{Header, Method, Request, Response, Server};

/// So viele Minuten ohne offene Seite, dann beendet sich das Tool.
const IDLE: u32 = 10;
static MINUTES: AtomicU32 = AtomicU32::new(0);
/// Sammelt auch ohne offene Seite und beendet sich nicht von selbst.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// Hält Preise, Handelshistorie und Prognosen aktuell, im selben Takt wie eine offene Seite.
fn collect(eve: &Mutex<Eve>, market: &market::Shared) {
    thread::sleep(Duration::from_secs(5));
    loop {
        let mut pause = 300;
        if BACKGROUND.load(Ordering::Relaxed) {
            let mut e = eve.lock().unwrap_or_else(|e| e.into_inner());
            match market::advice(&mut e, market) {
                Ok(v) if v["state"] == "prices" => pause = 20,
                Ok(_) => {
                    let _ = market::lists::lists(&mut e, market, true, false);
                    let _ = market::sale::view(&mut e, market, false);
                    let _ = market::whole::whole(&mut e, market, &HashMap::new(), true);
                    market::trade::background(&mut e, market);
                    market::wallet::background(&e);
                    market::plex::background(&e, market);
                }
                Err(_) => pause = 120, // kein Netz oder nicht angemeldet, später noch einmal
            }
        } else {
            pause = 5;
        }
        thread::sleep(Duration::from_secs(pause));
    }
}

/// Eine Seite in der eingestellten Sprache, die englische baut `build.rs`
macro_rules! page {
    ($name:literal) => {
        if lang::english() { include_str!(concat!(env!("OUT_DIR"), "/", $name, ".en.html")) } else { include_str!(concat!($name, ".html")) }
    };
}

enum Out {
    Json(Value),
    Page,
    Html(String),
    Go(String),
    /// Antwort, die das Sitzungs-Cookie setzt oder löscht
    Cookie(String),
    /// Datei zum Herunterladen, die danach gelöscht wird
    File(std::fs::File, backup::Temp),
}

fn header(r: &Request, name: &'static str) -> String {
    r.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.to_string()).unwrap_or_default()
}

fn body(r: &mut Request) -> Res<Value> {
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(r.as_reader(), 60_000), &mut text)?;
    Ok(serde_json::from_str(&text)?)
}

fn route(r: &mut Request, eve: &Mutex<Eve>, market: &market::Shared, guard: Option<&Guard>) -> Res<Out> {
    let (host, port) = (header(r, "Host"), port());
    // Fremde Webseiten dürfen das Tool nicht ansprechen.
    match guard {
        Some(g) if !g.conf.allows(&host) => return err(403, format!("Der Name {} ist auf diesem Server nicht erlaubt. Trage ihn in {} unter NAMEN ein.",
            host.chars().filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c)).take(100).collect::<String>(), server::CONF)),
        None if host != format!("localhost:{port}") && host != format!("127.0.0.1:{port}") => return err(403, "Nicht erlaubt."),
        _ => {}
    }
    let url = r.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let q: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let lock = || eve.lock().unwrap_or_else(|e| e.into_inner());
    let post = *r.method() == Method::Post;
    let origin = header(r, "Origin");
    if !post && path == "/" {
        lock().first_language(&header(r, "Accept-Language"));
    }
    let secure = guard.is_some() && origin == format!("https://{host}");
    if post && !secure && origin != format!("http://{host}") {
        return err(403, "Nicht erlaubt.");
    }
    // Im Server-Betrieb ist ohne Anmeldung nur die Anmeldeseite erreichbar.
    if let Some(g) = guard {
        let ip = r.remote_addr().map(|a| a.ip());
        let cookies = header(r, "Cookie");
        let token = server::session(&cookies);
        let valid = g.valid(token);
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        match (post, path) {
            (false, "/api/session") => return Ok(Out::Json(json!({"ok": valid, "setup": g.code().is_some()}))),
            (false, "/callback") => return Ok(Out::Html(page!("callback").replacen("<html", "<html data-server=\"1\"", 1))),
            (true, "/api/setup") => {
                let v = body(r)?;
                return Ok(Out::Cookie(server::cookie(&g.setup(ip, &text(&v, "code"), &text(&v, "password"))?, secure)));
            }
            (true, "/api/login") => {
                let v = body(r)?;
                return Ok(Out::Cookie(server::cookie(&g.login(ip, &text(&v, "password"))?, secure)));
            }
            (false, "/") if !valid => return Ok(Out::Html(page!("login").into())),
            _ if !valid => return err(419, "Bitte melde dich wieder am Server an."),
            (true, "/api/leave") => {
                g.end(token)?;
                return Ok(Out::Cookie(server::cookie("", secure)));
            }
            (true, "/api/eve-login") => {
                let (code, state) = server::pasted(&text(&body(r)?, "address"), &lock().expected())?;
                lock().finish_login(&code, &state).map_err(|e| Error { status: 400, ..e })?;
                return Ok(Out::Json(json!({})));
            }
            (true, "/api/autologin") => {
                if g.conf.callback != eve::CALLBACK {
                    return err(400, format!("Die Callback-Adresse steht fest in {}. Dort kannst du sie ändern.", server::CONF));
                }
                // Die Herkunft ist oben geprüft: Es ist genau die erlaubte Adresse, unter der die Seite gerade offen ist.
                lock().set_auto((body(r)?["on"] == true).then(|| format!("{origin}/callback")))?;
                return Ok(Out::Json(json!({})));
            }
            (true, "/api/quit" | "/api/autostart") => return err(404, "Das gibt es auf dem Server nicht."),
            _ => {}
        }
    }
    if post {
        return match path {
            "/api/language" => {
                lock().set_language(body(r)?["lang"] == "en")?;
                Ok(Out::Json(json!({})))
            }
            "/api/ping" => {
                MINUTES.store(0, Ordering::Relaxed);
                Ok(Out::Json(json!({})))
            }
            "/api/config" => {
                let v = body(r)?;
                let id = v["client_id"].as_str().unwrap_or("").trim();
                if !(16..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                    return err(400, "Das sieht nicht nach einer Client ID aus.");
                }
                lock().set_client_id(id)?;
                Ok(Out::Json(json!({})))
            }
            "/api/settings" => {
                let v = body(r)?;
                let e = lock().detached();
                let checked = market::options::check(&e, market, &v)?;
                market::options::store(&lock(), &checked)?;
                Ok(Out::Json(json!({})))
            }
            "/api/plan" => {
                let v = body(r)?;
                market::plan::change(&mut lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/need" => {
                let v = body(r)?;
                market::need::take(&mut lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/project" => {
                let v = body(r)?;
                Ok(Out::Json(market::scratch::change(&mut lock(), &v)?))
            }
            "/api/source" => {
                let v = body(r)?;
                market::sale::choose(&mut lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/trade" => {
                let v = body(r)?;
                market::trade::save(&lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/character" => {
                let v = body(r)?;
                let (e, id) = (lock(), eve::int(&v["id"]));
                match v["do"].as_str() {
                    Some("main") => e.promote(id)?,
                    Some("remove") => {
                        e.forget(id)?;
                        market::budget::forget(&e, id)?;
                    }
                    Some("roles") => e.set_roles(id, &v["roles"])?,
                    _ => return err(400, "Das geht nicht."),
                }
                Ok(Out::Json(json!({})))
            }
            "/api/check" => {
                let v = body(r)?;
                let e = lock().detached();
                Ok(Out::Json(market::melt::check(&e, market, v["hub"].as_u64().unwrap_or(99) as usize, v["type"].as_i64().unwrap_or(0))?))
            }
            "/api/multi" => {
                let v = body(r)?;
                Ok(Out::Json(market::multi::view(&mut lock(), market, &v)?))
            }
            "/api/sold" => {
                let v = body(r)?;
                Ok(Out::Json(market::multi::done(&lock(), &v)?))
            }
            "/api/fresh" => {
                let v = body(r)?;
                let e = lock().detached();
                Ok(Out::Json(market::trade::fresh(&e, market, v["region"].as_i64().unwrap_or(0), v["type"].as_i64().unwrap_or(0))?))
            }
            "/api/import" => {
                let e = lock().detached();
                Ok(Out::Json(backup::import(&e, market, r.as_reader())?))
            }
            "/api/wallet" => {
                let v = body(r)?;
                market::wallet::change(&lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/budget" => {
                let v = body(r)?;
                market::budget::change(&lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/plex" => {
                let v = body(r)?;
                market::plex::change(&lock(), &v)?;
                Ok(Out::Json(json!({})))
            }
            "/api/logout" => {
                let (v, e) = (body(r)?, lock());
                // Käufe und Verkäufe bleiben, wenn jemand sie nicht ausdrücklich mit löschen will.
                if let Some(id) = e.card()["id"].as_i64().filter(|_| v["wipe"] == true) {
                    e.wipe(id)?;
                }
                e.logout();
                Ok(Out::Json(json!({})))
            }
            "/api/autostart" => {
                let on = body(r)?["on"] == true;
                if !platform::set_autostart(on) {
                    return err(0, "Windows hat die Einstellung nicht angenommen.");
                }
                BACKGROUND.store(on, Ordering::Relaxed);
                Ok(Out::Json(json!({ "on": on })))
            }
            "/api/quit" => {
                thread::spawn(|| {
                    thread::sleep(Duration::from_millis(500));
                    process::exit(0)
                });
                Ok(Out::Json(json!({})))
            }
            _ => err(404, "Nicht gefunden."),
        };
    }
    // Gilt für Übersicht, Vorschläge, Industrie, Planeten und Forschungsagenten. Das Station-Trading prüft seinen Charakter selbst.
    let who = q.get("who");
    match path {
        "/" => Ok(Out::Page),
        "/lizenzen" => Ok(Out::Html(include_str!("lizenzen.html").into())),
        "/api/status" => {
            let mut s = lock().status();
            s["autostart"] = json!(if guard.is_some() { None } else { platform::autostart() });
            if let Some(g) = guard {
                let auto = lock().auto();
                let locked = g.conf.callback != eve::CALLBACK;
                let direct = server::leads(if locked { &g.conf.callback } else { auto.as_deref().unwrap_or("") }, &host);
                s["auto"] = json!({"on": auto, "locked": locked, "direct": direct});
            }
            Ok(Out::Json(s))
        }
        "/api/overview" => Ok(Out::Json(lock().overview(q.contains_key("force"))?)),
        "/api/advice" => Ok(Out::Json(lock().as_who(who, |e| market::advice(e, market))?)),
        "/api/industry" => Ok(Out::Json(lock().as_who(who, industry::view)?)),
        "/api/find" => Ok(Out::Json(market::scratch::find(&mut lock(), q.get("q").map_or("", |s| s))?)),
        "/api/projects" => Ok(Out::Json(market::scratch::projects(&mut lock())?)),
        "/api/project" => {
            let id = q.get("id").and_then(|i| i.parse().ok()).unwrap_or(0);
            Ok(Out::Json(market::scratch::project(&mut lock(), market, id)?))
        }
        "/api/sources" => Ok(Out::Json(market::sale::sources(&mut lock())?)),
        "/api/worth" => Ok(Out::Json(lock().as_who(who, |e| market::worth::view(e, market))?)),
        "/api/sale" => Ok(Out::Json(lock().as_who(who, |e| if e.is_main() { market::sale::view(e, market, q.get("quick").map(|v| v.as_ref()) != Some("0")) } else {
            err(400, "Lager gibt es nur beim Hauptcharakter.")
        })?)),
        // Die Übersicht fragt mit peek, das lädt keine Verkaufszahlen nach.
        "/api/whole" => Ok(Out::Json(market::whole::whole(&mut lock(), market, &q, !q.contains_key("peek"))?)),
        "/api/need" => Ok(Out::Json(market::need::view(&mut lock(), market, &q)?)),
        "/api/melt" => Ok(Out::Json(market::melt::melt(&mut lock(), market)?)),
        "/api/planets" => Ok(Out::Json(lock().as_who(who, |e| market::planets::view(e, market, !q.contains_key("peek")))?)),
        "/api/agents" => Ok(Out::Json(lock().as_who(who, |e| market::agents::view(e, market, !q.contains_key("peek")))?)),
        "/api/trade" => Ok(Out::Json(market::trade::view(&mut lock(), market, &q)?)),
        "/api/wallet" => Ok(Out::Json(market::wallet::view(&mut lock(), market, q.contains_key("peek"))?)),
        "/api/budget" => Ok(Out::Json(market::budget::view(&mut lock())?)),
        "/api/plex" => Ok(Out::Json(market::plex::view(&mut lock(), market)?)),
        "/api/systems" => {
            let e = lock().detached();
            Ok(Out::Json(market.places.systems(&e)?))
        }
        "/api/stations" => {
            let e = lock().detached();
            Ok(Out::Json(market.places.stations(&e, q.get("system").and_then(|s| s.parse().ok()).unwrap_or(0))?))
        }
        "/api/chart" => {
            let e = lock().detached();
            let n = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
            Ok(Out::Json(market::charts::history(&e, n("hub") as usize, n("type"), n("days"))?))
        }
        "/api/sparks" => {
            let e = lock().detached();
            Ok(Out::Json(market::charts::sparks(&e, q.get("keys").map_or("", |s| s))?))
        }
        "/api/lists" => Ok(Out::Json(market::lists::lists(&mut lock(), market, q.get("deduct").is_none_or(|d| d != "0"), q.get("planets").is_some_and(|d| d == "1"))?)),
        "/api/export" => {
            let e = lock().detached();
            let (file, temp) = backup::export(&e)?;
            Ok(Out::File(file, temp))
        }
        "/login" => {
            let mut e = lock();
            // Direkt zurück geht es nur über die Adresse, unter der die Seite gerade offen ist. Sonst und auf Wunsch von Hand.
            let back = guard.filter(|g| g.conf.callback == eve::CALLBACK && !q.contains_key("manual")).and_then(|_| e.auto()).filter(|a| server::leads(a, &host));
            Ok(Out::Go(if e.client_id().is_some() { e.login_url(q.get("with").map(|s| s.as_str()).or(q.contains_key("structures").then_some("structures")), q.contains_key("side"), back)? } else { "/".into() }))
        }
        "/callback" if q.get("state").is_some_and(|s| lock().foreign(s)) => Ok(Out::Html(page!("callback").into())),
        "/callback" => {
            let done = match q.get("code") {
                Some(code) => lock().finish_login(code, q.get("state").map_or("", |s| s)),
                None => err(0, eve::refused(&q)),
            };
            Ok(Out::Go(match done {
                Ok(()) => "/".into(),
                Err(e) => format!("/?{}", url::form_urlencoded::Serializer::new(String::new()).append_pair("error", &lang::say(e.text)).finish()),
            }))
        }
        _ => err(404, "Nicht gefunden."),
    }
}

fn answer(mut r: Request, eve: &Mutex<Eve>, market: &market::Shared, guard: Option<&Guard>) {
    let h = |k: &str, v: &str| Header::from_bytes(k, v).unwrap();
    let common = || [h("Cache-Control", "no-store"), h("X-Content-Type-Options", "nosniff"), h("X-Frame-Options", "DENY"), h("Referrer-Policy", "no-referrer"), h("X-Version", env!("CARGO_PKG_VERSION"))];
    let html = || h("Content-Type", "text/html; charset=utf-8");
    let (status, body, extra) = match route(&mut r, eve, market, guard) {
        Ok(Out::File(f, temp)) => {
            let mut a = Response::from_file(f).with_header(h("Content-Type", "application/gzip"))
                .with_header(h("Content-Disposition", "attachment; filename=\"eve-handelstool-sicherung.evebackup\""));
            common().into_iter().for_each(|c| a.add_header(c));
            let _ = r.respond(a);
            drop(temp);
            return;
        }
        Ok(Out::Cookie(c)) => (200, "{}".into(), h("Set-Cookie", &c)),
        Ok(Out::Html(t)) => (200, t, html()),
        Ok(Out::Json(v)) => (200, lang::answer(v).to_string(), h("Content-Type", "application/json; charset=utf-8")),
        Ok(Out::Page) => (200, page!("index").into(), html()),
        Ok(Out::Go(to)) => (302, String::new(), h("Location", &to)),
        Err(e) => (if matches!(e.status, 400 | 401 | 403 | 404 | 419 | 429) { e.status } else { 502 },
                   json!({ "error": lang::say(e.text) }).to_string(), h("Content-Type", "application/json; charset=utf-8")),
    };
    let mut a = Response::from_string(body).with_status_code(status);
    a.add_header(extra);
    common().into_iter().for_each(|c| a.add_header(c));
    let _ = r.respond(a);
}

fn main() {
    let has = |x: &str| env::args().any(|a| a == x);
    if has("--server") {
        return serve();
    }
    let background = has("--background");
    let show = !background && !has("--no-browser");
    let home = format!("http://localhost:{}/", port());
    let server = match Server::http(("127.0.0.1", port())) {
        Ok(s) => Arc::new(s),
        Err(_) => {
            // Läuft diese Version schon, dann nur die Seite wieder öffnen.
            let running = ureq::get(format!("{home}api/status")).config().proxy(None)
                .timeout_global(Some(Duration::from_secs(3))).build().call().ok()
                .and_then(|mut r| r.body_mut().read_to_string().ok())
                .is_some_and(|t| t.contains("\"app\":\"eve-handelstool/"));
            if background {
                return; // läuft schon
            }
            if running {
                platform::open(&home);
            } else {
                platform::alert("Der Port 8635 ist belegt. Falls die alte Version noch läuft, schließe ihr schwarzes Fenster und starte das Tool neu.\n\nPort 8635 is already in use. Close the program that is using it, then start the tool again.");
            }
            return;
        }
    };
    let run = start(server, None);
    // Wer das Tool selbst startet und den Autostart eingeschaltet hat, will auch sammeln.
    BACKGROUND.store(background || platform::autostart() == Some(true), Ordering::Relaxed);
    if show {
        platform::open(&home);
    }
    thread::spawn(|| loop {
        thread::sleep(Duration::from_secs(60));
        if MINUTES.fetch_add(1, Ordering::Relaxed) >= IDLE && !BACKGROUND.load(Ordering::Relaxed) {
            process::exit(0);
        }
    });
    for w in run {
        let _ = w.join();
    }
}

/// Startet die Hintergrundarbeit und beantwortet Anfragen.
fn start(server: Arc<Server>, guard: Option<Guard>) -> Vec<thread::JoinHandle<()>> {
    let eve = Eve::new(guard.as_ref().map(|g| (g.conf.data.clone(), g.conf.callback.clone())));
    let market = market::Shared::start(&eve);
    let (eve, guard) = (Arc::new(Mutex::new(eve)), Arc::new(guard));
    {
        let (eve, market) = (eve.clone(), market.clone());
        thread::spawn(move || collect(&eve, &market));
    }
    (0..6).map(|_| {
        let (server, eve, market, guard) = (server.clone(), eve.clone(), market.clone(), guard.clone());
        thread::spawn(move || while let Ok(r) = server.recv() { answer(r, &eve, &market, guard.as_ref().as_ref()) })
    }).collect()
}

/// Dauerbetrieb als Dienst. Meldungen gehen ins Protokoll.
fn serve() {
    let stop = |text: String| -> ! {
        eprintln!("{text}");
        process::exit(1)
    };
    let conf = server::read(env::var("EVE_CONF").unwrap_or_else(|_| server::CONF.into()).as_ref()).unwrap_or_else(|e| stop(e));
    let (address, port) = (conf.address.clone(), conf.port);
    let guard = Guard::open(conf).unwrap_or_else(|e| stop(e.text));
    let ip = address.parse::<std::net::IpAddr>().unwrap_or_else(|_| stop("ADRESSE ist ungültig".into()));
    let server = Server::http((ip, port)).unwrap_or_else(|e| stop(format!("Port {port} auf {address} lässt sich nicht öffnen: {e}")));
    println!("Hamstero {} läuft auf Port {port}.", env!("CARGO_PKG_VERSION"));
    if let Some(c) = guard.code() {
        println!("Einrichtungscode: {c}");
    }
    BACKGROUND.store(true, Ordering::Relaxed);
    for w in start(Arc::new(server), Some(guard)) {
        let _ = w.join();
    }
}
