const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const pending={id:'FAKE-PENDING-INTENT',command:'cancel_sale',args:{id:1,documentTime:40},scope:'FAKE-SCOPE-ORIGINAL',state:'pending'};
for(const scenario of ['actor switch','logout and login','different dataset','missing receipt under another actor'])test(`HOLD 2 blocks ${scenario}`,async()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(pending)]]);
  let posts=0;
  const u=fixture(async(c)=>{if(c==='cancel_sale'){posts++;return null;}if(c==='lookup_write_intent')return null;return [];},{storage});
  vm.runInContext('writeScope="FAKE-SCOPE-OTHER"',u.context);
  await u.get('#write-retry').listeners.click();
  assert.equal(posts,0);assert.match(u.get('#catalog-status').textContent,/hồ sơ.*bộ dữ liệu/);
  assert.equal(JSON.parse(storage.get('wise-p0-write-intent')).id,pending.id);
});
test('HOLD 3 lost ACK recovery shows pending approval and stable request, never posted',async()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(pending)]]);
  const receipt={outcome:'pending_approval',request_id:7,result:null,error:'Đã gửi yêu cầu',voucher_code:'FAKE-REQUEST-7'};
  const u=fixture(async()=>receipt,{storage});vm.runInContext('writeScope="FAKE-SCOPE-ORIGINAL"',u.context);
  await u.get('#write-lookup').listeners.click();
  assert.match(u.get('#write-result').textContent,/Đã gửi yêu cầu.*Chờ Giám đốc duyệt; chưa hủy phiếu\/chưa đổi sổ.*7/);
  assert.doesNotMatch(u.get('#write-result').textContent,/Đã ghi/);
});
for(const command of ['cancel_sale','cancel_purchase','replace_sale','replace_purchase'])test(`HOLD 3 ${command} typed pending response stops success cleanup`,async()=>{
  const u=fixture(async(c)=>{if(c===command)throw JSON.stringify({outcome:'pending_approval',request_id:8,message:'Đã gửi yêu cầu'});return [];});
  u.context.command=command;
  await assert.rejects(vm.runInContext('sendWrite(command,{id:1})',u.context),/Chờ Giám đốc duyệt/);
  const record=JSON.parse(u.storage.get('wise-p0-write-intent'));assert.equal(record.state,'pending_approval');assert.equal(record.requestId,8);assert.equal(record.args,undefined);
  assert.doesNotMatch(u.get('#write-result').textContent,/Đã ghi/);
  await u.get('#write-retry').listeners.click();assert.equal(u.calls.filter(c=>c.c===command).length,1);
});
test('HOLD 3 typed rejection differs from uncertain transport failure',async()=>{
  const u=fixture(async()=>{throw JSON.stringify({outcome:'rejected',message:'Invented rejection',request_id:null});});
  await assert.rejects(vm.runInContext('sendWrite("create_expense",{amount:1})',u.context),/Đã từ chối/);
  assert.equal(JSON.parse(u.storage.get('wise-p0-write-intent')).state,'rejected');
  const uncertain=fixture(async()=>{throw Error('Invented transport interruption');});
  await assert.rejects(vm.runInContext('sendWrite("create_expense",{amount:1})',uncertain.context));
  assert.equal(JSON.parse(uncertain.storage.get('wise-p0-write-intent')).state,'pending');
  assert.match(uncertain.get('#write-result').textContent,/Chưa xác định/);
});
test('HOLD 3 legacy error receipt cannot display as posted',async()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify({...pending,scope:'FAKE-SCOPE'})]]);
  const u=fixture(async()=>({result:null,error:'Legacy pending status',voucher_code:'FAKE-LEGACY'}),{storage});
  await u.get('#write-lookup').listeners.click();assert.doesNotMatch(u.get('#write-result').textContent,/Đã ghi/);assert.match(u.get('#write-result').textContent,/Chưa xác định/);
});
