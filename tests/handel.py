"""Station-Trading und mehrere Charaktere gegen ein nachgebautes CCP.
Aufruf: python handel.py <Programm> [<älteres Programm>]. Mit älterem Programm wird auch die Übernahme seiner Anmeldung geprüft."""
import base64, gzip, json, os, shutil, subprocess, sys, tempfile, threading, time
import urllib.error, urllib.parse as U, urllib.request as R
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT, CID, MAIN, ALT, THIRD = "8637", "testclient0123456789", 42, 43, 44
NAME = {MAIN: "Haupt", ALT: "Alt Eins", THIRD: "Alt Zwei"}
JITA, NEAR, FAR = 30000142, 30000144, 30000143
HUB = 60003760
SKILLS = {MAIN: {3446: 5, 16622: 5, 16597: 5, 3443: 5}, ALT: {3446: 0, 16622: 0, 3443: 1}, THIRD: {}}
STAND = {MAIN: [(1000035, "npc_corp", 5.0), (500001, "faction", 10.0)], ALT: [], THIRD: []}
seen, dead, buys = [], set(), [0]
iso = lambda h: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 3600 * h))
names = {34: "Tritanium", 587: "Rifter", 691: "Rifter Blueprint", 3380: "Industry", 100: "Gut", 101: "Einzeln", 102: "Mond", 103: "Ruhig", 104: "Sprung", 105: "Teuer", 106: "Nachbar", 107: "Eigen", 17: "Container", 588: "Slasher", 692: "Slasher Blueprint", 70: "Rohstoff", 71: "Physik"}
TYPES = [{"typeID": i, "name": {"en": n, "de": n}, "volume": 1, "published": True, "marketGroupID": 1, "groupID": 25, "metaGroupID": 1} for i, n in names.items()]
TABLES = {
    "types": TYPES, "categories": [{"categoryID": 6, "name": {"de": "Schiff"}}], "groups": [{"groupID": 25, "categoryID": 6}],
    "typeDogma": [{"typeID": 3380, "dogmaAttributes": [{"attributeID": 275, "value": 1.0}]}],
    "typeMaterials": [{"typeID": 587, "materials": [{"materialTypeID": 34, "quantity": 9}]}],
    "blueprints": [{"blueprintTypeID": 691, "activities": {"manufacturing": {"time": 60, "materials": [{"typeID": 34, "quantity": 100}], "products": [{"typeID": 587, "quantity": 1}], "skills": []}}, "maxProductionLimit": 30},
                   {"blueprintTypeID": 692, "activities": {"manufacturing": {"time": 60, "materials": [{"typeID": 34, "quantity": 100}], "products": [{"typeID": 588, "quantity": 1}], "skills": []}}, "maxProductionLimit": 30}],
    "mapStargates": [{"stargateID": 1, "solarSystemID": JITA, "destination": {"solarSystemID": NEAR}}, {"stargateID": 2, "solarSystemID": NEAR, "destination": {"solarSystemID": JITA}},
                     {"stargateID": 3, "solarSystemID": NEAR, "destination": {"solarSystemID": FAR}}, {"stargateID": 4, "solarSystemID": FAR, "destination": {"solarSystemID": NEAR}}],
}
ORDERS, number = {}, [1000]
asked, granted, short = [[]], {}, [1200]
def order(kind, buy, price, left=1000, place=HUB, system=JITA, range="station", who=None, age=10):
    number[0] += 1
    o = {"order_id": number[0], "type_id": kind, "is_buy_order": buy, "price": price, "volume_remain": left, "volume_total": left * 2, "min_volume": 1, "location_id": place, "system_id": system,
         "range": range, "issued": iso(-age), "duration": 90}
    ORDERS[number[0]] = (o, who)
    return number[0]
def both(kind, bid, ask, left=1000):
    for i in (0, 1):
        order(kind, True, bid - i, left); order(kind, False, ask + i, left)
both(100, 1000.0, 1300.0); both(105, 50000.0, 65000.0, 20000); both(102, 1000.0, 5000.0); both(103, 1000.0, 1300.0); both(104, 1000.0, 1300.0); both(106, 1000.0, 1300.0); both(107, 1000.0, 1300.0)
order(101, True, 1000.0); order(101, True, 999.0); order(101, False, 1300.0)
order(106, True, 1100.0, place=7, system=NEAR, range="1"); order(106, True, 1200.0, place=8, system=FAR, range="1")
order(34, False, 5.0, 10**7); order(588, False, 2000.0, 500)
MINE = {"first": order(100, False, 1299.0, who=MAIN), "beaten": order(105, False, 66000.0, 100, who=MAIN), "alt": order(107, False, 1290.0, who=ALT), "behind": order(107, False, 1295.0, who=MAIN),
        "bid": order(105, True, 49000.0, 10, who=MAIN, range="5")}
AVERAGE = {100: 1150, 101: 1150, 102: 1150, 103: 1150, 104: 1150, 105: 57500, 106: 1200, 107: 1150, 588: 2000}

asks, rich, plexes, PLEX = [], [False], [0], 44992
# Wallet: Käufe, Verkäufe und Buchungen je Charakter
DEALS, BOOKS, BALANCE, PARTNER = {}, {}, {}, 987654321
def deal(who, id, kind, buy, count, price, ago, place=None):
    DEALS.setdefault(who, []).append({"transaction_id": id, "date": iso(-ago), "location_id": place or HUB, "type_id": kind, "unit_price": price, "quantity": count, "client_id": PARTNER, "is_buy": buy, "is_personal": True, "journal_ref_id": id * 10})
def book(who, id, kind, amount, ago, balance, context=None):
    BOOKS.setdefault(who, []).append({"id": id, "date": iso(-ago), "ref_type": kind, "amount": amount, "balance": balance, "description": "Handel", "first_party_id": who, "second_party_id": PARTNER, **({"context_id": context, "context_id_type": "market_transaction_id"} if context else {})})
def job(i, who, end): return {"job_id": i, "activity_id": 1, "status": "active", "blueprint_id": 7, "blueprint_type_id": 692 if who == ALT else 691, "product_type_id": 588 if who == ALT else 587, "runs": 2, "licensed_runs": 0,
    "cost": 1.0, "duration": 7200, "facility_id": HUB, "station_id": HUB, "start_date": iso(-5), "end_date": iso(end)}
def jwt(who, scopes):
    f = lambda o: base64.urlsafe_b64encode(json.dumps(o).encode()).rstrip(b"=").decode()
    return f({}) + "." + f({"iss": "https://login.eveonline.com", "aud": [CID, "EVE Online"], "sub": f"CHARACTER:EVE:{who}", "name": NAME[who], "exp": time.time() + short[0], "scp": scopes}) + ".x"
