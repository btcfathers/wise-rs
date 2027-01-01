const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const {fixture} = require('./test-harness.cjs');

function overview(read) {
  const u = fixture(read);
  u.get('#catalog-app').hidden = false;
  u.load = () => u.get('#overview-refresh').listeners.click();
  u.output = () => u.get('#overview-data').innerHTML;
  return u;
}
const zero = {revenue:0, profit:0, expenses:0, returns:0};

test('seven ICT days meet at midnight and exclude future seconds across New Year', () => {
  const u = fixture();
  const days = vm.runInContext('overviewRange(Date.parse("2027-01-01T00:00:00+07:00")/1000,{kind:"week"}).buckets', u.context);
  assert.equal(days.length,7);
  assert.equal(days[0].tick,'26/12');
  assert.equal(days[6].tick,'01/01');
  assert.equal(days[6].to-days[6].from,1);
  assert.equal(days[6].from,Date.parse('2026-12-31T17:00:00Z')/1000);
  for (let i=1;i<7;i++) assert.equal(days[i-1].to,days[i].from);
});

test('overview reads reports only, preserves losses and ranks five positive net revenues',async()=>{
  const u=overview(async cmd=>cmd==='profit_report'?{...zero,profit:-42000}:
    [0,1,2,3,4,5,-1,6].map(n=>({name:'<item>'+n,net_revenue:n})));
  await u.get("#period-week-btn").listeners.click();
  assert.deepEqual(u.calls.map(x=>x.c),[...Array(8).fill('profit_report'),'revenue_by_product_report','customer_ageing_report','supplier_ageing_report','stock_movement_report']);
  assert.equal(u.calls[8].a.from,u.calls[0].a.from);
  assert.equal(u.calls[8].a.to,u.calls[0].a.to);
  const html=u.output();
  assert.match(html,/-42\.000 đ/);
  assert.doesNotMatch(html,/<item>|NaN|Infinity|&lt;item&gt;1/);
  assert.equal(html.match(/class="rank-item"/g).length,5);
  assert.ok(html.indexOf('&lt;item&gt;6') < html.indexOf('&lt;item&gt;2'));
});

