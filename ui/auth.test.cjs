// Invented local profile data; exercise the actual authentication handlers.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');

test('first run blocks application reads and visibly requires PIN setup',async()=>{
  const u=fixture(async c=>{assert.equal(c,'auth_status');return {setup_required:true,needs_login:false,actor:null,setup_profile:null};});
  await vm.runInContext('showRole("server")',u.context);
  assert.equal(u.get('#catalog-app').hidden,true);
  assert.ok(u.get('#auth-panel'));
  assert.equal(u.get('#auth-panel').hidden,false);
  assert.match(u.get('#auth-status').textContent,/thiết lập.*lần đầu/i);
  assert.deepEqual(u.calls.map(x=>x.c),['auth_status']);
});

test('mismatched first-run PINs never call the core',async()=>{
  const u=fixture();
  assert.ok(u.get('#auth-form'));
  vm.runInContext('authSetup=true',u.context);
  const form=u.get('#auth-form');form.values={name:'Giám đốc giả',machineId:'FAKE',role:'director',pin:'2468',pinConfirm:'0000'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  assert.equal(u.calls.length,0);
  assert.match(u.get('#auth-status').textContent,/khớp/);
});

test('correct first-run PIN is sent once, cleared, and opens the app only after core authentication',async()=>{
  let authenticated=false;
  const u=fixture(async(c,a)=>{
    if(c==='set_current_user'){assert.equal(a.pin,'2468');assert.equal(a.role,'director');authenticated=true;return {name:'Giám đốc giả',role:'director',machine_id:'FAKE'};}
    if(c==='auth_status')return {setup_required:false,needs_login:false,actor:authenticated?{name:'Giám đốc giả',role:'director',machine_id:'FAKE'}:null};
    assert.equal(authenticated,true,'no application reads before core authentication');
    if(c==='sync_status')return {role:'server',pending:0,conflicts:0};
    return [];
  });
  assert.ok(u.get('#auth-form'));
  vm.runInContext('authSetup=true;activeMachineRole="server"',u.context);
  const form=u.get('#auth-form');form.values={name:'Giám đốc giả',machineId:'FAKE',role:'director',pin:'2468',pinConfirm:'2468'};
  u.get('#auth-pin').value='2468';u.get('#auth-pin-confirm').value='2468';
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  assert.equal(u.get('#auth-pin').value,'');assert.equal(u.get('#auth-pin-confirm').value,'');
  assert.equal(u.get('#catalog-app').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,true);
  assert.equal(u.get('#setup-card').hidden,true);
  assert.equal(u.calls.filter(x=>x.c==='set_current_user').length,1);
});

test('failed login keeps the application hidden and the Vietnamese error visible',async()=>{
  const u=fixture(async c=>{assert.equal(c,'set_current_user');throw Error('PIN Giám đốc không đúng.');});
  assert.ok(u.get('#auth-form'));
  const form=u.get('#auth-form');form.values={name:'Giám đốc giả',machineId:'FAKE',role:'director',pin:'0000'};
  await form.listeners.submit({preventDefault(){},currentTarget:form});
  assert.equal(u.get('#catalog-app').hidden,true);
  assert.match(u.get('#auth-status').textContent,/PIN Giám đốc không đúng/);
});

test('restore-locked entry requires re-login and never offers first-run PIN setup',async()=>{
  const u=fixture(async c=>{assert.equal(c,'auth_status');return {setup_required:false,needs_login:true,actor:null,setup_profile:null};});
  await vm.runInContext('showRole("client")',u.context);
  assert.equal(u.get('#catalog-app').hidden,true);
  assert.equal(u.get('#auth-confirm-label').hidden,true);
  assert.match(u.get('#auth-status').textContent,/khôi phục.*đăng nhập lại/i);
  assert.equal(vm.runInContext('authSetup',u.context),false);
});

test('legacy PIN-less first setup offers the retained profile identity',async()=>{
  const u=fixture(async()=>({setup_required:true,needs_login:false,actor:null,setup_profile:{name:'Giám đốc cũ giả',machine_id:'FAKE'}}));
  await vm.runInContext('showRole("server")',u.context);
  assert.equal(u.get('#auth-name').value,'Giám đốc cũ giả');
  assert.equal(u.get('#auth-machine').value,'FAKE');
  assert.equal(u.get('#auth-pin-confirm').required,true);
  assert.equal(u.get('#catalog-app').hidden,true);
});
