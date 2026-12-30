// SPDX-FileCopyrightText: 2026 Shihab Shaharia
// SPDX-License-Identifier: AGPL-3.0-only

// Films the landing page's demos for the README, one frame at a time, so nothing stutters.
//   node scripts/readme-pictures.mjs OUT still NAME [MS]       one picture, MS into the demo
//   node scripts/readme-pictures.mjs OUT film NAME PART PARTS  its frames; run the parts side by side
// Then: python3 scripts/readme-colours.py OUT NAME, which brings each clip down to 255 colours. Saved without loss, that's
// smaller than a lossy clip and leaves no traces behind moving things:
//   img2webp -loop 0 -lossless -m 2 -d 33 OUT/NAME-*.png -o docs/pictures/NAME.webp   (40 for the call: 25 frames a second; 50 for the top: 20)
import {spawn} from 'node:child_process';
import {mkdirSync,rmSync,writeFileSync,readFileSync} from 'node:fs';
import {dirname,join} from 'node:path';
import {fileURLToPath} from 'node:url';

const here=dirname(fileURLToPath(import.meta.url)),site=join(here,'../site/index.html'),shots=join(here,'../docs/pictures');
const only=(section,part)=>`body>*:not(main),main>*:not(${section}){display:none!important}${section}{padding:0!important;background:none!important}${section}>*:not(${part}){display:none!important}`;
const row=(n,part)=>only('#languages',`.row:nth-child(${n})`)+`.row:nth-child(${n}){display:block!important;margin:0!important}.row:nth-child(${n})>*:not(${part}){display:none!important}`;
const HERO='body>*:not(.hero):not(#top),#top a:not(.name),.first>div,.pause{display:none!important}#top{position:absolute!important}#top::before{display:none!important}.hero{border-radius:32px;padding-bottom:44px}.first{display:block!important}h1{max-width:none}.loud-area{padding-top:120px}.sound{inset:8px 0 -80px!important}';
const MEET=only('#meetings','.card')+'.card{background:var(--plum);color:#fff8ec;--line:#ffffff40;border-radius:32px;padding:32px}.pause{display:none!important}.steps4{margin:0 0 26px!important}';
const app=file=>`document.body.innerHTML='<main><div class="show real">'+document.querySelector('${file==='home'?'#apps':file==='meeting'?'.row:last-child':'#free'} .art').outerHTML+'<b><img src="data:image/png;base64,${readFileSync(join(shots,file+'.png')).toString('base64')}"></b></div></main>'`;
const APP='body>main{display:block}.show.real{padding:44px 52px;background:none}.real b{display:block;position:relative;overflow:hidden;border-radius:15px;aspect-ratio:1541/1028;box-shadow:0 24px 60px #1c0d1a66}.real img{position:absolute;width:103.83%;left:-1.95%;top:-1.95%}';
const SCENES={
  hero:{w:1000,big:1.2,css:HERO+'.hero{padding-inline:36px!important}#top>div{padding-inline:16px!important}h1{font-size:60px}.first{padding-top:18px!important}.loud-area{padding-top:108px}',at:16400,fps:20},
  'hero-phone':{w:390,css:HERO+'.hero{border-radius:24px;padding-bottom:20px}h1{font-size:37px}.loud-area{padding-top:84px}.sound{inset:-6px 0 -80px!important}',at:16400,fps:20},
  call:{w:1000,css:MEET,at:13000,fps:25,wrap:1,length:29000},
  'call-phone':{w:390,css:MEET+'.card{border-radius:24px;padding:20px 14px 14px}.stage{margin:0!important}.steps4{margin-bottom:18px!important}',at:13000,fps:25,wrap:1,length:29000},
  handsfree:{w:1000,css:row(2,'.show')+'.pause{display:none!important}.free{padding:44px 150px 100px!important}.free .lands{min-height:4.6em!important}',at:4000,fps:30,length:12500},
  'handsfree-phone':{w:390,css:row(2,'.show')+'.pause{display:none!important}.show{border-radius:24px}',at:4000,fps:30,length:12500},
  letters:{w:1000,css:row(1,'.show')+'.apps{grid-template-columns:1fr 1fr;gap:24px;padding:60px 44px!important}.apps .pick{flex-wrap:wrap}'},
  'letters-phone':{w:390,css:row(1,'.show')+'.show{border-radius:24px}'},
  apps:{w:1000,css:row(3,'.show')+'.show{padding:48px 200px!important}'},
  'apps-phone':{w:390,css:row(3,'.show')+'.show{border-radius:24px}'},
  'app-home':{w:1000,css:APP,js:app('home')},
  'app-meeting':{w:1000,css:APP,js:app('meeting')},
  'app-dictation':{w:1000,css:APP,js:app('dictation')},
  download:{w:300,scale:3,css:'body{width:max-content}.get{margin:0!important;background:#ff5a2b!important;color:#1c0d1a!important;padding:15px 30px!important}',js:`document.body.innerHTML='<a class="get">Download for Mac</a>'`},
  star:{w:300,scale:3,css:'body{width:max-content}.like{display:block;background:none;padding:0}.like::before{display:none}.get{margin:0!important;background:#ffb71b!important;color:#1c0d1a!important;padding:15px 26px!important}',js:`document.body.innerHTML='<div class="like">'+document.querySelector('#give').outerHTML+'</div>'`},
  // what a link to the page shows in a chat or a post: 1280 by 640
  social:{w:1280,h:640,scale:1,at:3300,after:`document.querySelectorAll('.sound i').forEach((e,i)=>e.style.setProperty('--h',.2+.75*Math.exp(-(((i-15.5)/8)**2))*(.6+.4*Math.abs(Math.sin(i*1.9)))))`,css:HERO+'.hero{border-radius:0!important;height:640px;box-sizing:border-box;padding-inline:56px}#top>div{padding-inline:6px!important}.saying,.hold{display:none!important}.first{padding-top:20px!important}h1{font-size:73px}.loud-area{padding-top:128px}'},
};
const [out,mode,name,a='',b='1']=process.argv.slice(2),scene=SCENES[name];
if(!scene){console.error('Pictures: '+Object.keys(SCENES).join(', '));process.exit(1)}
const film=mode==='film',scale=scene.scale??(scene.w<500?2:film?scene.big??1.4:1.6);

