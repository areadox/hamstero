// Umschalter für Charaktere in der Übersicht und auf den Seiten. Haupt ohne Planeten und Agenten, Alt Eins mit allem, Alt Zwei abgemeldet.
// Aufruf: node tests/charaktere.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8'),wait=ms=>new Promise(r=>setTimeout(r,ms));
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),p=await load(fix),V=()=>p.ids.view.textContent,go=async(t,w)=>{p.run(`tab='${t}';OPEN.set('sidelines',true);view();enter()`);if(w!=null)p.run(`setWho(${w})`);await wait(80);return V()};
const [main,alt,third]=fix['/api/status'].characters.map(c=>c.id),has=(t,...w)=>w.forEach(x=>assert(t.includes(x),`${x} fehlt: ${t}`)),not=(t,...w)=>w.forEach(x=>assert(!t.includes(x),`${x} zu viel: ${t}`));
// Alle: Jobs beider Charaktere mit Namen, Fehlendes benannt und nicht als 0
let t=await go('dash');has(t,'Alt Eins: Jita 4-4','1 fertigen Job abholen','Haupt, Fertigung','Alt Eins, Fertigung','Extraktoren auf einem Planeten neu starten','Alt Eins, verkaufen in Jita','Nicht enthalten: Haupt, Alt Zwei','Nicht enthalten: Alt Zwei','1 Kolonie','1 Agent forscht','Wert der Assets','Zusammen');assert.deepEqual(p.errors,[]);
assert.equal(p.run('$("#ready").textContent'),'1');const sum=[main,alt].reduce((a,w)=>a+fix['/api/worth?who='+w].value,0);has(t,p.run(`isk(${sum})`));
assert.equal(p.ids.folk.hidden,false);assert.deepEqual(p.ids.folk.querySelectorAll('button').map(b=>b.dataset.f),['who-0',...[main,alt,third].map(i=>'who-'+i)]);has(p.ids.folk.textContent,'Alle','Haupt');
for(const d of p.ids.view.querySelectorAll('details')){d.open=true;d.ontoggle()}t=V();has(t,'Für Haupt fehlt der Zugriff auf Planeten.','Die Anmeldung von Alt Zwei ist abgelaufen.','Alt Zwei neu anmelden','In deiner EVE-Anwendung muss dafür auch ausgewählt sein');not(t,'undefined','NaN');
const url=n=>p.ids.view.querySelectorAll('a').find(a=>a.textContent===n).href;const u=url('Alt Zwei neu anmelden');assert(u.startsWith('/login?side=1&with=')&&['assets','blueprints','jobs'].every(x=>u.includes(x)),u);assert(/^\/login\?with=/.test(url('Haupt neu anmelden')));
// Der Knopf für den Bauplan gehört nur zum Hauptcharakter
not(p.ids.view.querySelectorAll('button').map(b=>b.textContent).join(),'In den Bauplan');
// Einzelne Charaktere: nur ihre Daten
t=await go('dash',alt);has(t,'Slasher','Jita 4-4','1 Kolonie');not(t,'Alt Eins: Jita','Alt Eins, ','Haupt, ','Nicht enthalten','Lager für fertige');assert.equal(p.store.who,alt);
t=await go('dash',main);not(t,'Slasher','fertigen Job abholen','1 Kolonie');has(t,'Für Haupt fehlt der Zugriff auf Planeten.');
t=await go('dash',third);has(t,'Die Anmeldung von Alt Zwei ist abgelaufen.');not(t,'Slasher','0 ISK','Gerade läuft kein Job');
// Seiten mit Umschalter
t=await go('industry',0);has(t,'Haupt','Alt Eins','Nicht enthalten: Alt Zwei','1 Job zum Abholen');t=await go('industry',main);not(t,'Slasher');t=await go('industry',alt);has(t,'Slasher');not(t,'Rifter');
t=await go('planets',0);has(t,'Auf einem Planeten sind Extraktoren abgelaufen','Nicht enthalten: Haupt, Alt Zwei');t=await go('agents',alt);has(t,'1 Agent forscht');
t=await go('advice',alt);has(t,'Slasher lohnt sich für Alt Eins am meisten','Bauplan und Listen gelten nur für Haupt');assert(!p.ids.view.querySelectorAll('button').some(b=>/Bauplan/.test(b.textContent)));assert(!p.ids.folk.querySelectorAll('button').some(b=>b.textContent==='Alle'));
p.run('WHO=0;AWHO=0');t=await go('advice');not(t,'Slasher');has(await go('plan'),'Gilt für Haupt');assert.equal(p.ids.folk.hidden,true);
// Entfernter Charakter: zurück auf „Alle“. Nur ein Charakter: kein Umschalter.
p.run('WHO=999');await go('dash');assert.equal(p.run('who()'),0);
p.run('ST.characters=ST.characters.slice(0,1)');t=await go('dash');assert.equal(p.ids.folk.hidden,true);not(t,'Nicht enthalten','Wert der Assets','fehlt der Zugriff');
// Viele Charaktere: Auswahlfeld
p.run('ST.characters=[1,2,3,4,5,6].map(i=>({id:i,name:"C "+i,main:i===1,expired:i>1}))');await go('dash');assert.equal(p.ids.folk.className,'many');assert.deepEqual(p.errors,[]);
console.log('Oberfläche stimmt: Charaktere')})().catch(e=>{console.error(e);process.exit(1)});