class H(BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def out(s, o, c=200, h={}):
        b = gzip.compress(o if isinstance(o, bytes) else json.dumps(o).encode())
        s.send_response(c)
        for k, v in {**h, "Content-Encoding": "gzip", "Content-Length": str(len(b))}.items(): s.send_header(k, v)
        s.end_headers(); s.wfile.write(b)
    def do_POST(s):
        b = s.rfile.read(int(s.headers["Content-Length"]))
        if "token" in s.path:
            q = dict(U.parse_qsl(b.decode()))
            if q["grant_type"] == "refresh_token":
                who = int(q["refresh_token"][1:])
                return s.out({"error": "invalid_grant"}, 400) if who in dead else s.out({"access_token": jwt(who, granted[who]), "refresh_token": q["refresh_token"]})
            who = int(q["code"]); granted[who] = asked[0]
            return s.out({"access_token": jwt(who, asked[0]), "refresh_token": f"r{who}"})
        s.out([{"id": i, "name": {HUB: "Jita 4-4"}.get(i, f"Ort {i}")} for i in json.loads(b)])
    def do_GET(s):
        p = s.path; q = dict(U.parse_qsl(U.urlsplit(p).query))
        if p.endswith(".jsonl"): return s.out("\n".join(map(json.dumps, TABLES.get(p.split("/")[-1][:-6], [{"_key": 1}]))).encode())
        if "/markets/prices" in p: return s.out([{"type_id": 34, "adjusted_price": 4.0}])
        if "/industry/systems" in p: return s.out([{"solar_system_id": JITA, "cost_indices": [{"activity": a, "cost_index": .05} for a in ("manufacturing", "copying", "invention")]}])
        if "/industry/facilities" in p: return s.out([])
        if "/markets/19000001/history" in p: return s.out([{"date": time.strftime("%Y-%m-%d", time.gmtime(time.time() - 86400 * d)), "volume": 1000000, "average": 5e6 + 1000 * (d % 7), "highest": 5.2e6, "lowest": 4.9e6, "order_count": 900} for d in range(400, 0, -1)])
        if "/markets/19000001/orders" in p: plexes[0] += 1; return s.out([o for o, _ in ORDERS.values() if o["type_id"] == PLEX])
        if "/universe/structures/" in p: return s.out({"error": "Forbidden"}, 403)
        if "/history" in p:
            k = int(q["type_id"]); asks.append((p.split("/")[2], k)); days = range(30, 0, -1) if k != 103 else (3, 2)
            return s.out([{"date": time.strftime("%Y-%m-%d", time.gmtime(time.time() - 86400 * d)), "volume": 10000, "average": AVERAGE.get(k, 1) * (2 if k == 104 and d < 7 else 1), "highest": AVERAGE.get(k, 1) * 1.2, "lowest": 1, "order_count": 50} for d in days] if "10000002" in p else [])
        if p.startswith("/markets/"):
            if "10000002" not in p: return s.out([])
            rows = [o for o, _ in ORDERS.values() if o["type_id"] != PLEX and ("type_id" not in q or o["type_id"] == int(q["type_id"])) and q["order_type"] in ("all", "buy" if o["is_buy_order"] else "sell")]
            if q["order_type"] == "buy" and "type_id" not in q:
                buys[0] += 1; n = int(q["page"]); half = len(rows) // 2
                return s.out(rows[:half] if n == 1 else rows[half:], h={"X-Pages": "2"})
            return s.out(rows)
        # Ab hier nur mit dem Token genau dieses Charakters
        t = json.loads(base64.urlsafe_b64decode(s.headers["Authorization"][7:].split(".")[1] + "=="))
        who = int(p.split("/")[2]); seen.append((who, p.split("/")[3].split("?")[0]))
        if t["sub"] != f"CHARACTER:EVE:{who}": seen.append(("fremd", p)); return s.out({"error": "falscher Token"}, 403)
        if "/skills" in p: return s.out({"skills": [{"skill_id": i, "active_skill_level": l, "skillpoints_in_skill": 1} for i, l in SKILLS[who].items()], "total_sp": 1})
        if "/standings" in p: return s.out([{"from_id": i, "from_type": k, "standing": v} for i, k, v in STAND[who]])
        if p.split("?")[0].endswith("/wallet"): return s.out(BALANCE[who], h={"Cache-Control": "private, max-age=120"})
        if "/wallet/transactions" in p:
            l = sorted((t for t in DEALS.get(who, []) if "from_id" not in q or t["transaction_id"] <= int(q["from_id"])), key=lambda t: -t["transaction_id"])
            return s.out(l[:3])
        if "/wallet/journal" in p:
            l = sorted(BOOKS.get(who, []), key=lambda t: -t["id"]); n = int(q.get("page", 1)); return s.out(l[n * 2 - 2:n * 2], h={"X-Pages": str(max(1, (len(l) + 1) // 2))})
        if "/orders/history" in p: return s.out([])
        if "/orders" in p: return s.out([{**{k: v for k, v in o.items() if k != "system_id"}, "region_id": 19000001 if o["type_id"] == PLEX else 10000002, "is_corporation": False} for o, w in ORDERS.values() if w == who])
        if "/industry/jobs" in p: return s.out([job(1, MAIN, 3)] if who == MAIN else [job(2, ALT, -1), job(3, ALT, 1)] if who == ALT else [])
        if p.endswith("/planets"): return s.out([{"planet_id": 900 + who, "solar_system_id": JITA, "planet_type": "barren", "upgrade_level": 3, "num_pins": 1, "last_update": iso(-9), "owner_id": who}] if who == ALT else [])
        if "/planets/" in p: return s.out({"pins": [{"pin_id": 1, "type_id": 1, "latitude": 0, "longitude": 0, "install_time": iso(-30), "expiry_time": iso(-2), "extractor_details": {"heads": [], "product_type_id": 70, "cycle_time": 1800, "qty_per_cycle": 9000}}], "links": [], "routes": []})
        if "/agents_research" in p: return s.out([{"agent_id": 5, "skill_type_id": 71, "started_at": iso(-99), "points_per_day": 50.0, "remainder_points": 10.0}] if who == ALT else [])
        if "/assets" in p and who == ALT and rich[0]: return s.out([{"item_id": i, "type_id": k, "quantity": n, "location_id": at, "location_type": "station", "location_flag": "Hangar", "is_singleton": False} for i, k, n, at in ((21, 100, 9, HUB), (22, 34, 1000, HUB), (23, 104, 1, HUB))])
        if "/assets" in p: return s.out([{"item_id": i, "type_id": k, "quantity": n, "location_id": HUB, "location_type": "station", "location_flag": "Hangar", "is_singleton": False} for i, k, n in ((1, 100, 7 if who == MAIN else 9), (2, 105, 3), (3, 587, 2), (4, 106, 4)) if k == 100 or who == MAIN])
        if "/blueprints" in p and who in (ALT, THIRD): return s.out([{"item_id": 50 + who, "type_id": 692, "location_id": HUB, "location_flag": "Hangar", "quantity": -1, "runs": -1, "material_efficiency": 0, "time_efficiency": 0}])
        if "/blueprints" in p and who == MAIN: return s.out([{"item_id": 50, "type_id": 691, "location_id": HUB, "location_flag": "Hangar", "quantity": -1, "runs": -1, "material_efficiency": 0, "time_efficiency": 0}])
        s.out([])

web = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=web.serve_forever, daemon=True).start()
b, d = f"http://127.0.0.1:{web.server_port}", tempfile.mkdtemp()
def run(exe, b=b):
    p = subprocess.Popen([os.path.abspath(exe), "--no-browser"], env={**{k: v for k, v in os.environ.items() if "proxy" not in k.lower()}, "EVE_SSO": b, "EVE_ESI": b, "EVE_SDE": b, "EVE_PORT": PORT, "EVE_RUNKEY": "Software\\eve-handelstool-test2", "EVE_DATA": d})
    for _ in range(80):
        try: g("/"); return p
        except OSError: time.sleep(.25)
    raise SystemExit("Das Programm startet nicht.")
class N(R.HTTPRedirectHandler):
    def redirect_request(*a): return None
web_ = R.build_opener(R.ProxyHandler({}), N); L = "http://127.0.0.1:" + PORT
def g(u, v=None):
    try: r = web_.open(R.Request(L + u, None if v is None else json.dumps(v).encode(), {"Origin": L}), timeout=60)
    except urllib.error.HTTPError as e: r = e
    return r.status, r.headers, r.read()
js = lambda u: json.loads(g(u)[2])
def login(who, path="/login"):
    q = dict(U.parse_qsl(U.urlsplit(g(path)[1]["Location"]).query)); asked[0] = q["scope"].split(" ")
    return U.unquote_plus(g(f"/callback?code={who}&state={q['state']}")[1]["Location"])
def trade(who=None, state="ready", extra=""):
    for _ in range(160):
        x = js("/api/trade?" + (f"who={who}" if who else "") + extra)
        if x.get("state") == state and not x["checking"]: return x
        time.sleep(.25)
    raise AssertionError(x)
near = lambda a, b, e=1e-6: abs(a - b) <= e * max(1, abs(b))
folder = lambda who: os.path.join(d, "charaktere", str(who))
alt_scopes = "/login?side=1&with=orders,standings,assets"

old = sys.argv[2] if len(sys.argv) > 2 else None
p = run(old or sys.argv[1])
try:
    # Anmeldung der älteren Version übernehmen
    assert g("/api/config", {"client_id": CID})[0] == 200
    assert login(MAIN, "/login?with=orders,standings") == "/"
    before = open(d + "/login.bin", "rb").read()
    if old:
        assert "characters" not in js("/api/status")
        p.terminate(); p.wait(); p = run(sys.argv[1])
    s = js("/api/status"); assert s["name"] == "Haupt" and [c["name"] for c in s["characters"]] == ["Haupt"] and s["characters"][0]["main"] and s["characters"][0]["full"], s
    assert open(d + "/login.bin", "rb").read() == before and not os.path.exists(d + "/charaktere")

    # Zwei weitere Charaktere. Der Hauptcharakter bleibt, seine Scopes auch.
    assert "ist schon dein Hauptcharakter" in login(MAIN, alt_scopes) and open(d + "/login.bin", "rb").read() == before
    assert login(ALT, alt_scopes) == "/" and set(asked[0]) == {"esi-skills.read_skills.v1", "esi-markets.read_character_orders.v1", "esi-characters.read_standings.v1", "esi-assets.read_assets.v1"}
    s = js("/api/status"); assert s["name"] == "Haupt" and "Alt Eins" in s["news"] and js("/api/status")["news"] is None
    assert login(THIRD, "/login?side=1&with=") == "/" and asked[0] == ["esi-skills.read_skills.v1"]
    s = js("/api/status"); assert [(c["name"], c["main"], c["orders"]) for c in s["characters"]] == [("Haupt", True, True), ("Alt Eins", False, True), ("Alt Zwei", False, False)], s
    raw = open(folder(ALT) + "/login.bin", "rb").read()
    if os.name == "nt": assert b"Alt Eins" not in raw and b"r43" not in raw
    else: assert os.stat(folder(ALT) + "/login.bin").st_mode & 0o77 == 0

    # Gebühren: jeder Charakter mit seinen Skills und Standings
    x = trade(MAIN); m = x["fees"]; assert near(m["broker"], .03 - .015 - .003 - .001) and near(m["sales"], .075 * .45) and near(m["relist"], .2), m
    y = trade(ALT); a = y["fees"]; assert near(a["broker"], .03) and near(a["sales"], .075) and near(a["relist"], .5), a
    # Maklergebühr von Hand gilt nur für den Hauptcharakter und nur am eingetragenen Hub
    assert g("/api/settings", {"brokers": [2, None, None, None, None]})[0] == 200 and near(trade(MAIN)["fees"]["broker"], .02) and near(trade(ALT)["fees"]["broker"], .03)
    assert g("/api/settings", {"reset": "sell"})[0] == 200 and near(trade(MAIN)["fees"]["broker"], m["broker"])
    assert not trade(THIRD)["known"]["standings"]
    rows = lambda x: {r["id"]: r for r in x["rows"]}
    X, Y = rows(trade(MAIN, extra="&all=1")), rows(trade(ALT, extra="&all=1"))
    r = Y[100]; assert (r["buy"], r["sell"], r["rivals"]) == (1001.0, 1299.0, [2, 2]), r
    def check(r, f, changes=2):
        n, B, S = r["count"], r["buy"] * r["count"], r["sell"] * r["count"]
        step = lambda p: 10 ** (len(str(int(p))) - 4) if p >= 1000 else .01
        relist = lambda new, old: max(100, f["relist"] * f["broker"] * new + f["broker"] * max(new - old, 0))
        want = S - B - max(100, f["broker"] * B) - max(100, f["broker"] * S) - f["sales"] * S - changes * (relist(B, B - step(r["buy"]) * n) + relist(S, S))
        assert near(r["round"], want), (r, want); assert near(r["profit"], want / n) and near(r["margin"], want / B)
    for k in (100, 105, 106): check(X[k], m); check(Y[k], a)
    assert X[106]["profit"] > Y[106]["profit"]
    # Halber Handel je Seite, davon 10 % Marktanteil
    assert near(Y[107]["per_day"], 10000 * .5 * .1) and near(Y[107]["volume"], 10000)
    # Reichweite: eine Order aus einem Sprung Entfernung gilt, eine aus zwei Sprüngen nicht
    assert Y[106]["bid"] == 1100.0, Y[106]
    why = {k: " ".join(r["why"]) for k, r in Y.items()}
    assert "einzelnen Order" in why[101] and "über dem Üblichen" in why[102] and "von 30 Tagen" in why[103] and "Preis zuletzt" in why[104], why
    top = {r["id"] for r in y["top"]}; assert top and not top & {101, 102, 103, 104, 107} and 100 in top, top  # 107 läuft dort schon
    assert X[100]["stock"] == 7 and Y[100]["stock"] == 9 and X[100]["running"] and not Y[100]["running"]
    assert {r["id"] for r in trade(ALT, extra="&all=1&only=einzeln")["rows"]} == {101} and {r["id"] for r in trade(ALT, extra="&q=nachb")["rows"]} == {106}

    # Zum Kopieren: eine Stufe besser als die beste fremde Order, beim eigenen Charakter vorn derselbe Preis
    c = Y[100]["tips"]; assert (c["buy"]["price"], c["buy"]["own"], c["sell"]["price"], c["sell"]["own"]) == (1001.0, None, 1299.0, "Haupt"), c
    c = Y[107]["tips"]["sell"]; assert (c["price"], c["own"]) == (1290.0, "Alt Eins"), c
    c = Y[105]["tips"]; assert (c["buy"]["price"], c["sell"]["price"], c["sell"]["warn"]) == (50010.0, 64990.0, []), c
    # Verkauf: Handelsware ist, wofür der Charakter hier eine Order hat. Eigene Produkte und Ware unklarer Herkunft stehen getrennt.
    z = trade(MAIN); W = {r["id"]: r for r in z["ready"]}
    assert set(W) == {100, 105} and [r["id"] for r in z["other"]] == [106] and z["others"] == 1 and [(r["id"], r["count"]) for r in z["made"]] == [(587, 2)] and z["stock_known"], z["ready"]
    w = W[105]; net = 64990 * 3 * (1 - m["sales"]) - max(100, m["broker"] * 64990 * 3)
    assert (w["count"], w["price"], w["paid"], w["selling"]) == (3, 64990.0, 49000.0, 100) and near(w["net"], net) and near(w["gain"], net - 49000 * 3 - max(100, m["broker"] * 49000 * 3)) and w["warn"] == [], w
    w = W[100]; assert (w["price"], w["own"], w["paid"], w["gain"]) == (1299.0, "Haupt", None, None), w
    z = trade(ALT); assert z["ready"] == z["made"] == [] and [(r["id"], r["count"]) for r in z["other"]] == [(100, 9)], z["ready"]
    assert not trade(THIRD)["stock_known"]
    # Eine erfüllte Kauforder nennt CCP nicht mehr, der Einkaufspreis bleibt bekannt
    def again(who):
        f = (d if who == MAIN else folder(who)) + "/orders.json"; k = json.load(open(f)); k["asked"] = 0; json.dump(k, open(f, "w"))
    gone_ = ORDERS.pop(MINE["bid"]), ORDERS.pop(MINE["beaten"]); again(MAIN); z = trade(MAIN)
    assert [o["type"] for c in z["people"] if c["main"] for o in c["rows"]].count(105) == 0 and {r["id"]: r["paid"] for r in z["ready"]} == {100: None, 105: 49000.0}, z["ready"]
    ORDERS[MINE["bid"]], ORDERS[MINE["beaten"]] = gone_; ORDERS[MINE["bid"]][0]["price"] = 70000.0; again(MAIN); w = {r["id"]: r for r in trade(MAIN)["ready"]}[105]
    assert w["paid"] == 70000 and w["gain"] < 0 and w["warn"][0].startswith("Verlust"), w
    ORDERS[MINE["bid"]][0]["price"] = 49000.0; again(MAIN)
    # Mehrere verkaufen: zwei Charaktere mit eigenen Gebühren, Plätzen und Beständen
    def multi(*l, **k): c, _, r = g("/api/multi", {"items": l, **k}); assert c == 200, r; return json.loads(r)
    pick = lambda who, k, n=None, **z: {"who": who, "id": k, "hub": 0, "count": n, "trade": 0, **z}
    trade(MAIN); x = multi(pick(MAIN, 105), pick(ALT, 100, 50), pick(MAIN, 100, 2), pick(MAIN, 105, 1), load=True); A, B, C = x["items"]
    assert (A["free"], A["count"], A["order"]["price"], A["paid"], A["fixed"]) == (3, 3, 64990.0, True, False) and near(A["order"]["net"], net) and near(A["order"]["gain"], net - 49000 * 3 * (1 + m["broker"])), A
    assert (A["quick"]["count"], A["quick"]["price"]) == (3, 50000.0) and near(A["quick"]["net"], 150000 * (1 - m["sales"])), A
    assert (B["free"], B["count"], B["order"]["price"], B["order"]["own"], B["cost"], B["fixed"]) == (9, 9, 1299.0, "Haupt", None, True) and near(B["order"]["net"], 11691 * (1 - a["sales"] - a["broker"])) and near(B["quick"]["net"], 9000 * (1 - a["sales"])), B
    assert (C["free"], C["count"]) == (7, 2) and near(C["order"]["fees"], 2598 * m["sales"] + 100), C
    assert x["state"] == "ready" and {c["id"]: c["free"] for c in x["people"]} == {MAIN: 21, ALT: 8}, x
    # Dasselbe Item aus zwei Quellen zählt einmal
    assert [multi(pick(MAIN, 106, **k))["items"][0]["free"] for k in ({}, {"listed": True}, {"listed": True, "trade": None})] == [4, 4, 4]
    n = json.loads(g("/api/sold", {"who": ALT, "type": 100, "hub": 0, "count": 4})[2])["n"]; assert [r["count"] for r in trade(ALT)["other"]] == [5] and multi(pick(ALT, 100))["items"][0]["count"] == 5
    assert {r["id"]: r["count"] for r in trade(MAIN)["ready"]}[100] == 7 and os.path.exists(folder(ALT) + "/sold.json") and not os.path.exists(d + "/sold.json")
    assert g("/api/sold", {"who": ALT, "back": n})[0] == 200 and [r["count"] for r in trade(ALT)["other"]] == [9]
    # Die Übersicht fragt nur mit, wenn der Handel in den letzten sieben Tagen offen war
    assert trade(extra="&dash=1")["people"]
    # Warnung vor Verlust
    assert g("/api/trade", {"who": ALT, "changes": 50})[0] == 200
    c = rows(trade(ALT, extra="&all=1"))[100]; assert c["profit"] <= 0 and all(c["tips"][k]["warn"][0].startswith("Verlust") for k in ("buy", "sell")), c
    assert g("/api/trade", {"who": ALT, "changes": 2})[0] == 200
    # Ein Item neu laden, höchstens so oft, wie CCP neue Daten hat
    fresh = lambda **k: (lambda r: (r[0], json.loads(r[2])))(g("/api/fresh", k))
    assert fresh()[0] == fresh(region=1, type=34)[0] == fresh(region=10000002)[0] == 400
    code, z = fresh(region=10000002, type=102); assert code == 200 and z["again"] and near(z["next"], z["time"] + 300)
    n = order(102, False, 4000.0); assert not fresh(region=10000002, type=102)[1]["again"] and rows(trade(ALT, extra="&all=1"))[102]["ask"] == 5000.0
    del ORDERS[n]

    # Kapital: nie mehr als der Anteil je Item und zusammen nie mehr als vorhanden
    # Das „freie Kapital“ aus 0.24 wird zum Handelskontingent dieses Charakters.
    assert trade(ALT)["budget"] is None and js("/api/budget")["pools"] == [] and js("/api/budget")["mode"] == "all"
    path = folder(ALT) + "/trade.json"; v = json.load(open(path)); v["capital"] = 5e6; json.dump(v, open(path, "w")); assert g("/api/trade", {"who": ALT, "part": 20})[0] == 200
    bud = lambda **v: g("/api/budget", v)[0]; y = js("/api/budget"); assert (y["mode"], y["each"], y["all"]) == ("each", {str(ALT): 5e6}, None) and [(p_["who"], p_["free"], p_["over"]) for p_ in y["pools"]] == [(ALT, 5e6, 0)], y
    x = trade(ALT); assert x["budget"] == {"total": 5e6, "free": 5e6} and x["top"] and all(r["need"] <= 1e6 for r in x["top"]) and x["used"] <= 5e6 and near(x["used"], sum(r["need"] for r in x["top"]))
    # Vorgemerkt: einmal je Item, die Vorschläge bleiben dabei stehen, frei wird weniger
    t0 = x["top"][0]; h = {"do": "hold", "who": ALT, "type": t0["id"], "hub": 0, "price": t0["tips"]["buy"]["price"], "count": t0["count"]}; assert bud(**h) == bud(**h) == 200
    y = js("/api/budget")["pools"][0]; assert near(y["wait"], h["price"] * h["count"]) and near(y["free"], 5e6 - y["wait"]), y
    x2 = trade(ALT); assert [r["id"] for r in x2["top"]] == [r["id"] for r in x["top"]] and x2["budget"]["free"] == 5e6, x2["budget"]
    assert bud(**{**h, "do": "drop"}) == 200 and js("/api/budget")["pools"][0]["free"] == 5e6
    assert bud(do="set", each={str(ALT): 1000}) == 200 and trade(ALT)["top"] == [] and bud(do="set", each={str(ALT): None}) == 200 and trade(ALT)["budget"] is None and trade(ALT)["top"]
    assert [bud(do="set", each={"99": 5}), bud(do="set", all=-1), bud(do="set", plex="x"), bud(do="set", mode="x"), bud(do="hold", who=ALT, type=100, hub=0, price=0, count=1), bud(do="hold", who=ALT, type=100, hub=9, price=1, count=1), bud(do="weg")] == [400] * 7 and bud(do="set", mode="all") == 200
    for bad in ({"hub": 9}, {"hub": "x"}, {"part": 0}, {"changes": 99}): assert g("/api/trade", {"who": ALT, **bad})[0] == 400, bad
    assert g("/api/trade", {"who": 99, "hub": 1})[0] == 400
    # Hub und Kapital gelten je Charakter
    assert g("/api/trade", {"who": ALT, "hub": 1})[0] == 200
    assert js(f"/api/trade?who={ALT}")["hub"] == "Amarr" and js(f"/api/trade?who={MAIN}")["hub"] == "Jita"
    assert g("/api/trade", {"who": ALT, "hub": 0})[0] == 200

    # Halbe Gebühren in Amarr, auch beim Ändern einer Order
    assert g("/api/settings", {"amarr_deal": True, "amarr_until": "2099-01-01"})[0] == 200 and g("/api/trade", {"who": ALT, "hub": 1})[0] == 200
    f = js(f"/api/trade?who={ALT}")["fees"]; assert near(f["broker"], .015) and near(f["sales"], .0375) and near(f["relist"], .5) and f["deal"] == "2099-01-01" and trade(MAIN)["fees"] == m, f
    assert g("/api/settings", {"amarr_until": "2026-01-01"})[0] == 200 and near(js(f"/api/trade?who={ALT}")["fees"]["sales"], .075) and g("/api/trade", {"who": ALT, "hub": 0})[0] == 200
    # Eigene Orders: vorn, unterboten, und ein eigener Alt ist keine Konkurrenz
    x = trade(MAIN); P = {c["name"]: c for c in x["people"]}; O = {o["id"]: o for o in P["Haupt"]["rows"]}
    o = O[MINE["first"]]; assert o["state"] == "first" and o["advice"] == "leave", o
    o = O[MINE["beaten"]]; assert o["state"] == "beaten" and o["best"] == 65000.0 and o["new"] == 64990.0 and o["advice"] == "fix" and o["orders"] == 2, o
    f = m; cost = f["relist"] * f["broker"] * 64990 * 100; assert near(o["cost"], cost)
    base = 49000 * (1 + f["broker"]); assert near(o["gain"], (66000 * (1 - f["sales"]) - base) * 100) and near(o["after"], (64990 * (1 - f["sales"]) - base) * 100 - cost), o
    assert o["paid"] == 49000 and O[MINE["first"]]["paid"] is None
    o = O[MINE["behind"]]; assert o["state"] == "own" and o["by"] == "Alt Eins" and o["advice"] == "leave", o
    o = O[MINE["bid"]]; assert o["state"] == "beaten" and o["best"] == 50000.0 and o["new"] == 50010.0, o
    assert near(o["gain"], (64990 * (1 - f["broker"] - f["sales"]) - 49000) * 10), o
    assert P["Haupt"]["escrow"] == 490000 and P["Haupt"]["slots"] == 25 and P["Haupt"]["free"] == 21 and P["Alt Eins"]["slots"] == 9 and P["Alt Eins"]["free"] == 8
    assert P["Alt Eins"]["goods"] == 1290 * 1000 and not P["Alt Zwei"]["known"] and P["Haupt"]["next"] > time.time()
    assert not [z for z in seen if z[0] == "fremd"] and (THIRD, "orders") not in seen and (THIRD, "standings") not in seen
    # Eigenes Produkt ohne bekannten Einkauf: 100 Tritanium zu 5 und 400 * 7,25 % Jobkosten als Vergleich, hier ein Verlust
    n = order(587, False, 400.0, 10, who=ALT); again(ALT); x = trade(MAIN); o = {o["id"]: o for c in x["people"] for o in c["rows"]}[n]; b = o["build"]
    assert o["paid"] is None and near(b["unit"], 529) and near(b["gain"], (400 * (1 - a["broker"] - a["sales"]) - 529) * 10) and "build" not in O[MINE["beaten"]] and O[MINE["first"]]["build"] is None, b
    del ORDERS[n]; again(ALT); trade(MAIN)
    n = buys[0]; trade(MAIN); assert buys[0] == n, "Kauforders werden zu oft geladen"
    if shutil.which("node"):
        fix = {"/api/status": js("/api/status"), "/api/overview": js("/api/overview"), "/api/advice": js("/api/advice"), "/api/trade": trade(MAIN, extra="&all=1"), "/api/trade?dash=1": trade(MAIN),
               "POST /api/multi": multi(pick(MAIN, 105), pick(ALT, 100), pick(MAIN, 100, 2), {"who": MAIN, "id": 587, "hub": 1, "listed": True})}
        json.dump(fix, open(d + "/handel.json", "w")); subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "handel.js"), d + "/handel.json"], check=True)

    # Rolle tauschen: Der Alt hat zu wenige Zugriffe, mit neuer Anmeldung wird er Hauptcharakter und der alte bleibt
    assert g("/api/character", {"id": ALT, "do": "main"})[0] == 400 and js("/api/status")["name"] == "Haupt"
    assert login(ALT, "/login?with=orders,standings") == "/"
    s = js("/api/status"); assert [(c["name"], c["main"]) for c in s["characters"]] == [("Alt Eins", True), ("Alt Zwei", False), ("Haupt", False)] and js("/api/overview")["name"] == "Alt Eins", s
    assert os.path.exists(folder(MAIN) + "/login.bin") and not os.path.exists(folder(ALT))
    assert g("/api/character", {"id": MAIN, "do": "main"})[0] == 200 and js("/api/status")["name"] == "Haupt" and js("/api/overview")["name"] == "Haupt"
    assert near(trade(MAIN)["fees"]["broker"], .011) and near(trade(ALT)["fees"]["broker"], .03)

    # Übersicht je Charakter: jeder mit seinen Daten, seinen Rechten und seinem Bestand
    def of(path, who=None, state=None):
        for _ in range(160):
            c, _, r = g(f"/api/{path}" + (f"?who={who}" if who is not None else "")); x = json.loads(r)
            if state is None or x.get("state") == state: return c, x
            time.sleep(.25)
        raise AssertionError(x)
    VIEWS = ("advice", "industry", "planets", "agents", "worth", "sale")
    for v in VIEWS:
        for bad in (99, "x", "", "-1", "42%2F..", "0"): assert of(v, bad)[0] == 400, (v, bad)
    rich[0] = True; assert login(ALT, alt_scopes) == "/"
    for v in ("advice", "industry", "planets", "agents"): assert of(v, ALT) == (200, of(v, ALT)[1]) and of(v, ALT)[1]["allowed"] is False, v
    for v in VIEWS[:5]: assert of(v, THIRD)[0] == 200 and of(v, THIRD)[1]["allowed"] is False, v
    assert of("sale", ALT)[0] == 400 and of("sale", MAIN)[0] == 200 and "Lager" in of("sale", ALT)[1]["error"]
    # 9 und 1 Stück zu 1150, denn höchstens zählt der übliche Preis, dazu 1000 Tritanium zu 5
    w = of("worth", ALT, "ready")[1]; assert w["allowed"] and w["items"] == 3 and near(w["value"], 9 * 1150 + 5000 + 1150) and w["unknown"] == 0, w
    assert not [z for z in seen if z[0] == "fremd"] and (THIRD, "assets") not in seen and (THIRD, "industry") not in seen and (ALT, "planets") not in seen
    full = "/login?side=1&with=orders,standings,assets,blueprints,jobs,planets,agents"
    assert login(ALT, full) == "/" and len(asked[0]) == 8 and "esi-universe.read_structures.v1" not in asked[0]
    m0 = of("advice", None, "ready")[1]; n = len(asks); x = of("advice", ALT, "ready")[1]
    r = {r["id"]: r for r in x["rows"]}; assert set(r) == {588} and r[588]["runs"] == 10 and r[588]["materials"][0]["free"] == 1000 and x["top"][0]["id"] == 588 and x["checked"] == 1, x
    m1 = of("advice", None, "ready")[1]; assert m1["checked"] == m0["checked"] == 1 and [r["id"] for r in m1["rows"]] == [r["id"] for r in m0["rows"]] and 588 not in [r["id"] for r in m1["rows"]], m1["rows"]
    assert of("advice", MAIN, "ready")[1]["checked"] == 1
    # Dasselbe Item bei einem dritten Charakter: Preise, Historie und Prognosen gibt es nur einmal
    assert login(THIRD, full.replace(",planets,agents", "")) == "/"; n = len(asks); y = of("advice", THIRD, "ready")[1]
    assert not y["rows"] and y["short"][0]["id"] == 588 and y["short"][0]["materials"][0]["have"] == 0, y
    assert len(asks) == n and len([z for z in asks if z == ("10000002", 588)]) == 1, asks[n:]
    for w_ in (None, ALT, THIRD): of("advice", w_)
    time.sleep(3); import sqlite3; db = sqlite3.connect(d + "/markt.db"); rows = db.execute("SELECT hub, count(*) FROM forecast WHERE type_id=588 GROUP BY hub").fetchall(); db.close()
    assert rows == [(0, 1)], rows
    # Bauplan des Hauptcharakters: verbraucht nichts beim Alt
    assert g("/api/plan", {"blueprint": 691, "me": 0, "te": 0, "copy": False, "runs": 9})[0] == 200
    assert {r["id"]: r["runs"] for r in of("advice", ALT)[1]["rows"]} == {588: 10}; assert g("/api/plan", {"blueprint": 691, "me": 0, "te": 0, "copy": False, "runs": 0})[0] == 200
    i = of("industry", ALT)[1]; assert sorted((o["id"], o["state"]) for o in i["open"]) == [(2, "ready"), (3, "running")] and [o["id"] for o in of("industry")[1]["open"]] == [1] and of("industry", THIRD)[1]["open"] == []
    c = of("planets", ALT)[1]; assert len(c["colonies"]) == 1 and not c["colonies"][0]["programs"][0]["running"] and of("planets")[1]["allowed"] is False
    a_ = of("agents", ALT)[1]; assert [r["id"] for r in a_["rows"]] == [5] and of("agents")[1]["allowed"] is False
    assert not [z for z in seen if z[0] == "fremd"], seen
    # Abgelaufen: 403 statt 401, sonst hielte sich die Oberfläche für abgemeldet. Die anderen laufen weiter.
    dead.add(THIRD); short[0] = 5; login(THIRD, full); short[0] = 1200; c, x = of("industry", THIRD); assert c == 403 and "Alt Zwei" in x["error"], (c, x)
    assert of("industry", THIRD)[0] == 403 and of("worth", THIRD)[0] == 403 and of("industry", ALT)[0] == 200 and js("/api/status")["name"] == "Haupt"
    assert [(c["name"], c["expired"]) for c in js("/api/status")["characters"]] == [("Haupt", False), ("Alt Eins", False), ("Alt Zwei", True)]
    if shutil.which("node"):
        fix = {f"/api/{v}": js(f"/api/{v}") for v in ("status", "overview", "advice", "industry", "planets", "agents", "sale", "lists", "projects", "whole")}
        fix.update({f"/api/{v}?who={w}{z}": js(f"/api/{v}?who={w}") for v in VIEWS[:5] for w in (MAIN, ALT) for z in ("", "&peek=1")}); fix["/api/trade"] = trade(MAIN); fix["/api/systems"] = js("/api/systems"); fix["/api/sparks"] = {}; fix["/api/stations"] = []
        json.dump(fix, open(d + "/handel.json", "w")); subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "charaktere.js"), d + "/handel.json"], check=True)
    dead.discard(THIRD); assert login(THIRD, "/login?side=1&with=") == "/"; print("Übersicht je Charakter stimmt")

    # Rollen: nur Einstellungen, geprüft und je Charakter gespeichert
    role = lambda who, l: g("/api/character", {"id": who, "do": "roles", "roles": l})[0]
    roles = lambda: {c["id"]: c["roles"] for c in js("/api/status")["characters"]}
    assert roles() == {MAIN: [], ALT: [], THIRD: []} and not os.path.exists(d + "/roles.json")
    for bad in (["fliegen"], ["build", "x"], "build", None, {}, [1], [["build"]]): assert role(ALT, bad) == 400, bad
    for who in (99, None, "42/../x"): assert role(who, ["build"]) == 400, who
    assert roles() == {MAIN: [], ALT: [], THIRD: []}
    before = trade(MAIN)
    assert role(ALT, ["research", "build", "build"]) == 200 and role(MAIN, ["trade"]) == 200 and role(THIRD, ["planets"]) == 200
    assert roles() == {MAIN: ["trade"], ALT: ["build", "research"], THIRD: ["planets"]}
    # Ohne Handelsrolle bleibt die Order des Alts eine eigene, sie wird nie unterboten
    now_ = trade(MAIN); o = {o["id"]: o for c in now_["people"] for o in c["rows"]}
    assert o[MINE["behind"]]["state"] == "own" and o[MINE["behind"]]["by"] == "Alt Eins" and o[MINE["behind"]]["advice"] == "leave"
    assert [r["id"] for r in now_["top"]] == [r["id"] for r in before["top"]] and next(c for c in now_["people"] if c["id"] == ALT)["roles"] == ["build", "research"]
    # Sicherung: Rollen sind dabei, alte Sicherungen ohne Rollen ändern nichts daran
    raw = g("/api/export")[2]; import zlib; plain_ = gzip.decompress(raw); magic, head, rest = plain_.split(b"\n", 2); h = json.loads(head)
    assert h["roles"] == {str(MAIN): ["trade"], str(ALT): ["build", "research"], str(THIRD): ["planets"]}, h["roles"]
    def back(change):
        x = dict(h); x["db"] = x["wallet"] = 0; change(x)
        r = web_.open(R.Request(L + "/api/import", gzip.compress(magic + b"\n" + json.dumps(x).encode() + b"\n"), {"Origin": L}), timeout=60); return r.status
    assert back(lambda x: x.pop("roles")) == 200 and roles()[ALT] == ["build", "research"]
    assert back(lambda x: x.update(roles={str(ALT): ["trade", "fliegen"]})) == 200 and roles() == {MAIN: [], ALT: ["trade"], THIRD: []}
    # Weitergabe der Hauptrolle ändert keine Rollen
    assert role(MAIN, ["build"]) == 200 and g("/api/character", {"id": ALT, "do": "main"})[0] == 200 and roles() == {ALT: ["trade"], MAIN: ["build"], THIRD: []}
    assert g("/api/character", {"id": MAIN, "do": "main"})[0] == 200 and roles() == {MAIN: ["build"], ALT: ["trade"], THIRD: []}
    if shutil.which("node"): subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "rollen.js"), d + "/handel.json"], check=True)
    print("Rollen stimmen")

    # Wallet: ohne Zugriff nur die Orders, danach Käufe, Verkäufe, echte Einkaufspreise und Meldungen
    who_ = lambda x, w: next(p for p in x["people"] if p["id"] == w)
    x = js("/api/wallet"); assert not who_(x, ALT)["wallet"] and "sums" not in who_(x, ALT) and x["notes"] == [], x
    rich[0] = False
    # 30 Stück 100 gekauft, 5 davon verkauft: Es kosten die ältesten. Verkauf von 101 ohne bekannten Kauf.
    deal(ALT, 1, 100, True, 20, 1000.0, 5); deal(ALT, 2, 100, True, 10, 1100.0, 4); deal(ALT, 3, 100, False, 5, 1300.0, 3); deal(ALT, 4, 101, False, 2, 1300.0, 2); deal(ALT, 5, 34, True, 7, 5.0, 1.5); deal(ALT, 6, 34, True, 1, 5.0, 1.4); deal(ALT, 7, 34, True, 1, 5.0, 1.3)
    book(ALT, 1, "brokers_fee", -300.0, 50, 90000.0); book(ALT, 2, "transaction_tax", -487.5, 3, 95000.0, 3); book(ALT, 3, "bounty_prizes", 1000.0, 2.5, 96000.0); BALANCE[ALT] = 123456.78; BALANCE[MAIN] = 5.0
    # 3 zu 100 gehört auch dem Hauptcharakter: gleiche Nummer, anderes Wallet
    deal(MAIN, 3, 100, True, 5, 1300.0, 3)
    assert login(ALT, alt_scopes + ",wallet") == "/" and "esi-wallet.read_character_wallet.v1" in asked[0]
    x = js("/api/wallet"); a = who_(x, ALT); assert a["wallet"] and a["balance"] == 123456.78 and len(a["rows"]) == 7 and a["error"] is None, a
    r = {r["id"]: r for r in a["rows"]}; assert (r[3]["known"], r[3]["cost"], r[3]["tax"], r[3]["sure"], r[3]["fee"], r[3]["gain"]) == (5, 5000.0, 487.5, True, None, 1012.5), r[3]
    assert r[4]["gain"] is None and near(r[4]["tax"], 2600 * .075) and r[4]["sure"] is False and r[4]["known"] == 0, r[4]
    t = a["sums"][2]; assert (t["income"], t["spent"], t["tax"], t["broker"], t["other"], t["gain"], t["known"], t["unknown"]) == (9100.0, 31045.0, 487.5, 300.0, 1000.0, 1012.5, 5, 2) and a["days"][-1][1] == 123456.78, t
    assert [(n["kind"], n["read"], n["who"]) for n in x["notes"] if not n["read"]] == [("first", False, ALT)] and a["unread"] == 1 and x["notes"][0]["sales"] == [2, 9100.0], x["notes"]
    # Noch 9 Stück da: Das sind die neuesten Einkäufe zu 1100
    y = trade(ALT); w = {r["id"]: r for r in y["ready"]}[100]; assert w["paid"] == 1100.0 and w["source"] == {"from": "wallet", "price": 1100.0, "known": 9, "have": 9, "name": None}, w
    assert near(w["gain"], w["net"] - 1100 * w["count"] - max(100, .03 * 1100 * w["count"])), w
    # Aus der Order erkannt, dann vom Wallet in zwei Teilen bestätigt: eine Meldung
    def later(who, *files):
        for f, key in files:
            path = (folder(who) if who != MAIN else d) + "/" + f; v = json.load(open(path))
            if f == "orders.json": v["asked"] = 0
            else: v["next"] = {}
            json.dump(v, open(path, "w"))
    new = lambda: [n for n in js("/api/wallet?peek=1")["notes"] if n["who"] == ALT and not n["read"]]
    assert g("/api/wallet", {"do": "read", "who": ALT})[0] == 200 and new() == []
    time.sleep(1.1); ORDERS[MINE["alt"]][0]["volume_remain"] -= 40; later(ALT, ("orders.json", 0)); n = new()
    assert [(z["kind"], z["type"], z["count"], z["open"], z["value"], z["hub"]) for z in n] == [("sale", 107, 40, 40, 51600.0, 0)], n
    deal(ALT, 8, 107, False, 25, 1290.0, 0); deal(ALT, 9, 107, False, 15, 1290.0, 0); later(ALT, ("wallet.json", 0)); m = new()
    assert [(z["id"], z["count"], z["open"], z["deals"], z["gain"]) for z in m] == [(n[0]["id"], 40, 0, 2, None)], m
    # Verkauf mit Verlust. Ein zweiter Abruf ändert nichts.
    deal(ALT, 10, 100, False, 4, 900.0, 0); later(ALT, ("wallet.json", 0)); m = new(); z = next(z for z in m if z["type"] == 100); assert z["loss"] and near(z["gain"], 3600 * .925 - 4000), z
    later(ALT, ("wallet.json", 0)); assert new() == m and len(who_(js("/api/wallet"), ALT)["rows"]) == 10
    if shutil.which("node"):
        fix = json.load(open(d + "/handel.json")); fix["/api/wallet"] = js("/api/wallet"); fix["/api/wallet?peek=1"] = js("/api/wallet?peek=1"); fix["/api/status"] = js("/api/status"); fix["/api/trade"] = trade(ALT)
        json.dump(fix, open(d + "/handel.json", "w")); subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "wallet.js"), d + "/handel.json"], check=True)
    # Handelspartner stehen nirgends, auch nicht in der Sicherung
    raw = g("/api/export")[2]; plain_ = gzip.decompress(raw)
    for blob in [plain_] + [open(os.path.join(r_, f), "rb").read() for r_, _, fs in os.walk(d) for f in fs if "wallet" in f]: assert str(PARTNER).encode() not in blob and PARTNER.to_bytes(4, "big") not in blob
    if os.name != "nt": assert os.stat(d + "/wallet.db").st_mode & 0o77 == 0
    # Löschen, aus der Sicherung zurückholen, eine Sicherung ohne Wallet ändert nichts
    keep_ = json.load(open(folder(ALT) + "/wallet.json")); assert g("/api/wallet", {"do": "wipe", "who": ALT})[0] == 200 and g("/api/wallet", {"do": "wipe"})[0] == 400 and g("/api/wallet", {"do": "wipe", "who": 99})[0] == 400
    assert js("/api/wallet")["notes"] == [] and "rows" in who_(js("/api/wallet"), ALT) and who_(js("/api/wallet"), ALT)["rows"] == [] and not who_(js("/api/wallet"), ALT)["stored"]
    r = web_.open(R.Request(L + "/api/import", raw, {"Origin": L}), timeout=60); assert json.loads(r.read())["wallet"] == 10 and len(who_(js("/api/wallet"), ALT)["rows"]) == 10
    head = json.loads(plain_.split(b"\n", 2)[1]); assert head["wallet"] > 0; assert back(lambda x: (x.pop("wallet"), x.pop("roles"))) == 200 and len(who_(js("/api/wallet"), ALT)["rows"]) == 10
    print("Wallet stimmt")

    # PLEX: eigene Region, Bestand aus dem Wallet, Mindestbestand und Grenzen
    px = lambda **v: g("/api/plex", v)[0]; y = js("/api/plex"); assert y["stock"] is None and y["bid"] is None and y["ask"] is None and y["tips"] == {"buy": None, "sell": None} and y["orders"] == [] and y["region"] == 19000001, y
    assert y["position"]["test"]["sound"] is False and len(y["days"]) >= 390 and [(m["id"], m["lacks"]) for m in y["missing"]] == [(MAIN, ["wallet"]), (THIRD, ["wallet", "orders", "assets"])], y["missing"]
    # Eine Struktur ohne Zugang hat die beste Kauforder. Eigene Orders zählen nicht als Konkurrenz.
    # Das Kassenbuch rechnet in ganzen Sekunden: In derselben Sekunde wie der letzte Abruf fiele die neue Order nicht auf.
    time.sleep(1.1)
    order(PLEX, True, 5.0e6, 100, range="region"); order(PLEX, True, 5.1e6, 500, place=10**12 + 1, system=NEAR, range="region"); order(PLEX, False, 5.2e6, 50, range="region"); order(PLEX, False, 5.21e6, 1000, range="region")
    mine_ = order(PLEX, False, 5.25e6, 30, who=ALT, range="region"); order(PLEX, True, 4.9e6, 10, who=MAIN, range="region"); later(ALT, ("orders.json", 0)); later(MAIN, ("orders.json", 0)); px(do="place", who=ALT, hub=0)
    def stale():
        path = d + "/plexdays.json"; v = json.load(open(path)); v["next"] = 0; json.dump(v, open(path, "w"))
    p.terminate(); p.wait(); p = run(sys.argv[1]); stale(); y = js("/api/plex")
    assert (y["bid"], y["ask"], y["tips"]["buy"]["price"], y["tips"]["sell"]["price"], y["closed"]["buy"]["price"], y["closed"]["sell"]) == (5.0e6, 5.2e6, 5101000.0, 5199000.0, 5.1e6, None), y
    assert [b[:2] for b in y["bids"]] == [[5.0e6, 100]] and [a[:2] for a in y["asks"]] == [[5.2e6, 50], [5.21e6, 1000]] and (y["selling"], y["buying"]) == (30, 10) and len(y["days"]) >= 390, y
    f = next(f for f in y["fees"] if f["who"] == ALT)["hubs"][0]; assert near(f[0], .03) and near(f[1], .075), f
    o = {o["who"]: o for o in y["orders"]}; assert o[ALT]["state"] == "beaten" and o[ALT]["new"] == 5199000.0 and o[MAIN]["new"] == 5101000.0 and o[MAIN]["buy"], o
    # Eingaben prüfen, dann eintragen. Ein Kauf davor zählt nicht.
    assert [px(do="add", count=5), px(do="set", count=-1), px(do="set", count=1.5), px(do="set"), px(do="set", count=5, price=-1), px(do="keep", count=-3), px(do="limits", below="x"), px(do="place", hub=9), px(do="place", who=99), px(do="kaufen")] == [400] * 10
    deal(ALT, 20, PLEX, True, 7, 5.0e6, .01); later(ALT, ("wallet.json", 0)); assert px(do="set", count=1030, price=4.0e6, note="Start") == 200 and px(do="keep", count=1000) == 200
    st = js("/api/plex")["stock"]; assert (st["count"], st["selling"], st["hangar"], st["free"], st["spare"], st["average"], st["odd"]) == (1030, 30, 0, 1000, 0, 4.0e6, False), st
    assert near(st["even"]["order"], 4470000) and near(st["even"]["now"], 4325000) and near(st["worth"]["order"], 5199000 * 1030 * .895) and st["worth"]["now"] is None and st["worth"]["sold"] == 100, st
    pn = lambda: [(n["kind"], n["read"]) for n in js("/api/wallet?peek=1")["notes"] if n["who"] == 0]
    assert js("/api/plex")["short"] is None and pn() == []
    # Kauf danach: 100 zu 5 Mio, ohne erkannte Kauforder also ohne Maklergebühr. Derselbe zweimal geliefert zählt einmal
    time.sleep(1.1); deal(ALT, 21, PLEX, True, 100, 5.0e6, 0); later(ALT, ("wallet.json", 0)); js("/api/wallet"); later(ALT, ("wallet.json", 0)); js("/api/wallet"); st = js("/api/plex")["stock"]
    assert st["count"] == 1130 and near(st["average"], (1030 * 4e6 + 100 * 5e6) / 1130) and st["spare"] == 100, st
    # Verkauf aus der Order, dann einer, der unter den Mindestbestand geht: eine Meldung, auch beim zweiten Blick
    ORDERS[mine_][0]["volume_remain"] = 10; deal(ALT, 22, PLEX, False, 20, 5.25e6, 0); later(ALT, ("wallet.json", 0), ("orders.json", 0)); js("/api/wallet"); st = js("/api/plex")["stock"]
    assert (st["count"], st["selling"], st["free"]) == (1110, 10, 1100) and near(st["gain"], 20 * 5.25e6 * .895 - 20 * st["average"]) and pn() == [], st
    deal(ALT, 23, PLEX, False, 150, 5.0e6, 0); later(ALT, ("wallet.json", 0)); js("/api/wallet"); y = js("/api/plex"); assert y["short"]["count"] == 50 and near(y["short"]["fill"]["now"], 50 * 5.2e6) and near(y["short"]["fill"]["order"], 50 * 5101000 * 1.03), y["short"]
    js("/api/plex"); assert pn() == [("plexshort", False)], pn()
    # Aufgefüllt und wieder darunter: neue Meldung. Korrektur mit Notiz, zurücknehmen nur einmal.
    assert px(do="add", count=60, note="Echtgeld") == 200 and js("/api/plex")["short"] is None and px(do="add", count=-60) == 200 and js("/api/plex")["short"]["count"] == 50 and len(pn()) == 2
    last = js("/api/plex")["stock"]["log"][0]["at"]; assert px(do="undo", at=last) == 200 and px(do="undo", at=1) == 400 and js("/api/plex")["stock"]["count"] == 1020
    # Mehr im Hangar, als gezählt wurde
    path = folder(ALT) + "/stock.json"; keep_ = open(path).read(); v = json.loads(keep_); v["rows"].setdefault(str(HUB), {})[str(PLEX)] = 1015; json.dump(v, open(path, "w")); y = js("/api/plex")
    assert y["stock"]["odd"] and y["hangar"] == 1015 and pn()[0][0] == "plexodd", (y["stock"], pn()); v["rows"][str(HUB)][str(PLEX)] = 15; json.dump(v, open(path, "w")); y = js("/api/plex")["stock"]; assert not y["odd"] and (y["hangar"], y["vault"]) == (15, 995), y
    # Grenzen: einmal melden, erst eine neue Grenze meldet wieder
    assert px(do="limits", below=5.2e6, above=5.1e6) == 200; js("/api/plex"); js("/api/plex"); assert [k for k, _ in pn()].count("plexlow") == 1 and "plexhigh" not in [k for k, _ in pn()], pn()
    assert px(do="limits", below=5.2e6, above=5.0e6) == 200; js("/api/plex"); assert [k for k, _ in pn()].count("plexlow") == [k for k, _ in pn()].count("plexhigh") == 1
    assert g("/api/wallet", {"do": "read", "who": 0})[0] == 200 and all(r for _, r in pn())
    if shutil.which("node"):
        fix = json.load(open(d + "/handel.json")); fix["/api/plex"] = js("/api/plex"); fix["/api/wallet"] = js("/api/wallet"); fix["/api/wallet?peek=1"] = js("/api/wallet?peek=1"); fix["/api/status"] = js("/api/status"); json.dump(fix, open(d + "/plex.json.test", "w"))
        subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "plex.js"), d + "/plex.json.test"], check=True)
    # In der Sicherung dabei, eine ohne PLEX ändert nichts
    raw = g("/api/export")[2]; head = json.loads(gzip.decompress(raw).split(b"\n", 2)[1]); assert len(head["plex"]["entries"]) == 2 and len(head["plexdays"]["rows"]) >= 390 and all(ALT not in m for m in head["plex"]["moves"]), head["plex"]
    assert back(lambda x: (x.pop("plex", 0), x.pop("plexdays", 0), x.pop("roles"))) == 200 and js("/api/plex")["stock"]["count"] == 1020
    assert px(do="set", count=1) == 200 and js("/api/plex")["stock"]["count"] == 1; r = web_.open(R.Request(L + "/api/import", raw, {"Origin": L}), timeout=60); assert js("/api/plex")["stock"]["count"] == 1020 and js("/api/plex")["keep"] == 1000
    open(path, "w").write(keep_)
    for i in [i for i, (o, _) in ORDERS.items() if o["type_id"] == PLEX]: del ORDERS[i]
    DEALS[ALT] = [x for x in DEALS[ALT] if x["type_id"] != PLEX]; later(ALT, ("orders.json", 0)); later(MAIN, ("orders.json", 0))
    print("PLEX stimmt")

    # Handelskontingent: gemeinsam für alle mit der Rolle Handel, dazu Kauforder, Ware und Verkauf
    # Von Hand: Haupt hat eine Kauforder 10 × 49.000 und 103 Stück davon zu 49.000, der Alt 9 Stück zu 1.100. Ohne Einkaufspreis: 1000 + 1007 beim Haupt, 960 beim Alt.
    assert role(MAIN, ["trade"]) == 200 and bud(do="set", all=2e6) == 200; pool = lambda: js("/api/budget")["pools"][0]; y = pool()
    assert (y["members"], y["orders"], y["goods"], y["blind"], y["over"], y["free"], y["balance"]) == ([MAIN, ALT, THIRD], 490000.0, 103 * 49000.0 + 9 * 1100, [3, 2967], 3546900.0, 0.0, None), y
    x = trade(ALT); assert x["top"] == [] and x["rest"] > 0 and x["budget"] == {"total": 2e6, "free": 0.0}, x["budget"]
    # Genug Kontingent, aber der Kontostand des Alts ist kleiner
    assert bud(do="set", all=2e7) == 200 and near(pool()["free"], 2e7 - 5546900) and trade(ALT)["budget"] == {"total": 2e7, "free": 123456.78}
    # Ohne die Rolle Handel zählt der Haupt nicht mit
    assert role(MAIN, ["build"]) == 200 and pool()["members"] == [ALT, THIRD] and pool()["goods"] == 9900.0 and trade(MAIN)["budget"] is None
    assert bud(do="set", mode="each", each={str(ALT): 5e5, str(MAIN): 1e7}) == 200; y = next(q for q in js("/api/budget")["pools"] if q["who"] == ALT); assert (y["left"], y["free"], y["short"], y["name"]) == (490100.0, 123456.78, True, "Alt Eins"), y
    # Gewinne wieder einsetzen: 4 Stück zu 1500, minus 7,5 % Steuer und 4 × 1000 Einkauf. Ausgeschaltet zählt nichts davon.
    aq = lambda: next(q for q in js("/api/budget")["pools"] if q["who"] == ALT); assert bud(do="set", reinvest=True) == 200 and aq()["gain"] == 0; time.sleep(1.1); deal(ALT, 24, 100, False, 4, 1500.0, 0); later(ALT, ("wallet.json", 0)); js("/api/wallet")
    assert near(aq()["gain"], 6000 * .925 - 4000) and near(aq()["total"], 501550) and bud(do="set", reinvest=False) == 200 and aq()["total"] == 5e5, aq()
    # Vorgemerktes fällt weg, sobald CCP die Order liefert
    assert bud(do="hold", who=ALT, type=101, hub=0, price=1000, count=5) == 200 and aq()["wait"] == 5000.0; n = order(101, True, 1000.0, 5, who=ALT, age=0); later(ALT, ("orders.json", 0)); y = aq(); assert (y["wait"], y["orders"]) == (0, 5000.0), y
    # PLEX hat einen eigenen Betrag
    assert bud(do="set", plex=5e9) == 200; y = js("/api/plex"); q, st = y["budget"], y["stock"]; assert near(q["stock"], st["average"] * st["known"], 1e-3) and abs(q["blind"] - (st["count"] - st["known"])) <= 1 and near(q["free"], 5e9 - q["stock"]), q
    if shutil.which("node"):
        bud(do="hold", who=ALT, type=103, hub=0, price=1001, count=3); fix = json.load(open(d + "/handel.json"))
        for u in ("budget", "plex", "wallet", "status"): fix["/api/" + u] = js("/api/" + u)
        fix["/api/trade"] = trade(ALT); json.dump(fix, open(d + "/budget.json.test", "w")); bud(do="drop", who=ALT, type=103, hub=0)
        subprocess.run(["node", os.path.join(os.path.dirname(os.path.abspath(__file__)), "kontingent.js"), d + "/budget.json.test"], check=True)
    head = json.loads(gzip.decompress(g("/api/export")[2]).split(b"\n", 2)[1]); assert head["budget"]["each"] == {str(ALT): 5e5, str(MAIN): 1e7} and head["budget"]["plex"] == 5e9
    del ORDERS[n]; later(ALT, ("orders.json", 0)); print("Handelskontingent stimmt")

    # Abgelaufene Anmeldung eines Alts: Er bleibt sichtbar, der Rest läuft weiter
    dead.add(ALT); short[0] = 5; login(ALT, alt_scopes + ",wallet"); short[0] = 1200; time.sleep(.1)
    x = js(f"/api/trade?who={ALT}")
    assert next(c for c in x["people"] if c["id"] == ALT)["error"] and js("/api/overview")["name"] == "Haupt"
    c = next(c for c in js("/api/status")["characters"] if c["id"] == ALT); assert c["expired"] and c["name"] == "Alt Eins" and os.path.exists(folder(ALT) + "/trade.json")
    assert trade(MAIN)["top"] is not None

    # Entfernen löscht genau diesen Charakter
    files = lambda: {os.path.relpath(os.path.join(r, f), d) for r, _, fs in os.walk(d) for f in fs if not f.startswith(("markt.db", "static-", "handel.json"))}
    trade(MAIN); f0 = files(); assert g("/api/character", {"id": MAIN, "do": "remove"})[0] == 400 and g("/api/character", {"id": 99, "do": "remove"})[0] == 400
    assert g("/api/character", {"id": ALT, "do": "remove"})[0] == 200
    gone = f0 - files(); assert gone and all(x.startswith(os.path.join("charaktere", str(ALT))) for x in gone), gone
    assert roles() == {MAIN: ["build"], THIRD: []} and str(ALT) not in json.load(open(d + "/roles.json"))
    assert js("/api/budget")["each"] == {str(MAIN): 1e7}
    assert not os.path.exists(folder(ALT)) and [c["name"] for c in js("/api/status")["characters"]] == ["Haupt", "Alt Zwei"] and js("/api/overview")["name"] == "Haupt"
    import sqlite3; rows_ = lambda w: (lambda c: (c.execute("SELECT COUNT(*) FROM trade WHERE who=?", (w,)).fetchone()[0], c.close())[0])(sqlite3.connect(d + "/wallet.db")); assert rows_(ALT) == 0, "Käufe und Verkäufe bleiben nach dem Entfernen"
    # Mit dem Haupt: Abmelden behält Käufe und Verkäufe, außer es ist anders gewünscht
    assert login(MAIN, "/login?with=orders,standings,wallet") == "/" and who_(js("/api/wallet"), MAIN)["rows"][0]["count"] == 5
    assert g("/api/logout", {})[0] == 200 and rows_(MAIN) == 1 and login(MAIN, "/login?with=orders,standings,wallet") == "/" and len(who_(js("/api/wallet"), MAIN)["rows"]) == 1
    assert g("/api/logout", {"wipe": True})[0] == 200 and rows_(MAIN) == 0 and login(MAIN, "/login?with=orders,standings") == "/"
    # Abmelden betrifft nur den Hauptcharakter
    assert g("/api/logout", {})[0] == 200 and not os.path.exists(d + "/login.bin") and os.path.exists(folder(THIRD) + "/login.bin")
    assert json.load(open(d + "/roles.json")) == {}, "Die Rolle bleibt nach dem Abmelden"
    print("STATION-TRADING OK")
finally:
    p.terminate(); p.wait(); web.shutdown()
    shutil.rmtree(d, ignore_errors=True)
