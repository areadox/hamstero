import base64,glob,gzip,shutil,sqlite3,gzip,hashlib,json,os,subprocess,sys,tempfile,threading,time,urllib.parse as U,urllib.request as R,urllib.error
from http.server import *
PORT="8636";HOLDING=False;CID="testclient0123456789";st={"hist":0,"refresh":0,"etag304":0,"chal":None,"assets":0,"jobs":0,"fail":False,"scp":["a"],"names":0,"gone":False,"buy":0,"big":False,"offer":True,"pi":0,"rp":0,"idle":False,"cols":3}
MAP={"categories":[{"categoryID":6,"name":{"de":"Schiff"}}],
"typeDogma":[{"typeID":3380,"dogmaAttributes":[{"attributeID":275,"value":1.0}]},{"typeID":3381,"dogmaAttributes":[{"attributeID":275,"value":2.0},{"attributeID":182,"value":3380.0},{"attributeID":277,"value":4.0}]},{"typeID":1230,"dogmaAttributes":[{"attributeID":790,"value":60377.0}]},{"typeID":70,"dogmaAttributes":[{"attributeID":1640,"value":2.5},{"attributeID":1641,"value":5.0}]},{"typeID":71,"dogmaAttributes":[{"attributeID":1641,"value":400.0}]},{"typeID":80,"dogmaAttributes":[{"attributeID":182,"value":3380.0},{"attributeID":277,"value":1.0}]}],
"mapPlanets":[{"planetID":i,"celestialIndex":n,"solarSystemID":30000142} for i,n in [(1,1),(2,4),(3,19)]],
"npcCharacters":[{"characterID":3001,"corporationID":1000,"locationID":60003760,"agent":{"agentTypeID":4,"level":4},"skills":[{"typeID":3380}]},{"characterID":3002,"agent":{"agentTypeID":2,"level":4}}],
"planetSchematics":[{"schematicID":7,"cycleTime":1800,"types":[{"typeID":70,"isInput":True,"quantity":3000},{"typeID":71,"isInput":False,"quantity":20}]}],
"groups":[{"groupID":42,"categoryID":42},{"groupID":25,"categoryID":6},{"groupID":12,"categoryID":2}],
"typeMaterials":[{"typeID":1230,"materials":[{"materialTypeID":34,"quantity":400}]},{"typeID":587,"materials":[{"materialTypeID":34,"quantity":9}]}],
"mapRegions":[{"regionID":1,"name":{"de":"Forge"}}],
"mapSolarSystems":[{"solarSystemID":i,"name":{"de":n},"regionID":1,"securityStatus":s} for i,n,s in [(30000142,"Jita",.9459),(30000143,"Ohne Station",.02),(30000144,"Ohne Index",.5)]],
"stationOperations":[{"operationID":1,"services":[5,14]},{"operationID":2,"services":[5,15]}],
"npcStations":[{"stationID":60003760,"operationID":1},{"stationID":60003761,"operationID":2},{"stationID":60003762,"operationID":1}]}
def jwt(exp):
    f=lambda o:base64.urlsafe_b64encode(json.dumps(o).encode()).rstrip(b"=").decode()
    return f({})+"."+f({"iss":"https://login.eveonline.com","aud":[CID,"EVE Online"],"sub":"CHARACTER:EVE:42","name":"Tester","exp":exp,"scp":st["scp"]})+".x"
T=[{"typeID":i,"name":{"en":n,"de":{34:"Tritanium DE"}.get(i,n)},"volume":9,"packagedVolume":.5,"published":True,"marketGroupID":1,"groupID":{34:18,70:42,17:12,80:333}.get(i,25),"metaGroupID":2 if i in(900,901,90,960) else 1} for i,n in [(34,"Tritanium"),(587,"Rifter"),(691,"Rifter Blueprint"),(3380,"Industry"),(900,"T2 Blueprint"),(901,"T2"),(17,"Container"),(70,"Roh"),(71,"PI"),(72,"Reaktionsprodukt"),(950,"Formel"),(1230,"Veldspar"),(80,"Datacore"),(90,"Mega"),(960,"Mega Blueprint")]]
act=lambda p,l:{"manufacturing":{"time":60,"materials":[{"typeID":34,"quantity":100}],"products":[{"typeID":p,"quantity":1}],"skills":[{"typeID":3380,"level":l}]}}
BP=[{"blueprintTypeID":691,"activities":{**act(587,1),"invention":{"time":1,"materials":[{"typeID":80,"quantity":2}],"products":[{"typeID":900,"probability":.5,"quantity":10}],"skills":[]}},"maxProductionLimit":30},{"blueprintTypeID":950,"activities":{"reaction":{"time":100,"materials":[{"typeID":71,"quantity":5}],"products":[{"typeID":72,"quantity":10}]}}},
{"blueprintTypeID":960,"activities":{"manufacturing":{"time":60,"materials":[{"typeID":901,"quantity":15},{"typeID":587,"quantity":2},{"typeID":72,"quantity":1}],"products":[{"typeID":90,"quantity":1}],"skills":[{"typeID":3380,"level":5}]}}},
{"blueprintTypeID":900,"activities":act(901,5),"maxProductionLimit":1}]
A=[{"item_id":1,"type_id":17,"quantity":1,"location_id":60003760,"location_type":"station","location_flag":"Hangar","is_singleton":True},{"item_id":2,"type_id":34,"quantity":500,"location_id":1,"location_type":"item"},
{"item_id":4,"type_id":587,"quantity":3,"location_id":60003760,"location_flag":"Hangar","is_singleton":False},{"item_id":5,"type_id":587,"quantity":1,"location_id":60003760,"location_flag":"Hangar","is_singleton":True},{"item_id":6,"type_id":34,"quantity":1,"location_id":5,"location_flag":"HiSlot0","is_singleton":True}]
A2=[{"item_id":3,"type_id":34,"quantity":7,"location_id":1030000000001,"location_type":"other","location_flag":"Hangar"}]
B=[{"item_id":8,"location_id":1,"type_id":691,"quantity":-1,"material_efficiency":10,"time_efficiency":20,"runs":-1},{"item_id":9,"type_id":900,"quantity":-2,"material_efficiency":2,"time_efficiency":4,"runs":3}]
iso=lambda h:time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime(time.time()+3600*h))
def job(i,act,status,runs,start,end,bp=691,item=99,**k):return {"job_id":i,"activity_id":act,"status":status,"runs":runs,"start_date":iso(start),"end_date":iso(end),"duration":int((end-start)*3600),"blueprint_id":item,"blueprint_type_id":bp,
"blueprint_location_id":1,"facility_id":60003760,"station_id":60003760,"output_location_id":1,"installer_id":42,"cost":1234.5,**k}
JOBS=[job(1,1,"active",10,-1,1,item=8,product_type_id=587),job(2,1,"active",2,-5,-1,product_type_id=587),job(3,5,"paused",3,-3,5,pause_date=iso(1-2),licensed_runs=7,product_type_id=691),
job(4,1,"delivered",5,-80,-72,completed_date=iso(-70),product_type_id=587),job(5,8,"delivered",4,-30,-28,completed_date=iso(-27),probability=.34,successful_runs=1,product_type_id=900)]
# Drei Kolonien: läuft noch 12 Stunden, abgelaufen, leer
pin=lambda **k:{"pin_id":1,"type_id":1,"latitude":0,"longitude":0,**k}
drill=lambda a,b:pin(install_time=iso(a),expiry_time=iso(b),extractor_details={"heads":[],"product_type_id":70,"cycle_time":1800,"qty_per_cycle":9000})
PINS={1:[drill(-36,12),pin(schematic_id=7,factory_details={"schematic_id":7},contents=[{"type_id":70,"amount":3000}]),pin(contents=[{"type_id":71,"amount":50}])],2:[drill(-72,-24),pin(schematic_id=7,factory_details={"schematic_id":7})],3:[]}
COLS=[{"planet_id":i,"planet_type":t,"solar_system_id":30000142,"upgrade_level":4,"num_pins":len(PINS[i]),"last_update":iso(-36),"owner_id":42} for i,t in [(1,"barren"),(2,"gas"),(3,"ice")]]
PRICE={500:3000,510:4000,520:5000,901:9000,910:900000,530:120000};BIDS=[(4.0,300000),(3.0,10**6)];ASKS=[(100000.0,4),(120000.0,7),(170000.0,50)]
class H(BaseHTTPRequestHandler):
    def log_message(s,*a):0
    def out(s,o,c=200,h={}):
        b=gzip.compress(o if isinstance(o,bytes) else json.dumps(o).encode());s.send_response(c)
        for k,v in h.items():s.send_header(k,v)
        s.send_header("Content-Encoding","gzip");s.send_header("Content-Length",str(len(b)));s.end_headers();s.wfile.write(b)
    def do_POST(s):
        b=s.rfile.read(int(s.headers["Content-Length"]))
        if "token" in s.path:
            q=dict(U.parse_qsl(b.decode()));assert q["client_id"]==CID
            if q["grant_type"]=="refresh_token":
                st["refresh"]+=1;assert q["refresh_token"]=="r1";return s.out({"access_token":jwt(time.time()+1200),"refresh_token":"r2"})
            assert base64.urlsafe_b64encode(hashlib.sha256(q["code_verifier"].encode()).digest()).rstrip(b"=").decode()==st["chal"]
            return s.out({"access_token":jwt(time.time()+5),"refresh_token":"r1"})
        j=json.loads(b)
        if "assets/names" in s.path:
            assert s.headers["Authorization"].startswith("Bearer ") and len(set(j))==len(j);st["names"]+=1
            if len(j)>1 and 5 in j:return s.out({"error":"Invalid IDs"},404) # ein ungültiger Eintrag, alles scheitert
            return s.out({"error":"Invalid IDs"},404) if j==[5] else s.out([{"item_id":i,"name":{1:"Verkaufskiste"}.get(i,"None")} for i in j])
        assert j==[60003760] or HOLDING or st["big"];s.out([{"id":i,"name":{60003760:"Jita 4-4",30000142:"Jita"}.get(i,f"Ort {i}")} for i in j])
    def do_GET(s):
        p=s.path
        if p.endswith(".jsonl"):
            return s.out("\n".join(map(json.dumps,MAP.get(p.split("/")[-1][:-6]) or (T if "types" in p else BP))).encode(),h={"ETag":"x"})
        if "/markets/prices" in p:return s.out([{"type_id":34,"adjusted_price":4.0}])
        if "/industry/systems" in p:return s.out([{"solar_system_id":i,"cost_indices":[{"activity":"manufacturing","cost_index":0.05},{"activity":"copying","cost_index":0.01},{"activity":"invention","cost_index":0.02}]} for i in (30000142,30000143)])
        # 3761 kann nur forschen, 3762 fehlt in der ESI-Liste
        if "/industry/facilities" in p:return s.out([{"facility_id":i,"solar_system_id":30000142} for i in (60003760,60003761)])
        # Zweite Welt für den ganzen Markt und die Aufbereitung
        if st["big"] and "/history" in p:
            st["hist"]+=1;t=int(p.split("type_id=")[1].split("&")[0])
            return s.out([{"date":time.strftime("%Y-%m-%d",time.gmtime(time.time()-86400*k)),"volume":3000,"average":PRICE.get(t,5)} for k in range(30,0,-1)] if "10000002" in p else [])
        if st["big"] and "/orders" in p:
            O1=lambda t,pr,n,at=60003760,sy=30000142,buy=False:{"type_id":t,"price":pr,"volume_remain":n,"is_buy_order":buy,"location_id":at,"system_id":sy,"min_volume":1,"range":"station"}
            if "10000002" not in p:return s.out([])
            if "order_type=buy" in p:st["buy"]+=1;return s.out([O1(34,pr,n,buy=True) for pr,n in BIDS] if "type_id=34" in p else [])
            mod=[O1(530,pr,n) for pr,n in ASKS] if st["offer"] else []
            if "type_id=530" in p:return s.out(mod)
            return s.out([O1(34,5.0,10**9),O1(80,60000.0 if st["pi"] or st["rp"] else 100.0,10**6),O1(71,500.0,10**6),O1(501,9e6,1),O1(501,5e6,1,7,30000143),O1(511,1e6,1)]+[O1(t,v*1.1,9) for t,v in PRICE.items() if t not in(530,901)]+mod)
        if "/history" in p:
            st["hist"]+=1
            if "type_id=34" in p:return s.out([{"date":time.strftime("%Y-%m-%d",time.gmtime(time.time()-86400*k)),"volume":9,"average":2,"highest":3,"lowest":1,"order_count":1} for k in range(30,0,-1)])
            assert "type_id=587" in p;amarr="10000043" in p
            return s.out([{"date":time.strftime("%Y-%m-%d",time.gmtime(time.time()-86400*k)),"volume":300000,"average":1200 if amarr else 1000} for k in range(30,0,-1)])
        if "/orders" in p:
            R1=lambda t,pr,st:{"type_id":t,"price":pr,"volume_remain":10**9,"is_buy_order":False,"location_id":st}
            if "order_type=buy" in p:
                assert "type_id=" in p;st["buy"]+=1;t=int(p.split("type_id=")[1].split("&")[0])
                B1=lambda pr,n,least,rg,at:{"type_id":t,"price":pr,"volume_remain":n,"min_volume":least,"range":rg,"is_buy_order":True,"location_id":at}
                return s.out([B1(900,2,1,"station",60003760),B1(800,99,1,"region",7),B1(5000,99,1,"5",7),B1(2000,99,50,"region",7)] if "10000002" in p and t==587 else [])
            if "10000002" in p:return s.out([R1(587,1050,60003760)] if "page=2" in p else [R1(34,5.0,60003760),R1(34,1.0,1030000000001)],h={"X-Pages":"2"})
            return s.out([R1(587,1300,60008494)] if "10000043" in p else [])
        assert s.headers["Authorization"].startswith("Bearer ") and s.headers["X-Compatibility-Date"]
        if "industry/jobs" in p:
            assert "include_completed=true" in p;st["jobs"]+=1;return s.out({"error":"kaputt"},500) if st["fail"] else s.out(JOBS)
        if "/planets" in p:
            st["pi"]+=1;x=p.split("/planets")[1]
            return s.out({"error":"kaputt"},500) if st["fail"] else s.out({"links":[],"routes":[],"pins":PINS[int(x[1:])]}) if x else s.out(COLS[:st["cols"]])
        if "/agents_research" in p:
            st["rp"]+=1;return s.out([] if st["idle"] else [{"agent_id":3001,"skill_type_id":3380,"started_at":iso(-48),"points_per_day":100.0,"remainder_points":50.5}])
        if "skills" in p:return s.out({"skills":[{"skill_id":3380,"active_skill_level":3}],"total_sp":5})
        if "assets" in p:
            st["assets"]+=1;return s.out(A2 if "page=2" in p else [a for a in A if not(st["gone"] and a["item_id"]==1)],h={"X-Pages":"2","Last-Modified":time.strftime("%a, %d %b %Y %H:%M:%S GMT",time.gmtime(time.time()-7200))})
        if "blueprints" in p:return s.out(B)
        s.out({"error":"Forbidden"},403)
