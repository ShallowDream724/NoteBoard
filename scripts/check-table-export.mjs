/* global window, document, getComputedStyle, NodeFilter */
import fs from 'node:fs/promises';
import path from 'node:path';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { build } from 'vite';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_MODULE || 'playwright');
const root=process.cwd(), dir=path.join(root,'.tmp/table-export-check');
await fs.mkdir(dir,{recursive:true});
await fs.cp(path.join(root,'src'),path.join(dir,'src'),{recursive:true});
await fs.writeFile(path.join(dir,'index.html'),'<!doctype html><html><head><meta charset="utf-8"></head><body><main id="document"></main><script type="module" src="./entry.ts"></script></body></html>');
await fs.writeFile(path.join(dir,'entry.ts'),`
import {renderDocument} from './src/features/export/renderDocument';
import {createLayoutSession} from './src/features/export/layout';
import {markTableEdges} from './src/features/export/tableLayout';
import {DEFAULT_PDF} from './src/features/export/model';
import {documentParser} from './src/features/editor-md/documentExtensions';
import {parseNativeNode} from './src/features/editor-md/editorDocumentCodec';
import './src/features/export/document.css';
import './src/features/export/standalonePage.css';
window.tablePdf={async render(markdown){const root=document.querySelector('#document');root.classList.remove('export-reader');const result=await renderDocument(markdown,'表格排版检查','');root.innerHTML=result.html;document.documentElement.style.cssText='--export-font:10.5pt;--export-line:1.4;--export-width:186mm';await document.fonts.ready;window.layout=createLayoutSession(root);return window.layout.update(DEFAULT_PDF);},async html(html,standalone=false){const root=document.querySelector('#document');root.classList.toggle('export-reader',standalone);root.innerHTML=html;if(standalone)root.querySelectorAll('table').forEach(markTableEdges);document.documentElement.style.cssText='--export-font:10.5pt;--export-line:1.4;--export-width:186mm';await document.fonts.ready;window.layout=createLayoutSession(root);return standalone?null:window.layout.update(DEFAULT_PDF);},update(mode){return window.layout.update({...DEFAULT_PDF,items:{'table-manual':mode}})}};
window.academicTable = async (source, mode) => {
  const schema = documentParser().schema;
  const content = parseNativeNode(source, schema).toJSON().content;
  const table = content.find(node => node.type === 'table');
  // Extend the original rows to exercise repeating all three real header tiers.
  const [first, second, third, ...rows] = table.content;
  table.content = mode === 'print' ? [first, second, third, ...Array.from({length: 8}, () => rows).flat()] : table.content;
  const snapshot = schema.nodeFromJSON({type: 'doc', content: [content[0], table]});
  const result = await renderDocument('', '河湾样点定时观测', '', undefined, snapshot, undefined, undefined, mode);
  return window.tablePdf.html(result.html, mode === 'html');
};
`);
if(!process.argv.includes('--reuse-build')) await build({configFile:false,root:dir,base:'./',worker:{format:'es'},build:{outDir:path.join(dir,'dist'),emptyOutDir:false,minify:true},logLevel:'warn'});
const mime={'.html':'text/html','.js':'text/javascript','.css':'text/css','.woff2':'font/woff2'};
const server=createServer(async(req,res)=>{try{const p=new URL(req.url,'http://localhost').pathname;res.setHeader('Content-Type',mime[path.extname(p==='/'?'index.html':p)]??'application/octet-stream');res.end(await fs.readFile(path.join(dir,'dist',p==='/'?'index.html':p)));}catch{res.statusCode=404;res.end();}});
await new Promise(r=>server.listen(0,'127.0.0.1',r));
const browser=await chromium.launch({channel:'msedge',headless:true});
try{
 const page=await browser.newPage({viewport:{width:1000,height:1100}}); const errors=[];page.on('pageerror',e=>errors.push(String(e)));
 await page.goto(`http://127.0.0.1:${server.address().port}/`);await page.waitForFunction(()=>window.tablePdf);
 const formula='F='+Array.from({length:22},(_,i)=>`\\frac{a_{${i+1}}}{1+b_{${i+1}}}`).join('+');
 const record=Array.from({length:600},(_,i)=>`高行片段${i+1}`).join(' ');
 const text=`# 单元格与自然宽度\n\n| 项目 | 推导 | 来源 |\n| --- | --- | --- |\n| 甲 | $a^2+b^2=c^2$ | [KaTeX](https://katex.org) |\n| 乙 | $${formula}$ | [Pandoc](https://pandoc.org) |\n\n## 连续数据\n\n| 序号 | 观测值 | 备注 |\n| --- | --- | --- |\n`+Array.from({length:100},(_,i)=>`| R${String(i).padStart(5,'0')} | ${(i/8).toFixed(3)} | 第 ${i} 次观测，边界记录 CONT |`).join('\n')+`\n\n## 跨页单行\n\n| 名称 | 记录 |\n| --- | --- |\n| HIGHEST | ${record} |`;
 const report=await page.evaluate(md=>window.tablePdf.render(md),text);
 const geometry=await page.evaluate(()=>{const tables=[...document.querySelectorAll('table')];const text=cell=>{const copy=cell.cloneNode(true);copy.querySelectorAll('.export-table-location').forEach(e=>e.remove());return copy.textContent;};return {width:document.querySelector('#document').getBoundingClientRect().width,tables:tables.map(t=>({width:t.getBoundingClientRect().width,columns:[...t.rows[0].cells].map(c=>c.getBoundingClientRect().width),rows:t.rows.length})),links:[...tables[0].querySelectorAll('a[href="https://katex.org"],a[href="https://pandoc.org"]')].map(a=>({text:a.textContent,rects:a.getClientRects().length})),parts:[...tables.at(-1).querySelectorAll('[data-export-row-part]')].map(r=>({label:text(r.cells[0]),text:text(r.cells[1]),height:r.getBoundingClientRect().height}))};});
 assert.deepEqual(report.issues.filter(i=>i.blocking),[]); assert.deepEqual(errors,[]);
 assert.ok(geometry.links.every(a=>a.rects===1));assert.ok(geometry.tables[1].width<geometry.width*.9);
 assert.ok(geometry.parts.length>1);assert.equal(geometry.parts.map(p=>p.text).join(''),record);
 assert.ok(geometry.parts.slice(1).every(p=>p.label.includes('HIGHEST')&&p.label.includes('续')));
 await page.pdf({path:path.join(dir,'table-layout.pdf'),format:'A4',printBackground:true,margin:{top:'12mm',bottom:'12mm',left:'12mm',right:'12mm'},displayHeaderFooter:true,headerTemplate:'<span></span>',footerTemplate:'<div style="font-size:9px;text-align:center;width:100%"><span class="pageNumber"></span></div>'});
 await page.screenshot({path:path.join(dir,'first-table.png')});
 const manual='<table data-export-item="table-manual" style="width:1800px"><colgroup><col style="width:1200px"><col style="width:600px"></colgroup><thead><tr><th>ID</th><th>Description</th></tr></thead><tbody><tr style="height:2000px;min-height:2000px"><td>R-01</td><td><p>Readable content retained at the selected body size. '+ 'LONGIDENTIFIER'.repeat(35) +'</p></td></tr><tr><td>R-02</td><td>End-of-manual-content</td></tr></tbody></table>';
 const automatic=await page.evaluate(html=>window.tablePdf.html(html),manual);
 const tableGeometry=()=>page.evaluate(()=>{const table=document.querySelector('table'),cell=table.rows[1].cells[1];return {width:table.getBoundingClientRect().width,rowHeight:table.rows[1].getBoundingClientRect().height,columns:[...table.querySelectorAll('col')].map(col=>col.getBoundingClientRect().width),font:getComputedStyle(cell).fontSize,zoom:getComputedStyle(table).zoom,cellWidth:cell.clientWidth,cellScroll:cell.scrollWidth,text:table.textContent.replaceAll('\u00a0','')}});
 const autoGeometry=await tableGeometry();
 assert.deepEqual(automatic.issues.filter(i=>i.blocking),[]);assert.ok(autoGeometry.width<=geometry.width+1);assert.ok(autoGeometry.columns[0]<100);assert.equal(autoGeometry.zoom,'1');assert.equal(autoGeometry.font,'14px');assert.ok(autoGeometry.cellScroll<=autoGeometry.cellWidth+1);
 await page.pdf({path:path.join(dir,'manual-auto.pdf'),format:'A4',printBackground:true,margin:{top:'12mm',bottom:'12mm',left:'12mm',right:'12mm'}});
 const original=await page.evaluate(()=>window.tablePdf.update('original'));
 const originalGeometry=await tableGeometry();assert.equal(originalGeometry.width,1800);assert.equal(originalGeometry.columns[0],1200);assert.ok(originalGeometry.rowHeight>=2000);assert.ok(original.issues.some(i=>i.blocking&&i.message.includes('原列宽')));
 const again=await page.evaluate(()=>window.tablePdf.update('auto'));assert.deepEqual(again.issues.filter(i=>i.blocking),[]);const againGeometry=await tableGeometry();assert.equal(againGeometry.text,autoGeometry.text);assert.equal(againGeometry.font,autoGeometry.font);assert.ok(againGeometry.columns.every((width,index)=>Math.abs(width-autoGeometry.columns[index])<2));
 await page.evaluate(html=>window.tablePdf.html(html,true),manual);
 const reader=await tableGeometry();assert.equal(reader.width,1800);
 await page.emulateMedia({media:'print'});const readerPrint=await tableGeometry();assert.ok(readerPrint.width<=geometry.width+1);assert.ok(readerPrint.columns[0]>=60&&readerPrint.columns[0]<100);assert.ok(readerPrint.rowHeight<200);assert.equal(readerPrint.font,reader.font);assert.ok(readerPrint.cellScroll<=readerPrint.cellWidth+1);assert.equal(readerPrint.text,reader.text);
 await page.pdf({path:path.join(dir,'standalone-print.pdf'),format:'A4',printBackground:true,margin:{top:'12mm',bottom:'12mm',left:'12mm',right:'12mm'}});
 await page.evaluate(()=>document.querySelector('table').dataset.exportTableMode='original');assert.equal((await tableGeometry()).width,1800);
 await page.emulateMedia({media:'screen'});const readerAfter=await tableGeometry();assert.equal(readerAfter.width,reader.width);assert.equal(readerAfter.rowHeight,reader.rowHeight);assert.equal(readerAfter.font,reader.font);assert.equal(readerAfter.text,reader.text);
 const nested='<table data-export-item="table-parent" style="width:500px"><colgroup><col style="width:250px"><col style="width:250px"></colgroup><tbody><tr><td><p>Parent label</p></td><td>'+manual+'</td></tr></tbody></table>';
 const nestedReport=await page.evaluate(html=>window.tablePdf.html(html),nested);
 const nestedGeometry=await page.evaluate(()=>{const parent=document.querySelector('table'),table=parent.querySelector('table'),cell=table.parentElement,style=getComputedStyle(cell);return {parentWidth:parent.getBoundingClientRect().width,width:table.getBoundingClientRect().width,available:cell.clientWidth-parseFloat(style.paddingLeft)-parseFloat(style.paddingRight),rowHeight:table.rows[1].getBoundingClientRect().height,cellScroll:cell.scrollWidth,cellWidth:cell.clientWidth}});
 assert.deepEqual(nestedReport.issues.filter(i=>i.blocking),[]);assert.ok(nestedGeometry.width<=nestedGeometry.available+1);assert.ok(nestedGeometry.cellScroll<=nestedGeometry.cellWidth+1);assert.ok(nestedGeometry.rowHeight<900);
 await page.emulateMedia({media:'print'});
 await page.pdf({path:path.join(dir,'nested-auto.pdf'),format:'A4',printBackground:true,margin:{top:'12mm',bottom:'12mm',left:'12mm',right:'12mm'}});
 await page.emulateMedia({media:'screen'});
 const continued=await page.evaluate(html=>window.tablePdf.html(html),nested.replace('Parent label','Parent continuation content '.repeat(300)));
 assert.deepEqual(continued.issues.filter(i=>i.blocking),[]);
 assert.ok(await page.locator('table[data-export-item="table-parent"] > tbody > tr').count()>1);
 await page.evaluate(()=>window.tablePdf.update('original'));
 assert.equal(await page.locator('table[data-export-item="table-manual"]').evaluate(table=>table.style.width),'1800px');
 const continuedAgain=await page.evaluate(()=>window.tablePdf.update('auto'));assert.deepEqual(continuedAgain.issues.filter(i=>i.blocking),[]);
 assert.equal(await page.locator('table[data-export-item="table-manual"]').count(),1);
 const sample = await fs.readFile(path.join(root, 'src/features/welcome/showcase.nb'), 'utf8');
 await page.addStyleTag({content: "body { --export-font-family: 'Segoe Print', KaiTi, sans-serif; }"});
 await page.emulateMedia({media:'print'});
 const academicReport = await page.evaluate(source => window.academicTable(source, 'print'), sample);
 assert.deepEqual(academicReport.issues.filter(issue => issue.blocking), []);
 const academic = page.locator('table[data-export-item="table-1"]');
 const inspectAcademic = () => academic.evaluate(table => {
   const header = table.tHead;
   const outer = getComputedStyle(header.rows[0].cells[0]);
   const group = header.rows[0].cells[2];
   const groupRule = getComputedStyle(group);
   const emphasis = table.querySelector('td[data-cell-background] strong');
   const rows = table.tBodies[0].rows;
   const totals = rows[rows.length - 1];
   const singleLineTexts = [header.rows[2].cells[0], header.rows[2].cells[4], rows[0].cells[2], totals.cells[5]]
     .map(cell => {
       const text = document.createTreeWalker(cell.querySelector('p'), NodeFilter.SHOW_TEXT).nextNode();
       const range = document.createRange();
       range.selectNodeContents(text);
       return { text: text.textContent, lines: range.getClientRects().length };
     });
   return {headerRows: header.rows.length, rowspan: header.rows[0].cells[0].rowSpan,
     colspan: group.colSpan, groupRule: groupRule.borderBottomColor, headerRule: outer.borderBottomColor,
     topRule: outer.borderTopWidth, fill: getComputedStyle(emphasis.closest('td')).backgroundColor,
     gapRule: getComputedStyle(rows[0].cells[0]).borderRightColor,
     zoom: getComputedStyle(table).zoom, fontSize: outer.fontSize, fontFamily: outer.fontFamily,
     singleLineTexts, lastNumber: totals.cells[10].querySelector('p').textContent,
     caption: table.caption.textContent};
 });
 const studyPrint = await inspectAcademic();
 assert.deepEqual([studyPrint.headerRows, studyPrint.rowspan, studyPrint.colspan], [3,3,5]);
 assert.notEqual(studyPrint.groupRule, 'rgba(0, 0, 0, 0)');
 assert.notEqual(studyPrint.groupRule, studyPrint.headerRule);
 assert.equal(studyPrint.topRule, '2px');
 assert.equal(studyPrint.fill, 'rgb(220, 238, 225)');
 assert.equal(studyPrint.gapRule, 'rgba(0, 0, 0, 0)');
 assert.equal(studyPrint.zoom, '1');
 assert.equal(studyPrint.fontSize, '14px');
 assert.match(studyPrint.fontFamily, /Segoe Print/);
 assert.deepEqual(studyPrint.singleLineTexts, ['水温', '合计', '19.2', '107'].map(text => ({ text, lines: 1 })));
 assert.equal(studyPrint.lastNumber, '162');
 assert.ok(studyPrint.caption.includes('模拟数据'));
 const studyPdf = await page.pdf({path:path.join(dir,'academic-table.pdf'),format:'A4',printBackground:true,margin:{top:'12mm',bottom:'12mm',left:'12mm',right:'12mm'}});
 const academicTask = getDocument({data:new Uint8Array(studyPdf),useSystemFonts:true});
 const academicPdf = await academicTask.promise;
 const bodyLabels = ['入口', '湾心', '上段', '下段', '内侧', '外侧', '个体总数'];
 const headerText = '生境样点晨间（08:00）午后（14:00）水质蜻蜓目个体数水质蜻蜓目个体数水温溶氧蜻蜓豆娘合计水温溶氧蜻蜓豆娘合计';
 let dataPages = 0, printedTotals = 0, capturedText = '';
 const numbers = [];
 for (let index = 1; index <= academicPdf.numPages; index++) {
   const sheet = await academicPdf.getPage(index);
   const items = (await sheet.getTextContent()).items;
   const words = items.map(item => item.str || '').join('').replace(/\s+/g, '');
   if (bodyLabels.some(label => words.includes(label))) {
     dataPages++;
     assert.ok(words.startsWith(headerText), `page ${index}: incomplete three-tier header`);
   }
   for (const item of items) {
     if (['19.2', '107'].includes(item.str?.trim())) numbers.push({text: item.str.trim(), size: Math.abs(item.transform[3])});
   }
   printedTotals += (words.match(/个体总数/g) || []).length;
   capturedText += words;
 }
 assert.ok(dataPages > 1);
 assert.equal(printedTotals, 8);
 assert.ok(capturedText.includes('河湾样点定时观测（模拟数据）'));
 assert.ok(capturedText.includes('各时段最高合计加粗并标色。'));
 for (const text of ['19.2', '107']) {
   const values = numbers.filter(item => item.text === text);
   assert.equal(values.length, 8, text);
   assert.ok(values.every(({size}) => Math.abs(size - 10.5) < .2), JSON.stringify(values));
 }
 await academicTask.destroy();
 await page.emulateMedia({media:'screen'});
 await page.evaluate(source => window.academicTable(source, 'html'), sample);
 await page.emulateMedia({media:'print'});
 const studyHtml = await inspectAcademic();
 assert.deepEqual(studyHtml, studyPrint);
 await page.emulateMedia({media:'screen'});
 const printed=[];
 for(const name of ['manual-auto.pdf','standalone-print.pdf','nested-auto.pdf']){
  const task=getDocument({data:new Uint8Array(await fs.readFile(path.join(dir,name))),useSystemFonts:true});const pdf=await task.promise;let text='';const fonts=[];
  for(let index=1;index<=pdf.numPages;index++){const sheet=await pdf.getPage(index);for(const item of (await sheet.getTextContent()).items){text+=item.str||'';if(item.str?.includes('Readable'))fonts.push(Math.abs(item.transform[0]));}}
  assert.equal((text.match(/LONGIDENTIFIER/g)||[]).length,35);assert.ok(text.includes('End-of-manual-content'));assert.ok(fonts.length&&fonts.every(size=>Math.abs(size-10.5)<.2));printed.push({name,pages:pdf.numPages,fontPt:fonts});await task.destroy();
 }
 await fs.writeFile(path.join(dir,'results.json'),JSON.stringify({report,geometry,manual:{automatic,autoGeometry,original,originalGeometry,reader,readerPrint,readerAfter},nested:{report:nestedReport,geometry:nestedGeometry,continued,continuedAgain},academic:{studyPrint,studyHtml,dataPages,printedTotals,numbers},printed,errors},null,2));
 console.log(JSON.stringify({report,tables:geometry.tables,links:geometry.links,tallParts:geometry.parts.map(({label,height})=>({label,height})),errors},null,2));
}finally{await browser.close();server.close();}
