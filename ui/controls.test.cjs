// Static layout contracts and real UI handlers with invented data only.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const html=fs.readFileSync(`${__dirname}/index.html`,'utf8');
const css=fs.readFileSync(`${__dirname}/styles.css`,'utf8').replace(/\/\*[\s\S]*?\*\//g,'');
const app=fs.readFileSync(`${__dirname}/app.js`,'utf8');
function rule(selector){
  return [...css.matchAll(/([^{}]+)\{([^{}]+)\}/g)].filter(m=>m[1].trim()===selector).map(m=>m[2]).join('\n');
}
const run=(u,code)=>vm.runInContext(code,u.context);
const report={dry_run:true,total_rows:1,accepted_rows:1,imported_rows:0,skipped_rows:0,errors:[]};
async function preview(u){
  const form=u.get('#import-form');
  form.values={kind:'customers',csv:'code,name\nFAKE,Khách giả'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
}

test('all selects including setup share native reset, SVG and reserved chevron space',()=>{
  assert.ok((html.match(/<select\b/g)||[]).length>25);
  const select=rule('select');
  assert.match(select,/-webkit-appearance:\s*none/);
  assert.match(select,/(?:^|\s)appearance:\s*none/);
  assert.match(select,/background-image:\s*url\([^;]*svg/);
  assert.match(select,/padding-right:\s*3rem/);
  assert.match(rule('.catalog-app select'),/padding-right:\s*3rem/);
});
test('every number input suppresses WebKit and Firefox spinners with readable placeholders',()=>{
  assert.match(rule('input[type=number]'),/(?:-moz-appearance:\s*textfield|appearance:\s*textfield)/);
  assert.match(css,/input\[type=number\]::-webkit-inner-spin-button/);
  assert.match(css,/input\[type=number\]::-webkit-outer-spin-button/);
  assert.match(css,/-webkit-appearance:\s*none;\s*margin:\s*0/);
  assert.match(rule('input[type=number]::placeholder'),/text-align:\s*left/);
});
test('form and module tracks can shrink without clipping controls',()=>{
  assert.match(rule('*'),/box-sizing:\s*border-box/);
  for(const selector of ['.module-content','.module-screen','#sales-section'])assert.match(rule(selector),/min-width:\s*0/,selector);
  assert.match(rule('.module-screen'),/grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(rule('.catalog-app form > *'),/min-width:\s*0/);
  assert.match(rule('.catalog-app form'),/minmax\(min\(100%,\s*\d+px\),\s*1fr\)/);
  assert.match(rule('.catalog-app input, .catalog-app select, .catalog-app textarea'),/max-width:\s*100%/);
});
test('narrow forms collapse to one shrinkable column and long selectors get a full row',()=>{
  assert.match(css,/@media\s*\(max-width:\s*700px\)\s*\{[\s\S]*?\.catalog-app form\s*\{[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(rule('.catalog-app label:has(select)'),/grid-column:\s*1\s*\/\s*-1/);
  assert.match(rule('.select-value'),/overflow-wrap:\s*anywhere/);
});
test('selected long text is readable and programmatic selection updates its hint safely',()=>{
  const u=fixture();
  const note={classList:{contains:()=>true}};
  u.context.select={selectedOptions:[{textContent:'WALK-IN · Khách lẻ văn bản giả để kiểm tra'}],nextElementSibling:note};
  run(u,'updateSelectValue(select)');
  assert.equal(note.textContent,u.context.select.title);assert.equal(note.hidden,false);
  u.context.select.selectedOptions=[{textContent:'Ngắn'}];run(u,'updateSelectValue(select)');
  assert.equal(note.hidden,true);
});
test('module navigation clears the banner and its error styling without changing drafts',()=>{
  const u=fixture();
  u.get('#sale-line-form [name=quantity]').value='1,25';
  for(const module of ['sales','expenses','purchasing','inventory','debt','reports','system','overview']){
    run(u,'showError(new Error("Số lượng cần tối đa 3 chữ số thập phân."))');
    run(u,`showModule("${module}")`);
    assert.equal(u.get('#catalog-status').textContent,'',module);
    assert.equal(u.get('#catalog-status').className,'',module);
  }
  assert.equal(u.get('#sale-line-form [name=quantity]').value,'1,25');
});
test('errors normalize string and Error prefixes and new errors replace old errors',()=>{
  const u=fixture();
  run(u,'showError(new Error("Số lượng cần tối đa 3 chữ số thập phân."))');
  assert.equal(u.get('#catalog-status').textContent,'Lỗi: Số lượng cần tối đa 3 chữ số thập phân.');
  run(u,'showError("  Lỗi: Error: Dữ liệu giả không hợp lệ.  ")');
  assert.equal(u.get('#catalog-status').textContent,'Lỗi: Dữ liệu giả không hợp lệ.');
  assert.doesNotMatch(app,/Lỗi: Error:/);
});
test('a late IPC failure cannot revive an error after leaving and returning to its module',async()=>{
  let reject;
  const u=fixture(()=>new Promise((_,r)=>{reject=r;}));
  run(u,'showModule("sales")');
  const pending=u.get('#invoice-reload').listeners.click();
  run(u,'showModule("expenses");showModule("sales")');
  reject(Error('Lỗi cũ giả'));await pending;
  assert.equal(u.get('#catalog-status').textContent,'');
});
test('CSV chooser accepts CSV and the preview action owns a full unwrapped row',()=>{
  assert.match(html,/<input[^>]*id="import-file"[^>]*type="file"[^>]*accept="[^"]*\.csv[^"]*text\/csv/);
  const button=rule('#import-form button');
  assert.match(button,/grid-column:\s*1\s*\/\s*-1/);
  assert.match(button,/white-space:\s*nowrap/);
  assert.match(button,/font-size:\s*clamp\(/);
});
test('choosing CSV loads text, invalidates earlier review and never writes or previews automatically',async()=>{
  const u=fixture(async()=>report);await preview(u);
  const chooser=u.get('#import-file');assert.equal(typeof chooser.listeners.change,'function');
  await chooser.listeners.change({currentTarget:{files:[{name:'invented.csv',text:async()=> 'code,name\nFAKE2,Khách giả mới'}]}});
  assert.equal(u.get('#import-form [name=csv]').value,'code,name\nFAKE2,Khách giả mới');
  assert.equal(u.get('#import-retry').disabled,true);
  await u.get('#import-retry').listeners.click();assert.equal(u.calls.length,1);
});
test('editing CSV during preview cannot authorize the older contents for writing',async()=>{
  let finish;
  const u=fixture(()=>new Promise(r=>{finish=r;}));
  const pending=preview(u);
  u.get('#import-form').listeners.input();finish(report);await pending;
  assert.equal(u.get('#import-retry').disabled,true);
  await u.get('#import-retry').listeners.click();assert.equal(u.calls.length,1);
});
test('failed CSV reading preserves typed contents and leaves writing locked',async()=>{
  const u=fixture();u.get('#import-form [name=csv]').value='invented typed text';
  const handler=u.get('#import-file').listeners.change;assert.equal(typeof handler,'function');
  await handler({currentTarget:{files:[{name:'invented.csv',text:async()=>{throw Error('Không đọc được tệp giả');}}]}});
  assert.equal(u.get('#import-form [name=csv]').value,'invented typed text');
  assert.equal(u.get('#import-retry').disabled,true);assert.equal(u.calls.length,0);
  assert.match(u.get('#catalog-status').textContent,/Không đọc được/);
});
test('typing during a file read preserves new text and unlocks preview when that read finishes',async()=>{
  let finish;
  const u=fixture();
  const pending=u.get('#import-file').listeners.change({currentTarget:{files:[{text:()=>new Promise(r=>{finish=r;})}]}});
  u.get('#import-form [name=csv]').value='new invented CSV';
  u.get('#import-form').listeners.input();finish('old invented CSV');await pending;
  assert.equal(u.get('#import-form [name=csv]').value,'new invented CSV');
  assert.equal(u.get('#import-form button').disabled,false);
  assert.equal(u.get('#import-retry').disabled,true);
});
test('a newer file read owns preview availability and wins over a delayed older file',async()=>{
  const u=fixture();let first,last;
  const handler=u.get('#import-file').listeners.change;
  const old=handler({currentTarget:{files:[{text:()=>new Promise(r=>{first=r;})}]}});
  const current=handler({currentTarget:{files:[{text:()=>new Promise(r=>{last=r;})}]}});
  first('old invented CSV');await old;
  assert.equal(u.get('#import-form button').disabled,true);
  last('current invented CSV');await current;
  assert.equal(u.get('#import-form [name=csv]').value,'current invented CSV');
  assert.equal(u.get('#import-form button').disabled,false);
  assert.equal(u.calls.length,0);
});
test('machine status is last in workspace, small, bottom right and in its own non-overlay row',()=>{
  assert.match(html,/<\/div>\s*<details class="device-info">[\s\S]*?<\/details>\s*<\/div>\s*<\/main>/);
  assert.match(rule('.workspace'),/grid-template-rows:\s*auto minmax\(0,\s*1fr\) auto/);
  const device=rule('.device-info');
  assert.match(device,/font-size:\s*11px/);
  assert.match(device,/justify-self:\s*end/);
  assert.match(device,/max-height:/);
  assert.match(device,/overflow-y:\s*auto/);
  assert.doesNotMatch(device,/position:\s*(fixed|absolute)/);
});
