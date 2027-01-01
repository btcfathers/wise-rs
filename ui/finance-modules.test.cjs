// UI-to-IPC contract regressions. All amounts, documents and profiles are invented.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const {fixture}=require('./test-harness.cjs');
async function submit(u,id,values){const form=u.get(id);form.values=values;form.reset=()=>{form.wasReset=true;};await form.listeners.submit({preventDefault(){},currentTarget:form});}
for(const kind of ['customer','supplier']){
  test(`${kind} payment posts one original document, integer dong and explicit ICT time`,async()=>{
    const u=fixture(async(c,a)=>{
      if(c===`create_${kind}_payment`){assert.ok(a.intentId);assert.equal(a.intentScope,"FAKE-SCOPE");const {intentId,intentScope,...businessArgs}=a;assert.deepEqual({...businessArgs},{[kind==='customer'?'saleId':'purchaseId']:7,paymentTime:1798784400,amount:60000});return 9;}
      if(c==='sync_status')return {role:'client',pending:1,conflicts:0};return [];
    });
    await submit(u,`#${kind}-payment-form`,{[kind==='customer'?'saleId':'purchaseId']:'7',paymentTime:'2027-01-01T13:20',amount:'60000'});
    assert.equal(u.calls.filter(x=>x.c===`create_${kind}_payment`).length,1);
    assert.match(u.get('#catalog-status').textContent,/Đã ghi.*#9.*Chờ máy chủ/);
    assert.equal(u.get(`#${kind}-payment-form`).wasReset,true);
  });
  test(`${kind} backend rejection preserves form and never claims receipt`,async()=>{
    const u=fixture(async c=>{assert.equal(c,`create_${kind}_payment`);throw Error('Vượt số dư giả');});
    await submit(u,`#${kind}-payment-form`,{saleId:'7',purchaseId:'7',paymentTime:'2027-01-01T13:20',amount:'60000'});
    assert.match(u.get('#catalog-status').textContent,/Vượt số dư giả/);assert.equal(u.get(`#${kind}-payment-form`).wasReset,undefined);
  });
}
for(const amount of ['1.5','1e3','9007199254740992','0','-1',''])test(`expense rejects invalid integer dong ${JSON.stringify(amount)} before IPC`,async()=>{
  const u=fixture();await submit(u,'#expense-form',{expenseType:'fuel',expenseTime:'2027-01-01T13:20',amount,memo:'Chi phí giả'});
  assert.equal(u.calls.length,0);assert.match(u.get('#expense-result').textContent,/Chưa ghi được/);
});
test('expense uses the existing flat command signature and clears fields only after success',async()=>{
  const u=fixture(async(c,a)=>{assert.equal(c,'create_expense');assert.ok(a.intentId);assert.equal(a.intentScope,"FAKE-SCOPE");const {intentId,intentScope,...businessArgs}=a;assert.deepEqual({...businessArgs},{expenseType:'fuel',expenseTime:1798784400,amount:50000,memo:'Diễn giải giả'});return 4;});
  await submit(u,'#expense-form',{expenseType:'fuel',expenseTime:'2027-01-01T13:20',amount:'50000',memo:' Diễn giải giả '});
  assert.match(u.get('#expense-result').textContent,/Đã ghi chi phí #4/);assert.equal(u.get('#expense-form').wasReset,true);
});
test('profit displays backend money verbatim, with ICT inclusive dates converted to half-open seconds',async()=>{
  const u=fixture(async(c,a)=>{assert.equal(c,'profit_report');assert.deepEqual({...a},{from:1798736400,to:1798909200});return {revenue:100000,returns:10000,cost_of_goods:60000,expenses:5000,profit:23456};});
  await submit(u,'#report-form',{kind:'profit',from:'2027-01-01',to:'2027-01-02'});
  const h=u.get('#report-result').innerHTML;assert.match(h,/23[.,]456 đ/);assert.doesNotMatch(h,/25[.,]000/);assert.match(h,/tạm tính/);assert.match(h,/class="money"/);
});
for(const [kind,command] of [['product','revenue_by_product_report'],['industry','revenue_by_industry_report'],['movement','stock_movement_report']])test(`${kind} report uses backend rows, numeric alignment and escapes text`,async()=>{
  const u=fixture(async(c,a)=>{assert.equal(c,command);if(kind==='movement'){assert.equal(a.warehouseId,null);assert.equal(a.groupId,null);return [{product_code:'FAKE',product_name:'<mẫu>',warehouse_name:'Kho giả',opening_quantity_milli:0,inbound_quantity_milli:1000,outbound_quantity_milli:2000,closing_quantity_milli:-1000,opening_value:0,inbound_value:20000,outbound_value:40000,closing_value:-20000}];}return [{code:'FAKE',name:'<mẫu>',revenue:20000,returns:5000,net_revenue:15000}];});
  await submit(u,'#report-form',{kind,from:'2027-01-01',to:'2027-01-01'});
  const h=u.get('#report-result').innerHTML;assert.match(h,/&lt;mẫu&gt;/);assert.match(h,/class="num"/);assert.match(h,kind==='movement'?/-20[.,]000 đ/:/15[.,]000 đ/);
});
test('failed reports clear previous figures and invalid ranges never call IPC',async()=>{
  const u=fixture(async()=>{throw Error('Lỗi báo cáo giả');});u.get('#report-result').innerHTML='Số cũ 1.000.000 đ';
  await submit(u,'#report-form',{kind:'profit',from:'2027-01-02',to:'2027-01-01'});assert.equal(u.calls.length,0);
  await submit(u,'#report-form',{kind:'profit',from:'2027-01-01',to:'2027-01-01'});assert.match(u.get('#report-result').innerHTML,/Lỗi báo cáo giả/);assert.doesNotMatch(u.get('#report-result').innerHTML,/1.000.000/);
});
test('backup delegates permissions and reports unconfigured status without invented success',async()=>{
  const u=fixture(async c=>{if(c==='backup_status')return {settings:{directory:null},last_backup:null};assert.equal(c,'backup_now');throw Error('Cần quyền Giám đốc');});
  await u.get('#backup-status').listeners.click();assert.match(u.get('#backup-result').textContent,/Chưa cấu hình.*Chưa có bản sao lưu/);
  await u.get('#backup-now').listeners.click();assert.match(u.get('#backup-result').textContent,/Cần quyền Giám đốc/);assert.doesNotMatch(u.get('#backup-result').textContent,/Đã sao lưu/);
});

test('refund confirmation remains reachable from the debt module after relocation',async()=>{
  const u=fixture(async(c,a)=>{
    if(c==='mark_sync_refund_paid'){assert.equal(a.globalId,'FAKE-REFUND');return null;}
    if(c==='sync_status')return {role:'server',pending:0,conflicts:0};if(c==='negative_stock_list')return [];throw Error(c);
  });
  await u.get('#sync-debt-panel').listeners.click({target:{dataset:{confirmRefund:'FAKE-REFUND'}}});
  assert.equal(u.calls.filter(x=>x.c==='mark_sync_refund_paid').length,1);assert.match(u.get('#catalog-status').textContent,/xác nhận nhận tiền hoàn thực tế/);
});
