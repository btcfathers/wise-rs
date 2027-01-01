// Invented profiles only; run the real startup and role/auth event handlers.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const setup={setup_required:true,needs_login:false,actor:null,setup_profile:null};
const tick=()=>new Promise(resolve=>setImmediate(resolve));

test('packaged configuration enables the public Tauri 2 global API',()=>{
  const config=JSON.parse(fs.readFileSync(`${__dirname}/../src-tauri/tauri.conf.json`,'utf8'));
  assert.equal(config.app.withGlobalTauri,true);
});

test('no saved role shows both machine choices before authentication',()=>{
  const u=fixture(undefined,{bridge:'internals'});
  assert.equal(u.get('#role-picker').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,true);
  assert.equal(u.get('#catalog-app').hidden,true);
  for(const role of ['server','client'])assert.equal(typeof u.get(`[data-role="${role}"]`).listeners.click,'function');
  assert.equal(u.calls.length,0);
});

test('internals-only packaged bridge reaches auth_status without the global API',async()=>{
  const u=fixture(async()=>setup,{bridge:'internals',savedRole:'server'});
  await tick();
  assert.equal(vm.runInContext('window.__TAURI__',u.context),undefined);
  assert.deepEqual(u.calls.map(x=>x.c),['auth_status']);
  assert.equal(u.get('#auth-panel').hidden,false);
  assert.match(u.get('#auth-heading').textContent,/Tạo Giám đốc lần đầu/);
});

for(const role of ['server','client'])test(`${role} selection exposes first director setup and a working role retry`,async()=>{
  const u=fixture(async()=>setup);
  await u.get(`[data-role="${role}"]`).listeners.click();await tick();
  assert.equal(u.get('#role-picker').hidden,true);
  assert.equal(u.get('#role-confirmation').hidden,false);
  assert.match(u.get('#selected-role').textContent,role==='server'?/Máy chủ/:/Máy trạm/);
  assert.equal(u.get('#auth-panel').hidden,false);
  assert.match(u.get('#auth-heading').textContent,/Tạo Giám đốc lần đầu/);
  assert.match(u.get('#auth-status').textContent,/Giám đốc.*PIN/);
  assert.equal(u.get('#auth-name-label').textContent,'Tên Giám đốc');
  assert.equal(u.get('#auth-role-label').hidden,true);
  assert.equal(u.get('#auth-role').disabled,true);
  assert.equal(u.get('#auth-director-role').hidden,false);
  assert.equal(u.get('#auth-confirm-label').hidden,false);
  assert.equal(u.get('#auth-pin').required,true);
  assert.match(u.get('#auth-submit').textContent,/Tạo Giám đốc.*PIN/);
  u.get('#auth-pin').value='2468';u.get('#auth-pin-confirm').value='2468';
  await u.get('#change-role').listeners.click();
  assert.equal(u.get('#role-picker').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,true);
  assert.equal(u.get('#role-confirmation').hidden,true);
  assert.equal(u.get('#auth-pin').value,'');assert.equal(u.get('#auth-pin-confirm').value,'');
  assert.equal(vm.runInContext('localStorage.getItem("wise-role")',u.context),null);
  assert.deepEqual(u.calls.map(x=>x.c),['auth_status']);
});

for(const bridge of ['none','global'])test(`${bridge} bridge failure keeps role retry visible and disables uncertain login`,async()=>{
  const u=fixture(async()=>{throw Error('Lỗi cầu nối thử nghiệm.');},{bridge,savedRole:'client'});
  await tick();
  assert.equal(u.get('#role-confirmation').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,false);
  assert.match(u.get('#auth-status').textContent,bridge==='none'?/Không kết nối được.*WISE/:/Không thể đọc phiên đăng nhập/);
  assert.equal(u.get('#auth-submit').disabled,true);
  await u.get('#change-role').listeners.click();
  assert.equal(u.get('#role-picker').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,true);
});

test('ordinary login keeps explicit profile permission and hides setup-only fields',async()=>{
  const u=fixture(async()=>({...setup,setup_required:false,needs_login:true}));
  await vm.runInContext('showRole("client")',u.context);
  assert.equal(u.get('#auth-heading').textContent,'Đăng nhập WISE');
  assert.equal(u.get('#auth-name-label').textContent,'Tên hồ sơ');
  assert.equal(u.get('#auth-role-label').hidden,false);
  assert.equal(u.get('#auth-role').disabled,false);
  assert.equal(u.get('#auth-role').value,'');
  assert.equal(u.get('#auth-director-role').hidden,true);
  assert.equal(u.get('#auth-confirm-label').hidden,true);
  assert.equal(u.get('#auth-submit').disabled,false);
});

test('choosing again during auth_status ignores the previous role response',async()=>{
  let finish;
  const u=fixture(()=>new Promise(resolve=>{finish=resolve;}));
  const pending=vm.runInContext('showRole("server")',u.context);
  await u.get('#change-role').listeners.click();finish(setup);await pending;
  assert.equal(u.get('#role-picker').hidden,false);
  assert.equal(u.get('#auth-panel').hidden,true);
});

test('auth form has vertical scoped styling and explicit labels and machine guidance',()=>{
  const html=fs.readFileSync(`${__dirname}/index.html`,'utf8');
  const css=fs.readFileSync(`${__dirname}/styles.css`,'utf8');
  assert.match(html,/<span id="auth-name-label">Tên hồ sơ<\/span>/);
  assert.match(html,/<label>Mã máy[\s\S]*?id="auth-machine"[^>]*aria-describedby="auth-machine-hint"/);
  assert.match(html,/id="auth-machine-hint">[^<]*Ví dụ: QUAY-01/);
  assert.match(html,/<label>PIN\s*<input id="auth-pin"/);
  assert.match(css,/#auth-form\s*\{[^}]*display:\s*grid;[^}]*grid-template-columns:\s*minmax\(0,\s*1fr\)/);
  assert.match(css,/#auth-form input,\s*#auth-form select\s*\{[^}]*width:\s*100%/);
  assert.match(css,/#auth-submit\s*\{[^}]*background:/);
});
