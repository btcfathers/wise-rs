const errors=[];let checks=0;
const check=(condition,label)=>{checks++;if(!condition)errors.push(label);};
const tick=()=>new Promise(r=>setTimeout(r,20));
const deferred=()=>{let resolve;const promise=new Promise(r=>resolve=r);return {promise,resolve};};
const encode=text=>new TextEncoder().encode(text).buffer;
const form=document.querySelector('#import-form'),file=document.querySelector('#import-file'),text=form.elements.csv,kind=form.elements.kind;
const preview=document.querySelector('#import-preview'),write=document.querySelector('#import-retry');
const csv='source_id,code,amount,debt_date\n00001,0007,100,2027-01-01';
const report={dry_run:true,total_rows:1,accepted_rows:1,imported_rows:0,skipped_rows:0,errors:[]};
catalogApp.hidden=true;document.querySelector('#setup-card').hidden=true;showModule('system','Nhập CSV');catalogApp.hidden=false;writeScope='FAKE-SCOPE';
let pendingPreview=null;const imports=[];
fixtureCommand=async(c,a)=>{
  if(c==='import_legacy_csv'){imports.push(a);if(a.dryRun && pendingPreview)return pendingPreview.promise;return {...report,dry_run:a.dryRun,imported_rows:a.dryRun?0:1};}
  if(c==='lookup_write_intent')return null;
  return [];
};
const gates=new Map(),nativeRead=File.prototype.arrayBuffer;
File.prototype.arrayBuffer=function(){return gates.get(this.name)?.promise||nativeRead.call(this);};
const choose=(name,content)=>{
  const transfer=new DataTransfer();transfer.items.add(new File([typeof content==='string'?content:new Uint8Array(content)],name));file.files=transfer.files;
  const revision=importRevision;
  file.dispatchEvent(new Event('input',{bubbles:true}));file.dispatchEvent(new Event('change',{bubbles:true}));
  check(importRevision===revision+1,name+' one owner for bubbling file events');
};
choose('invented-valid.csv',csv);await tick();
check(text.value===csv && !preview.disabled,'valid bubbling file fills textarea and enables preview');
check(!reviewedImport && write.disabled,'file load alone never authorizes writing');
form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await tick();
check(imports.length===1 && imports[0].dryRun && imports[0].csv===csv,'preview invokes only dry run with exact textual source/code');
check(!write.disabled && reviewedImport?.csv===csv,'only current preview unlocks write');
// A and B finish in reverse order.
const a=deferred(),b=deferred();gates.set('invented-a.csv',a);gates.set('invented-b.csv',b);
choose('invented-a.csv','A');choose('invented-b.csv','B');b.resolve(encode(csv.replace('00001','00002')));await tick();
check(text.value.includes('00002') && !preview.disabled,'latest B read wins first');a.resolve(encode(csv.replace('00001','00003')));await tick();
check(text.value.includes('00002') && !reviewedImport && write.disabled,'late A cannot overwrite B or revive preview');
// Typing owns the text immediately, and cancels a delayed successful read.
const manual=deferred();gates.set('invented-manual.csv',manual);choose('invented-manual.csv','old');
text.value=csv.replace('00001','00004');text.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText'}));manual.resolve(encode(csv));await tick();
check(text.value.includes('00004') && !preview.disabled && write.disabled,'manual edit cancels old read');
// A delayed read failure cannot invalidate a newer manual edit either.
const bad=deferred();gates.set('invented-bad-late.csv',bad);choose('invented-bad-late.csv','old');
text.value=csv.replace('00001','00005');text.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText'}));bad.resolve(new Uint8Array([255,254,0]).buffer);await tick();
check(text.value.includes('00005') && !preview.disabled && !importInvalidSelection,'late binary failure cannot lock manual replacement');
const change=deferred();gates.set('invented-kind.csv',change);choose('invented-kind.csv','old');kind.value='supplier_debts';kind.dispatchEvent(new Event('change',{bubbles:true}));change.resolve(encode(csv));await tick();
check(text.value.includes('00005') && !preview.disabled && !reviewedImport,'kind change cancels read and requires new preview');
// A preview started before invalid selection cannot revive its authorization.
kind.value='customer_debts';text.value=csv;text.dispatchEvent(new InputEvent('input',{bubbles:true}));pendingPreview=deferred();
form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await tick();
choose('invented-binary.csv',[80,75,3,4,0]);await tick();pendingPreview.resolve(report);await tick();pendingPreview=null;
check(!reviewedImport && write.disabled && preview.disabled,'late preview cannot revive binary selection');
choose('invented-wrong.xlsx',csv);await tick();check(importInvalidSelection && write.disabled,'wrong suffix blocked');
choose('invented-correct.csv',csv);await tick();check(text.value===csv && !preview.disabled && !importInvalidSelection,'valid CSV recovers after wrong suffix');
choose('invented-empty.csv','');await tick();check(importInvalidSelection && preview.disabled,'empty CSV rejected');
choose('invented-bom.csv','\ufeff'+csv);await tick();check(text.value===csv && !preview.disabled,'UTF-8 BOM accepted without changing IDs');
choose('invented-bom-only.csv','\ufeff');await tick();check(importInvalidSelection && preview.disabled,'BOM-only CSV rejected');
// Explicit same-source retry always requires a current preview and keeps identity.
choose('invented-retry.csv',csv);await tick();form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await tick();
write.click();await tick();check(imports.at(-1).dryRun===false && imports.at(-1).csv===csv,'deliberate first write retains source ID');
choose('invented-retry.csv',csv);await tick();check(write.disabled,'same-file reselection invalidates old review');
form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await tick();write.click();await tick();
const real=imports.filter(x=>!x.dryRun);check(real.length===2 && real.every(x=>x.csv===csv) && real[0].intentId!==real[1].intentId,'intentional same-source retry uses new intent, stable sources');
File.prototype.arrayBuffer=nativeRead;
return JSON.stringify({checks,errors});
