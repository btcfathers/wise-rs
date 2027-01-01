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
const csvFile=(name,text)=>({name,arrayBuffer:async()=>new TextEncoder().encode(await text()).buffer});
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
  u.context.select={selectedOptions:[{textContent:'WALK-IN · Khách lẻ văn bản giả để kiểm tra'}],nextElementSibling:note,closest:()=>({querySelector:()=>note})};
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
  await chooser.listeners.change({currentTarget:{files:[csvFile('invented.csv',async()=> 'code,name\nFAKE2,Khách giả mới')]}});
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
  await handler({currentTarget:{files:[csvFile('invented.csv',async()=>{throw Error('Không đọc được tệp giả');})]}});
  assert.equal(u.get('#import-form [name=csv]').value,'invented typed text');
  assert.equal(u.get('#import-retry').disabled,true);assert.equal(u.calls.length,0);
  assert.match(u.get('#catalog-status').textContent,/Không đọc được/);
});
test('typing during a file read preserves new text and unlocks preview when that read finishes',async()=>{
  let finish;
  const u=fixture();
  const pending=u.get('#import-file').listeners.change({currentTarget:{files:[csvFile('invented.csv',()=>new Promise(r=>{finish=r;}))]}});
  u.get('#import-form [name=csv]').value='new invented CSV';
  u.get('#import-form').listeners.input({target:{matches:s=>s==='textarea[name=csv],select[name=kind]'}});finish('old invented CSV');await pending;
  assert.equal(u.get('#import-form [name=csv]').value,'new invented CSV');
  assert.equal(u.get('#import-preview').disabled,false);
  assert.equal(u.get('#import-retry').disabled,true);
});
test('a newer file read owns preview availability and wins over a delayed older file',async()=>{
  const u=fixture();let first,last;
  const handler=u.get('#import-file').listeners.change;
  const old=handler({currentTarget:{files:[csvFile('invented-a.csv',()=>new Promise(r=>{first=r;}))]}});
  const current=handler({currentTarget:{files:[csvFile('invented-b.csv',()=>new Promise(r=>{last=r;}))]}});
  first('old invented CSV');await old;
  assert.equal(u.get('#import-preview').disabled,true);
  last('current invented CSV');await current;
  assert.equal(u.get('#import-form [name=csv]').value,'current invented CSV');
  assert.equal(u.get('#import-preview').disabled,false);
  assert.equal(u.calls.length,0);
});
test('machine status is always visible in the final workspace row, with clear warnings',()=>{
  assert.match(html,/<\/div>\s*<footer class="device-info" aria-label="Trạng thái trên máy này">[\s\S]*?<\/footer>\s*<\/div>\s*<\/main>/);
  assert.doesNotMatch(html,/<details class="device-info"/);
  assert.match(rule('.workspace'),/grid-template-rows:\s*auto minmax\(0,\s*1fr\) auto/);
  const device=rule('.device-info');
  assert.match(device,/font-size:\s*60%/);
  assert.match(rule(".device-info .attention"),/font-size:\s*12px/);
  assert.match(rule(".sidebar-note"),/font-size:\s*60%/);
  assert.match(device,/justify-self:\s*end/);
  assert.match(device,/max-height:/);
  assert.match(device,/overflow-y:\s*auto/);
  assert.doesNotMatch(device,/position:\s*(fixed|absolute)/);
});


