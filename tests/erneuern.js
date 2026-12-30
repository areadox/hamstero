// Prüft mit gestellter Uhr, wie sich die Seite selbst erneuert. Aufruf: node tests/erneuern.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8');
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const wait=ms=>new Promise(r=>setTimeout(r,ms));
(async()=>{const all=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),fix=JSON.parse(JSON.stringify(all.voll)),MIN=60000;fix['/api/trade']??={state:'idle'};
// calls zählt die Abrufe, down stört das Netz, version und status verändern die Antworten
async function open(){const p=await load(fix);p.run(`var CALLS=[],DOWN=false,STATUS=0,VERSION='1',SHIFT=0,RELOADS=0;{const real=fetch,now=Date.now.bind(Date);Date=class extends Date{constructor(...a){super(...(a.length?a:[now()+SHIFT]))}static now(){return now()+SHIFT}};location.reload=()=>RELOADS++;
fetch=async(p,o)=>{CALLS.push(p.split('?')[0]);if(DOWN)throw Error('Netz');if(STATUS)return{ok:false,status:STATUS,headers:{get:()=>VERSION},json:async()=>({error:'Fehler '+STATUS})};const r=await real(p,o);return{ok:r.ok,status:r.status??200,json:()=>r.json(),headers:{get:()=>VERSION}}}};document.hidden=false`);
return Object.assign(p,{async on(min){const n=p.run('CALLS.length');p.run(`SHIFT+=${min*MIN};beat()`);await wait(30);return p.run(`CALLS.slice(${n})`)},async go(t){p.run(`tab='${t}';view();enter()`);await wait(40)},fresh:()=>p.ids.fresh.textContent})}
const has=(l,...x)=>x.forEach(k=>assert(l.includes('/api/'+k),`${k} fehlt: ${l}`)),none=(l,...x)=>x.forEach(k=>assert(!l.includes('/api/'+k),`${k} zu viel: ${l}`));

{const p=await open();await p.go('assets');let c=await p.on(0);assert.deepEqual([...c],[]);assert(/Aktualisiert um .*nächster Abruf in/.test(p.fresh()),p.fresh());
// Listen alle fünf Minuten, der Bestand erst, wenn CCP Neues haben kann
c=await p.on(4);none(c,'overview','advice','lists');c=await p.on(2);has(c,'advice','lists','industry');none(c,'overview');
fix['/api/overview'].wait=0;c=await p.on(61);has(c,'overview');assert.equal(p.run('D.name'),fix['/api/overview'].name);
// Neuer Bestand rechnet die offenen Listen gleich neu
await p.on(0);p.run('SHIFT+=0');fix['/api/overview']={...fix['/api/overview'],time:fix['/api/overview'].time+3600,wait:3600,assets:[]};p.run(`feed('own').due=Date.now()`);await p.on(0);assert.equal(p.run('D.assets.length'),0);c=await p.on(0);has(c,'advice','lists');none(c,'overview');
p.run(`FEEDS.forEach((x,n)=>assertDue(n,x));function assertDue(){}`);assert.deepEqual(p.errors,[]);console.log('Zeitplan und neuer Bestand stimmen')}

// Im Hintergrund seltener, nach einer Stunde nicht mehr, beim Zurückkommen sofort
{const p=await open();await p.go('sell');p.run('document.hidden=true;beat()');let c=await p.on(6);assert.deepEqual([...c],[]);c=await p.on(10);has(c,'lists');await p.on(50);c=await p.on(600);assert.deepEqual([...c],[]);
p.run('document.hidden=false;CALLS.length=0;wakeUp()');await wait(40);c=p.run('CALLS');has(c,'lists','advice','overview','ping');console.log('Hintergrund und Zurückkommen stimmen')}

// Netzfehler: alte Daten bleiben, der Abstand wächst, danach geht es allein weiter
{const p=await open();await p.go('sell');const old=p.run('L');p.run('DOWN=true');await p.on(6);assert.equal(p.run('L'),old);await p.on(0);assert(p.fresh().includes('Keine neuen Daten')&&p.fresh().includes('Neuer Versuch'),p.fresh());
const gap=()=>p.run(`Math.round((feed('lists').due-Date.now())/1000)`),g=[gap()];for(let i=0;i<7;i++){await p.on(11);g.push(gap())}assert.deepEqual(g,[30,60,120,240,480,600,600,600]);assert(p.ids.err.textContent);
p.run('DOWN=false;CALLS.length=0;wakeUp()');await wait(40);has(p.run('CALLS'),'lists');await p.on(0);assert.equal(p.ids.err.textContent,'');assert(p.fresh().startsWith('Aktualisiert'),p.fresh());console.log('Netzfehler stimmen')}

// Ausgeschaltet: nichts von allein, nur Angefangenes lädt fertig
{const p=await open();await p.go('sell');p.store.fresh='0';let c=await p.on(120);assert.deepEqual([...c],[]);assert(p.fresh().includes('ausgeschaltet'));p.run(`queue('lists',lists,2000)`);c=await p.on(1);assert.deepEqual([...c],['/api/lists']);console.log('Schalter stimmt')}

// Neue Version: einmal neu laden, nie beim Tippen, keine Schleife
{const p=await open();p.run(`var sessionStorage={removeItem(k){delete this[k]}}`);await p.go('sell');p.run(`VERSION='2'`);p.run(`document.activeElement=Object.assign(document.createElement('input'),{tagName:'INPUT',type:'text',value:'abc',was:''})`);await p.on(6);await p.on(1);assert.equal(p.run('RELOADS'),0);
p.run('document.activeElement=document.body');await p.on(1);assert.equal(p.run('RELOADS'),1);const k=JSON.parse(p.run('sessionStorage.kept'));assert.equal(k.tab,'sell');await p.on(1);await p.on(1);assert.equal(p.run('RELOADS'),1);
p.run(`OPEN.set('x',true);FW.q='';reloadPage();OPEN.clear();restore()`);assert.equal(p.run(`OPEN.get('x')`),true);assert.equal(p.run('sessionStorage.kept'),undefined);console.log('Neue Version stimmt')}

// Serveranmeldung abgelaufen: Seite neu laden, dort steht die Anmeldung. EVE-Anmeldung abgelaufen: Anmeldeseite, kein stilles Weiterlaufen
{const p=await open();p.run(`var sessionStorage={removeItem(k){delete this[k]}}`);await p.go('sell');p.run('STATUS=419');await p.on(6);assert(p.run('RELOADS')>0);
const q=await open();await q.go('sell');q.run(`{const f=fetch;fetch=async(p,o)=>p.startsWith('/api/status')?{ok:true,status:200,json:async()=>({...ST,name:null,characters:[]})}:f(p,o)};STATUS=401`);await q.on(6);assert.equal(q.ids.main.hidden,true);assert.equal(q.ids.login.hidden,false);assert(q.ids.err.textContent.includes('401'));assert.deepEqual([...await q.on(60)],[]);console.log('Abgelaufene Anmeldungen stimmen')}

// Geänderter Preis beim Handeln der Reihe nach: Reihenfolge fest, Änderung sichtbar, Verschwundenes bleibt nicht klickbar
{const p=await open();p.run(`localStorage.done='{}'`);const l=p.run('L.done.rows.filter(r=>r.tip&&r.count>0)');assert(l.length>0);
p.run(`{const a=L.done.rows.find(r=>r.tip&&r.count>0);L.done.rows=[1,2,3].map(i=>({...a,id:900+i,name:'Ding '+i,en:'Thing '+i,tip:{...a.tip,price:i*100}}))};STEP={src:'sell',who:0,side:'sell'};tab='step';view()`);const v=p.ids.view,t=()=>v.textContent;assert(t().includes('Ding 1')&&t().includes('1 von 3'),t());
p.run(`L={...L,done:{...L.done,rows:[...L.done.rows].reverse()}};L.done.rows[2]={...L.done.rows[2],tip:{...L.done.rows[2].tip,price:90}};view(1)`);assert(t().includes('Ding 1')&&t().includes('1 von 3')&&t().includes('Preis geändert, vorher 100'),t());
v.querySelector('[data-f="cp-step2"]').onclick();p.run('view(1)');assert(!t().includes('Preis geändert'),t());p.run('L.done.rows[2].tip.price=80;view(1)');assert(t().includes('Du hast 90')&&t().includes('kopiert'),t());
p.run('L.done.rows.pop();view(1)');assert(t().includes('Nicht mehr dabei')&&!v.querySelector('[data-f="cp-step2"]'),t());p.run('stepOn()');assert(t().includes('Ding 2')&&t().includes('1 von 2'),t());assert.deepEqual(p.errors,[]);console.log('Feste Reihenfolge und Preisänderung stimmen')}
console.log('ERNEUERN OK')})().catch(e=>{console.error(e);process.exit(1)});
