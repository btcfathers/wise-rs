// Invented profiles and bridge responses only; execute the actual navigation/auth handlers.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const html=fs.readFileSync(`${__dirname}/index.html`,'utf8');
const css=fs.readFileSync(`${__dirname}/styles.css`,'utf8');
const modules=[['overview','Tổng quan'],['sales','Bán hàng'],['inventory','Kho'],['purchasing','Mua hàng'],['debt','Công nợ'],['expenses','Chi phí'],['reports','Báo cáo'],['system','Hệ thống']];

// Small structural reader, including void elements, so placeholders/aria-labels cannot pass as labels.
function tree(source){
  const root={tag:'root',attrs:{},children:[]},stack=[root];
  for(const token of source.match(/<!--[\s\S]*?-->|<[^>]+>|[^<]+/g)||[]){
    if(token.startsWith('<!--')||token.startsWith('<!'))continue;
    if(token.startsWith('</')){stack.pop();continue;}
    if(!token.startsWith('<')){stack.at(-1).children.push(token);continue;}
    const tag=token.match(/^<([\w-]+)/)?.[1];if(!tag)continue;
    const attrs=Object.fromEntries([...token.matchAll(/([\w-]+)="([^"]*)"/g)].map(m=>[m[1],m[2]]));
    const node={tag,attrs,children:[],parent:stack.at(-1)};stack.at(-1).children.push(node);
    if(!/^(input|meta|link|br|hr|img)$/.test(tag)&&!token.endsWith('/>'))stack.push(node);
  }
  return root;
}
function all(n){return [n,...n.children.filter(c=>typeof c!=='string').flatMap(all)];}
function text(n){return n.children.map(c=>typeof c==='string'?c:text(c)).join('').trim();}
const nodes=all(tree(html));

test('sidebar navigation has exactly eight modules in the required order',()=>{
  const nav=nodes.find(n=>n.tag==='nav'&&n.attrs.id==='module-nav');assert.ok(nav,'module navigation exists');
  const buttons=all(nav).filter(n=>n.tag==='button'&&n.attrs['data-module']);
  assert.deepEqual(buttons.map(n=>[n.attrs['data-module'],text(n)]),modules);
  for(const [id] of modules)assert.equal(nodes.filter(n=>n.attrs['data-module-screen']===id).length,1);
});

test('module clicks show one screen, hide the previous screen and retain draft state',async()=>{
  const u=fixture();assert.ok(u.get('#module-overview'),'overview screen exists');
  const visible=()=>modules.filter(([id])=>!u.get(`#module-${id}`).hidden).map(([id])=>id);
  assert.deepEqual(visible(),['overview']);
  u.get('#sale-line-form [name=quantity]').value='1,25';
  for(const [id,name] of [...modules,...modules.slice().reverse()]){
    await u.get(`[data-module="${id}"]`).listeners.click();
    assert.deepEqual(visible(),[id]);assert.equal(u.get('#screen-title').textContent,name);
    for(const [other] of modules)assert.equal(u.get(`[data-module="${other}"]`).attributes['aria-current'],other===id?'page':'false');
  }
  assert.equal(u.get('#sale-line-form [name=quantity]').value,'1,25');assert.equal(u.calls.length,0);
});

test('authenticated entry defaults to overview with actor and sync status in sidebar account',async()=>{
  const u=fixture(async c=>c==='auth_status'?{actor:{name:'Kế toán giả',role:'accountant',machine_id:'FAKE-01'},setup_required:false}:c==='sync_status'?{role:'client',pending:2,conflicts:1}:[]);
  assert.ok(u.get('#topbar-sync'),'compact sync status exists');
  await u.get('[data-module="inventory"]').listeners.click();
  await vm.runInContext('showRole("client")',u.context);
  assert.equal(u.get('#catalog-app').hidden,false);assert.equal(u.get('#module-overview').hidden,false);assert.equal(u.get('#module-inventory').hidden,true);
  assert.match(u.get('#actor-summary').textContent,/Kế toán giả · Kế toán · FAKE-01/);
  assert.match(u.get('#topbar-sync').textContent,/2.*chờ.*1.*xung đột/);
  const topbar=nodes.find(n=>n.attrs.id==='app-topbar');assert.ok(topbar);
  assert.ok(all(topbar).some(n=>n.attrs.id==='screen-title'));
  const sidebar=nodes.find(n=>(n.attrs.class||'').split(' ').includes('sidebar'));
  for(const id of ['actor-summary','topbar-sync','switch-user','role-back'])assert.ok(all(sidebar).some(n=>n.attrs.id===id),id);
});

test('every catalog input/select/textarea has a real nonempty visible-text label',()=>{
  const app=nodes.find(n=>n.attrs.id==='catalog-app'),descendants=all(app),labels=descendants.filter(n=>n.tag==='label');
  const missing=descendants.filter(n=>['input','select','textarea'].includes(n.tag)).filter(n=>{
    let parent=n.parent;while(parent&&parent!==app){if(parent.tag==='label'&&text(parent).replace(text(n),'').trim())return false;parent=parent.parent;}
    return !labels.some(l=>n.attrs.id&&l.attrs.for===n.attrs.id&&text(l));
  }).map(n=>n.attrs.id||n.parent?.attrs.id+':'+n.attrs.name);
  assert.deepEqual(missing,[],'hidden identifiers are labelled too; placeholders are examples only');
});

test('all selects share appearance reset, SVG chevron and text clearance',()=>{
  const rule=[...css.replace(/\/\*[\s\S]*?\*\//g,'').matchAll(/([^{}]+)\{([^{}]+)\}/g)].find(m=>m[1].trim()==='select'&&/appearance\s*:\s*none/.test(m[2]));
  assert.ok(rule,'global select rule resets native appearance');
  assert.match(rule[2],/background-image\s*:\s*url\([^;]*svg/);
  assert.match(rule[2],/padding-right\s*:\s*(?:[3-9]\dpx|[2-9][\d.]*rem)/);
  assert.match(rule[2],/background-position\s*:\s*right 12px center/);
});

test('business controls live inside their assigned module and shortcuts use navigation',async()=>{
  const mapping={overview:['sync-conflict-list'],sales:['customer-form','price-form','sale-line-form','sale-form','invoice-search','sales','invoice-preview-panel','serial-sale-form','serial-lookup-form','return-form'],inventory:['product-search','warehouse-form','group-form','product-form','unit-form','transfer-form','serial-intake-form','negative-stock-list'],purchasing:['supplier-form','purchase-line-form','purchase-form','purchases'],debt:['ageing-form','sync-supplier-list','sync-refund-list','customer-payment-form','supplier-payment-form'],expenses:['expense-form'],reports:['report-form'],system:['sync-server-addr','sync-now','sync-serve','period-refresh','import-form','import-retry','audit-refresh','invoice-store-form','backup-status','backup-now']};
  for(const [module,ids] of Object.entries(mapping)){
    const children=all(nodes.find(n=>n.attrs['data-module-screen']===module));
    for(const id of ids)assert.equal(children.filter(n=>n.attrs.id===id).length,1,`${module}: ${id}`);
  }
  const u=fixture();
  for(const id of ['sales','inventory','debt']){
    await u.get(`[data-open-module="${id}"]`).listeners.click();assert.equal(u.get(`#module-${id}`).hidden,false);assert.equal(u.get('#module-overview').hidden,true);
  }
});

test('add-to-sale search action switches from inventory to the sales form',async()=>{
  const u=fixture();u.context.rows=[{id:1,code:'FAKE-P'}];vm.runInContext('products=rows',u.context);
  const product=u.get('#sale-line-form [name=product]');let event;
  product.dispatchEvent=e=>{event=e.type;};
  await u.get('[data-module="inventory"]').listeners.click();await u.click({addSale:'1'});
  assert.equal(u.get('#module-inventory').hidden,true);assert.equal(u.get('#module-sales').hidden,false);assert.equal(product.value,1);assert.equal(event,'change');
});

test('brand colors agree across setup, module navigation and the two local logos', () => {
  assert.match(css, /--teal:\s*#005B58/i);
  assert.match(css, /--orange:\s*#FF903D/i);
  for (const [file, ink] of [['wise.svg', '#005B58'], ['wise-inverse.svg', '#FFFFFF']]) {
    assert.ok(html.includes('src="./' + file + '"'));
    const logo = fs.readFileSync(__dirname + '/' + file, 'utf8');
    assert.deepEqual(new Set(logo.match(/#[a-f0-9]{6}/gi)), new Set([ink, '#FF903D']));
  }
});

test('module icons are distinct and decorative, with no accent stripe on selection', () => {
  const paths = new Set();
  for (const [id, label] of modules) {
    const button = nodes.find(n => n.attrs['data-module'] === id);
    const icon = button.children.find(n => n.tag === 'svg');
    assert.equal(icon.attrs['aria-hidden'], 'true');
    assert.equal(text(button), label);
    const path = icon.children.find(n => n.tag === 'path').attrs.d;
    assert.ok(path);
    paths.add(path);
  }
  assert.equal(paths.size, modules.length);
  const selected = css.match(/#module-nav button\[aria-current=page\]\s*\{([^}]+)\}/)[1];
  assert.doesNotMatch(selected, /orange|box-shadow|border-left/);
});

test('setup and sidebar share the tagline independently of the store name', () => {
  const brands = nodes.filter(n => n.attrs.class === 'brand');
  assert.equal(brands.length, 2);
  for (const brand of brands) assert.equal(text(brand), 'Quản lý doanh nghiệp');
  assert.equal(text(nodes.find(n => n.attrs.id === 'sidebar-store')), '');
});
