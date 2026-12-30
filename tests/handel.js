// Zeichnet die Seite „Station-Trading“ und die Charaktere in den Einstellungen. Aufruf: node tests/handel.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8');
// Dasselbe Ersatz-DOM wie im großen Oberflächentest
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const wait=ms=>new Promise(r=>setTimeout(r,ms));
// Kopieren mit und ohne Freigabe des Browsers, Zahlenformat, Warnungen und „Handeln der Reihe nach“
async function copying(fix){
const n=await load(fix);n.run(`localStorage.dec=''`);const raw=(v,l)=>{n.ids.lang.value=l;return n.run(`raw(${v})`)};
assert.deepEqual([raw(24010000,'de'),raw(15.79,'de'),raw(15.79,'en'),raw(15.8,'de'),raw(5,'en'),raw(0.01,'en'),raw(1234000000000,'de')],['24010000','15,79','15.79','15,80','5','0.01','1234000000000']);
n.store.dec=',';assert.equal(raw(15.79,'en'),'15,79');n.store.dec='';
for(const secure of[false,true]){const p=await load(fix,{secure});await p.page('trade');p.run(`tab='trade';SEG.set('bids','Neue Kauforders');FT.all=false;TR.top.length||(TR.top=TR.rows.slice(0,3));view()`);
const x=p.run('TR.top[0]'),all=()=>p.ids.view.querySelectorAll('button').filter(b=>(b.dataset.f||'').startsWith('cp-')),toast=()=>p.ids.toast.textContent;assert(all().length>=3);
const b=all().find(b=>b.title.startsWith('Preis'));b.onclick();await wait(5);assert.equal(p.clip.text,p.run(`raw(TR.top[0].tips.buy.price)`));assert.equal(p.clip.by,secure?'api':'feld');assert(toast().includes('Preis kopiert: '+p.clip.text));
all().find(b=>b.title.startsWith('Name')).onclick();await wait(5);assert.equal(p.clip.text,x.name);
// Verboten: nichts behaupten, sondern markierten Text zeigen
p.clip.mode='deny';p.clip.text=null;all().find(b=>b.title.startsWith('Menge')).onclick();await wait(5);assert.equal(p.clip.text,null);assert(!toast().includes('kopiert:')&&toast().includes('Strg+C'),toast());assert.equal(p.ids.toast.querySelectorAll('textarea')[0].value,String(x.count))}
// Verlust und eigener Charakter vorn
const w=await load(fix);await w.page('trade');w.run(`tab='trade';SEG.set('bids','Neue Kauforders');TR.top=TR.rows.slice(0,1);TR.top[0].tips.buy.warn=['Verlust: Probe'];TR.top[0].tips.buy.own='Alt Eins';view()`);assert(w.ids.view.textContent.includes('Verlust: Probe.')&&w.ids.view.textContent.includes('Alt Eins liegt hier vorn'));
w.ids.view.querySelectorAll('button').find(b=>(b.title||'').startsWith('Preis')).onclick();await wait(5);assert(w.ids.toast.textContent.includes('Verlust: Probe.'));
// Der Reihe nach, jeweils nur eine Seite
const h=await load(fix);await h.page('trade');h.run(`TR.top=TR.rows.slice(0,2);STEP={src:'trade',who:0,side:'buy'}`);const kinds=()=>h.run(`SRC.trade.tasks().map(t=>t.act)`);assert(kinds().length&&kinds().every(a=>/^(Kaufen|Kauforder)/.test(a)),kinds());h.run(`tab='step';CUR=SRC.trade.tasks().find(t=>t.key[0]==='b').key;view()`);assert(h.ids.view.textContent.includes('Reichweite im Spiel: Station'));assert.deepEqual(JSON.parse(h.run(`JSON.stringify([-1,0,1,999].map(range=>wide({buy:true,range})).concat(wide({buy:false,range:5})))`)),[null,'Reichweite Sonnensystem: Ware kann in einer anderen Station des Systems liegen','Reichweite 1 Sprung: Ware kann woanders in der Region liegen','Reichweite ganze Region: Ware kann woanders in der Region liegen',null]);h.run(`tab='trade';STEP.side='sell'`);assert(kinds().some(a=>/^Verkaufen/.test(a))&&kinds().every(a=>/^Verkauf/.test(a)),kinds());
const p=await load(fix);await p.page('trade');p.run(`tab='step';localStorage.step=JSON.stringify({src:'trade',who:${fix['/api/trade'].who},side:'sell'});enter()`);await wait(20);assert.equal(p.ids.view.querySelectorAll('h2')[0].textContent,'Verkauf');const T=()=>p.ids.view.textContent,key=k=>p.keys.keydown({key:k,target:null,preventDefault(){}}),list=()=>p.run(`SRC.trade.tasks()`);
const l=list();assert(l.length>=2&&l[0].key[0]==='o'&&l.some(t=>t.key[0]==='s'),JSON.stringify(l.map(t=>t.key)));assert(T().includes(`0 von ${l.length} erledigt`));
key('1');await wait(5);assert.equal(p.clip.text,l[0].r.name);key('2');await wait(5);assert.equal(p.clip.text,p.run(`raw(${l[0].price})`));key('3');await wait(5);assert.equal(p.clip.text,String(l[0].count));
key('Enter');assert(T().includes(`1 von ${l.length} erledigt`)&&T().includes(`2 von ${l.length}`),T());
// Neuer Preis: erledigt, aber veraltet. Liegt die beste Order genau beim eingetragenen Preis, ist es wohl die eigene.
p.run(`TR.people.find(c=>c.id===TR.who).rows.find(o=>'o'+o.id==='${l[0].key}').new*=2;view()`);assert(T().includes('1 mit altem Preis'),T());for(let i=1;i<l.length;i++)key('Enter');assert(T().includes('inzwischen anders'),T());
p.run(`{const o=TR.people.find(c=>c.id===TR.who).rows.find(o=>'o'+o.id==='${l[0].key}');o.best=o.new/2;CUR=null;view()}`);assert(T().includes('Alles erledigt'),T());
p.run(`document.body.className=''`);assert(!/undefined|NaN/.test(T()));console.log('Kopieren und Handeln der Reihe nach stimmen')}
// Mehrere verkaufen: anhaken, Preisliste je Hub, Mengenhinweis, Tasten und abhaken
async function several(fix){const p=await load(fix),T=()=>p.ids.view.textContent,A=fix['/api/trade'].who,M=fix['POST /api/multi'],btn=f=>p.ids.view.querySelectorAll('button').find(b=>b.dataset.f===f),key=k=>p.keys.keydown({key:k,target:null,preventDefault(){}}),picks=()=>JSON.parse(p.store.sale);
await p.page('trade');p.run(`tab='sell';SEG.set('sellpage','Bereit');view()`);const box=p.ids.view.querySelectorAll('input').find(i=>i.dataset.f==='pk-trade-105');box.checked=true;box.onchange();await wait(10);assert.deepEqual(picks(),{[A+'-105']:{hub:0,count:null,who:A,id:105,trade:0}});
const n=p.ids.view.querySelectorAll('input').find(i=>i.dataset.f==='pn-trade-105');n.value='2';n.onchange();await wait(10);assert.equal(picks()[A+'-105'].count,2);assert.equal(p.posts.filter(x=>x[0]==='/api/multi').pop()[1].items[0].count,2);n.value='99';n.onchange();assert.equal(picks()[A+'-105'].count,null);
p.store.sale=JSON.stringify(Object.fromEntries(M.items.map(i=>[i.who+'-'+i.id,{who:i.who,id:i.id,hub:i.hub_id,count:i.count,listed:true}])));p.run(`tab='multi';view();enter()`);await wait(20);assert(T().includes('Mehrere verkaufen')&&T().includes('Verkaufsorder')&&!/undefined|NaN/.test(T()),T());
btn('cp-sale-all').onclick();await wait(5);assert.equal(p.clip.text,'Gut 1299\nTeuer 64990');assert(T().includes('Menge im Spiel auf 2 ändern, dort liegen 7.'),T());
btn('b-mode1').onclick();assert(btn('cp-sale-all'),T());btn('cp-sale-all').onclick();await wait(5);assert.equal(p.clip.text,'Gut 1000\nTeuer 50000');btn('b-mode0').onclick();
key('1');await wait(5);assert.equal(p.clip.text,'Gut');key('2');await wait(5);assert.equal(p.clip.text,'1299');key('3');await wait(5);assert.equal(p.clip.text,'2');key('4');await wait(5);assert(p.clip.text.includes('\n'));
p.run('MU.items.forEach(i=>i.kept=0)');key('Enter');await wait(5);assert.deepEqual(p.posts.filter(x=>x[0]==='/api/sold').pop()[1],{who:A,type:100,hub:0,count:2});assert(!picks()[A+'-100']&&picks()[A+'-105']);
assert.deepEqual(p.errors,[]);console.log('Mehrere verkaufen: Oberfläche stimmt')}
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),p=await load(fix),t=await p.page('trade'),x=fix['/api/trade'];
assert.deepEqual(p.errors,[]);assert(t.includes('ISK Gewinn pro Tag')||t.includes('Empfehlung'),t.slice(0,300));
const show=(n,sell)=>{p.run(`tab='${sell?'sell':'trade'}';SEG.set('${sell?'sellpage':'bids'}','${n}');FT.all=false;view()`);return p.ids.view.textContent},copies=()=>p.ids.view.querySelectorAll('button').filter(b=>(b.title||'').startsWith('Preis kopieren')).map(b=>b.dataset.copy);
const o=show('Offene Verkaufsorders',1)+show('Bereit',1);for(const w of['Nachbessern lohnt','unterboten um','Alt Eins ist vorn','2 Items jetzt verkaufen','Handelsware','Herkunft unbekannt','eingekauft zu','Einkauf unbekannt','Verkauf der Reihe nach','Alle mit Gewinn anhaken'])assert(o.includes(w),w+' fehlt: '+o.slice(0,2500));assert(!o.includes('überboten um')&&!o.includes('Neue Kauforders'));
// Preis zum Kopieren steht in der angehakten Zeile
p.run(`pickAll(TR.ready.filter(r=>r.id===105),'trade',true)`);await wait(5);p.run('view()');
const rawP=v=>p.run(`raw(${v})`),R=x.ready.find(r=>r.id===105);assert(copies().includes(rawP(R.price))&&!copies().includes(rawP(R.paid)));p.run('unpick()');await wait(5);
// Dieselben Summen wie das Programm rechnet, nichts doppelt
{const w=JSON.parse(p.run('JSON.stringify(worth(wares().filter(x=>x.src==="trade")))')),sum=k=>x.ready.reduce((a,r)=>a+(r[k]||0),0);assert.equal(w.n,x.ready.length);assert(Math.abs(w.net-sum('net'))<.01&&Math.abs(w.gain-sum('gain'))<.01)}
const b=show('Offene Kauforders')+show('Neue Kauforders');for(const w of['in Jita kaufen','überboten um','Neue Kauforders','Einkauf der Reihe nach','Reichweite im Spiel: Station','Reichweite 5 Sprünge: Ware kann woanders in der Region liegen'])assert(b.includes(w),w+' fehlt: '+b.slice(0,1500));assert(!b.includes('unterboten um')&&!b.includes('jetzt verkaufen'));for(const r of x.top)assert(!copies().includes(rawP(r.tips.sell.price)),'Verkaufspreis im Einkauf');
// Übersicht: Nachbessern führt in den passenden Bereich
p.run(`tab='dash';view()`);const go=p.ids.view.querySelectorAll('a').find(a=>a.textContent.includes('Verkaufsorder nachbessern'));assert(go&&go.href.endsWith('#sell'),p.ids.view.textContent.slice(0,600));
p.run(`tab='trade';SEG.set('bids','Alle Charaktere');view()`);const a=p.ids.view.textContent;x.people.forEach(c=>assert(a.includes(c.name)));assert(a.includes('Zugriff auf Orders fehlt'));
p.run(`TR={...TR,people:TR.people.map(c=>({...c,expired:true,rows:[],known:false})),top:[],rows:[]};SEG.set('bids','Neue Kauforders');view()`);assert(p.ids.view.textContent.includes('abgelaufen'));
for(const s of['prices','orders','loading']){p.run(`TR={...TR,state:'${s}',progress:[1,2],open:5};view()`);assert(!/undefined|NaN/.test(p.ids.view.textContent+p.ids.state.textContent))}
p.run(`tab='settings';view()`);const s=p.ids.people.textContent;for(const w of['Hauptcharakter','Alt Eins','Entfernen','Weiteren Charakter anmelden'])assert(s.includes(w),w);
console.log('Oberfläche stimmt: Station-Trading');await copying(fix);await several(fix)})().catch(e=>{console.error(e);process.exit(1)});
