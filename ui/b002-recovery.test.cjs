const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const original={id:'FAKE-OLD-INTENT-0001',scope:'FAKE-OLD-SCOPE',command:'create_expense',args:{expenseType:'fuel',expenseTime:30,amount:100,memo:'Invented private draft'},state:'pending'};
for(const scope of ['FAKE-NEW-SESSION','FAKE-OTHER-PROFILE','FAKE-RESTORED-DATASET',undefined])test(`B002 isolation preserves evidence and frees unrelated work: ${scope||'pre-v12'}`,async()=>{
  const record={...original};if(scope)record.scope=scope;else delete record.scope;
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(record)]]);
  const u=fixture(async c=>c==='quarantine_write_intent'?true:c==='create_expense'?2:[],{storage});
  assert.ok(u.get('#write-quarantine'),'isolation action must exist');
  await u.get('#write-quarantine').listeners.click();
  assert.equal(storage.has('wise-p0-write-intent'),false);
  const archive=JSON.parse(storage.get('wise-held-write-intents'));
  assert.deepEqual(archive[0].record,record);
  assert.equal(u.calls.filter(x=>x.c==='create_expense').length,0,'no automatic repost');
  await vm.runInContext('sendWrite("save_warehouse",{code:"FAKE-NEW",name:"Invented"})',u.context);
  assert.equal(u.calls.filter(x=>x.c==='save_warehouse').length,1);
  // Exact duplicate remains blocked locally, including before-commit unknown receipts.
  u.context.duplicate=original.args;
  await assert.rejects(vm.runInContext('sendWrite("create_expense",duplicate)',u.context),/đối soát/);
  assert.equal(u.calls.filter(x=>x.c==='create_expense').length,0);
});
test('B002 failed quarantine never clears original pending or permits writes',async()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(original)]]);
  const u=fixture(async()=>{throw Error('Invented disconnected bridge');},{storage});
  assert.ok(u.get('#write-quarantine'));
  await u.get('#write-quarantine').listeners.click();
  assert.equal(storage.get('wise-p0-write-intent'),JSON.stringify(original));
  await assert.rejects(vm.runInContext('sendWrite("save_warehouse",{code:"FAKE"})',u.context));
});
test('B002 delayed receipt read cannot revive another profile view after sign-out',async()=>{
  let release;const delayed=new Promise(r=>release=r);
  const u=fixture(async c=>c==='inspect_held_write_intent'?delayed:[]);
  const reading=u.click({inspectHeld:original.id});
  vm.runInContext('showAuth({setup_required:false})',u.context);
  release({outcome:'posted',can_review:true});await reading;
  assert.equal(u.get('#held-write-status').textContent,'');
  assert.equal(u.get('#held-write-review').hidden,true);
});
test('B002 recovery audit entries describe isolation and review in Vietnamese',async()=>{
  const u=fixture(async()=>['quarantine_write_intent','review_write_intent'].map(action=>({occurred_at:30,actor_name:'Invented director',actor_role:'director',machine_id:'FAKE',action,object_type:'write_intent',object_id:'FAKE-AUDIT-INTENT',metadata_json:'{}'})));
  await u.get('#audit-refresh').listeners.click();
  const html=u.get('#audit-list').innerHTML;
  assert.match(html,/Giữ riêng giao dịch để đối soát/);assert.match(html,/Xác nhận đối soát giao dịch/);
  assert.doesNotMatch(html,/quarantine_write_intent|review_write_intent|write_intent|Thao tác khác|Đối tượng khác/);
});
