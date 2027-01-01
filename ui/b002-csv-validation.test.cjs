const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const file=(name,bytes)=>({name,arrayBuffer:async()=>new Uint8Array(bytes).buffer});
const utf8=text=>new TextEncoder().encode(text);
for(const [name,bytes] of [
  ['invented.xlsx',utf8('code,name\n0001,Invented')],['invented.zip',[80,75,3,4,0]],
  ['invented.csv',[80,75,3,4,0]],['invented.csv',[0,1,2,3]],
  ['invented.csv',[0xff,0xfe,99,0]],['invented.csv',[0xc3,0x28]],
  ['invented.txt',utf8('code,name\n0001,Invented')],['invented.csv',utf8('')],
])test(`B002 rejects unsupported or corrupt selection: ${name} ${bytes.length}`,async()=>{
  const u=fixture();u.context.file=file(name,bytes);
  await assert.rejects(vm.runInContext('readCsvFile(file)',u.context),/CSV|UTF-8|Excel/);
});
test('B002 valid UTF-8/BOM stays textual and preserves leading zero/source IDs',async()=>{
  const u=fixture();u.context.file=file('invented.CSV',utf8('\ufeffsource_id,code,amount,debt_date\n00001,0007,100,2027-01-01'));
  assert.equal(await vm.runInContext('readCsvFile(file)',u.context),'source_id,code,amount,debt_date\n00001,0007,100,2027-01-01');
});
for(const [kind,header] of Object.entries({products:'code,name,base_unit',customers:'code,name,kind',suppliers:'code,name',customer_debts:'source_id,code,amount,debt_date',supplier_debts:'source_id,code,amount,debt_date'}))test(`B002 blank template matches importer: ${kind}`,()=>{
  const u=fixture();u.context.kind=kind;
  assert.equal(vm.runInContext('csvTemplate(kind)',u.context),header+'\r\n');
});
test('B002 invalid file clears previous authorization and cannot preview or write old text',async()=>{
  const report={dry_run:true,total_rows:1,accepted_rows:1,imported_rows:0,skipped_rows:0,errors:[]};
  const u=fixture(async()=>report),form=u.get('#import-form');form.values={kind:'customers',csv:'code,name,kind\n0007,Invented,retail'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});assert.equal(u.get('#import-retry').disabled,false);
  await u.get('#import-file').listeners.change({currentTarget:{files:[file('invented.xlsx',utf8('PK'))],value:'invented.xlsx'}});
  assert.equal(u.get('#import-retry').disabled,true);assert.equal(vm.runInContext('reviewedImport',u.context),null);
  await form.listeners.submit({preventDefault(){},currentTarget:form});await u.get('#import-retry').listeners.click();
  assert.equal(u.calls.length,1);assert.match(u.get('#catalog-status').textContent,/WISE chưa hỗ trợ Excel \(\.xlsx\)/);
});