test('read failure and unsafe money are not displayed as zero',async()=>{
  let i=0;
  const u=overview(async cmd=>{
    if(cmd!=='profit_report'||++i===1) throw Error('fixture');
    return i===7?{...zero,revenue:Number.MAX_SAFE_INTEGER+1}:zero;
  });
  await u.get("#period-week-btn").listeners.click();
  assert.equal(u.output().match(/aria-label="[^"]*Thiếu dữ liệu"/g).length,1);
  assert.match(u.output(),/Chưa đọc được báo cáo mặt hàng/);
  assert.match(u.output(),/0 đ/);
  assert.match(u.output(),/—/);
});
test('a slow older request cannot repaint a refreshed overview',async()=>{
  let release;
  const u=overview(async cmd=>{
    if(!release)return new Promise(resolve=>{release=resolve;});
    return cmd==='profit_report'?zero:[];
  });
  const first=u.load();
  await u.get("#period-week-btn").listeners.click();
  const expected=u.output();
  assert.match(expected,/Chưa có mặt hàng/);
  release({...zero,profit:123});
  await first;
  assert.equal(u.output(),expected);
  assert.equal(u.calls.length,13);
});

for (const [key,label] of Object.entries({revenue:'Doanh thu trước trả hàng',returns:'Mặt hàng trả lại',profit:'Giá vốn',expenses:'Khung giờ'})) {
  test(key+' opens a dedicated detail and returns to the overview',async()=>{
    const u=overview(async c=>c==='profit_report'?{...zero,cost_of_goods:20,profit:-20}:[]);
    await u.get("#period-yesterday-btn").listeners.click();
    assert.match(u.output(),new RegExp('<button type="button" data-metric="'+key+'"'));
    await vm.runInContext('openMetric("'+key+'")',u.context);
    assert.equal(u.get('#module-reports').hidden,false);
    assert.equal(u.get('#period-reports').hidden,true);
    assert.equal(u.get('#metric-detail').hidden,false);
    const body=u.get('#metric-content').innerHTML;
    assert.ok(body.includes(label));
    assert.match(body,/Tổng kỳ/);
    if(key==='profit')assert.match(body,/-20 đ/);
    if(key==='expenses'){
      const slots=u.calls.slice(1,5);
      assert.equal(slots[0].a.from,u.calls[0].a.from);
      assert.equal(slots.at(-1).a.to,u.calls[0].a.to);
      for(let i=1;i<slots.length;i++)assert.equal(slots[i].a.from,slots[i-1].a.to);
    }
    if(key==='revenue'||key==='returns'){
      assert.equal(u.calls[5].a.from,u.calls[0].a.from);
      assert.equal(u.calls[5].a.to,u.calls[0].a.to);
    }
    u.get('#metric-back').listeners.click();
    assert.equal(u.get('#module-overview').hidden,false);
    assert.equal(u.get('#metric-detail').hidden,true);
    assert.equal(u.get('#period-reports').hidden,false);
  });
}
test('late product detail cannot repaint another screen',async()=>{
  let release;
  const u=overview(async(c,a)=>c==='profit_report'?zero:
    a.to-a.from<=86400?new Promise(r=>{release=r;}):[]);
  const pending=u.load();
  for(let i=0;!release && i<100;i++) await Promise.resolve();
  assert.ok(release);
  vm.runInContext('showModule("sales")',u.context);
  release([]);
  await pending;
  assert.equal(u.get('#metric-content').innerHTML,'');
  assert.equal(u.output(),'');
});
test('changed product totals are flagged and never presented as reconciled',async()=>{
  const u=overview(async c=>c==='profit_report'?zero:[{name:'Mismatch',revenue:10,quantity_milli:1000,net_revenue:10}]);
  await u.load();
  await vm.runInContext('openMetric("revenue")',u.context);
  assert.match(u.get('#metric-content').innerHTML,/chưa khớp/);
  assert.doesNotMatch(u.get('#metric-content').innerHTML,/Mismatch/);
});

test('ICT presets and inclusive custom ranges partition the exact reporting window',()=>{
  const u=fixture();
  const range=(stamp,kind,start,end)=>{
    u.context.filter={kind,start,end};
    u.context.now=Date.parse(stamp+'+07:00')/1000;
    return vm.runInContext('overviewRange(now,filter)',u.context);
  };
  const at='2028-03-01T14:00:00';
  for (const [kind,count] of [['today',1],['yesterday',1],['week',7],['month',1],['previous',29],['custom',3]]) {
    const r=range(at,kind,'2028-02-28','2028-03-01');
    assert.equal(r.count,count);
    assert.equal(r.buckets[0].from,r.from);
    assert.equal(r.buckets.at(-1).to,r.to);
    assert.equal(r.to,Date.parse('2028-03-01T00:00:00+07:00')/1000+(['yesterday','previous'].includes(kind)?0:50401));
    for(let i=1;i<r.buckets.length;i++)assert.equal(r.buckets[i-1].to,r.buckets[i].from);
  }
  assert.equal(range('2027-01-12T13:00:00','previous').count,31);
  assert.equal(range(at,'custom','2028-02-29','2028-02-29').buckets.length,4);
  assert.ok(range(at,'custom','2020-01-01','2028-01-01').buckets.length<=31);
  for(const [start,end] of [['',''],['2028-02-30','2028-03-01'],['2028-03-01','2028-02-29'],['2028-01-01','2028-03-02']])
    assert.throws(()=>range(at,'custom',start,end));
});
test('custom range uses identical times for all four details and both charts',async()=>{
  for(const key of ['revenue','profit','expenses','returns']){
    const u=overview(async(c,a)=>{
      const n=(a.to-a.from)/86400;
      return c==='profit_report'?{revenue:n*100,profit:n*40,expenses:n*10,returns:n*20,cost_of_goods:n*30}:
        [{name:'Demo',code:'P',revenue:n*100,returns:n*20,net_revenue:n*80,quantity_milli:n*1000,returned_quantity_milli:n*200}];
    });
    u.get('#period-start').value='2024-02-28';
    u.get('#period-end').value='2024-03-01';
    await u.get('#period-custom').listeners.submit({preventDefault(){}});
    assert.equal(u.calls.length,8);
    assert.equal(u.calls[0].a.from,u.calls[4].a.from);
    assert.equal(u.calls[0].a.to,u.calls[4].a.to);
    assert.equal(u.output().match(/class="day-bar"/g).length,3);
    assert.match(u.output(),/240 đ/);
    vm.runInContext('openMetric("'+key+'")',u.context);
    const body=u.get('#metric-content').innerHTML;
    assert.ok(body.includes(({revenue:300,profit:120,expenses:30,returns:60})[key]+' đ'));
    assert.match(body,/29\/02\/2024/);
    assert.equal(u.calls.length,8);
    u.get('#metric-back').listeners.click();
    assert.equal(u.get('#period-custom-btn').attributes['aria-pressed'],'true');
    assert.equal(u.get('#period-end').value,'2024-03-01');
  }
});

const debt = {status:'complete',total:1500,rows:[{code:'P',name:'<Demo>',total:1500,buckets:[{label:'31-60',amount:1500}]}]};
const stockLine = {warehouse_id:12,warehouse_name:'Kho A',product_code:'P1',product_name:'<Test>',
  opening_value:3000,inbound_value:500,outbound_value:1000,closing_value:2500,closing_quantity_milli:2500};
function loadBalances(aged,stock) {
  return overview(async c=>c==='profit_report'?zero:c.endsWith('_ageing_report')?aged:c==='stock_movement_report'?stock:[]);
}
for (const key of ['customer','supplier','all','12']) {
  test('closing balances use the selected exclusive stock and inclusive ageing boundaries: '+key,async()=>{
    const u=loadBalances(debt,[stockLine,{...stockLine,warehouse_id:5,warehouse_name:'Kho B'}]);
    await u.get('#period-previous-btn').listeners.click();
    const [{a:customer},{a:supplier},{a:movement}]=u.calls.slice(-3);
    assert.equal(customer.asOf,movement.to-1);
    assert.equal(supplier.asOf,movement.to-1);
    assert.equal(movement.from,u.calls[0].a.from);
    assert.equal(movement.to,u.calls[0].a.to);
    const count=u.calls.length;
    vm.runInContext('openBalance("'+key+'")',u.context);
    assert.equal(count,u.calls.length);
    const html=u.get('#metric-content').innerHTML;
    assert.match(html,/Tháng trước/);
    if(key==='customer'||key==='supplier'){
      assert.match(html,/31–60 ngày/);
      assert.match(html,/&lt;Demo&gt;/);
      assert.match(html,/1\.500 đ/);
    } else {
      assert.match(html,/&lt;Test&gt;/);
      assert.match(html,/Kho A/);
      if(key==='all')assert.match(html,/5\.000 đ/);
      else assert.doesNotMatch(html,/Kho B/);
    }
  });
}
test('no false zero on paired debt or missing stock; failed reports clear earlier values',async()=>{
  const u=loadBalances({...debt,status:'incomplete',snapshot_id:null,reasons:['Còn phiếu chờ']},null);
  await u.load();
  assert.doesNotMatch(u.output(),/1\.500 đ|data-balance="all"/);
  vm.runInContext('openBalance("customer")',u.context);
  const html=u.get('#metric-content').innerHTML;
  assert.match(html,/Còn phiếu chờ/);
  assert.doesNotMatch(html,/0 đ|Demo/);
});
test('cached debt identifies the server snapshot and hides zero parties',async()=>{
  const u=loadBalances({...debt,status:'stale',snapshot_id:'fixture',snapshot_at:1700000000,
    rows:[...debt.rows,{code:'zero',name:'Absent',total:0,buckets:[]}]},[]);
  await u.load();
  vm.runInContext('openBalance("supplier")',u.context);
  const html=u.get('#metric-content').innerHTML;
  assert.match(html,/Bản sao máy chủ/);
  assert.doesNotMatch(html,/Absent/);
});
test('negative balances retain their sign and inconsistent movement rows are rejected',async()=>{
  const u=loadBalances(debt,[{...stockLine,outbound_value:4500,closing_value:-1000}]);
  await u.load();
  assert.match(u.output(),/-1\.000 đ/);
  assert.equal(vm.runInContext('stockBalance([{warehouse_id:1}])',u.context),null);
});

function chartProduct(id,qty) {
  return {key_id:id,name:'<Same>',code:'P'+id,quantity_milli:qty*1000,returned_quantity_milli:0,
    revenue:qty*100,returns:0,net_revenue:qty*100};
}
function chartFixture() {
  return overview(async(c,a)=>{
    const days=(a.to-a.from)/86400;
    if(c==='profit_report')return {...zero,revenue:days*300};
    if(c==='revenue_by_product_report')return [chartProduct(1,days),chartProduct(2,days*2)];
    return [];
  });
}
test('each revenue column reads only its own interval and escapes product names',async()=>{
  const u=chartFixture();
  await u.get('#period-previous-btn').listeners.click();
  const interval=u.calls[4].a;
  await vm.runInContext('openChart("column",3)',u.context);
  const read=u.calls.at(-1);
  assert.equal(read.c,'revenue_by_product_report');
  assert.equal(read.a.from,interval.from);
  assert.equal(read.a.to,interval.to);
  const html=u.get('#metric-content').innerHTML;
  assert.match(html,/300 đ/);
  assert.match(html,/&lt;Same&gt;/);
  assert.doesNotMatch(html,/class="warning"/);
});
test('ranked product is matched by stable ID across buckets even with duplicate names',async()=>{
  const u=chartFixture();
  await u.get('#period-previous-btn').listeners.click();
  await vm.runInContext('openChart("item",0)',u.context);
  const html=u.get('#metric-content').innerHTML;
  assert.match(html,/P2 · &lt;Same&gt;/);
  assert.doesNotMatch(html,/P1 ·|class="warning"/);
  assert.equal(u.calls.at(-1).a.to,u.calls[0].a.to);
});
test('changed product totals withhold inconsistent interval rows',async()=>{
  let changed=false;
  const u=overview(async c=>c==='profit_report'?zero:c==='revenue_by_product_report'?[chartProduct(2,changed?3:1)]:[]);
  await u.get('#period-yesterday-btn').listeners.click();
  changed=true;
  await vm.runInContext('openChart("item",0)',u.context);
  assert.match(u.get('#metric-content').innerHTML,/chưa khớp/);
  assert.doesNotMatch(u.get('#metric-content').innerHTML,/300 đ/);
});
test('leaving a chart cancels pending detail rendering',async()=>{
  let release,hold=false;
  const u=overview(async c=>c==='profit_report'?zero:hold?new Promise(resolve=>{release=resolve;}):[]);
  await u.load();
  hold=true;
  const pending=vm.runInContext('openChart("column",0)',u.context);
  vm.runInContext('showModule("sales")',u.context);
  release([]);
  await pending;
  assert.equal(u.get('#metric-content').innerHTML,'');
});
