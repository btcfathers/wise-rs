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

test('B002 director recovery requires an explicit note and retains the exact local archive',async()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(original)]]);
  const u=fixture(async c=>c==='recover_legacy_write_intent'?true:[],{storage});
  vm.runInContext('recoveryDirector=true;renderWrite(storedWrite())',u.context);
  const form=u.get('#write-legacy-recovery');assert.ok(form);
  u.get('#write-legacy-note').value='   ';
  await form.listeners.submit({});
  assert.equal(u.calls.filter(x=>x.c==='recover_legacy_write_intent').length,0);
  assert.equal(storage.get('wise-p0-write-intent'),JSON.stringify(original));
  u.get('#write-legacy-note').value='Invented archive verified; no posting assumed';
  await form.listeners.submit({});
  const call=u.calls.find(x=>x.c==='recover_legacy_write_intent');assert.ok(call);
  assert.deepEqual(JSON.parse(JSON.stringify(call.a.args)),original.args);
  assert.equal(call.a.originalScope,original.scope);
  assert.equal(storage.has('wise-p0-write-intent'),false);
  assert.deepEqual(JSON.parse(storage.get('wise-held-write-intents'))[0].record,original);
  assert.equal(u.calls.filter(x=>x.c==='create_expense').length,0);
});

test('B002 uncertain director review requires explicit acknowledgement without claiming a posting',async()=>{
  const u=fixture(async c=>c==='inspect_held_write_intent'?{outcome:'uncertain',can_review:true,reviewed:false}:[]);
  await u.click({inspectHeld:original.id});
  const checkbox=u.get('#held-write-uncertainty');assert.ok(checkbox);
  u.get('#held-write-note').value='Invented reconciliation; result still unknown';
  checkbox.checked=false;
  await u.get('#held-write-review').listeners.submit({});
  assert.equal(u.calls.filter(x=>x.c==='review_held_write_intent').length,0);
  checkbox.checked=true;
  await u.get('#held-write-review').listeners.submit({});
  assert.equal(u.calls.find(x=>x.c==='review_held_write_intent').a.acknowledgeUncertainty,true);
  assert.match(u.get('#held-write-status').textContent,/chưa xác định/i);
});

test('B002 sign-out hides and clears the separate director recovery form',()=>{
  const storage=new Map([['wise-p0-write-intent',JSON.stringify(original)]]);
  const u=fixture(async()=>[],{storage});
  vm.runInContext('recoveryDirector=true;renderWrite(storedWrite())',u.context);
  u.get('#write-legacy-note').value='Invented director private note';
  vm.runInContext('showAuth({setup_required:false})',u.context);
  assert.equal(u.get('#write-legacy-recovery').hidden,true);
  assert.equal(u.get('#write-legacy-note').value,'');
  assert.equal(storage.get('wise-p0-write-intent'),JSON.stringify(original));
});

test('B002 director recovery and uncertain review audit details are Vietnamese',async()=>{
  const u=fixture(async()=>[
    {action:'recover_legacy_write_intent',metadata:JSON.stringify({original_archive_attested:true})},
    {action:'review_write_intent',metadata:JSON.stringify({outcome:'uncertain',acknowledge_uncertainty:true})}
  ].map(row=>({...row,occurred_at:30,actor_name:'Invented director',actor_role:'director',machine_id:'FAKE',object_type:'write_intent',object_id:'FAKE-AUDIT-INTENT'})));
  await u.get('#audit-refresh').listeners.click();
  const html=u.get('#audit-list').innerHTML;
  assert.match(html,/Khôi phục bản chờ cũ để đối soát/);
  assert.match(html,/Đã kiểm tra bằng chứng gốc: Có/);
  assert.match(html,/Kết quả đối soát: Chưa xác định/);
  assert.doesNotMatch(html,/uncertain|original_archive_attested|acknowledge_uncertainty|Thông tin bổ sung/);
});
