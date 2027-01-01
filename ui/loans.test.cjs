const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');

function dashboard(role){
  const u=fixture(async(c,a)=>{
    if(c==='profit_report')return {revenue:100,expenses:12,operating_expenses:5,interest_expense:7,profit:88,returns:0};
    if(c!=='loan_report')return [];
    return {available:true,principal:90,interest:4,expense:7,rows:[
      {contract:"V1",bank:"<bank>",principal:90,interest:4,maturity:a.to+864000,
        plan:[{due:a.to-100,principal:10,interest:4},{due:a.to+6*86400,principal:80,interest:0}],
        events:[{kind:'accrue',at:a.from,reference:'AC1',interest:7,principal:0,memo:'test'},
          {kind:'pay',at:a.from-1,reference:'OLD',interest:0,principal:10,memo:''}]}]};
  });
  u.get('#catalog-app').hidden=false;
  vm.runInContext('activeMachineRole='+JSON.stringify(role),u.context);
  return u;
}
test('financial balances and accrued expenses follow the same period as profit',async()=>{
  const u=dashboard('server');
  await u.get('#period-week-btn').listeners.click();
  assert.deepEqual(u.calls.find(x=>x.c==='loan_report').a,u.calls.find(x=>x.c==='profit_report').a);
  const html=u.get('#overview-data').innerHTML;
  assert.match(html,/Công nợ thương mại/);
  assert.match(html,/1 kỳ quá hạn · 1 kỳ đến hạn/);
  vm.runInContext('openFinance()',u.context);
  const detail=u.get('#metric-content').innerHTML;
  assert.match(detail,/94\s*đ/);
  assert.match(detail,/&lt;bank&gt;/);
  assert.match(detail,/AC1/);
  assert.doesNotMatch(detail,/OLD/);
  await vm.runInContext('readLoans("expenses")',u.context);
  assert.match(u.get('#interest-summary').innerHTML,/AC1/);
});
test('paired overview labels unavailable finance data and never requests it',async()=>{
  const u=dashboard('client');
  await u.get('#period-week-btn').listeners.click();
  assert.match(u.get('#overview-data').innerHTML,/chưa đồng bộ nợ vay/);
  assert.equal(u.calls.some(x=>x.c==='loan_report'),false);
});
test('interest-only payment permits explicit zero principal and requires a voucher',()=>{
  const u=dashboard('server');
  u.context.fields={kind:'pay',contract:'V1',reference:'AC2',at:'2026-11-01T07:00',principal:'0',interest:'3'};
  const input=()=>vm.runInContext('loanInput({get:k=>fields[k]},{rows:[{contract:"V1"}]})',u.context);
  assert.equal(input().principal,0);
  assert.equal(input().interest,3);
  u.context.fields.reference='';
  assert.throws(input,/chứng từ/);
});
test('automatic monthly terms preserve fractional rates and ICT dates',()=>{
  const u=dashboard('server');
  u.context.fields={kind:'draw',mode:'auto',code:'V1',reference:'GN1',at:'2026-11-01T07:00',
    principal:'1200000000',rate:'8,05',months:'12',first:'2026-11-30'};
  const input=()=>vm.runInContext('loanInput({get:k=>fields[k]},{rows:[]})',u.context);
  assert.equal(input().rate_bp,805);
  assert.equal(input().first_due,Date.parse('2026-11-30T23:59:59+07:00')/1000);
  assert.equal(input().months,12);
  u.context.fields.rate='8.555';
  assert.throws(input,/lãi suất/);
  u.context.fields.rate='8.5';
  assert.equal(input().rate_bp,850);
  u.context.fields.months='0';
  assert.throws(input,/số kỳ/);
});
test('manual loans retain explicit maturity and omit automated terms',()=>{
  const u=dashboard('server');
  u.context.fields={kind:'draw',mode:'manual',code:'V1',reference:'GN1',at:'2026-11-01T07:00',
    principal:'1200000000',due:'2027-11-01'};
  const entry=vm.runInContext('loanInput({get:k=>fields[k]},{rows:[]})',u.context);
  assert.equal(entry.due,Date.parse('2027-11-01T23:59:59+07:00')/1000);
  assert.equal(entry.months,undefined);
});
test('rate notice separates posting from effective ICT midnight and rejects malformed extra rates',()=>{
  const u=dashboard('server');
  u.context.fields={kind:'rate',contract:'V1',reference:'R1',at:'2026-11-01T07:00',rate:'9,75',extra:'4.25',effective:'2026-11-16'};
  const input=()=>vm.runInContext('loanInput({get:k=>fields[k]},{rows:[{contract:"V1",months:12}]})',u.context);
  assert.equal(input().due,Date.parse('2026-11-16T00:00:00+07:00')/1000);
  assert.equal(input().rate_bp,975);
  assert.equal(input().extra_bp,425);
  assert.equal(input().principal,0);
  assert.equal(input().interest,0);
  for(const invalid of ['-5','0.123','150','']){
    u.context.fields.extra=invalid;
    assert.throws(input);
  }
});
test('schedule shows the surcharge separately and includes it once',()=>{
  const u=dashboard('server');
  u.context.report={rows:[{contract:'V1',bank:'A',maturity:1234567890,rate_bp:1000,months:1,
    rates:[{effective:1000000000,rate_bp:1000,extra_bp:500}],principal:100,interest:0,
    plan:[{due:1234567890,principal:100,interest:14,penalty:4}],events:[]}]};
  const html=vm.runInContext('loanDetails(report,{from:0,to:1234567891})',u.context);
  assert.match(html,/15%/);
  assert.match(html,/114\s*đ/);
  assert.match(html,/>10\s*đ/);
  assert.doesNotMatch(html,/>118\s*đ/);
});
