// Invented fixtures; dispatch models the browser clearing currentTarget on return.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const {fixture}=require('./test-harness.cjs');
const vm=require('node:vm');
function dispatch(u,id,values){
  const form=u.get(id);form.values=values;form.reset=()=>{form.wasReset=true;};
  const event={preventDefault(){},currentTarget:form};
  const pending=form.listeners.submit(event);event.currentTarget=null;return pending;
}
test('P0 expense retains form after browser dispatch and reports committed result',async()=>{
  const u=fixture(async c=>c==='create_expense'?4:[]);
  await dispatch(u,'#expense-form',{expenseType:'fuel',expenseTime:'2027-01-01T13:20',amount:'50',memo:'Invented'});
  assert.equal(u.get('#expense-form').wasReset,true);
  assert.match(u.get('#expense-result').textContent,/Đã ghi.*4/);
});
test('P0 slow warehouse submit blocks double click and repeated Enter',async()=>{
  let release;const wait=new Promise(r=>release=r);
  const u=fixture(async c=>{if(c==='save_warehouse'){await wait;return 1;}return [];});
  const values={code:'FAKE',name:'Invented'};
  const first=dispatch(u,'#warehouse-form',values);
  const second=dispatch(u,'#warehouse-form',values);
  const third=dispatch(u,'#warehouse-form',values);
  assert.equal(u.calls.filter(x=>x.c==='save_warehouse').length,1);
  release();await Promise.all([first,second,third]);
});

