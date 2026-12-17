// Render an offline, scalable edition of the Windows 1.1.0 release page.
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import assert from 'node:assert/strict';

const dir = dirname(fileURLToPath(import.meta.url));
const read = file => JSON.parse(readFileSync(join(dir, file), 'utf8'));
const sessions = read('session.json'), files = read('editor.json');
assert.deepEqual(sessions.builds, files.builds);
assert.deepEqual(sessions.hardware, files.hardware);
const runs = [...sessions.samples, ...files.opens];
function pair(key, metric) {
  return ['stable', 'candidate'].map(edition => {
    const list = runs.filter(x => x.edition === edition && (x.scenario ?? x.file) === key);
    assert.deepEqual(list.map(x => x.trial).sort(), [1, 2, 3]);
    const values = list.map(x => x[metric]);
    assert(values.every(Number.isFinite));
    return values.sort((a, b) => a - b)[1];
  });
}
const pct = ([a,b]) => ((1-b/a)*100).toFixed(1);
const parts = [];
const add = value => parts.push(value);
const white = '#f4f5fa', gray = '#acb7ca', blue = '#82baff', mint = '#6be4d0', old = '#ff9285';
const roman = "Bodoni MT, Times New Roman, serif";
const chinese = "STZhongsong, STSong, SimSun, serif";
const sans = "Segoe UI, Microsoft YaHei UI, sans-serif";
const mono = "Consolas, monospace";
function text(x,y,label,size,fill=white,font=sans,weight=400,anchor='start',tracking=0) {
  add('<text x="'+x+'" y="'+y+'" fill="'+fill+'" font-family="'+font+'" font-size="'+size+'" font-weight="'+weight+'" text-anchor="'+anchor+'" letter-spacing="'+tracking+'">'+label+'</text>');
}
function rect(x,y,w,h,r,fill,border='none') {
  add('<rect x="'+x+'" y="'+y+'" width="'+w+'" height="'+h+'" rx="'+r+'" fill="'+fill+'" stroke="'+border+'"/>');
}
function dot(x,y,r,fill) { add('<circle cx="'+x+'" cy="'+y+'" r="'+r+'" fill="'+fill+'"/>'); }
function line(x,y,endX,endY,color='#2b3545',stroke=1) {
  add('<path d="M'+x+' '+y+'L'+endX+' '+endY+'" fill="none" stroke="'+color+'" stroke-width="'+stroke+'"/>');
}
add('<svg xmlns="http://www.w3.org/2000/svg" width="1080" height="1480" viewBox="0 0 1080 1480" style="font-variant-numeric:tabular-nums">');
add('<defs><radialGradient id="sky" cx="82%" cy="26%" r="60%"><stop stop-color="#205995"/><stop offset=".47" stop-color="#0e2552"/><stop offset="1" stop-color="#080b12"/></radialGradient>'+
  '<linearGradient id="tide" gradientUnits="userSpaceOnUse" x1="590" x2="1080" y1="0" y2="0"><stop stop-color="#67e6fe" stop-opacity="0"/><stop offset=".42" stop-color="#4688fa"/><stop offset=".77" stop-color="#9effff"/><stop offset="1" stop-color="#7965ff"/></linearGradient>'+
  '<linearGradient id="page" x1="0" y1="1" x2="1" y2="0"><stop stop-color="#7996fe" stop-opacity=".08"/><stop offset=".54" stop-color="#4279df" stop-opacity=".25"/><stop offset="1" stop-color="#7ddbf5" stop-opacity=".64"/></linearGradient>'+
  '<linearGradient id="wash"><stop stop-color="#0d192d"/><stop offset=".66" stop-color="#101c30"/><stop offset="1" stop-color="#0d1422"/></linearGradient>'+
  '<linearGradient id="blue"><stop stop-color="#3875ff"/><stop offset="1" stop-color="#76c9ff"/></linearGradient>'+
  '<linearGradient id="paper"><stop stop-color="#1d3751"/><stop offset="1" stop-color="#17304a"/></linearGradient>'+
  '<linearGradient id="identity" x1="0" y1="0" x2="0.8" y2="1"><stop stop-color="#63f6f8"/><stop offset=".57" stop-color="#639fff"/><stop offset="1" stop-color="#ac83ff"/></linearGradient></defs>');
