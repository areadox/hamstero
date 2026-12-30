// Seite „Wallet“, Meldungen, Zähler und Kontostand in der Übersicht. Aufruf: node tests/wallet.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8'),wait=ms=>new Promise(r=>setTimeout(r,ms));
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const has=(t,...w)=>w.forEach(x=>assert(t.includes(x),`${x} fehlt: ${t}`)),not=(t,...w)=>w.forEach(x=>assert(!t.includes(x),`${x} zu viel: ${t}`));
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),[main,alt]=fix['/api/status'].characters.map(c=>c.id);
const p=await load(fix);let t=await p.page('dash');has(t,'Meldungen 2','Verkauft: 40 ×','Mit Verlust verkauft','Kontostand');assert.equal(p.run(`$('#unread').textContent`),'2');
p.run(`localStorage.money='0';view()`);not(p.ids.view.textContent,'Kontostand');p.run(`localStorage.money='1'`);
await p.page('wallet');t=p.full;has(t,'Meldungen (2 neu)','123,46 Tsd ISK'.slice(0,6),'Einnahmen aus Verkäufen','Verlauf des Kontostands','Gelesen (','Nicht enthalten: Haupt');assert.deepEqual(p.errors,[]);p.run(`SEG.set('walletpage','Meldungen');view()`);
has(p.run(`WAL.people.flatMap(p=>(p.rows||[]).filter(r=>!r.buy)).map(r=>[dealFacts(r)].flat().map(e=>e.textContent)).join()`),'Verkaufssteuer laut Journal','Verkaufssteuer, berechnet','nicht eindeutig zuzuordnen');
has(p.ids.view.textContent,'Wallet zum ersten Mal gelesen','Es zählt nur dein eigenes Wallet');
// Nach Charakter und Art filtern
p.run(`setWho(${main})`);t=p.ids.view.textContent;has(t,'fehlt der Zugriff auf das Wallet');not(t,'Verkauft: 40');p.run(`setWho(${alt});NKIND='loss';view()`);t=p.ids.view.textContent;has(t,'Meldungen (1 neu)','Mit Verlust verkauft');not(t,'Verkauft: 40');p.run(`NKIND='';view()`);
// Gelesen: erst eine, dann alle
const btn=f=>p.ids.view.querySelectorAll('button').find(b=>b.dataset.f===f);p.ids.view.querySelectorAll('button').find(b=>b.textContent==='Gelesen').onclick();await wait(30);const sent=()=>p.posts.filter(x=>x[0]==='/api/wallet').map(x=>x[1]);
assert.equal(sent()[0].ids.length,1);assert.equal(sent()[0].who,alt);assert.equal(p.run(`$('#unread').textContent`),'1');btn('b-allread').onclick();await wait(30);assert.equal(sent().length,2);assert.equal(p.run(`$('#unread').hidden`),true);has(p.ids.view.textContent,'Nichts Neues.');
// Abmelden fragt, was mit den Daten passiert. Beim Hauptcharakter ist nichts gespeichert, also keine Frage.
assert.equal(p.run(`purse(mainC()).stored`),false);
// Echter Einkaufspreis mit Quelle
p.run(`FT.who=${alt};setWho(${alt})`);await p.page('trade');p.run(`tab='sell';SEG.set('sellpage','Bereit');view()`);has(p.ids.view.textContent,'laut Wallet');
for(const[s,w]of[[{from:'mixed',price:5,known:2,have:9},'deshalb zählen hier die Baukosten'],[{from:'order',price:5},'letzten Kauforder'],[{from:'wallet',price:5,known:2,have:9,name:'X'},'laut Wallet von X']])has(p.run(`paidWhy(${JSON.stringify({source:s})})`),w);
assert.deepEqual(p.errors,[]);console.log('Oberfläche stimmt: Wallet')})().catch(e=>{console.error(e);process.exit(1)});
