// Invented bridge data; execute the real UI handlers without a desktop database.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

function ui(syncStatus, syncError, onCommand) {
  const ids = new Set([...fs.readFileSync(`${__dirname}/index.html`, 'utf8').matchAll(/id="([^"]+)"/g)].map(m => `#${m[1]}`));
  const elements = new Map();
  const document = {
    querySelector(selector) {
      if (/^#[\w-]+$/.test(selector) && !ids.has(selector)) return null;
      if (!elements.has(selector)) elements.set(selector, {
        value: '', textContent: '', innerHTML: '', listeners: {},
        addEventListener(event, handler) { this.listeners[event] = handler; },
      });
      return elements.get(selector);
    },
    querySelectorAll() { return []; }, addEventListener() {},
  };
  const context = vm.createContext({ document, localStorage: { getItem() { return null; }, setItem() {}, removeItem() {} },
    window: { crypto:require('node:crypto').webcrypto, __TAURI__: { core: { async invoke(command, args) {
      if (onCommand && ["resolve_sync_conflict", "mark_sync_refund_paid", "start_sync_server"].includes(command)) return onCommand(command, args);
      if (command === 'sync_now_command' && syncError) throw new Error(syncError);
      if (command === 'sync_status' || command === 'sync_now_command') return syncStatus;
      if (command === 'negative_stock_list') return [];
      throw new Error(`Unexpected command ${command}`);
    } } } },
  });
  vm.runInContext(fs.readFileSync(`${__dirname}/app.js`, 'utf8'), context);
  vm.runInContext('writeScope="FAKE-SCOPE"',context);
  return { context, get: s => document.querySelector(s) };
}

const conflict = { role: 'client', pending: 0, conflicts: 1, last_success_at: 100, stock_snapshot_at: 100,
  rejected_documents: [{ global_id: 'fake-id', printed_number: 'BH-FAKE-1', document_type: 'sale', document_time: 12,
    reason: 'Kỳ <fake> đã khóa; cần đối soát.' }] };

test('server listener status and saved address appear without browser storage', async () => {
  const state={...conflict,role:'server',server:{configured_addr:'127.0.0.1:12345',listening_addr:'127.0.0.1:12345',error:null}};
  const {context,get}=ui(state);
  await vm.runInContext('refreshSync("server")',context);
  assert.equal(get('#sync-server-addr').value,state.server.configured_addr);
  assert.match(get('#sync-server-status').textContent,/đang hoạt động tại/);
  state.server.listening_addr=null;
  state.server.error='Không tự mở được máy chủ đồng bộ. Vẫn dùng offline được.';
  await vm.runInContext('refreshSync("server")',context);
  assert.match(get('#sync-server-status').textContent,/Không tự mở/);
  assert.match(get('#sync-server-status').textContent,/offline/);
});

test('manual server open refreshes durable listener status and keeps retry available', async () => {
  const state={...conflict,role:'server',server:{configured_addr:'127.0.0.1:12345',listening_addr:null,error:'Không tự mở được; offline.'}};
  let fail=true;
  const {context,get}=ui(state,null,(command,args)=>{
    assert.equal(command,'start_sync_server');assert.equal(args.serverAddr,'127.0.0.1:12345');
    if(fail)throw Error('Cổng bận giả');
    state.server.listening_addr=args.serverAddr;state.server.error=null;return args.serverAddr;
  });
  await vm.runInContext('refreshSync("server")',context);
  await get('#sync-serve').listeners.click();
  assert.match(get('#catalog-status').textContent,/Cổng bận giả/);
  assert.match(get('#sync-server-status').textContent,/Không tự mở/);
  fail=false;
  await get('#sync-serve').listeners.click();
  assert.match(get('#catalog-status').textContent,/Cấu hình đã lưu/);
  assert.match(get('#sync-server-status').textContent,/đang hoạt động tại/);
  assert.doesNotMatch(get('#sync-server-status').textContent,/Không tự mở/);
});

test('sync displays a rejected printed number and escaped reconciliation reason', async () => {
  const { context, get } = ui(conflict);
  await vm.runInContext('refreshSync("client")', context);
  assert.match(get('#sync-summary').textContent, /xung đột: 1/);
  const list = get('#sync-conflict-list');
  assert.ok(list, 'the conflict list exists in the actual HTML');
  assert.match(list.innerHTML, /BH-FAKE-1/);
  assert.match(list.innerHTML, /&lt;fake&gt;/);
  assert.doesNotMatch(list.innerHTML, /<fake>/);
  assert.match(list.innerHTML, /tạm tính/);
});

test('sync with rejected documents reports reconciliation instead of unconditional success', async () => {
  const { get } = ui(conflict);
  get('#sync-server-addr').value = '127.0.0.1:12345';
  await get('#sync-now').listeners.click();
  assert.match(get('#catalog-status').textContent, /xung đột/);
  assert.match(get('#catalog-status').textContent, /đối soát/);
});

test('a failed pull still refreshes the rejection saved by the preceding push', async () => {
  const { get } = ui(conflict, 'Mất kết nối khi kéo dữ liệu giả');
  get('#sync-server-addr').value = '127.0.0.1:12345';
  await get('#sync-now').listeners.click();
  assert.match(get('#catalog-status').textContent, /Mất kết nối/);
  assert.match(get('#sync-summary').textContent, /xung đột: 1/);
  assert.match(get('#sync-conflict-list').innerHTML, /BH-FAKE-1/);
});

const supplierStatus = { role:'client', pending:0, conflicts:1, last_success_at:100, stock_snapshot_at:100,
  rejected_documents:[], supplier_balances:[{code:'FAKE-S',name:'NCC giả <test>',payable:40000,refund:0}],
  payment_conflicts:[{global_id:'fake-pay',printed_number:'BH-FAKE-B-1',kind:'supplier_payment',party_code:'FAKE-S',amount:60000,owed_at_conflict:40000,excess:20000,status:'pending',applied_amount:0,excess_amount:0}], refunds:[] };

test('supplier payment conflict shows printable evidence, held amount and excess', async () => {
  const {context,get}=ui(supplierStatus);await vm.runInContext('refreshSync("client")',context);
  const html=get('#sync-conflict-list').innerHTML;
  assert.match(html,/BH-FAKE-B-1/);assert.match(html,/60[.,]000/);assert.match(html,/40[.,]000/);assert.match(html,/20[.,]000/);
  assert.match(html,/chưa ghi sổ/);assert.match(html,/đối soát/);
  const balances=get('#sync-supplier-list');assert.ok(balances);assert.match(balances.innerHTML,/40[.,]000/);assert.match(balances.innerHTML,/&lt;test&gt;/);
});

test('supplier refund plan remains receivable until receipt is confirmed', async () => {
  const state={...supplierStatus,conflicts:0,payment_conflicts:[],supplier_balances:[{code:'FAKE-S',name:'NCC giả',payable:0,refund:20000}],
    refunds:[{global_id:'fake-pay',kind:'supplier_payment',party_code:'FAKE-S',amount:20000,status:'pending',paid_at:null}]};
  const {context,get}=ui(state);await vm.runInContext('refreshSync("client")',context);
  assert.ok(get('#sync-supplier-list'), 'supplier balances exist in actual HTML');
  assert.ok(get('#sync-refund-list'), 'refund evidence exists in actual HTML');
  assert.match(get('#sync-supplier-list').innerHTML,/20[.,]000/);
  assert.match(get('#sync-refund-list').innerHTML,/chờ nhận/);
  assert.doesNotMatch(get('#sync-refund-list').innerHTML,/Đã nhận/);
  state.refunds[0].status='paid';state.refunds[0].paid_at=123;state.supplier_balances[0].refund=0;
  await vm.runInContext('refreshSync("client")',context);assert.match(get('#sync-refund-list').innerHTML,/Đã nhận/);
});

test('pending documents never produce an unconditional completed sync message', async () => {
  const {get}=ui({...supplierStatus,conflicts:0,payment_conflicts:[],pending:1});get('#sync-server-addr').value='127.0.0.1:12345';
  await get('#sync-now').listeners.click();assert.doesNotMatch(get('#catalog-status').textContent,/Đã đồng bộ với máy chủ/);
  assert.match(get('#catalog-status').textContent,/chưa hoàn tất/);
});


test('server refund selection and actual cash receipt use separate UI actions', async () => {
  const state={...supplierStatus,role:'server',payment_conflicts:supplierStatus.payment_conflicts.map(c=>({...c})),refunds:[]};
  const calls=[];
  const {context,get}=ui(state,null,(command,args)=>{
    assert.equal(args.globalId,'fake-pay');assert.ok(Number.isSafeInteger(args.documentTime));
    calls.push(command);
    if(command==='resolve_sync_conflict') {
      assert.equal(args.resolution,'refund_full');state.payment_conflicts[0].status='resolved';
      state.conflicts=0;state.refunds=[{global_id:'fake-pay',party_code:'FAKE-S',kind:'supplier_payment',amount:60000,status:'pending',paid_at:null}];
    }else {state.refunds[0].status='paid';state.refunds[0].paid_at=args.documentTime;}
  });
  await vm.runInContext('refreshSync("server")',context);
  assert.match(get('#sync-conflict-list').innerHTML,/Chọn hoàn toàn bộ, chờ nhận tiền/);
  await get('#sync-panel').listeners.click({target:{dataset:{resolvePayment:'fake-pay',resolution:'refund_full'}}});
  assert.deepEqual(calls,['resolve_sync_conflict']);assert.match(get('#sync-refund-list').innerHTML,/chờ nhận tiền thực tế/);
  assert.match(get('#sync-refund-list').innerHTML,/data-confirm-refund/);
  await get('#sync-panel').listeners.click({target:{dataset:{confirmRefund:'fake-pay'}}});
  assert.deepEqual(calls,['resolve_sync_conflict','mark_sync_refund_paid']);assert.match(get('#sync-refund-list').innerHTML,/Đã nhận tiền hoàn/);
});