rect(0,0,1080,1480,0,'#080b12');
rect(0,0,1080,510,0,'url(#sky)');
// A stack of ruled translucent sheets turns into a single, rising pen stroke.
for(let j=0;j<5;j++) {
  const i=4-j;
  add('<g transform="translate('+(i*19-11)+' '+(i*12-5)+') rotate('+(i*6-12)+' 802 220)">');
  add('<path d="M700 80Q700 65 715 65H856L928 137V306Q928 321 913 321H715Q700 321 700 306Z" fill="url(#page)" stroke="#92d4ff" stroke-opacity="'+(0.17+j*0.11)+'" stroke-width="1.25"/>');
  if (!i) {
    add('<path d="M856 65V122Q856 137 871 137H928" stroke="#bfedff" stroke-width="1.4" fill="#9fdfff" fill-opacity=".32"/>');
    for (const [n,w] of [88,136,106,71].entries()) rect(732,138+n*23,w,n===0?5:3,2,'#b4daff');
    add('<path d="M731 283 C749 269 758 218 778 221 C797 223 772 307 801 285 S849 185 865 207 C878 226 806 266 833 269 Q848 271 891 246" stroke="#adfcff" stroke-width="4" fill="none" stroke-linecap="round"/>');
  }
  add('</g>');
}
for(let i=0;i<42;i++) {
  const p=i/41;
  add('<path d="M590 '+(245+95*p)+' C694 '+(180+p*154)+' 777 '+(588-p*168)+' 1126 '+(185+p*87)+'" fill="none" stroke="url(#tide)" stroke-opacity="'+(0.1+p*.46)+'" stroke-width="'+(0.6+p*.54)+'"/>');
}
add('<g transform="translate(69,48)" fill="none" stroke-linejoin="round" stroke-linecap="round">'+
  '<path d="M34 14V7Q34 1 28 1H7Q1 1 1 7V32Q1 38 7 38H28Q34 38 34 32V26M8 38L6 42M27 38L29 42" stroke="url(#identity)" stroke-width="2.5"/>'+
  '<path d="M2 12L12 2V9Q12 12 9 12Z" fill="#5fe3ff"/><path d="M7 17H21M7 21H18M7 25H13" stroke="#cbdeff" stroke-width="1.55"/>'+
  '<path d="M13 32Q22 21 20 28T26 28" stroke="url(#identity)" stroke-width="2"/>'+
  '<path d="M26 28L28 23 40 10Q43 9 43 13L30 26Z" fill="#deebff"/></g>');
text(127,80,'NoteBoard',34,white,roman,400,'start',-.6);
text(66,228,'1.1.0',147,white,roman,400,'start',-4);
text(70,304,'全新 CPUI 原生编辑器',45,white,chinese);
text(70,358,'打开五份文本，内存占用减少 '+Math.round(Number(pct(pair('tabs','working_set_mib'))))+'%。',32,'#b9ccec',chinese);

rect(66,424,948,174,21,'url(#wash)','#254373');
const tabs = pair('tabs','working_set_mib');
text(102,473,'五个标签的内存占用',20,'#cfdaed');
text(100,558,Math.round(tabs[0]),76,old,roman);
add('<path d="M247 534h65m-17-15 17 15-17 15" stroke="#6886b3" stroke-width="2" fill="none"/>');
text(335,558,Math.round(tabs[1]),82,white,roman);
text(434,557,'MiB',27,blue);
line(555,456,555,566,'#293a56');
text(603,473,'运行进程',20,'#cfdaed');
for(const [idx, value] of pair('tabs','processes').entries()) {
  const y=511+idx*41;
  text(605,y+6,idx?'1.1.0':'1.0.5',17,idx?blue:old,mono);
  for(let j=0;j<value;j++) dot(712+j*32,y,10,idx?'#68b4ff':'#d87371');
  text(968,y+7,value+' 个',19,idx?blue:old,sans,500,'end');
}