// time only moves when we say so; and it's a film, not something to press
const before=`{let now=0,todo=[];performance.now=()=>now;window.requestAnimationFrame=f=>todo.push(f);
window.step=ms=>{now+=ms;const all=todo;todo=[];for(const f of all)f(now);for(const m of document.getAnimations()){if(m.playState!=='paused')m.pause(),m.at=0;m.at+=ms;const end=m.effect.getComputedTiming().endTime;if(m.at>=end)m.finish();else m.currentTime=m.at}}}`;
let html=readFileSync(site,'utf8')
  .replaceAll('Try it: hold this key','Hold this key').replace('A demo. This page doesn’t use your microphone.','Or pick the right ⌥ or ⌘ instead.')
  .replace("const TAKES=[['bn','own'],['bn','latin'],['hi','own'],['hi','latin'],['en','own']]","const TAKES=[['bn','own'],['hi','latin']]")
  .replace('Let’s keep the old photos for a week, in case we need them.','Let’s keep the old photos for a week.')
  .replace('from+=900+w*EACH+300+3000}','from+=900+w*EACH+300+1700}from=Math.round(from/100)*100;window.loop=from;');
html=html.replace('<head>',`<head><base href="file://${join(here,'../site/')}">`+`<script>${before}</script>`)
  .replace('</head>',`<style>html,body{background:none!important;overflow:hidden}.sound,.stage,.show,.hero{contain:none}${film?'.stage::before,.show::before,.hero::after{display:none!important}':''}${scene.css}</style></head>`);
if(scene.wrap)html=html.replace('<script>\n{','<script>{const c=document.createElement("div");c.className="card";const m=document.querySelector("#meetings");m.append(c);c.append(document.querySelector("#scenes"),document.querySelector("#stage"))}</script>\n<script>\n{');
if(scene.js)html=html.replace('</body>',`<script>${scene.js}</script></body>`);

mkdirSync(out,{recursive:true});const home=join(out,`.chrome-${name}-${a||0}`),page=join(out,`.${name}-${a||0}.html`);writeFileSync(page,html);
const chrome=spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',['--headless=new','--hide-scrollbars','--remote-debugging-port=0',`--user-data-dir=${home}`,'--blink-settings=preferredColorScheme=1','about:blank'],{stdio:['ignore','ignore','pipe']});
const port=await new Promise(r=>{let s='';chrome.stderr.on('data',d=>{s+=d;const m=s.match(/127\.0\.0\.1:(\d+)/);if(m)r(m[1])})});
const tab=(await(await fetch(`http://127.0.0.1:${port}/json`)).json()).find(t=>t.type==='page');
const ws=new WebSocket(tab.webSocketDebuggerUrl);await new Promise(r=>ws.onopen=r);
let id=0;const waiting={};ws.onmessage=e=>{const m=JSON.parse(e.data);if(m.id){waiting[m.id][m.error?1:0](m.error??m.result);delete waiting[m.id]}};
const send=(method,params={})=>new Promise((y,n)=>{waiting[++id]=[y,n];ws.send(JSON.stringify({id,method,params}))});
const run=async s=>{const r=await send('Runtime.evaluate',{expression:s,awaitPromise:true,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
const size=h=>send('Emulation.setDeviceMetricsOverride',{width:scene.w,height:h,deviceScaleFactor:scale,mobile:false});
const wait=ms=>new Promise(r=>setTimeout(r,ms));
await send('Emulation.setDefaultBackgroundColorOverride',{color:{r:0,g:0,b:0,a:0}});
await size(2000);await send('Page.enable');await send('Page.navigate',{url:'file://'+page});await wait(900);
await run('document.fonts.ready.then(()=>1)');
const box=await run('(()=>{const b=document.body.getBoundingClientRect();return[Math.ceil(b.width),Math.ceil(b.height)]})()');
const width=Math.min(scene.w,box[0]),height=scene.h??box[1];await size(height);await wait(700);
const shot=async file=>writeFileSync(file,Buffer.from((await send('Page.captureScreenshot',{format:'png',clip:{x:0,y:0,width,height,scale:1}})).data,'base64'));
if(film){
  const ms=1000/scene.fps,length=scene.length??await run('window.loop'),frames=Math.round(length/ms),from=Math.floor(frames*a/b),to=Math.floor(frames*(+a+1)/b);
  // one whole round first, so the end runs into the beginning
  await run(`for(let i=0;i<${frames+from};i++)step(${ms})`);
  for(let i=from;i<to;i++){await run(`step(${ms})`);await shot(join(out,`${name}-${String(i).padStart(4,'0')}.png`))}
  console.log(name,'frames',from,'to',to-1,'of',frames,`${width*scale} by ${height*scale}`);
}else{
  await run(`for(let i=0;i<${Math.round((+a||scene.at||0)/20)};i++)step(20)`);if(scene.after)await run(scene.after);await wait(150);
  await shot(join(out,name+'.png'));console.log(name,`${width} by ${height}`);
}
const gone=new Promise(r=>chrome.on('exit',r));chrome.kill('SIGKILL');await gone;await wait(200);rmSync(home,{recursive:true,force:true,maxRetries:5,retryDelay:200});rmSync(page);
