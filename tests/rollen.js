// Rollen der Charaktere in Übersicht, Umschaltern, Anmeldung und Einstellungen. Aufruf: node tests/rollen.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8'),wait=ms=>new Promise(r=>setTimeout(r,ms));
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const has=(t,...w)=>w.forEach(x=>assert(t.includes(x),`${x} fehlt: ${t}`)),not=(t,...w)=>w.forEach(x=>assert(!t.includes(x),`${x} zu viel: ${t}`));
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),[main,alt,third]=fix['/api/status'].characters.map(c=>c.id);
for(const c of fix['/api/status'].characters)c.expired=false;
async function start(roles){const f=structuredClone(fix);f['/api/status'].characters.forEach(c=>c.roles=roles[c.id]||[]);f['/api/trade'].people.forEach(c=>c.roles=roles[c.id]||[]);const p=await load(f);await p.page('dash');
p.go=async(t,w)=>{p.run(`tab='${t}';OPEN.set('sidelines',true);if(EXTRA&&EXTRA.tab!==tab)EXTRA=null;view();enter()`);if(w!=null)p.run(`setWho(${w})`);await wait(80);return p.ids.view.textContent};p.tabs=()=>p.ids.folk.querySelectorAll('button').map(b=>b.dataset.f);p.links=()=>p.ids.view.querySelectorAll('a');return p}
// Keine Rollen: alles wie bisher
let p=await start({}),t=await p.go('dash',0);has(t,'Haupt, Fertigung','Alt Eins, Fertigung','Rollen für deine Charaktere festlegen');not(t,'Außerhalb der Rollen','Weitere Bereiche','Kein Charakter hat die Rolle');
await p.go('industry');assert.deepEqual(p.tabs(),['who-0',`who-${main}`,`who-${alt}`,`who-${third}`]);not(p.ids.view.textContent,'Ohne die Rolle');assert.deepEqual(p.errors,[]);
// Haupt handelt, Alt Eins baut und forscht
p=await start({[main]:['trade'],[alt]:['build','research'],[third]:['planets']});t=await p.go('dash',0);
has(t,'Alt Eins, Fertigung','Alt Eins, verkaufen in Jita','Außerhalb der Rollen: Alt Eins hat','1 Agent forscht');not(t,'Haupt, Fertigung','Haupt, verkaufen in','1 Kolonie','Kein Charakter hat die Rolle');
// Alt Zwei braucht für Planeten keine Assets: nicht zum Anmelden auffordern, aber sagen, dass er im Wert fehlt
has(t,'Im Wert nicht enthalten, weil der Zugriff auf Assets fehlt: Alt Zwei.');assert.equal(p.run('$("#ready").textContent'),'1');
has(p.ids.folk.textContent,'Haupt, Handel','Bauen, Forschung','Planeten');
// Order ohne Handelsrolle: sichtbar, aber kein Hinweis zum Nachbessern, und der Klick öffnet sie trotzdem
const orders=p.run(`outside(['orders']).filter(Boolean).map(e=>e.textContent)`);assert.equal(orders.length,1);has(orders[0],'Alt Eins hat','Order');
t=await p.go('trade');has(t,'Ohne die Rolle „Handel“ und deshalb nicht gezeigt: Alt Eins, Alt Zwei.','Außerhalb der Rollen: Alt Eins hat');const pick=()=>p.ids.view.querySelectorAll('select').find(s=>s.dataset.f==='t-who').querySelectorAll('option').map(o=>+o.value);assert.deepEqual(pick(),[main]);
p.run(`EXTRA={tab:'trade',id:${alt}};TR.who=${alt};view()`);assert.deepEqual(pick(),[main,alt]);
// Umschalter: nur wer die Rolle hat
t=await p.go('industry');assert.deepEqual(p.tabs(),[`who-${alt}`]);has(t,'Slasher','Ohne die Rolle „Bauen“ und deshalb nicht gezeigt: Haupt, Alt Zwei.');not(t,'Rifter');
t=await p.go('advice');assert.equal(p.run('advC().id'),alt);has(t,'Slasher');
t=await p.go('plan');has(t,'Gilt für Haupt','Haupt hat die Rolle „Bauen“ nicht','Alt Eins');
// Einzelner Charakter: nur seine Bereiche, der Rest darunter
t=await p.go('dash',main);has(t,'Rollen: Handel.','Weitere Bereiche','Marktorders','Wert der Assets');not(t,'Laufende Jobs','Jetzt bauen','Forschungsagenten','Planeten','Freie Slots nutzen');
const f=p.ids.view.querySelectorAll('details').find(d=>d.textContent.includes('Weitere Bereiche'));f.open=true;f.ontoggle();has(f.textContent,'Laufende Jobs','Jetzt bauen','Planeten','Forschungsagenten');
p.links().find(a=>a.textContent==='Industrie').listeners?.click?.forEach(x=>x());p.run(`EXTRA={tab:'industry',id:${main}}`);t=await p.go('industry');has(t,'Rifter');assert.deepEqual(p.tabs(),['who-0',`who-${alt}`,`who-${main}`]);
t=await p.go('planets');assert.equal(p.run('EXTRA'),null);
// Fertiger Job ohne Rolle „Bauen“
p=await start({[alt]:['trade'],[main]:['build'],[third]:['build']});t=await p.go('dash',0);has(t,'Außerhalb der Rollen: Alt Eins hat einen fertigen Job.');not(t,'fertigen Job abholen','Alt Eins, Fertigung');t=await p.go('dash',alt);has(t,'Außerhalb der Rollen: Alt Eins hat einen fertigen Job.');
t=await p.go('industry',0);has(t,'Außerhalb der Rollen: Alt Eins hat einen fertigen Job.');
// Niemand mit der Rolle: alle zeigen und es sagen
p=await start({[main]:['trade'],[alt]:['trade'],[third]:['trade']});t=await p.go('dash',0);has(t,'Kein Charakter hat die Rolle „Bauen“, deshalb siehst du hier alle.','Haupt, Fertigung','Alt Eins, Fertigung');not(t,'Außerhalb der Rollen');
t=await p.go('industry',0);has(t,'Kein Charakter hat die Rolle „Bauen“');assert.equal(p.tabs().length,4);
// Anmeldung: passende Zugriffe vorgewählt und abwählbar
p=await start({[third]:['planets','trade']});const url=w=>p.run(`login(folks().find(c=>c.id===${w}),'planets').querySelectorAll('a')[0].href`);assert.deepEqual(new Set(url(third).split('with=')[1].split(',')),new Set(['orders','standings','assets','wallet','planets']));
p.run(`{const b=login(folks().find(c=>c.id===${third}),'planets'),d=b.querySelectorAll('details').find(d=>d.textContent.includes('Zugriffe auswählen'));d.open=true;d.ontoggle();const i=d.querySelectorAll('input').find(i=>i.dataset.f.endsWith('-standings'));i.checked=false;i.onchange()}`);assert(!url(third).includes('standings')&&url(third).includes('planets'));
// Einstellungen: ankreuzen speichert, unbekannte Rollen werden übergangen
p.run(`tab='settings';view()`);const box=k=>p.ids.people.querySelectorAll('input').find(i=>i.dataset.f===`role-${alt}-${k}`);assert.equal(p.ids.people.querySelectorAll('input').filter(i=>/^role-/.test(i.dataset.f||'')).length,12);
for(const k of['trade','build']){const i=box(k);i.checked=true;i.onchange()}await wait(60);assert.deepEqual(p.posts.filter(x=>x[0]==='/api/character').map(x=>x[1]),[{id:alt,do:'roles',roles:['trade']},{id:alt,do:'roles',roles:['build','trade']}]);assert(box('build').checked);
has(p.ids.people.textContent,'Für die gewählten Rollen fehlen noch diese Zugriffe: Planeten, Eigene Marktorders, Standings');
p.run(`folks()[1].roles=['fliegen']`);assert.equal(p.run(`does(folks()[1],'build')`),true);
// Ein einziger Charakter mit Rolle
p=await start({[main]:['trade']});p.run('ST.characters=ST.characters.slice(0,1)');t=await p.go('dash');has(t,'Rollen: Handel.','Weitere Bereiche');not(t,'Laufende Jobs','undefined','NaN');assert.deepEqual(p.errors,[]);
console.log('Oberfläche stimmt: Rollen')})().catch(e=>{console.error(e);process.exit(1)});