m=ThreadingHTTPServer(("127.0.0.1",0),H);threading.Thread(target=m.serve_forever,daemon=True).start()
b=f"http://127.0.0.1:{m.server_port}";d=tempfile.mkdtemp();WINE=sys.argv[1].endswith(".exe") and os.name!="nt"
RUNKEY="Software\\eve-handelstool-test"
run=lambda how="--no-browser":subprocess.Popen([*(["wine"] if WINE else []),os.path.abspath(sys.argv[1]),how],env={**{k:v for k,v in os.environ.items() if "proxy" not in k.lower()},"WINEDEBUG":"-all","EVE_SSO":b,"EVE_ESI":b,"EVE_SDE":b,"EVE_PORT":PORT,"EVE_RUNKEY":RUNKEY,"EVE_DATA":("Z:" if WINE else "")+d})
p=run()
class N(R.HTTPRedirectHandler):
    def redirect_request(*a):return None
o=R.build_opener(R.ProxyHandler({}),N);L="http://127.0.0.1:"+PORT
def g(u,data=None,h={}):
    try:
        r=o.open(R.Request(L+u,data,h))
    except urllib.error.HTTPError as e:r=e
    return r.status,r.headers,r.read()
try:
    for _ in range(60):
        try:g("/");break
        except OSError:time.sleep(.5)
    O={"Origin":L};cfg=json.dumps({"client_id":CID}).encode()
    assert g("/api/overview")[0]==401
    assert g("/api/config",cfg,{"Origin":"http://evil"})[0]==403 and g("/",h={"Host":"evil"})[0]==403
    assert g("/api/config",b'{"client_id":"x"}',O)[0]==400 and g("/api/config",cfg,O)[0]==200
    assert "structures" in g("/login?structures=1")[1]["Location"] and "structures" not in g("/login")[1]["Location"]
    q=dict(U.parse_qsl(U.urlsplit(g("/login")[1]["Location"]).query));st["chal"]=q["code_challenge"]
    assert "error" in g("/callback?code=c&state=falsch")[1]["Location"]
    l=g("/callback?code=c&state="+q["state"])[1]["Location"];assert l=="/",U.unquote_plus(l)
    c,_,r=g("/api/overview");j=json.loads(r);assert c==200,r
    assert sys.argv[1].endswith(".exe")==(b"Tester" not in open(d+"/login.bin","rb").read())
    assert st["refresh"]==1 and st["assets"]==2 and j["buildable"]==1
    assert {(a["place"][:8],a["name"],a["count"]) for a in j["assets"]}=={("Jita 4-4","Container",1),("Jita 4-4","Tritanium DE",501),("Struktur","Tritanium DE",7),("Jita 4-4","Rifter",4)}
    g("/api/overview?force=1");assert st["assets"]==2
    # Sprache: Seite, Meldungen und Item-Namen wechseln zusammen, danach wieder Deutsch
    say=lambda x:g("/api/language",json.dumps({"lang":x}).encode(),O)[0];page=lambda:g("/")[2].decode()
    assert json.loads(g("/api/status")[2])["lang"]=="de" and "Von Grund auf" in page() and "Nicht erlaubt" in g("/",h={"Host":"evil"})[2].decode()
    assert say("en")==200 and g("/api/language",b'{"lang":"de"}')[0]==403
    t=page();assert '<html lang="en"' in t and "From scratch" in t and ">Von Grund auf<" not in t and "Not allowed" in g("/",h={"Host":"evil"})[2].decode()
    e=json.loads(g("/api/overview")[2]);assert {a["name"] for a in e["assets"]}=={"Container","Tritanium","Rifter"} and any(a["place"].startswith("Structure") for a in e["assets"]),e["assets"]
    g("/",h={"Accept-Language":"de-DE"});assert json.loads(g("/api/status")[2])["lang"]=="en" # gewählt bleibt gewählt
    assert b"SQLite" in g("/lizenzen")[2]
    assert say("de")==200 and any(a["name"]=="Tritanium DE" for a in json.loads(g("/api/overview")[2])["assets"]);print("Sprache stimmt")
    def adv():
        for _ in range(60):
            a=json.loads(g("/api/advice")[2])
            if a["state"]=="ready":return a
            time.sleep(.3)
        raise SystemExit(a)
    # Material egal und Blueprint überall, wie bis 0.13. Die neuen Standards kommen gleich.
    sets=lambda **k:g("/api/settings",json.dumps(k).encode(),O)[0]
    # Der Rabatt in Amarr endet irgendwann, die Rechnungen hier gelten ohne ihn. Er hat unten einen eigenen Test.
    assert sets(material="buy",only_here=False,amarr_deal=False)==200
    a=adv();x=a["rows"][0];assert a["guessed"] and x["hub"]=="Amarr" and x["price"]==1200 and a["no_skill"]==1
    w=json.loads(g("/api/systems")[2])["regions"];assert w==[{"id":1,"name":"Forge","systems":[[30000142,"Jita",.9,.05],[30000143,"Ohne Station",.1,.05]]}],w
    stn=lambda i:json.loads(g(f"/api/stations?system={i}")[2]).get("stations")
    assert stn(30000142)==[[60003760,"Jita 4-4"]] and stn(30000143)==[] and g("/api/stations?system=5")[0]==400
    def put(**k):return g("/api/settings",json.dumps({**dict(source=0,plant=0,tax=.25,share=10,system_id=30000142,station_id=60003760),**k}).encode(),O)[0]
    assert [put(**k) for k in (dict(system_id=5),dict(system_id="Jita"),dict(station_id=None),dict(station_id=60003761),dict(system_id=30000143))]==[400]*5
    # Alte settings.json ohne station_id bleibt lesbar
    json.dump(dict(plant=0,share=10.0,source=0,system="Jita",system_id=30000142,tax=.25),open(d+"/settings.json","w"))
    a=adv();assert a["settings"]["material"]=="here" and a["settings"]["only_here"] and a["settings"]["top"]==10 and a["settings"]["amarr_deal"] and sets(material="buy",only_here=False,amarr_deal=False)==200
    a=adv();assert not a["guessed"] and a["settings"]["system"]=="Jita" and a["settings"]["station_id"] is None
    assert put(system_id=30000143,plant=1,tax=1,station_id=None)==200
    a=adv();x=a["rows"][0];S=a["settings"];assert (S["plant"],S["tax"],S["station_id"],S["system"])==(1,1,None,"Ohne Station")
    n=x["runs"];assert n==int(86400/(60*.8*(1-.04*3)*.85)) and abs(x["job"]-n*400*(.05*.97+.01+.04))<1 and x["materials"][0]["need"]==-(-n*8910//100)
    assert put(system_id=None,station_id=None)==200 and adv()["guessed"]
    assert put(tax=5)==200 and adv()["settings"]["tax"]==.25
    a=adv();x=a["rows"][0]
    runs=min(int(86400/(60*.8*(1-.04*3))),30000);assert x["runs"]==runs,x
    want=runs*1200*(1-.03-.075)-runs*90*5-runs*100*4*(.05+.0025+.04)
    assert abs(x["profit"]-want)<1,(x["profit"],want);assert x["materials"][0]["have"]==507 and not a["guessed"]
    print("Gewinn stimmt:",round(want))
    assert x["confidence"]=="mittel" and x["price_factor"]==1 and a["db"]["checked"]==0 and x["materials"][0]["high"]==1.5 and x["high"] is None
    y=a["top"];assert len(y)==1 and y[0]["profit"]==x["profit"] and "now" not in y[0] and a["left_out"]=={},y
    # Blueprint in einem Container in Jita: Bausystem Jita braucht keinen Hinweis, ein anderes schon
    assert y[0]["place"] is None and put(system_id=30000143,plant=1,tax=1,station_id=None)==200 and adv()["top"][0]["place"]=="Jita 4-4" and put()==200
    # Standard: nur was mit Blueprint und Material im Bausystem sofort geht. Je Grund ein Fall.
    def how(**k):assert sets(**k)==200,k;return adv()
    pay=lambda n,broker=.03,haul=0:n*1200*(1-broker-.075)-n*90*5-n*400*(.05+.0025+.04)-n*haul
    a=how(material="here",only_here=True);x=a["top"][0];assert (x["runs"],x["materials"][0]["have"],x["materials"][0]["free"],a["short_count"])==(5,450,500,0) and abs(x["profit"]-pay(5))<.01,x # 500 von 507 liegen in Jita
    a=how(plant=1,system_id=30000143);assert a["top"]==a["rows"]==[] and a["left_out"]=={"Blueprint liegt nicht im Bausystem":1} and a["short_count"]==0,a
    a=how(only_here=False);assert a["top"]==a["rows"]==[] and a["left_out"]=={} and a["short_count"]==1 and (a["short"][0]["materials"][0]["have"],a["short"][0]["materials"][0]["away"])==(0,507),a # Material liegt woanders
    assert put()==200 and how(material="all",only_here=True)["top"][0]["materials"][0]["free"]==507
    a=how(material="here",hidden=[587]);assert a["rows"]==[] and a["left_out"]=={"von dir ausgeblendet":1} and a["hidden"]==[{"id":587,"name":"Rifter"}]
    a=how(hidden=[],max_material=449);assert a["rows"]==[] and a["left_out"]=={"über deinen Grenzen für Material oder Bauzeit":1}
    a=how(max_material=900);assert a["top"][0]["runs"]==2
    a=how(max_material=None,min_day=1e11);assert a["top"]==[] and len(a["rows"])==1 and a["weak"]=={"unter deinem Mindestgewinn":1}
    a=how(min_day=0,min_margin=900);assert a["weak"]=={"unter deiner Mindestmarge":1}
    # Eigene Maklergebühr 1 % und 100 ISK je m³ nach Amarr bei 0,5 m³, dann nur noch Verkauf in Jita
    a=how(min_margin=0,brokers=[None,1,None,None,None],freight=[0,100,0,0,0]);x=a["top"][0];assert abs(x["profit"]-pay(5,.01,50))<.01 and x["haul"]==250 and a["costs"]["own"][1] and a["costs"]["brokers"][0]==.03,x
    a=how(markets=[0]);assert a["top"][0]["hub"]=="Jita" and [h["hub"] for h in a["top"][0]["hubs"]]==["Jita"]
    a=how(reset="sell");assert a["settings"]["markets"]==[0,1,2,3,4] and a["top"][0]["hub"]=="Amarr" and a["settings"]["system"]=="Jita" and sets(amarr_deal=False)==200
    # Lager: nichts, Material, fertige Sachen, leer
    store=lambda k,u:g("/api/source",json.dumps({"key":k,"use":u}).encode(),O)[0]
    assert store("c1","material")==200;a=adv();assert a["top"][0]["runs"]==5 and a["stores"]=={"material":["Verkaufskiste"],"gone":[],"sell":0,"system":"Jita"},a["stores"]
    assert store("h1030000000001","material")==200 and store("c1",None)==200;a=adv();assert a["top"]==[] and a["short_count"]==1 # nur ein Lager außerhalb
    assert how(material="all")["short"][0]["materials"][0]["free"]==7 and [(z["key"],z["use"],z["far"]) for z in json.loads(g("/api/sources")[2])["rows"] if z["use"]]==[("h1030000000001","material",False)]
    assert sets(material="here")==200 and next(z for z in json.loads(g("/api/sources")[2])["rows"] if z["use"])["far"] and store("h1030000000001",None)==200
    assert store("c1","sell")==200;a=adv();assert a["top"]==[] and a["short"][0]["materials"][0]["have"]==0 and store("c1",None)==200 # Rohstoffe im Fertiglager sind kein Material
    k=[dict(key="c77",owner=42,name="Alte Kiste",place="Jita",use="material")];json.dump(k,open(d+"/sale.json","w"))
    a=adv();assert a["top"]==[] and a["short_count"]==1 and a["stores"]["gone"]==["Alte Kiste"] and store("c77",None)==200 and adv()["top"][0]["runs"]==5 # verschwunden: nicht still alles zählen
    assert store("c1","quatsch")==400 and [sets(**k) for k in({},dict(reset="x"),dict(top=0),dict(markets=[]),dict(brokers=[1]),dict(quatsch=1))]==[400]*6
    assert sets(material="buy",only_here=False)==200;print("Vorschläge und Lager stimmen")
    lst=lambda q="":json.loads(g("/api/lists"+q)[2])
    def add(runs,**k):return g("/api/plan",json.dumps({**dict(blueprint=691,me=10,te=20,copy=False,runs=runs),**k}).encode(),O)[0]
    assert g("/api/plan",b"{}")[0]==403 and [add(-1),add(1.5),add(5,blueprint=1),add(4,blueprint=900,me=2,te=4,copy=True),add(1,blueprint=900,me=3,te=4,copy=True)]==[400]*5
    assert add(10)==200 and add(20)==200 and add(3,blueprint=900,me=2,te=4,copy=True)==200 # 20*90 + 3*98
    l=lst();y=l["buy"]["rows"][0];assert len(l["entries"])==2 and [y[k] for k in ("need","have","buy","cost","volume")]==[2094,507,1587,7935,793.5],y
    assert l["buy"]["copy"]=={"de":"Tritanium DE\t1587","en":"Tritanium\t1587"} and [p["count"] for p in y["places"]]==[500,7]
    # Zum Kopieren: die teuerste nötige Order beim Einkauf, eine Stufe unter der besten beim Verkauf
    assert (y["pay"]["hub"],y["pay"]["price"],y["pay"]["own"],y["en"])==("Jita",5,None,"Tritanium") and [(m["hub"],m["count"],m["copy"]["en"]) for m in l["buy"]["multi"]]==[("Jita",1,"Tritanium\t1587")],l["buy"]
    z=l["done"]["rows"][0]["tip"];assert (z["price"],z["best"],z["own"],z["warn"])==(1299,1300,None,[]),z
    assert lst("?deduct=0")["buy"]["rows"][0]["buy"]==2094
    s=next(s for s in l["sell"] if s["hub"]=="Amarr")["rows"][0];assert s["count"]==20 and abs(s["net"]-20*1200*(1-.105))<.01 and s["days"]<1
    q=l["done"]["rows"];assert len(q)==1 and (q[0]["name"],q[0]["count"],q[0]["hub"])==("Rifter",3,"Amarr"),q
    # Baukosten von Hand: Job über 10 Läufe, 900 Tritanium zu 5 und 10 * 37 Jobkosten, je Stück 487. Netto 3 * 1074 = 3222
    u_=q[0]["build"];D=l["done"]["sum"];assert (u_["runs"],u_["me"],u_["copy"],u_["origin"],q[0]["paid"])==(10,10,False,None,None) and abs(u_["unit"]-487)<1e-6 and abs(u_["gain"]-1761)<1e-6 and u_["extra"]==0,q
    assert (D["known"],D["unknown"])==(1,0) and abs(D["cost"]-1461)<1e-6 and abs(D["gain"]-1761)<1e-6,D
    # T2-Kopie im Bauplan: Niemand bietet Datacores an, also ist der Preis unbekannt und nicht 0
    v_=next(z for z in l["entries"] if z["blueprint"]==900);assert (v_["extra"],v_["origin"],l["extra_unknown"])==(0,{"kind":"missing"},True) and u_["material"]==450,v_
    assert add(0,blueprint=900,me=2,te=4,copy=True)==200 and len(lst()["entries"])==1;print("Listen stimmen")
    # Bedarf: 300.000 Verkäufe am Tag, 14 Tage, 10 %: 420.000 Rifter, 3 sind fertig, 20 im Bauplan. Ein Original schafft in 14 Tagen 28.636 Läufe zu 42,24 s.
    nd=lambda q="":json.loads(g("/api/need"+q)[2]);y=nd();r=y["rows"][0];n=r["need"];assert (r["name"],r["hub"],r["state"],n["market"],n["stock"],n["planned"],n["want"],n["runs"],n["limit"])==("Rifter","Amarr","can",420000,3,20,419977,28616,"time"),r
    # Angebot der ganzen Region durch Verkäufe, viel mehr als 30 Tage
    assert (n["here"]["offered"],n["here"]["class"],y["sum"],y["blind"],n["here"]["flow"])==(10**9,"plenty",None,["Tester"],0) and r["missing"]==1,n
    # Auswahl von 7 Läufen: 630 Tritanium zu 5, das vorhandene braucht schon der Bauplan. Erlös 7 * 1200 * 0,895 = 7518, Jobs 7 * 37 = 259
    z=nd("?picks=691-10-20-0-7")["sum"];assert [z[k] for k in ("worth","cost","job","revenue","profit","jobs")]==[3150,3150,259,7518,4109,1] and (z["materials"][0]["need"],z["materials"][0]["have"])==(630,0) and abs(z["time"]-7*42.24)<.01,z
    assert nd("?q=gibtesnicht")["rows"]==[] and nd("?hub=0")["rows"][0]["hub"]=="Jita" and [sets(need_days=v) for v in (0,91,"x",30)]==[400,400,400,200] and nd()["days"]==30 and nd()["rows"][0]["need"]["market"]==900000 and sets(need_days=14)==200
    take=lambda p,h=O:g("/api/need",json.dumps({"picks":p}).encode(),h)[0];k=dict(blueprint=691,me=10,te=20,copy=False);t2=dict(blueprint=900,me=2,te=4,copy=True)
    # Alles oder nichts, vorhandene Einträge werden aufgestockt statt verdoppelt
    assert [take([]),take([{**k,"runs":0}]),take([{**k,"runs":7},{**t2,"runs":99}]),take([{**k,"runs":7}],{})]==[400,400,400,403] and [e["runs"] for e in lst()["entries"]]==[20]
    assert take([{**k,"runs":7},{**t2,"runs":3}])==200 and [(e["id"],e["runs"]) for e in lst()["entries"]]==[(587,27),(901,3)] and nd()["rows"][0]["need"]["planned"]==27,lst()["entries"]
    assert add(0,**t2)==200 and add(20)==200;print("Bedarf stimmt")
    # Von Grund auf: 2 Mega = 30 T2 (3 aus der Kopie, 27 aus 3 erfundenen), 4 Rifter, 2 aus der Reaktion mit PI
    pj=lambda **k:g("/api/project",json.dumps(k).encode(),O);one=lambda i=1:json.loads(g(f"/api/project?id={i}")[2])
    assert [h["id"] for h in json.loads(g("/api/find?q=mega")[2])]==[90] and json.loads(g("/api/find?q=m")[2])==[]
    assert [pj(product=34,count=1)[0],pj(product=90,count=0)[0],pj(id=9,count=2)[0],g("/api/project?id=1")[0]]==[400]*4 and g("/api/project",b"{}")[0]==403
    assert json.loads(pj(product=90,count=2)[2])=={"id":1}
    x=one();S={z["id"]:z for z in x["steps"]};assert [z["id"] for z in x["steps"]][-1]==90 and S[90]["runs"]==2
    assert [z["runs"] for z in S[901]["jobs"]]==[3,10,10,7] and [z["me"] for z in S[901]["jobs"]]==[2]*4 and [z["owned"] for z in S[901]["jobs"]]==[True]+[False]*3
    raw=dict((z["id"],z) for y in x["gather"] for z in y["rows"]);assert raw[34]["need"]==294+980+980+686+360 and raw[70]["need"]==3000 and raw[80]["need"]==12,raw
    assert [y["name"] for y in x["gather"]]==["Mineralien und Erze","Planeten","Für die Invention (Erwartungswert)"] and x["research"][0]["tries"]==6
    # 3300 Tritanium aus Veldspar zu 400 bei 50 %: 17 Portionen
    assert [(y["id"],y["count"]) for y in x["ore"]["rows"]]==[(1230,1700)] and {y["id"] for y in x["blueprints"]}=={900,960,950}
    assert pj(id=1,stock=True)[0]==pj(id=1,tick="m34",on=True)[0]==pj(id=1,base=60)[0]==200 and [pj(id=1,tick="x34",on=True)[0],pj(id=1,base=0)[0]]==[400]*2
    x=one();S={z["id"]:z for z in x["steps"]};assert S[587]["have"]==3 and S[587]["runs"]==1
    raw=dict((z["id"],z) for y in x["gather"] for z in y["rows"]);assert (raw[34]["need"],raw[34]["have"],raw[34]["done"])==(2940+90,507,True);print("Von Grund auf stimmt")
    time.sleep(1);c=json.loads(g("/api/chart?type=587&hub=1&days=30")[2]);assert len(c["days"])==30 and c["days"][-1][1:]==[1200,300000] and c["to"]-c["from"]==30 and c["forecasts"]==[],c
    assert json.loads(g("/api/chart?type=587&hub=4&days=90")[2])["days"]==[] and g("/api/chart?type=587&hub=9&days=30")[0]==g("/api/chart?type=587&hub=1&days=31")[0]==400
    c=json.loads(g("/api/sparks?keys=1-587,0-34,x,4-1")[2]);assert [len(c[k]) for k in ("1-587","0-34","4-1")]==[30,30,0] and len(c)==3
    # Container verkaufen: Kiste mit 500 Tritanium, Hangar mit Kiste, 3 Rifter und einem montierten
    src=lambda:json.loads(g("/api/sources")[2]);ch=lambda k,on=True,h=O:g("/api/source",json.dumps({"key":k,"use":"sell" if on else None}).encode(),h)[0]
    x=src();assert {(z["key"],z["kind"],z["name"],z["count"],z["use"]) for z in x["rows"]}=={("c1","box","Verkaufskiste",1,None),("h60003760","hangar","Jita 4-4",4,None),("h1030000000001","hangar","Struktur 1030000000001",1,None)},x["rows"]
    n1=st["names"];src();assert st["names"]==n1 and x["missing"]==[] and json.loads(g("/api/sale")[2])["state"]=="empty"
    assert [ch("c1",h={}),ch("c99"),ch("h5"),ch("c1"),ch("h60003760")]==[403,400,400,200,200]
    def sale():
        for _ in range(100):
            x=json.loads(g("/api/sale")[2])
            if x["state"]=="ready":return x
            time.sleep(.2)
        raise SystemExit(x)
    x=sale();S={z["id"]:z for z in x["rows"]};assert set(S)=={34,587} and [z["name"] for z in x["excluded"]["assembled"]]==["Container","Rifter"]
    y=S[587];assert (y["verdict"],y["hub"],y["count"],y["price"],y["median"],y["gap"])==("sell","Amarr",3,1200,1200,0) and abs(y["net"]-3600*.895)<.01 and (y["tip"]["price"],y["tip"]["warn"],y["region"])==(1299,[],10000043),y
    # Sofort: 2 zu 900 in der Station, 1 zu 800 regional, die Mindestmenge 50 und die Fünf-Sprünge-Order entfallen
    assert (y["quick"]["hub"],y["quick"]["count"])==("Jita",3) and abs(y["quick"]["net"]-2600*(1-x["sales"][0]))<.01,y["quick"]
    y=S[34];assert y["verdict"]=="hard" and y["count"]==500 and [z["name"] for z in y["boxes"]]==["Verkaufskiste"] and y["needed"]==1800 and y["quick"] is None and not y["quick_open"],y
    assert [(h["hub"],h["count"],h["volume"]) for h in x["hubs"]]==[("Amarr",1,1.5)] and "copy" not in x["hubs"][0] and {b["key"]:b["now"]>0 for b in x["boxes"]}=={"c1":False,"h60003760":True}
    # Mehrere verkaufen: höchstens der freie Bestand, Mindestmengen und ein Hub je Item
    me=json.loads(g("/api/status")[2])["characters"][0]["id"];mu=lambda *l,**k:json.loads(g("/api/multi",json.dumps({"items":l,**k}).encode(),O)[2]);it=lambda i,hub=0,n=None,**k:{"who":me,"id":i,"hub":hub,"count":n,**({"listed":True}|k)}
    x=mu(it(587),it(34,1,20),it(587,1,1));i1,i2=x["items"];assert len(x["items"])==2 and x["state"]=="ready" and x["people"][0]["id"]==me,x
    assert (i1["free"],i1["count"],i1["here"],i1["hub"],i1["order"]["price"],i1["order"]["best"],i1["old"])==(3,3,3,"Jita",1049,1050,False) and i1["from"][0]["here"],i1
    v=1049*3;assert abs(i1["order"]["net"]-(v-v*.075-max(100,v*.03)))<v*.05 and i1["order"]["haul"]==0,i1["order"]
    # Sofort: 2 zu 900 und 1 zu 800. Der niedrigste nötige Preis ist 800, abgezogen wird nur Steuer.
    q=i1["quick"];assert (q["count"],q["isk"],q["price"])==(3,2600,800) and abs(q["net"]-2600*(1-json.loads(g("/api/sale")[2])["sales"][0]))<.01,q
    assert (i2["count"],i2["free"],i2["here"],i2["hub"],i2["quick"]["count"])==(20,500,0,"Amarr",0) and i2["from"]==[{"place":i2["from"][0]["place"],"box":"Verkaufskiste","count":20,"here":False}],i2
    y=mu(it(587,0,99),it(34,0,-5));assert [z["count"] for z in y["items"]]==[3,500] and mu(it(587,1,2))["items"][0]["order"]["price"]==1299
    assert [z["id"] for z in mu(it(587,9),it(34))["items"]]==[34] and mu(it(587,9),{"who":1,"id":587,"hub":0,"listed":True},it(691))["items"][0]["gone"] and g("/api/multi",json.dumps({"items":[it(1)]*301}).encode(),O)[0]==400 and g("/api/multi",b"{}")[0]==403
    # Halbe Steuer und Maklergebühr in Amarr, nur dort und nur bis zum eingetragenen Tag. Eine Maklergebühr von Hand bleibt, wie sie ist.
    se=lambda **k:g("/api/settings",json.dumps(k).encode(),O)[0];am=lambda:(lambda x:(round(x["costs"]["sales"][0],6),round(x["costs"]["sales"][1],6),round(x["costs"]["brokers"][0],6),round(x["costs"]["brokers"][1],6),x["costs"]["deal"]))(json.loads(g("/api/sale")[2]))
    off=am();assert off==(.075,.075,.03,.03,None) and se(amarr_deal=True,amarr_until="2099-01-01")==200 and am()==(.075,.0375,.03,.015,"2099-01-01"),off
    y=next(z for z in sale()["rows"] if z["id"]==587);assert y["hub"]=="Amarr" and abs(y["net"]-3600*.9475)<.01 and abs(mu(it(587,1))["items"][0]["order"]["fees"]-(3897*.0375+100))<.01,y
    assert se(brokers=[None,2,None,None,None])==200 and am()[3]==.02 and se(brokers=[None]*5,amarr_until="2026-01-01")==200 and am()==off and se(amarr_until="x")==400 and se(amarr_deal=False)==200
    # Als verkauft abgehakt zählt nicht mehr als vorhanden, bis es zurückgenommen wird
    so=lambda **k:(lambda r:(r[0],json.loads(r[2])))(g("/api/sold",json.dumps({"who":me,**k}).encode(),O));num=lambda:{z["id"]:z["count"] for z in sale()["rows"]}
    for bad in({"type":587,"hub":9,"count":1},{"type":587,"hub":0,"count":0},{"type":0,"hub":0,"count":1},{"back":77},{"who":1,"type":587,"hub":0,"count":1}):assert so(**bad)[0]==400,bad
    a_,b_=so(type=587,hub=0,count=2)[1]["n"],so(type=34,hub=0,count=500)[1]["n"];assert num()=={587:1};x=mu(it(587),it(34));assert x["items"][0]["count"]==1 and x["items"][1]["gone"] and [(z["id"],z["count"],z["hub"]) for z in x["sold"]]==[(587,2,"Jita"),(34,500,"Jita")],x
    assert so(back=a_)[0]==so(back=b_)[0]==200 and num()=={587:3,34:500} and mu()["sold"]==[] and so(back=a_)[0]==400;print("Mehrere verkaufen stimmt")
    assert ch("h60003760",False)==200 and [z["id"] for z in sale()["rows"]]==[34] and st["buy"]==10;print("Container stimmen")
    # Antworten für den Oberflächentest festhalten
    fix={}
    def snap():
        time.sleep(.6);sale()
        k=["/api/status","/api/overview","/api/advice","/api/lists?deduct=1","/api/lists","/api/industry","/api/projects","/api/sources","/api/sale","/api/sale?quick=0","/api/systems","/api/whole","/api/melt","/api/planets","/api/agents","/api/need"]
        x={u:json.loads(g(u)[2]) for u in k};x["/api/chart"]=json.loads(g("/api/chart?type=587&hub=1&days=90")[2]);x["/api/sparks"]={};x["/api/stations"]=json.loads(g("/api/stations?system=30000142")[2]);x["/api/project"]=json.loads(g("/api/project?id=1")[2]);return x
    fix["ohne Jobs"]=snap()
    # Neustart mit alten Prognosen: zehnmal 1000 statt 1200 ISK, also Faktor 1 + 0,2 * 10/20
    def again(change):
        global p
        time.sleep(1);p.terminate();p.wait();change();p=run()
        for _ in range(60):
            try:return g("/")
            except OSError:time.sleep(.1)
    def old():
        c=sqlite3.connect(d+"/markt.db");now=int(time.time()//86400)
        assert c.execute("SELECT COUNT(*) FROM forecast").fetchone()[0]==5 and c.execute("SELECT COUNT(*) FROM snapshot").fetchone()[0]==3,c.execute("SELECT * FROM forecast").fetchall()
        c.executemany("INSERT INTO forecast VALUES(1,587,?,1000,300000)",[(now-k,) for k in range(10,20)]);c.commit();c.close()
    n=st["hist"];again(old);a=adv();x=a["rows"][0]
    assert st["hist"]==n and x["hub"]=="Amarr" and abs(x["price"]-1320)<.01 and x["volume_factor"]==1 and x["checked"]==10 and x["confidence"]=="hoch",x
    # Empfehlung mit dem üblichen Preis 1200, der korrigierte von 1320 steht daneben
    y=a["top"][0];assert abs(y["price"]-1200)<.01 and abs(y["now"]["price"]-1320)<.01 and y["profit"]<y["now"]["profit"]==x["profit"],y
    assert a["db"]["checked"]==10 and abs(a["db"]["error"]-.2)<1e-9 and a["settings"]["system"]=="Jita"
    c=json.loads(g("/api/chart?type=587&hub=1&days=30")[2])["forecasts"];assert len(c)==10 and c[0][1:]==[1000,1200]
    x=one();assert x["stock"] and x["ore"]["base"]==60 and x["gather"][0]["rows"][0]["done"] and pj(id=1,delete=True)[0]==200 and json.loads(g("/api/projects")[2])==[]
    assert [z["key"] for z in src()["rows"] if z["use"]=="sell"]==["c1"]
    l=lst();assert [e["runs"] for e in l["entries"]]==[20] and abs(l["sell"][0]["rows"][0]["price"]-1320)<.01
    def broken():
        for f in glob.glob(d+"/markt.db-*"):os.remove(f)
        open(d+"/markt.db","wb").write(b"kaputt"*999)
    again(broken);a=adv();assert "defekt" in a["db"]["note"] and a["rows"][0]["price"]==1200 and glob.glob(d+"/markt-defekt-*.db")
    print("Datenbank stimmt")
    # Alte Anmeldung ohne Scope: kein Abruf, alles andere läuft
    ind=lambda:json.loads(g("/api/industry")[2])
    assert not ind()["allowed"] and not ind()["structures"] and st["jobs"]==0 and lst()["slots"] is None and a["rows"][0]["busy"] is None and a["rows"][0]["work"] is None
    loc=g("/login")[1]["Location"];assert "esi-industry.read_character_jobs.v1" in U.unquote(loc)
    st["scp"]=["esi-industry.read_character_jobs.v1"];q=dict(U.parse_qsl(U.urlsplit(loc).query));st["chal"]=q["code_challenge"]
    l=g("/callback?code=c&state="+q["state"])[1]["Location"];assert l=="/",l
    i=ind();assert [(x["id"],x["state"]) for x in i["open"]]==[(2,"ready"),(1,"running"),(3,"paused")] and [x["id"] for x in i["done"]]==[5,4],i
    x=i["open"];assert abs(x[1]["left"]-3600)<30 and abs(x[1]["progress"]-.5)<.01 and abs(x[2]["left"]-6*3600)<5 and x[0]["place"]=="Jita 4-4" and x[2]["image"]=="bpc" and x[2]["units"] is None
    assert [(z["used"],z["all"]) for z in i["slots"]]==[(2,1),(1,1),(0,1)] and i["error"] is None
    a=adv();assert a["top"]==[] and a["left_out"]=={"Blueprint in Benutzung":1}
    assert a["rows"]==a["short"]==[]
    # Job 1 ist jünger als die Assets: 900 der 507 vorhandenen sind schon verbaut
    assert lst()["done"]["rows"]==[] and ch("h60003760")==200 # die Kiste enthält keine Produkte, der Hangar schon
    l=lst();assert l["started"]==1 and l["buy"]["rows"][0]["have"]==0 and l["entries"][0]["busy"]==l["entries"][0]["count"]==1
    assert [(z["name"],z["count"],z["hub"]) for z in l["soon"]]==[("Rifter",12,"Amarr")] and l["done"]["rows"][0]["count"]==3
    assert json.loads(g("/api/overview")[2])["blueprints"][0]["busy"]+json.loads(g("/api/overview")[2])["blueprints"][1]["busy"]==1 and st["jobs"]==1
    k=json.load(open(d+"/jobs.json"));k["asked"]=0;json.dump(k,open(d+"/jobs.json","w"));st["fail"]=True
    i=ind();assert "500" in i["error"] and len(i["open"])==3 and adv()["left_out"] and st["jobs"]==2;print("Industrie stimmt")
    fix["voll"]=snap()
    # Der Bauplan hakt sich ab. Die laufenden Jobs sind älter als der Eintrag und zählen nicht, auch 3 Rifter im Bestand nicht.
    B_J,F_=JOBS[:],st["fail"]
    def jobs(*x,fail=False):JOBS[:]=[*B_J,*x];st["fail"]=fail;k=json.load(open(d+"/jobs.json"));k["asked"]=0;json.dump(k,open(d+"/jobs.json","w"));return lst()
    def rif(l):w=next(z["count"] for z in l["soon"] if z["id"]==587);e=l["entries"][0];return e["wanted"],(e["work"] or {}).get("runs",0),w,l["done"]["rows"][0]["count"],[(z["job"],z["runs"],z["units"],z["name"]) for z in l["built"]]
    N=lambda i,s,n=5,**k:job(i,1,s,n,.02,1,item=8,product_type_id=587,**k)
    l=jobs();assert rif(l)==(20,0,12,3,[]) and l["buy"]["rows"][0]["need"]==1800 and l["tick"] and l["jobs_known"],l
    l=jobs(N(11,"active"));assert rif(l)==(15,5,17,3,[]) and l["buy"]["rows"][0]["need"]==1350,l
    over=N(11,"delivered",completed_date=iso(.03))
    l=jobs(over,fail=True);assert rif(l)[:2]==(15,5) and not l["jobs_known"] # Abruf fehlgeschlagen: nichts ändert sich
    # Abgeholt, im älteren Bestand noch nicht zu sehen: zählt weiter genau einmal
    l=jobs(over);assert rif(l)==(15,0,17,3,[(11,5,5,"Rifter")]) and next(z for z in l["soon"] if z["id"]==587)["work"]["landed"]==5,l
    assert nd()["rows"][0]["need"]["planned"]==15 and nd()["rows"][0]["need"]["running"]==17
    back=lambda i:g("/api/plan",json.dumps({"back":i}).encode(),O)[0]
    assert [back(11),back(11),back(99)]==[200,400,400] and rif(lst())==(20,0,17,3,[]) and rif(jobs(over))[0]==20
    # Mehr Läufe als geplant, dann abgebrochen
    l=jobs(over,N(12,"active",50));assert rif(l)[:2]==(0,20) and l["buy"]["rows"]==[] and l["entries"][0]["units"]==0,l
    assert rif(jobs(over,N(12,"cancelled",50)))==(20,0,17,3,[])
    assert sets(tick=False)==200 and rif(jobs(over,{**N(13,"active"),"start_date":iso(0)}))[:2]==(20,0) and sets(tick=True)==200 and rif(lst())[:2]==(20,0) and sets(tick="ja")==400
    # Für den Oberflächentest: etwas läuft, etwas ist gebaut
    x_=[over,N(14,"delivered",4,completed_date=iso(.03)),N(15,"active",6)]
    for z in x_[1:]:z["start_date"]=iso(.05)
    l=jobs(*x_);assert rif(l)[:2]==(10,6) and [z[0] for z in rif(l)[4]]==[14];fix["gebaut"]=snap()
    json.dump([dict(blueprint=691,me=10,te=20,copy=False,runs=20)],open(d+"/plan.json","w"));assert rif(jobs())==(20,0,12,3,[]);st["fail"]=F_;print("Bauplan stimmt")
    assert ch("h60003760",False)==200
    # Der Container verschwindet: gemeldet, nicht still gelöscht
    st["gone"]=True;k=json.load(open(d+"/character-v2.json"));k["time"]=0;json.dump(k,open(d+"/character-v2.json","w"))
    x=src();assert [(z["key"],z["name"],z["empty"]) for z in x["missing"]]==[("c1","Verkaufskiste",False)] and json.loads(g("/api/sale")[2])["missing"]
    assert ch("c1",False)==200 and src()["missing"]==[];print("Verschwundener Container stimmt")
    # Autostart: Eintrag setzen, genau diesen Befehl starten, ohne Seite sammeln
    if os.name=="nt":
        import winreg
        def reg():
            try:
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER,RUNKEY+"\\Run") as k:return winreg.QueryValueEx(k,"EVE-Handelstool")[0]
            except OSError:return None
        auto=lambda:json.loads(g("/api/status")[2])["autostart"];sw=lambda on:g("/api/autostart",json.dumps({"on":on}).encode(),{"Origin":L})[0]
        assert auto() is False and reg() is None and sw(True)==200 and auto() is True
        c=reg();assert c==f'"{os.path.abspath(sys.argv[1])}" --background',c
        with winreg.CreateKey(winreg.HKEY_CURRENT_USER,RUNKEY+"\\Explorer\\StartupApproved\\Run") as k:winreg.SetValueEx(k,"EVE-Handelstool",0,winreg.REG_BINARY,b"\3"+b"\0"*11)
        assert auto() is False and sw(True)==200 and auto() is True
        p.terminate();p.wait();[os.remove(f) for f in glob.glob(d+"/markt.db*")];n=st["hist"];p=run("--background")
        for _ in range(400):
            if st["hist"]>n:break
            time.sleep(.1)
        assert st["hist"]>n,"sammelt nicht ohne Seite"
        q=run("--background");assert q.wait(10)==0 # der zweite Start beendet sich still
        assert sw(False)==200 and auto() is False and reg() is None
        for k in("\\Run","\\Explorer\\StartupApproved\\Run","\\Explorer\\StartupApproved","\\Explorer",""):winreg.DeleteKey(winreg.HKEY_CURRENT_USER,RUNKEY+k)
        print("Autostart stimmt")
    # Umzug: sichern, am selben Tool wieder einspielen, dann auf dem Server
    here={"Origin":L}
    def files(path):return {k:(json.load(open(path+"/"+k+".json")) if os.path.exists(path+"/"+k+".json") else None) for k in("settings","plan","projects","sale")}
    pj(product=587,count=3);code,h,backup=g("/api/export");assert code==200 and "attachment" in h["Content-Disposition"]
    raw=gzip.decompress(backup);head=json.loads(raw.split(b"\n",2)[1]);before=files(d)
    assert set(head)=={"db","wallet","time","version","settings","plan","projects","sale","roles","plex","plexdays","budget"} and head["db"]>4096 and head["plan"] and head["projects"],head
    for secret in(b"access",b"refresh",CID.encode(),b"scopes"):assert secret not in raw.split(b"\n",2)[1],secret
    assert not glob.glob(d+"/*.tmp")
    json.dump([],open(d+"/plan.json","w"))
    c,h,t=g("/api/import",b"Quatsch",here);assert c==400 and "nichts ge" in t.decode()
    assert g("/api/import",backup)[0]==403 and json.load(open(d+"/plan.json"))==[]
    c,h,t=g("/api/import",backup,here);assert c==200,t
    r=json.loads(t);assert files(d)==before and json.load(open(d+"/"+r["folder"]+"/plan.json"))==[] and os.path.getsize(d+"/"+r["folder"]+"/markt.db")>4096
    assert json.loads(g("/api/status")[2])["name"]=="Tester" and adv()["db"]["note"] is None
    # Eine Anmeldung vom Server wird hier nicht verbraucht, sondern erklärt
    q=dict(U.parse_qsl(U.urlsplit(g("/login")[1]["Location"]).query))
    c,h,t=g("/callback?code=x&state=server-fremd");assert c==200 and "geh\u00f6rt zu deinem Server" in t.decode()
    st["chal"]=q["code_challenge"];assert g("/callback?code=c&state="+q["state"])[1]["Location"]=="/"
    p.terminate();p.wait()
    # Server-Betrieb mit leerem Datenordner
    sd=tempfile.mkdtemp();cf=sd+"/server.conf";open(cf,"w").write(f"DATEN={sd}/daten\nADRESSE=127.0.0.1\nPORT={PORT}\nNAMEN=eve-tool\n")
    def srv():
        global p
        p=subprocess.Popen([*(["wine"] if WINE else []),os.path.abspath(sys.argv[1]),"--server"],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,encoding="utf-8",env={**{k:v for k,v in os.environ.items() if "proxy" not in k.lower()},"WINEDEBUG":"-all","EVE_SSO":b,"EVE_ESI":b,"EVE_SDE":b,"EVE_CONF":cf,"EVE_PORT":PORT})
        return p.stdout.readline()
    assert "l\u00e4uft auf Port "+PORT in srv();code=p.stdout.readline().split(": ")[1].strip()
    jp=lambda u,v,h={}:g(u,json.dumps(v).encode(),{**here,**h})
    ses=lambda h={}:json.loads(g("/api/session",h=h)[2])
    assert ses()=={"ok":False,"setup":True}
    page=g("/")[2].decode();assert "Einrichtungscode" in page and code not in page and "Bauplan" not in page
    ALLE=["worth","status","overview","advice","industry","find?q=a","projects","project?id=1","sources","sale","systems","stations?system=1","chart?type=1&hub=1&days=30","sparks","lists","export","planets","agents","whole","melt","need","trade","wallet","plex","budget"]
    POSTS=["ping","config","settings","plan","project","need","source","import","logout","quit","autostart","leave","eve-login","autologin","check","fresh","multi","sold","trade","character","language","wallet","plex","budget"]
    src_=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),"../src/main.rs"),encoding="utf-8").read()
    known={x.split("?")[0] for x in ALLE+POSTS}|{"session","setup","login"};found=set(__import__("re").findall(r'"/api/([a-z-]+)"',src_));assert found<=known,found-known
    def locked(h={}):
        for u in ALLE:assert g("/api/"+u,h=h)[0]==419,u
        for u in POSTS:assert jp("/api/"+u,{},h)[0]==419,u
        assert g("/login",h=h)[0]==419
    locked();locked({"Cookie":"sitzung=falsch"})
    # Fremde Namen und fremde Seiten
    assert g("/",h={"Host":"boese.example:"+PORT})[0]==403 and g("/",h={"Host":"eve-tool:"+PORT})[0]==200 and g("/",h={"Host":"192.168.1.5:"+PORT})[0]==200
    assert g("/api/login",b'{}',{"Origin":"http://boese.example"})[0]==403 and g("/api/login",b'{}')[0]==403
    PW="Testpasswort "+__import__("secrets").token_hex(6)
    assert jp("/api/login",{"password":""})[0]==403 and jp("/api/setup",{"code":"AAAA","password":PW})[0]==403 and jp("/api/setup",{"code":code,"password":"kurz"})[0]==400
    c,h,t=jp("/api/setup",{"code":code,"password":PW});ck=h["Set-Cookie"];assert c==200 and "HttpOnly" in ck and "SameSite=Strict" in ck
    C={"Cookie":ck.split(";")[0]};assert ses(C)=={"ok":True,"setup":False} and jp("/api/setup",{"code":code,"password":PW})[0]==403
    locked();assert "Bauplan" in g("/",h=C)[2].decode() and g("/",h=C)[1]["X-Frame-Options"]=="DENY"
    s_=json.loads(g("/api/status",h=C)[2]);assert s_["server"] and s_["autostart"] is None and s_["client_id"]==(os.environ.get("EVE_CLIENT_ID") or None)
    assert jp("/api/quit",{},C)[0]==404 and jp("/api/autostart",{"on":True},C)[0]==404
    # EVE-Anmeldung mit kopierter Adresse
    assert jp("/api/config",{"client_id":CID},C)[0]==200
    q=dict(U.parse_qsl(U.urlsplit(g("/login",h=C)[1]["Location"]).query));st["chal"]=q["code_challenge"];assert q["state"].startswith("server-") and q["redirect_uri"]=="http://localhost:8635/callback"
    addr="http://localhost:8635/callback?"
    for bad in("","http://localhost:8635/",addr+"state="+q["state"],"http://boese.example/callback?code=c&state="+q["state"],addr+"code=c&state=server-falsch",addr+"code=c&state="+q["state"][7:]):assert jp("/api/eve-login",{"address":bad},C)[0]==400,bad
    c,h,t=jp("/api/eve-login",{"address":" "+addr+"code=c&state="+q["state"]+"\n"},C);assert c==200,t
    assert jp("/api/eve-login",{"address":addr+"code=c&state="+q["state"]},C)[0]==400 # gilt nur einmal
    assert json.loads(g("/api/status",h=C)[2])["name"]=="Tester"
    # Automatisch übernehmen: nur die Adresse, unter der die Seite gerade offen ist, je Anmeldung gemerkt
    LAN={"Host":"192.168.1.5:"+PORT,"Origin":"http://192.168.1.5:"+PORT};au=lambda h={}:json.loads(g("/api/status",h={**C,**h})[2])["auto"]
    assert au()=={"on":None,"locked":False,"direct":False} and jp("/api/autologin",{"on":True},{**C,"Origin":"http://boese.example"})[0]==403 and jp("/api/autologin",{"on":True},{**LAN})[0]==419
    assert jp("/api/autologin",{"on":True},{**C,**LAN})[0]==200 and au(LAN)=={"on":f"http://192.168.1.5:{PORT}/callback","locked":False,"direct":True} and not au()["direct"]
    def eve(u,h):q=dict(U.parse_qsl(U.urlsplit(g(u,h={**C,**h})[1]["Location"]).query));st["chal"]=q["code_challenge"];return q
    own=f"http://192.168.1.5:{PORT}/callback";q=eve("/login",LAN);assert q["redirect_uri"]==own
    c,h,t=g(f"/callback?code=geheimcode&state={q['state']}",h=LAN);assert c==200 and b"data-server" in t and b"geheimcode" not in t # ohne Cookie, wie nach der Weiterleitung von CCP
    assert jp("/api/eve-login",{"address":addr+"code=geheimcode&state="+q["state"]},{**C,**LAN})[0]==400 and jp("/api/eve-login",{"address":own+"?code=geheimcode&state="+q["state"]},LAN)[0]==419
    assert jp("/api/eve-login",{"address":own+"?code=geheimcode&state="+q["state"]},{**C,**LAN})[0]==200 and "Tester ist angemeldet" in json.loads(g("/api/status",h={**C,**LAN})[2])["news"]
    # Von Hand geht immer, ebenso unter einer anderen Adresse
    for u,h_ in(("/login?with=&manual=1",LAN),("/login?with=",{})):q=eve(u,h_);assert q["redirect_uri"]==addr[:-1]
    assert jp("/api/eve-login",{"address":own+"?code=c&state="+q["state"]},{**C,**LAN})[0]==400 and jp("/api/eve-login",{"address":addr+"code=c&state="+q["state"]},{**C,**LAN})[0]==200
    assert jp("/api/autologin",{"on":False},{**C,**LAN})[0]==200 and eve("/login",LAN)["redirect_uri"]==addr[:-1] and au(LAN)["on"] is None
    # Daten vom PC einspielen
    c,h,t=g("/api/import",backup,{**here,**C});assert c==200,t
    n=files(sd+"/daten");assert n==before,n
    for _ in range(300):
        a=json.loads(g("/api/advice",h=C)[2])
        if a["state"]=="ready":break
        time.sleep(.1)
    assert a["state"]=="ready" and a["db"]["since"] and a["db"]["note"] is None,a["db"]
    assert g("/api/export",h=C)[0]==200 and g("/api/import",backup,here)[0]==419
    # Neustart: Sitzung und Passwort bleiben, kein neuer Code
    p.terminate();p.wait();log_=p.stdout.read();assert "geheimcode" not in log_ and "server-" not in log_,log_;srv();time.sleep(.3);assert ses(C)=={"ok":True,"setup":False}
    for f in glob.glob(sd+"/daten/*"):
        if os.path.isfile(f):assert PW.encode() not in open(f,"rb").read()
    assert jp("/api/leave",{},C)[0]==200;locked(C)
    c,h,t=jp("/api/login",{"password":PW});assert c==200;C={"Cookie":h["Set-Cookie"].split(";")[0]}
    for i in range(5):assert jp("/api/login",{"password":"falsch"})[0]==403
    c,h,t=jp("/api/login",{"password":PW});assert c==429 and "warte" in t.decode() and ses(C)["ok"]
    print("Server und Umzug stimmen")
    p.terminate();p.wait();shutil.rmtree(sd);p=run()
    for _ in range(60):
        try:g("/");break
        except OSError:time.sleep(.1)
    # Ganzer Markt und Wiederaufbereiten in einem eigenen Datenordner
    p.terminate();p.wait();d1=d;d=tempfile.mkdtemp();st["big"]=True;st["gone"]=False;st["scp"]=["a"]
    for i,n in [(500,"Neuschiff"),(501,"Neuschiff Blueprint"),(510,"Skillschiff"),(511,"Skillschiff Blueprint"),(520,"Seltenschiff"),(521,"Seltenschiff Blueprint"),(910,"T2 Neu"),(911,"T2 Neu Blueprint"),(530,"Schrottmodul"),(3381,"Fortgeschritten")]:T.append({**T[1],"typeID":i,"name":{"en":n,"de":n},"metaGroupID":2 if i in(910,911) else 1})
    BP[:]=[BP[0],{"blueprintTypeID":501,"activities":{**act(500,1),"invention":{"time":1,"materials":[{"typeID":80,"quantity":2}],"products":[{"typeID":911,"probability":.5,"quantity":10}],"skills":[]}},"maxProductionLimit":30},
    {"blueprintTypeID":511,"activities":{"manufacturing":{**act(510,1)["manufacturing"],"skills":[{"typeID":3381,"level":2}]}}},{"blueprintTypeID":521,"activities":{"manufacturing":{**act(520,1)["manufacturing"],"materials":[{"typeID":34,"quantity":100},{"typeID":71,"quantity":1}]}}},{"blueprintTypeID":911,"activities":act(910,1),"maxProductionLimit":1}]
    MAP["typeMaterials"].append({"typeID":530,"materials":[{"materialTypeID":34,"quantity":100001}]})
    A.append({"item_id":7,"type_id":530,"quantity":2,"location_id":1,"location_flag":"AutoFit","is_singleton":False})
    p=run()
    for _ in range(60):
        try:g("/");break
        except OSError:time.sleep(.1)
    assert g("/api/config",cfg,O)[0]==200;q=dict(U.parse_qsl(U.urlsplit(g("/login")[1]["Location"]).query));st["chal"]=q["code_challenge"];assert g("/callback?code=c&state="+q["state"])[1]["Location"]=="/"
    assert g("/api/overview")[0]==200 and put()==200
    def until(u):
        for _ in range(200):
            x=json.loads(g(u)[2])
            if x["state"]=="ready":return x
            time.sleep(.1)
        raise SystemExit(x)
    for _ in range(100):
        x=json.loads(g("/api/whole?peek=1")[2])
        if x["state"]!="prices":break
        time.sleep(.1)
    # Die Übersicht lädt nichts nach, erst die Seite
    n=st["hist"];time.sleep(1);assert x["state"]=="loading" and x["open"]==5-1 and st["hist"]==n and json.loads(g("/api/whole?peek=1")[2])["open"]==4,x
    x=until("/api/whole");assert st["hist"]==n+4 and x["counts"]=={"can":0,"away":0,"print":2,"skill":1,"unknown":1} and x["checked"]==5,(x["counts"],st["hist"]-n)
    P={z["id"]:z for z in x["top"]["print"]};assert set(P)=={500,910} and [z["id"] for z in x["top"]["skill"]]==[510] and x["rows"]==[]
    y=P[500];o_=y["offer"];assert (o_["price"],o_["system"],o_["id"],y["me"],y["te"],y["invent"])==(5e6,"Ohne Station",501,0,0,None) and abs(o_["days"]-5e6/y["per_day"])<1e-6
    assert y["material"]==y["runs"]*500 and abs(y["job"]-y["runs"]*400*(.05+.0025+.04))<.01 and abs(y["profit"]-(y["revenue"]-y["material"]-y["job"]))<.01 and y["revenue"]<=y["units"]*3000
    y=P[910];i=y["invent"];assert (i["chance"],i["tries"],i["materials"],i["runs"],i["own"],y["runs"],y["me"],y["te"])==(.5,2,400,10,False,10,2,4),y
    job_=2*400*.02*((.02+.0425)+(.01+.0425));assert abs(i["jobs"]-job_)<1e-6 and abs(y["extra"]-400-job_)<1e-6 and abs(y["profit"]-(y["revenue"]-y["material"]-y["job"]-y["extra"]))<.01 and y["offer"]["id"]==501
    y=x["top"]["skill"][0];assert {z["id"]:(z["need"],z["have"],z["sp"]) for z in y["skills"]}=={3380:(4,3,37255),3381:(2,0,2829)} and y["sp"]==40084 and abs(y["hours"]-40084/1800)<1e-9
    big={"/api/whole":x};w=lambda q:json.loads(g("/api/whole?list=1&"+q)[2])
    x=w("");assert x["hits"]==4 and x["pages"]==1 and [c["name"] for c in x["categories"]]==["Schiff"]
    assert [z["id"] for z in w("state=unknown")["rows"]]==[520] and w("q=neuschiff")["hits"]==1 and w("cat=99")["hits"]==w("hub=1")["hits"]==w("q=zzz")["hits"]==0 and w("hub=0&cat=6")["hits"]==4 and w("page=9")["rows"]==[] and w("page=x")["hits"]==4
    n=st["hist"];until("/api/whole");time.sleep(.5);assert st["hist"]==n;every,mine_=[json.loads(g("/api/need"+q_)[2]) for q_ in ("?all=1","")];assert {r_["state"] for r_ in mine_["rows"]}<={"can"} and {r_["state"] for r_ in every["rows"]}&{"print","skill","unknown"},[(r_["name"],r_["state"]) for r_ in every["rows"]];big["/api/need"]=every;print("Ganzer Markt stimmt")
    # Eigene T2-Kopie: dieselben Kosten je Lauf, in Bauplan, Bedarf und Vorschlägen gleich und abschaltbar
    def stale():
        k=json.load(open(d+"/character-v2.json"));k["time"]=0;json.dump(k,open(d+"/character-v2.json","w"));assert g("/api/overview?force=1")[0]==200
    B.append({"item_id":12,"location_id":1,"type_id":911,"quantity":-2,"material_efficiency":2,"time_efficiency":4,"runs":3});stale();assert add(3,blueprint=911,me=2,te=4,copy=True)==200
    lab=lambda:next(z for z in lst()["entries"] if z["blueprint"]==911);per=(400+job_)/10;v_=lab()
    assert abs(v_["extra"]-3*per)<1e-6 and v_["origin"]=={"kind":"invented","decryptor":None,"guess":False} and abs(lst()["extra"]-3*per)<1e-6 and not lst()["extra_unknown"],(v_,per)
    z=json.loads(g("/api/need?picks=911-2-4-1-3")[2])["sum"];assert abs(z["extra"]-3*per)<1e-6,z
    how(material="buy",only_here=False);z=next(r_ for r_ in adv()["rows"] if r_["id"]==910);assert abs(z["extra"]-z["runs"]*per)<1e-6 and abs(z["profit"]-(z["revenue"]-z["material"]-z["job"]-z["extra"]))<.01,z
    assert sets(invent=False)==200;y=next(r_ for r_ in adv()["rows"] if r_["id"]==910);assert (y["extra"],y["origin"],lab()["extra"])==(0,{"kind":"off"},0) and abs(y["profit"]-z["profit"]-z["extra"])<.01
    assert sets(invent="ja")==400 and sets(reset="build")==200 and lab()["extra"]>0 and add(0,blueprint=911,me=2,te=4,copy=True)==200;B.pop();stale();print("Invention eigener Kopien stimmt")
    ml=lambda **k:sets(**{{"tax":"melt_tax","least":"melt_least"}.get(a,a):b for a,b in k.items()})
    assert [ml(),ml(**{"yield":0,"tax":5,"least":0}),ml(**{"yield":50,"tax":101,"least":0}),ml(**{"yield":50,"tax":5,"least":-1})]==[400]*4
    x=until("/api/melt");assert x["rows"]==[] and (x["yield"],x["tax"],x["least"],x["scrap"])==(50,5,1e6,50) and x["own"]["state"]=="empty"
    assert ml(**{"yield":50,"tax":5,"least":1000})==200;x=until("/api/melt");assert len(x["rows"])==1,x;y=x["rows"][0]
    def fill(book,n):
        z=0
        for pr,k in book:
            z+=pr*min(n,k);n-=min(n,k)
        return z
    def win(n):got=int(100001*.5*n);return fill(BIDS,got)*(1-x["sales"][0])-.05*got*4-fill(ASKS,n)
    n=max(range(1,62),key=win);assert (y["units"],y["hub"],y["cost"])==(n,"Jita",fill(ASKS,n)) and abs(y["profit"]-win(n))<.01 and y["limit"]==120000 and y["copy"]["de"]==f"Schrottmodul\t{n}" and not y["shared"],(y,n,win(n))
    # Einstellungen der anderen Seite bleiben, und umgekehrt
    assert put()==200;z=json.load(open(d+"/settings.json"));assert z["melt_least"]==1000 and z["system"]=="Jita" and "hubs" not in z
    assert ch("c1")==200;until("/api/sale");x=until("/api/melt");z=x["own"]["rows"];big["/api/melt"]=x
    assert [k["id"] for k in z]==[530] and z[0]["melt"]["better"] and z[0]["melt"]["parts"][0]["count"]==100001 and z[0]["melt"]["quick"]["sell"]==0 and abs(z[0]["melt"]["quick"]["melt"]-(400004*(1-x["sales"][0])-.05*400004))<.01,z
    assert next(k for k in sale()["rows"] if k["id"]==530)["melt"]["better"]
    ck_=lambda **k:g("/api/check",json.dumps(k).encode(),O)
    assert g("/api/check",b"{}")[0]==403 and ck_(hub=9,type=530)[0]==ck_(hub=0)[0]==400
    st["offer"]=False;assert json.loads(ck_(hub=0,type=530)[2])["again"] and until("/api/melt")["rows"]==[]
    st["offer"]=True;assert not json.loads(ck_(hub=0,type=530)[2])["again"];print("Wiederaufbereiten stimmt")
    # Planeten und Forschungsagenten: erst ohne Zugriff, dann beide in einer Anmeldung
    F=lambda x:x["costs"]["sales"][0]+x["costs"]["brokers"][0]
    pl=lambda:json.loads(g("/api/planets")[2]);ag=lambda:json.loads(g("/api/agents")[2]);PRICE.update({71:550,80:60000});st["fail"]=False
    assert not pl()["allowed"] and not ag()["allowed"] and st["pi"]==st["rp"]==0 and [o["key"] for o in json.loads(g("/api/status")[2])["optional"]]==["structures","planets","agents","orders","standings","wallet"]
    l=U.unquote(g("/callback?error=invalid_scope&error_description=x")[1]["Location"]);assert "Haken" in U.unquote_plus(l),l
    l=lambda w:dict(U.parse_qsl(U.urlsplit(g("/login"+w)[1]["Location"]).query))
    assert "planets" not in l("")["scope"] and "agents" in l("?with=agents")["scope"] and "planets" not in l("?with=agents")["scope"]
    q=l("?with=planets,agents,orders,standings");S_=[z for z in q["scope"].split() if any(k in z for k in("planets","agents","orders","standings"))]
    assert sorted(S_)==["esi-characters.read_agents_research.v1","esi-characters.read_standings.v1","esi-markets.read_character_orders.v1","esi-planets.manage_planets.v1"]
    st["scp"]=S_;st["chal"]=q["code_challenge"];assert g("/callback?code=c&state="+q["state"])[1]["Location"]=="/";assert all(z in l("")["scope"] for z in S_)
    st["pi"]=st["rp"]=0;again(lambda:None);until("/api/whole");st["rp"]=max(st["rp"],0)
    x=until("/api/planets");c={z["id"]:z for z in x["colonies"]};assert [z["id"] for z in x["colonies"]]==[2,1,3] and [z["name"] for z in x["colonies"]]==["Jita IV","Jita I","Jita XIX"] and c[1]["system"]=="Jita" and c[1]["image"]==2016,x
    k=c[1]["programs"][0];assert k["running"] and k["got"]<k["total"] and abs(k["per_day"]-k["total"]/2)<1e-6 and abs(c[1]["seen"]-time.time()+36*3600)<60 and not c[2]["programs"][0]["running"] and c[2]["makes"]==c[3]["makes"]==c[3]["store"]==[]
    assert {z["id"]:z["count"] for z in c[1]["store"]}=={71:50} and c[1]["plants"][0]["busy"]==1 and {z["id"]:z["per_day"] for z in c[1]["makes"]}=={71:960,70:k["per_day"]-144000}
    y=next(z for z in x["products"] if z["id"]==71);assert (y["hub"],y["price"],y["per_day"],y["toll"])==("Jita",500,960,960*400*.1) and abs(y["value"]-(960*500*(1-F(x))-38400))<.01 and y["next"] is None and x["tax"]==10
    tax=lambda v:sets(poco=v);assert tax(101)==tax(-1)==tax("x")==400 and tax(20)==200 and next(z for z in pl()["products"] if z["id"]==71)["toll"]==76800 and tax(10)==200
    n=st["pi"];pl();assert st["pi"]==n
    # Einkaufsliste: Lieferung und Lager stehen dabei, abgezogen wird erst mit dem eigenen Schalter
    assert add(100)==200 if False else g("/api/plan",json.dumps(dict(blueprint=521,me=0,te=0,copy=False,runs=100)).encode(),O)[0]==200
    B_=lambda q:next(z for z in json.loads(g("/api/lists?"+q)[2])["buy"]["rows"] if z["id"]==71)
    y=B_("deduct=1");assert (y["buy"],y["planet"]["per_day"],y["on_planets"])==(100,960,[{"place":"Jita I","count":50}]) and abs(y["planet"]["days"]-100/960)<1e-9 and B_("deduct=1&planets=1")["buy"]==50==B_("deduct=0&planets=1")["buy"],y
    i=json.loads(jp("/api/project",{"product":520,"count":100})[2] if False else g("/api/project",json.dumps({"product":520,"count":100}).encode(),O)[2])["id"]
    P_=lambda:json.loads(g(f"/api/project?id={i}")[2]);y=P_();assert [(z["id"],z["need"],z["per_day"],z["stored"]) for z in y["planets"]][0]==(71,100,960,50) and not y["planet_stock"],y["planets"]
    assert g("/api/project",json.dumps({"id":i,"planets":True}).encode(),O)[0]==200;y=P_();assert y["planet_stock"] and y["planets"][0]["need"]==50
    # Forschungsagent: 250,5 Punkte, also zwei Datacores
    x=until("/api/agents");y=x["rows"][0];assert (y["cores"],y["core"],y["level"],y["skill"],y["verdict"],y["price"])==(2,80,4,3,"fetch",60000) and abs(y["points"]-250.5)<.1,y
    assert abs(y["profit"]-2*(60000*(1-F(x))-10000))<.01 and abs(y["daily"]-(60000*(1-F(x))-10000))<.01 and x["fetch"]==y["profit"] and x["fields"][0]["agents"]==1 and abs(x["fields"][0]["per_day"]-1.2*49)<1e-9
    lo=lambda v:sets(cores_least=v);assert lo(-1)==400 and lo(5e6)==200 and ag()["least"]==5e6
    j_=json.loads(g("/api/project",json.dumps({"product":910,"count":1}).encode(),O)[2])["id"];y=ag()["rows"][0];assert y["verdict"]=="keep" and y["need"]>0
    r_=next(z for z in json.loads(g(f"/api/project?id={j_}")[2])["gather"][-1]["rows"] if z["id"]==80);assert (r_["points"]["now"],r_["points"]["per_day"])==(2,1)
    big["/api/planets"]=pl();big["/api/agents"]=ag();y=json.loads(g("/api/lists?deduct=1")[2]);assert y["has_planets"]
    # Fehler bei CCP: alte Werte bleiben. Ohne Agenten und Kolonien bleiben die Seiten leer.
    def old_(*f):
        for n_ in f:k=json.load(open(d+"/"+n_));k["asked"]=0;json.dump(k,open(d+"/"+n_,"w"))
    st["fail"]=True;old_("planets.json");x=pl();assert "500" in x["error"] and len(x["colonies"])==3;st["fail"]=False
    st["cols"]=0;st["idle"]=True;old_("planets.json","agents.json");x=pl();y=ag();assert x["colonies"]==x["products"]==[] and x["known"] and y["rows"]==[] and len(y["fields"])==1
    big0={"/api/planets":x,"/api/agents":y};assert g("/api/logout",b"{}",O)[0]==200 and not os.path.exists(d+"/planets.json") and not os.path.exists(d+"/agents.json")
    assert "planets" in l("")["scope"];print("Planeten und Forschungsagenten stimmen")
    p.terminate();p.wait();shutil.rmtree(d);d=d1;st["big"]=False;p=run()
    for _ in range(60):
        try:g("/");break
        except OSError:time.sleep(.1)
    fix["voll"].update(big);fix["voll"]["/api/advice"]["settings"]["next"]=True
    x=json.loads(json.dumps(fix["voll"]));x["/api/whole"].update(top={"print":[],"skill":[]},rows=[],hits=0,pages=0);x["/api/melt"].update(rows=[],found=0,own={"state":"empty","missing":[],"rows":[]});x["/api/overview"].update(assets=[],skills=[],blueprints=[]);x["/api/advice"].update(rows=[],top=[],left_out={},weak={},found=0,first=[],first_count=0,short=[],short_count=0);x["/api/need"].update(rows=[],found=0);x["/api/projects"]=[];x["/api/sources"].update(rows=[],missing=[])
    x["/api/sale"]=x["/api/sale?quick=0"]={k:v for k,v in x["/api/sale"].items() if k in("excluded","progress","error","stock_time")}|{"state":"empty","chosen":0,"missing":[]};x["/api/industry"].update(open=[],done=[])
    for u in("/api/lists","/api/lists?deduct=1"):
        l=x[u];l.update(entries=[],steps=[],sell=[],soon=[]);l["buy"].update(rows=[],cost=0,volume=0,short=0,multi=[]);l["done"].update(rows=[],kept=[])
    x.update(big0);fix["leer"]=x;json.dump(fix,open(d+"/antworten.json","w"))
    if shutil.which("node"):subprocess.run(["node",os.path.join(os.path.dirname(os.path.abspath(__file__)),"oberflaeche.js"),d+"/antworten.json"],check=True);subprocess.run(["node",os.path.join(os.path.dirname(os.path.abspath(__file__)),"erneuern.js"),d+"/antworten.json"],check=True)
    if "--hold" in sys.argv:HOLDING=True;print("HOLD",flush=True);time.sleep(int(os.environ.get("HOLD","25")))
    assert g("/api/logout",b"{}",O)[0]==200 and not os.path.exists(d+"/login.bin") and not os.path.exists(d+"/jobs.json");print("ALLE TESTS OK")
finally:p.terminate()
