// Invented bridge data; execute the real UI handlers without a desktop database.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

function ui(syncStatus, syncError) {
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
  const context = vm.createContext({ document, localStorage: { getItem() { return null; }, setItem() {} },
    window: { __TAURI__: { core: { async invoke(command) {
      if (command === 'sync_now_command' && syncError) throw new Error(syncError);
      if (command === 'sync_status' || command === 'sync_now_command') return syncStatus;
      if (command === 'negative_stock_list') return [];
      throw new Error(`Unexpected command ${command}`);
    } } } },
  });
  vm.runInContext(fs.readFileSync(`${__dirname}/app.js`, 'utf8'), context);
  return { context, get: s => document.querySelector(s) };
}

const conflict = { role: 'client', pending: 0, conflicts: 1, last_success_at: 100, stock_snapshot_at: 100,
  rejected_documents: [{ global_id: 'fake-id', printed_number: 'BH-FAKE-1', document_type: 'sale', document_time: 12,
    reason: 'Kỳ <fake> đã khóa; cần đối soát.' }] };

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
