// Seite „PLEX“: Bestand, Rechner, Meldungen. Aufruf: node tests/plex.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8'),wait=ms=>new Promise(r=>setTimeout(r,ms));
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const has=(t,...w)=>w.forEach(x=>assert(t.includes(x),`${x} fehlt: ${t}`)),near=(a,b)=>assert(Math.abs(a-b)<=1e-6*Math.max(1,Math.abs(b)),`${a} statt ${b}`);
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),p=await load(fix);await p.page('plex');let t=p.full;const s=fix['/api/plex'].stock;assert.deepEqual(p.errors,[]);
has(t,'1.020 PLEX','Tresor 995, Hangar 15, in Verkaufsorders 10','Zugriffe fehlen: Haupt','Einen Rat zum Kaufen oder Verkaufen gibt das Tool hier nicht','Deine PLEX-Orders','steht in einer Struktur, zu der kein Zugang bekannt ist');
// Von Hand: 100 Stück mit Kauforder zu 5.101.000 und 3 %, sofort 50 zu 5,2 und 50 zu 5,21 Mio
const run=x=>JSON.parse(p.run(`JSON.stringify(${x})`));let b=run(`pxBuy('order',{count:100,target:6e6})`);near(b.cost,5101000*100*1.03);near(b.gain,6e8*.895-b.cost);near(b.after,(s.average*s.known+b.cost)/(s.known+100));near(b.even,5101000*1.03/.895);
b=run(`pxBuy('now',{count:100})`);near(b.cost,50*5.2e6+50*5.21e6);assert.equal(run(`pxBuy('now',{count:5000})`).got,1050);assert.equal(run(`pxBuy('now',{budget:52e7})`).n,99);assert.equal(run(`pxBuy('order',{budget:5101000*1.03*7+5})`).n,7);
b=run(`pxSell('order',{count:10})`);near(b.isk,51990000*.895);near(b.gain,b.isk-s.average*10);b=run(`pxSell('now',{count:200})`);assert.equal(b.got,100);near(b.isk,5e8*.925);assert.equal(run(`pxDump([[10,9,6],[9,5,1]],5)`).isk,45);
// Rechner: Mindestbestand warnt, sperrt nicht
p.run(`SEG.set('plexpage','Rechner');SEG.set('pxcalc','Verkauf');PC.sell.count='20';view()`);t=p.ids.view.textContent;has(t,'Damit bleiben nur 990 PLEX, das sind 10 weniger als dein Mindestbestand.');assert(p.ids.view.querySelectorAll('button').some(b=>b.dataset.copy==='5199000'));
p.run(`SEG.set('pxcalc','Regelmäßig kaufen');PC.plan.isk='500000000';view()`);has(p.ids.view.textContent,'Rückblick seit','Für die Zukunft sagt das nichts');
// Neu eintragen und Grenzen schicken
const form=f=>p.ids.view.querySelectorAll('form').find(f);p.run(`OPEN.set('pxset',true);view()`);const f=form(f=>f.textContent.startsWith('Mindestbestand'));f.children[0].children[0].value='2000';f.onsubmit({preventDefault(){}});await wait(30);assert.deepEqual(p.posts.filter(x=>x[0]==='/api/plex').pop()[1],{do:'keep',count:2000});
// Meldungen gehören keinem Charakter und zählen trotzdem mit
{const g=JSON.parse(JSON.stringify(fix));let n=0;for(const k of['/api/wallet','/api/wallet?peek=1']){n=0;g[k].notes.forEach(x=>{if(!x.who){x.read=false;n++}else x.read=true});g[k].people.forEach(x=>x.unread=0)}assert(n>=4);const e=await load(g);has(await e.page('dash'),'PLEX ist unter deiner Grenze zum Nachkaufen');assert.equal(e.run(`$('#unread').textContent`),String(n));
e.run(`NKIND='plex'`);await e.page('wallet');e.run(`SEG.set('walletpage','Meldungen');view()`);has(e.ids.view.textContent,'Mindestbestand unterschritten: 50 PLEX fehlen','PLEX ist über deiner Grenze zum Verkaufen','PLEX-Bestand passt nicht mehr');const b=e.ids.view.querySelectorAll('button').find(b=>b.dataset.f==='b-allread');b.onclick();await wait(30);assert(e.posts.some(x=>x[0]==='/api/wallet'&&x[1].do==='read'&&!x[1].who),JSON.stringify(e.posts));assert.equal(e.run(`$('#unread').hidden`),true);assert.deepEqual(e.errors,[])}
// Noch kein Bestand und leerer Markt
const g=JSON.parse(JSON.stringify(fix));Object.assign(g['/api/plex'],{stock:null,short:null,bids:[],asks:[],bid:null,ask:null,tips:{buy:null,sell:null},closed:{buy:null,sell:null},orders:[],position:null,days:[],points:[]});const e=await load(g);t=await e.page('plex');has(t,'Wie viele PLEX hast du?','Die Tagespreise werden noch geladen.');assert.deepEqual(e.errors,[]);
// Unter dem Mindestbestand
{const g=JSON.parse(JSON.stringify(fix));g['/api/plex'].short={count:50,fill:{order:2.6e8,now:null}};const e=await load(g);t=await e.page('plex');has(t,'Unter deinem Mindestbestand: 50 PLEX fehlen','mit einer Kauforder');assert.equal(e.run('PC.buy.count'),'50')}
console.log('Oberfläche stimmt: PLEX')})().catch(e=>{console.error(e);process.exit(1)});