// Read literal text only: interpolation expressions, comments, selectors and
// identifier names are not UI copy. Nested template expressions still contribute
// their own string literals. No application dependency or browser is needed.
function scriptLiterals(source){
  const literals=[];let i=0;
  function code(stop=false){
    let braces=0,previous='';
    while(i<source.length){
      const c=source[i],next=source[i+1];
      if(/\s/.test(c)){i++;continue;}
      if(c==='/'&&next==='/'){i=source.indexOf('\n',i);if(i<0)i=source.length;continue;}
      if(c==='/'&&next==='*'){const end=source.indexOf('*/',i+2);i=end<0?source.length:end+2;continue;}
      if(c==='/'&&!/[\w)\]}]/.test(previous)){
        i++;let bracket=false;
        while(i<source.length){const r=source[i++];if(r==='\\'){i++;continue;}if(r==='[')bracket=true;if(r===']')bracket=false;if(r==='/'&&!bracket)break;}
        while(/[a-z]/i.test(source[i]||''))i++;
        previous=')';continue;
      }
      if(c==='"'||c==="'"||c==='`'){
        const internal=/\b(?:get|querySelector|querySelectorAll)\(\s*$/.test(source.slice(Math.max(0,i-40),i));
        const quote=c;i++;let text='';
        while(i<source.length){
          const r=source[i++];
          if(r==='\\'){text+=r+(source[i++]||'');continue;}
          if(r===quote){if(!internal)literals.push(text);break;}
          if(quote==='`'&&r==='$'&&source[i]==='{'){
            literals.push(text);text='';i++;code(true);continue;
          }
          text+=r;
        }
        previous=')';continue;
      }
      if(c==='{')braces++;
      if(c==='}'&&stop&&braces===0){i++;return;}
      if(c==='}')braces--;
      previous=c;i++;
    }
  }
  code();return literals;
}
function htmlCopy(markup){
  const clean=markup.replace(/<!--[\s\S]*?-->/g,'').replace(/<(script|style)\b[^>]*>[\s\S]*?<\/\1>/gi,'');
  const attributes=[...clean.matchAll(/\b(?:placeholder|title|aria-label|alt)\s*=\s*(["'])(.*?)\1/gi)].map(m=>m[2]);
  return clean.replace(/<[^>]*>/g,' ')+' '+attributes.join(' ');
}
const internalTerms=/\b(?:source_id|YYYY-MM-DD|HOLD|backend|snapshot|ID|Import)\b/i;
test('literal-copy reader keeps nested display strings and ignores internal identifiers',()=>{
  const source='// backend\nconst snapshot={source_id:1}; const x=`Máy ${snapshot.source_id} ${true?"Hiển thị backend":"Khác"}`;';
  assert.deepEqual(scriptLiterals(source),['Máy ',' ','Hiển thị backend','Khác','']);
  assert.match(scriptLiterals(source).join(' '),/Hiển thị backend/);
  assert.doesNotMatch(scriptLiterals('const snapshot={source_id:1}; // backend').join(' '),internalTerms);
  assert.match(htmlCopy('<input name="source_id" placeholder="backend"><p>HOLD</p>'),/backend.*HOLD|HOLD.*backend/);
});
test('HTML labels, help, placeholders and accessible names use user-facing Vietnamese',()=>{
  assert.doesNotMatch(htmlCopy(html),internalTerms);
});
test('application display literals omit internal implementation terminology',()=>{
  // Strip markup attributes, not words in plain status/error literals.
  // Exact downloadable CSV headers are exchange data, not interface copy.
  // Native WebKit separately verifies they do not appear in visible text.
  const headers=new Set(['code,name,base_unit','code,name,kind','code,name','source_id,code,amount,debt_date']);
  const copy=scriptLiterals(app).filter(s=>!headers.has(s)&&!/^#[\w-]+(?:\s+\[name=[\w-]+\])?$/.test(s))
    .map(s=>s.includes('<')?htmlCopy(s):s);
  for(const text of copy)assert.doesNotMatch(text,internalTerms);
});
test('CSV help explains the debt fields, retry identity, date example and Excel limitation',()=>{
  const help=html.slice(html.indexOf('id="import-form"'),html.indexOf('id="audit-refresh"'));
  for(const text of [/mã nguồn/i,/mã khách/i,/mã nhà cung cấp/i,/số tiền/i,/ngày phát sinh/i,/năm-tháng-ngày/i,/2027-01-01/,/giữ nguyên mã nguồn/i,/chưa hỗ trợ.*Excel/i])assert.match(htmlCopy(help),text);
});

test('import diagnostics explain technical field names while preserving reviewed CSV and escaping errors',()=>{
  const u=fixture();
  u.context.report={...report,errors:[{row:2,message:"source_id '<FAKE>': debt_date phải theo YYYY-MM-DD; code,amount"}]};
  run(u,'renderImport(report)');
  const text=u.get('#import-result').innerHTML;
  assert.doesNotMatch(text,internalTerms);
  for(const word of ['mã nguồn','ngày phát sinh','năm-tháng-ngày','số tiền','&lt;FAKE&gt;'])assert.ok(text.includes(word),word);
  assert.match(u.context.report.errors[0].message,/source_id/);
  const headerError=run(u,'errorText("Tiêu đề CSV phải là: source_id,code,amount,debt_date.")');
  assert.match(headerError,/giữ nguyên tên cột trong tệp/);assert.doesNotMatch(headerError,internalTerms);
});
test('application errors explain service and cached-data terms in Vietnamese',()=>{
  const u=fixture();run(u,'showError("backend: snapshot đang HOLD; thiếu source_id; ngày YYYY-MM-DD")');
  assert.doesNotMatch(u.get('#catalog-status').textContent,internalTerms);
  assert.match(u.get('#catalog-status').textContent,/mã nguồn/);
});
test('audit entries translate actions, roles, object types and structured detail keys',async()=>{
  const u=fixture(async()=>[{occurred_at:100,actor_name:'Người giả',actor_role:'director',machine_id:'FAKE-A',action:'request_cancellation',object_type:'sale',object_id:'42',metadata:'{"request_id":3,"action":"cancel"}'}]);
  await u.get('#audit-refresh').listeners.click();
  const text=u.get('#audit-list').innerHTML;
  assert.match(text,/Giám đốc/);assert.match(text,/Yêu cầu hủy/);assert.match(text,/Phiếu bán/);assert.match(text,/Mã yêu cầu/);
  assert.doesNotMatch(text,/director|request_cancellation|request_id|\bsale\b|\bcancel\b/);
});
test('serial lookup status uses Vietnamese without changing the lookup request',async()=>{
  const u=fixture(async()=>({serial:'FAKE-S',product_code:'FAKE-P',status:'available'}));
  const form=u.get('#serial-lookup-form');form.values={serial:'FAKE-S'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  assert.match(u.get('#serial-result').innerHTML,/Có thể bán/);
  assert.doesNotMatch(u.get('#serial-result').innerHTML,/available/);
  assert.equal(u.calls[0].c,'lookup_warranty_serial');assert.equal(u.calls[0].a.serial,'FAKE-S');
});

test('debt CSV preview and retry retain exact headers, source code, date and integer amount',async()=>{
  const u=fixture(async()=>report);
  const csv='source_id,code,amount,debt_date\nFAKE-SOURCE,0007,125000,2027-01-01';
  const form=u.get('#import-form');form.values={kind:'customer_debts',csv};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  await u.get('#import-retry').listeners.click();
  const imports=u.calls.filter(x=>x.c==="import_legacy_csv");assert.equal(imports.length,2);
  for(const [i,call] of imports.entries()){
    assert.equal(call.c,'import_legacy_csv');assert.equal(call.a.csv,csv);
    assert.equal(call.a.kind,'customer_debts');assert.equal(call.a.dryRun,i===0);
  }
});
test('cached ageing and period messages explain freshness and translate the age bucket',async()=>{
  const u=fixture(async command=>command==='period_status'?{source:'server_cache',snapshot_at:null,periods:[]}:
    {status:'stale',snapshot_at:100,total:10,rows:[{code:'FAKE',name:'Khách giả',total:10,buckets:[{label:'chua_den_han',amount:10}]}],reasons:['snapshot chưa đối soát đủ']});
  await u.get('#period-refresh').listeners.click();
  const period=u.get('#period-list').innerHTML;
  assert.match(period,/chưa nhận đủ dữ liệu từ máy chủ/);assert.doesNotMatch(period,internalTerms);
  const form=u.get('#ageing-form');form.values={kind:'customer',asOf:'2027-01-01'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  const ageing=u.get('#ageing-result').innerHTML;
  assert.match(ageing,/Dữ liệu máy chủ được lưu lúc/);assert.match(ageing,/Chưa đến hạn/);
  assert.doesNotMatch(ageing,/chua_den_han|Ảnh chụp/);assert.doesNotMatch(ageing,internalTerms);
});
test('audit detail preserves an invented reference and formats period boundaries in Vietnamese',()=>{
  const u=fixture();
  u.context.detail='{"reference":"cancel","from_ts":100,"to_ts":200,"direct":true}';
  const text=run(u,'auditDetail(detail)');
  assert.match(text,/Số chứng từ: cancel/);assert.match(text,/Đến trước thời điểm:/);
  assert.match(text,/Giám đốc thực hiện trực tiếp: Có/);assert.doesNotMatch(text,/from_ts|to_ts|direct/);
});