text(66,684,'内存占用更少',35,white,chinese);
text(564,684,'更快看到正文',35,white,chinese);
for(const x of [68,566]) {
  rect(x,713,22,8,3,'#ba625f');
  text(x+32,722,'1.0.5',17,old,mono);
  rect(x+117,713,22,8,3,x===68?'#579cff':mint);
  text(x+149,722,'1.1.0',17,x===68?blue:mint,mono);
}
line(540,655,540,1041);
const items=[['nb','图文笔记'],['md','Markdown'],['js','1 万行 JavaScript'],['txt','5 万条文本记录']];
for(const [index,[key,label]] of items.entries()) {
  const y=778+index*79;
  const mem=pair(key,'working_set_mib');
  text(68,y,label,20);
  text(508,y,'−'+pct(mem)+'%',24,blue,sans,600,'end');
  rect(68,y+19,226*mem[0]/700,10,5,'#9d5659');
  rect(68,y+19,226*mem[1]/700,10,5,'url(#blue)');
  text(508,y+30,'<tspan fill="'+old+'">'+mem[0].toFixed(1)+'</tspan> → <tspan fill="'+blue+'">'+mem[1].toFixed(1)+' MiB</tspan>',18,gray,mono,400,'end');
  const time=pair(key,'readable_ms');
  text(566,y,label,20);
  text(1013,y,'−'+pct(time)+'%',24,mint,sans,600,'end');
  const a=566+234*time[0]/1750, b=566+234*time[1]/1750;
  line(566,y+24,a,y+24,'#995056',2);
  line(566,y+24,b,y+24,mint,3);
  dot(a,y+24,6,old);
  dot(b,y+24,7,mint);
  text(1013,y+30,'<tspan fill="'+old+'">'+time[0]+'</tspan> → <tspan fill="'+mint+'">'+time[1]+' ms</tspan>',18,gray,mono,400,'end');
}
line(66,1091,1014,1091);
// Three gesture illustrations, drawn at the final typographic scale.
const rule = '#394862';
function keycap(x,y,label,w) {
  rect(x,y+4,w,48,9,'#202c42',rule);
  rect(x,y,w,48,9,'#121c2d','#577098');
  text(x+w/2,y+31,label,20,'#e0ecff',sans,500,'middle');
}
keycap(68,1152,'Ctrl',73);
keycap(152,1152,'Ctrl',73);
for(const r of [33,23]) add('<circle cx="283" cy="1177" r="'+r+'" stroke="#62abff" stroke-opacity="'+(r===33?.4:.8)+'" fill="#3970ce" fill-opacity=".09"/>');
line(283,1161,283,1193,'#89ceff',3);
for (const [i, selected] of [true,false,true].entries()) {
  const y=1136+i*30;
  rect(403,y,231,25,5,selected?'#142f46':'#111926');
  rect(414,y+6,13,13,3,selected?mint:'none',selected?mint:'#64748d');
  if(selected) add('<path d="M417 '+(y+12)+'l3 3 5-6" fill="none" stroke="#102738" stroke-width="2"/>');
  rect(439,y+10,[102,127,73][i],4,2,selected?'#86c1cf':'#475269');
}
for(const [i, name] of ['B5','A4','A3'].entries()) {
  const w=48+i*12,h=w*1.32,x=741+i*78-i*(2-i)*11;
  rect(x,1220-h,w,h,4,'url(#paper)','#759bc4');
  add('<path d="M'+(x+w-12)+' '+(1220-h)+'v12h12" fill="none" stroke="#8ebade"/>');
  text(x+w*.5,1220-h*.43,name,16,'#d7e9ff',mono,400,'middle');
}
for(const [x,title,first,last] of [
  [68,'两下 Ctrl，回到光标','单按看方向，连按两次，','回到刚才写字的那一行。'],
  [402,'批量整理文件','按住 Ctrl 或 Shift 多选文件。','误删一组，Ctrl+Z 一起还原。'],
  [737,'按纸张排版','选好纸张和字体，再决定','打印时是否带上补充说明。'],
]) {
  text(x,1275,title,26,white,sans,600);
  text(x,1318,first,18,gray);
  text(x,1349,last,18,gray);
}
line(66,1401,1014,1401);
text(68,1447,'NoteBoard',23,white,roman);
text(1014,1446,'Windows  ·  1.0.5 → 1.1.0',17,gray,mono,400,'end');
add('</svg>');
writeFileSync(process.argv[2] ?? join(dir,'windows.svg'), parts.join('\n'));
