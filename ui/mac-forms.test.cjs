const test=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');

for(const [id,command,fields] of [
  ['expense','create_expense',{expenseTime:'2027-01-01T09:00',expenseType:'fuel',memo:'Mẫu'}],
  ['customer-payment','create_customer_payment',{paymentTime:'2027-01-01T09:00',saleId:'1'}],
  ['supplier-payment','create_supplier_payment',{paymentTime:'2027-01-01T09:00',purchaseId:'1'}]
]){
  test(id+' retains the form after dispatch ends, even with a repeated submit',async()=>{
    const u=fixture(async c=>c===command?42:[]);
    const form=u.get('#'+id+'-form');
    let resets=0;
    form.values={...fields,amount:'10000000'};
    form.reset=()=>resets++;
    const event={preventDefault(){},currentTarget:form};
    const first=form.listeners.submit(event);
    const second=form.listeners.submit(event);
    event.currentTarget=null;
    await Promise.all([first,second]);
    assert.equal(resets,1);
    assert.equal(u.calls.filter(x=>x.c===command).length,1);
    if(id==='expense')assert.match(u.get('#expense-result').textContent,/#42/);
  });
}
test('money grouping keeps VND integers and rejects malformed inputs',()=>{
  const u=fixture();
  assert.equal(vm.runInContext('groupDong("10000000")',u.context),'10.000.000');
  assert.equal(vm.runInContext('rawDong("10.000.000")',u.context),'10000000');
  for(const bad of ['1.5','10,000','-1','9007199254740992']){
    u.context.bad=bad;
    assert.throws(()=>vm.runInContext('rawDong(bad)',u.context));
  }
});
for(const kind of ['draw','rate','accrue'])test(`loan report refresh preserves the ${kind} draft`,async()=>{
  const row={contract:'FAKE-LOAN',bank:'Invented bank',principal:100,interest:0,maturity:1798810000,
    months:12,rate_bp:800,extra_bp:200,suggested:600,events:[],plan:[]};
  const u=fixture(async c=>{assert.equal(c,'loan_report');return {available:true,principal:100,interest:0,expense:0,rows:[row]};});
  for(const name of ['mode','rate','extra','effective','months','first','code','select','bank','time','due','principal','interest']){
    u.get('#loan-'+name+'-wrap').querySelector=()=>({disabled:false});
  }
  u.get('#catalog-app').hidden=false;
  u.get('#loan-kind').value=kind;u.get('#loan-mode').value='auto';u.get('#loan-select').value='FAKE-LOAN';
  const selector=name=>['rate','extra','interest'].includes(name)?'#loan-'+name:`#loan-form [name=${name}]`;
  for(const [name,value] of Object.entries({rate:'9,75',extra:'4.25',interest:'123.456',principal:'1.000.000',code:'FAKE-DRAFT'}))u.get(selector(name)).value=value;
  vm.runInContext('activeMachineRole="server"',u.context);
  await vm.runInContext('readLoans("debt")',u.context);
  for(const [name,value] of Object.entries({rate:'9,75',extra:'4.25',interest:'123.456',principal:'1.000.000',code:'FAKE-DRAFT'}))assert.equal(u.get(selector(name)).value,value);
  // A deliberate kind/contract change still applies the existing suggestions.
  vm.runInContext('configureLoan()',u.context);
  assert.equal(u.get('#loan-interest').value,kind==='accrue'?'600':'');
  if(kind==='rate'){assert.equal(u.get('#loan-rate').value,'8');assert.equal(u.get('#loan-extra').value,'2');}
  if(kind==='draw'){assert.equal(u.get('#loan-rate').value,'');assert.equal(u.get('#loan-extra').value,'0');}
});
