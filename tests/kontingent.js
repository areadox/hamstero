// Handelskontingent: Balken, Rechnung, Eingabe, Vormerken. Aufruf: node tests/kontingent.js antworten.json
const fs=require('fs'),path=require('path'),assert=require('assert/strict');
const src=fs.readFileSync(path.join(__dirname,'oberflaeche.js'),'utf8'),wait=ms=>new Promise(r=>setTimeout(r,ms));
const load=new Function('require','__dirname','process',src.slice(0,src.indexOf('const PAGES='))+';return load')(require,__dirname,process);
const has=(t,...w)=>w.forEach(x=>assert(t.includes(x),`${x} fehlt: ${t}`));
(async()=>{const fix=JSON.parse(fs.readFileSync(process.argv[2],'utf8')),alt=fix['/api/trade'].who,p=await load(fix),sent=()=>p.posts.filter(x=>x[0]==='/api/budget').map(x=>x[1]);
p.run(`FT.who=${alt}`);await p.page('trade');p.run(`SEG.set('bids','Neue Kauforders');OPEN.set('budwhy',true);OPEN.set('buyset',true);view()`);let t=p.ids.view.textContent;assert.deepEqual(p.errors,[]);
has(t,'Handelskontingent von Alt Eins500 Tsd ISK','Vorgemerkt','Der Kontostand ist kleiner als der Rest des Kontingents','Ohne bekannten Einkaufspreis und deshalb nicht mitgezählt: 960 Stück','nicht mehr vormerken');
// Der Preis wird kopiert: vormerken, je Klick dieselbe Order
p.run(`TR.top.length||TR.top.push(TR.rows[0]);view()`);const r=JSON.parse(p.run('JSON.stringify(TR.top[0]||null)'));
if(r){const b=p.ids.view.querySelectorAll('button').find(b=>b.dataset.f===`cp-trade${r.id}0p`);b.onclick();await wait(30);assert.deepEqual(sent().pop(),{do:'hold',who:alt,type:r.id,hub:0,price:r.tips.buy.price,count:r.count})}
// Eingabe
const f=()=>p.ids.view.querySelectorAll('form').find(f=>f.textContent.startsWith('Handelskontingent')),inp=k=>f().all().find(e=>e.dataset.f==='bud-'+k);assert.equal(String(inp(alt).value),'500000');inp(alt).value='750000';inp('plex').value='';f().onsubmit({preventDefault(){}});await wait(40);const s=sent().pop();assert.equal(s.mode,'each');assert.equal(s.each[alt],750000);assert.equal(s.plex,null);
// Übersicht, PLEX und Einstellungen
has(await p.page('dash'),'Handelskontingent von Alt Eins');has(await p.page('plex'),'PLEX-Kontingent5 Mrd ISK','ist kein Kaufpreis bekannt');p.run(`tab='settings';SETTAB='Verkaufen';view();enter()`);await wait(40);has(p.ids['set-budget'].textContent,'Gewinne wieder einsetzen');
// Überzogen und ohne Kontingent
let g=JSON.parse(JSON.stringify(fix));Object.assign(g['/api/budget'].pools.find(x=>x.who===alt),{over:1e6,free:0});let e=await load(g);e.run(`FT.who=${alt}`);has(await e.page('trade'),'Du bist 1 Mio ISK darüber');
g=JSON.parse(JSON.stringify(fix));g['/api/budget'].pools=[];g['/api/trade'].budget=null;e=await load(g);e.run(`FT.who=${alt}`);t=await e.page('trade');assert(!t.includes('Vorgemerkt'));e.run(`tab='trade';OPEN.set('buyset',true);view()`);has(e.ids.view.textContent,'Leer heißt ohne Grenze');e.run(`holdBuy({id:5,count:1},5)`);await wait(20);assert(!e.posts.some(x=>x[1].do==='hold'));
assert(!(await e.page('dash')).includes('Handelskontingent'));assert.deepEqual([...p.errors,...e.errors],[]);console.log('Oberfläche stimmt: Handelskontingent')})().catch(e=>{console.error(e);process.exit(1)});