const valuesByForm={
  warehouse:{code:'FAKE',name:'Invented'},group:{name:'Invented'},
  product:{code:'FAKE-P',name:'Invented',baseUnit:'piece',specification:''},
  supplier:{code:'FAKE-S',name:'Invented'},customer:{code:'FAKE-C',name:'Invented',kind:'retail'},
  transfer:{product:'1',source:'1',receiving:'2',quantity:'1',freight:'0'},
  return:{product:'1',warehouse:'1',quantity:'1',saleLine:'',kind:'surplus'},
  'serial-intake':{serial:'FAKE-SERIAL',product:'1',warehouse:'1'},
  'serial-sale':{serial:'FAKE-SERIAL',saleId:'1',customer:'1'},
  'customer-payment':{saleId:'1',paymentTime:'2027-01-01T13:20',amount:'10'},
  'supplier-payment':{purchaseId:'1',paymentTime:'2027-01-01T13:20',amount:'10'},
  expense:{expenseType:'fuel',expenseTime:'2027-01-01T13:20',amount:'10',memo:'Invented'}
};
const commands={warehouse:'save_warehouse',group:'save_group',product:'save_product',supplier:'save_supplier',customer:'save_customer',transfer:'create_transfer',return:'create_return','serial-intake':'register_warranty_serial','serial-sale':'sell_warranty_serial','customer-payment':'create_customer_payment','supplier-payment':'create_supplier_payment',expense:'create_expense'};
for(const [name,values] of Object.entries(valuesByForm))test(`P0 browser dispatch, mouse and repeated Enter: ${name}`,async()=>{
  let release;const wait=new Promise(r=>release=r);const command=commands[name];
  const u=fixture(async(c,a)=>{
    if(c===command){assert.match(a.intentId,/^[0-9a-f-]{36}$/);assert.equal(JSON.parse(u.storage.get('wise-p0-write-intent')).id,a.intentId);await wait;return 7;}
    if(c==='lookup_write_intent')return {result:7,voucher_code:'BH-FAKE-00000007'};
    if(c==='sync_status')return {role:'server',pending:0,conflicts:0};return [];
  });
  u.get('#product-form').elements={baseUnit:{disabled:false}};
  vm.runInContext('sales=[{id:1,document_time:20}]',u.context);
  const pending=[dispatch(u,`#${name}-form`,values),dispatch(u,`#${name}-form`,values),dispatch(u,`#${name}-form`,values)];
  assert.equal(u.calls.filter(x=>x.c===command).length,1);release();await Promise.all(pending);
  assert.equal(u.get(`#${name}-form`).wasReset,true);
  assert.match(u.get('#write-result').textContent,/Đã ghi.*BH-FAKE/);
});
function durableBridge({loseAck=false,reject=false}={}){
  const receipts=new Map();let lost=false;
  return {receipts,async command(c,a){
    if(c==='lookup_write_intent')return receipts.get(a.intentId)||null;
    if(c==='create_expense'){
      if(reject)throw Error('Invented rollback');
      if(!receipts.has(a.intentId))receipts.set(a.intentId,{result:receipts.size+1,voucher_code:'BH-FAKE-'+(receipts.size+1)});
      if(loseAck&&!lost){lost=true;throw Error('Invented lost ACK');}
      return receipts.get(a.intentId).result;
    }
    if(c==='sync_status')return {pending:0,conflicts:0};return [];
  }};
}
test('P0 lost ACK survives renderer restart, lookup and explicit retry preserve original identity',async()=>{
  const b=durableBridge({loseAck:true}),u=fixture(b.command);
  await dispatch(u,'#expense-form',valuesByForm.expense);
  const original=JSON.parse(u.storage.get('wise-p0-write-intent'));
  assert.equal(original.state,'pending');assert.equal(b.receipts.size,1);
  // No second UI write while the previous result is uncertain.
  await dispatch(u,'#expense-form',valuesByForm.expense);assert.equal(b.receipts.size,1);
  const restarted=fixture(b.command,{storage:u.storage});
  await restarted.get('#write-retry').listeners.click();
  assert.equal(restarted.calls.find(x=>x.c==='create_expense').a.intentId,original.id);
  assert.equal(b.receipts.size,1);assert.match(restarted.get('#write-result').textContent,/BH-FAKE-1/);
  await restarted.get('#write-lookup').listeners.click();assert.equal(b.receipts.size,1);
  restarted.get('#write-new').listeners.click();
  await dispatch(restarted,'#expense-form',valuesByForm.expense);
  assert.equal(b.receipts.size,2);assert.notEqual(restarted.calls.filter(x=>x.c==='create_expense').at(-1).a.intentId,original.id);
});
test('P0 post-save reset error retains committed code and never reports failed write',async()=>{
  const b=durableBridge(),u=fixture(b.command),form=u.get('#expense-form');form.values=valuesByForm.expense;form.reset=()=>{throw Error('Invented reset failure');};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  assert.match(u.get('#expense-result').textContent,/Đã ghi.*BH-FAKE-1.*Chưa dọn/);
  assert.equal(JSON.parse(u.storage.get('wise-p0-write-intent')).state,'complete');assert.equal(b.receipts.size,1);
});
test('P0 refresh failure after warehouse save preserves receipt and blocks accidental retry',async()=>{
  const u=fixture(async c=>{if(c==='save_warehouse')return 3;if(c==='lookup_write_intent')return {result:3,voucher_code:'FAKE-W3'};throw Error('Invented refresh failure');});
  await dispatch(u,'#warehouse-form',valuesByForm.warehouse);
  assert.match(u.get('#catalog-status').textContent,/Đã ghi.*FAKE-W3.*Chưa hoàn tất tải lại/);
  await dispatch(u,'#warehouse-form',valuesByForm.warehouse);
  assert.equal(u.calls.filter(x=>x.c==='save_warehouse').length,1);
});
test('P0 late save response preserves edited draft and new navigation result',async()=>{
  let release;const wait=new Promise(r=>release=r);
  const u=fixture(async c=>{if(c==='create_expense'){await wait;return 1;}if(c==='lookup_write_intent')return {result:1,voucher_code:'BH-FAKE-1'};return [];});
  const pending=dispatch(u,'#expense-form',valuesByForm.expense);
  await u.documentEvent('input');vm.runInContext('clearStatus();status.textContent="New view"',u.context);
  u.get('#expense-form').values={...valuesByForm.expense,memo:'New draft'};release();await pending;
  assert.equal(u.get('#expense-form').wasReset,undefined);assert.equal(u.get('#catalog-status').textContent,'New view');
  assert.equal(u.get('#expense-form').values.memo,'New draft');assert.match(u.get('#write-result').textContent,/Đã ghi/);
});
test('P0 rollback lookup permits edited retry with the same ID',async()=>{
  const b=durableBridge({reject:true}),u=fixture(b.command);
  await dispatch(u,'#expense-form',valuesByForm.expense);const id=JSON.parse(u.storage.get('wise-p0-write-intent')).id;
  await u.get('#write-lookup').listeners.click();u.get('#write-edit').listeners.click();
  await dispatch(u,'#expense-form',{...valuesByForm.expense,amount:'20'});
  const writes=u.calls.filter(x=>x.c==='create_expense');assert.equal(writes.length,2);assert.equal(writes[1].a.intentId,id);assert.equal(writes[1].a.amount,20);
});
test('P0 slow CSV preview ignores changed data; committed first result survives retries',async()=>{
  let release;const wait=new Promise(r=>release=r);let slow=true,posts=0;
  const u=fixture(async(c,a)=>{
    if(c==='lookup_write_intent')return null;
    assert.equal(c,'import_legacy_csv');if(a.dryRun&&slow)await wait;
    if(!a.dryRun)posts++;
    return {dry_run:a.dryRun,accepted_rows:1,imported_rows:a.dryRun?0:posts===1?1:0,skipped_rows:0,errors:[{row:3,message:'Invented missing party'}]};
  });
  const form=u.get('#import-form');form.values={kind:'customer_debts',csv:'FAKE-A'};
  const first=dispatch(u,'#import-form',form.values);form.listeners.change({target:{matches:s=>s==='textarea[name=csv],select[name=kind]'}});release();await first;
  assert.equal(u.get('#import-retry').disabled,true);
  slow=false;await dispatch(u,'#import-form',{kind:'customer_debts',csv:'FAKE-B'});
  await u.get('#import-retry').listeners.click();const initial=u.get('#import-first-result').innerHTML;
  await u.get('#import-retry').listeners.click();assert.equal(posts,2);assert.equal(u.get('#import-first-result').innerHTML,initial);assert.match(initial,/Đã ghi lần này: 1/);assert.match(u.get('#import-result').innerHTML,/Đã ghi lần này: 0/);
});
for(const kind of ['sale','purchase'])test(`P0 ${kind} holds its posting lock and preserves a newer line draft`,async()=>{
  let release;const wait=new Promise(r=>release=r);const command=`create_${kind}`;
  const u=fixture(async c=>{if(c===command){await wait;return 2;}if(c==='lookup_write_intent')return {result:2,voucher_code:'BH-FAKE-2'};return [];});
  u.get('#sale-line-form').elements={customer:{value:'1'},tier:{value:'retail'}};
  u.get('#purchase-line-form [name=supplier]').value='1';
  vm.runInContext(`${kind}Draft=[{product_id:1,warehouse_id:1,unit_id:1,quantity_milli:1000,unit_price:10,goods_value:10}]`,u.context);
  const values={paid:'0',discount:'0',freight:'0',basis:'value'};
  const pending=dispatch(u,`#${kind}-form`,values);await dispatch(u,`#${kind}-form`,values);
  assert.equal(u.calls.filter(x=>x.c===command).length,1);
  vm.runInContext(`${kind}Draft.push({unit_price:20,goods_value:20});render${kind==='sale'?'Sale':'Purchase'}Draft()`,u.context);
  release();await pending;assert.equal(vm.runInContext(`${kind}Draft.length`,u.context),2);
});
test('P0 loan submit and reverse/refund/cancel actions share an in-flight gate',async()=>{
  for(const [dataset,command] of [[{cancelSale:'1'},'cancel_sale'],[{cancelPurchase:'1'},'cancel_purchase'],[{confirmTransfer:'1'},'confirm_transfer_receipt'],[{cancelTransfer:'1'},'cancel_transfer']]){
    let release;const wait=new Promise(r=>release=r);
    const u=fixture(async c=>{if(c===command){await wait;return null;}if(c==='lookup_write_intent')return {voucher_code:'BH-FAKE-ACTION'};return [];});
    const first=u.click(dataset),again=u.click(dataset);assert.equal(u.calls.filter(x=>x.c===command).length,1);release();await Promise.all([first,again]);
  }
  let release;const wait=new Promise(r=>release=r);
  const u=fixture(async c=>{if(c==='post_loan'){await wait;return 5;}if(c==='lookup_write_intent')return {voucher_code:'FAKE-LOAN-5'};return [];});
  u.get('#catalog-app').hidden=false;vm.runInContext('loanView={rows:[]};activeMachineRole="server"',u.context);
  const fields={kind:'draw',mode:'manual',code:'FAKE-L',reference:'FAKE-DRAW',at:'2026-11-01T07:00',principal:'100',due:'2027-11-01'};
  const first=dispatch(u,'#loan-form',fields);await dispatch(u,'#loan-form',fields);assert.equal(u.calls.filter(x=>x.c==='post_loan').length,1);release();await first;
});
test('P0 slow CSV write and refund actions ignore concurrent clicks',async()=>{
  for(const [dataset,command] of [[{resolvePayment:'FAKE-PAY',resolution:'refund_full'},'resolve_sync_conflict'],[{confirmRefund:'FAKE-PAY'},'mark_sync_refund_paid']]){
    let release;const wait=new Promise(r=>release=r);
    const u=fixture(async c=>{if(c===command){await wait;return null;}if(c==='sync_status')return {pending:0,conflicts:0};return [];});
    const listener=u.get('#sync-debt-panel').listeners.click;
    const first=listener({target:{dataset}}),second=listener({target:{dataset}});assert.equal(u.calls.filter(x=>x.c===command).length,1);release();await Promise.all([first,second]);
  }
  let release;const wait=new Promise(r=>release=r);
  const u=fixture(async(c,a)=>{if(c==='lookup_write_intent')return null;if(!a.dryRun)await wait;return {dry_run:a.dryRun,imported_rows:a.dryRun?0:1,accepted_rows:1,skipped_rows:0,errors:[]};});
  await dispatch(u,'#import-form',{kind:'customers',csv:'FAKE-CSV'});
  const first=u.get('#import-retry').listeners.click(),second=u.get('#import-retry').listeners.click();
  assert.equal(u.calls.filter(x=>x.c==='import_legacy_csv'&&!x.a.dryRun).length,1);release();await Promise.all([first,second]);
});
