// Invented invoices; real application handlers run in a small bridge harness.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
const sale=()=>({id:1,printed_number:'BH-FAKE-A-00000001',customer_id:1,customer_name:'Khách giả <A>',document_time:1798678800,tier:'retail',subtotal:150000,discount:0,total:150000,paid:50000,receivable:40000,status:'posted',payment_net:60000,original_receivable:100000,invoice_scope:'local',lines:[{product_id:1,product_code:'FAKE-P',product_name:'Dây giả <mẫu>',warehouse_name:'Kho giả',unit_name:'cuộn',price_unit_name:'mét',quantity_milli:1000,base_quantity:100000,unit_price:1500,line_total:150000}]});

test('case 1: two offline invoice numbers are printed, never SQLite IDs',()=>{const u=fixture(),a=sale(),b={...sale(),printed_number:'BH-FAKE-B-00000001'};const ha=u.html(a),hb=u.html(b);assert.match(ha,/BH-FAKE-A-00000001/);assert.match(hb,/BH-FAKE-B-00000001/);assert.doesNotMatch(ha,/SỐ 1(?:<|\s)|Phiếu bán #1/);assert.match(ha,/&lt;A&gt;/);assert.equal(u.calls.length,0);});
test('case 2: sale snapshot and later debt reconciliation are separate on both papers',()=>{const u=fixture();for(const size of ['A4','A5']){const h=u.html(sale(),size);for(const [label,amount] of [['Đã trả ngay lúc bán','50.000'],['Còn nợ lúc bán','100.000'],['Thu thêm sau bán (ròng)','60.000'],['Còn nợ hiện tại','40.000']])assert.ok(h.includes(label)&&h.includes(amount),label);assert.match(h,/Đối soát công nợ/);assert.match(h,/cục bộ/);}});
test('case 3: cancelled invoices are unmistakable in A4/A5 preview and reprint',()=>{const u=fixture();for(const size of ['A4','A5'])for(let n=0;n<2;n++){const h=u.html({...sale(),status:'cancelled',receivable:0},size);assert.match(h,/ĐÃ HỦY/);assert.match(h,/150[.,]000/);}});
test('case 4: price unit differs from selling unit on A4 and A5',()=>{const u=fixture();for(const size of ['A4','A5']){const h=u.html(sale(),size);assert.match(h,/đ\s*\/\s*mét/);assert.match(h,/cuộn/);assert.match(h,new RegExp(`size:\\s*${size}`));}});
test('BH lookup and repeated previews refresh invoice data using read commands only',async()=>{const u=fixture();assert.ok(u.get('#invoice-search'));u.context.rows=[sale(),{...sale(),id:2,printed_number:'BH-FAKE-B-00000001'}];vm.runInContext('sales=rows',u.context);u.get('#invoice-search').value='bh-fake-b-00000001';await u.get('#invoice-search').listeners.input();assert.match(u.get('#sales').innerHTML,/BH-FAKE-B-00000001/);assert.doesNotMatch(u.get('#sales').innerHTML,/BH-FAKE-A-00000001/);for(const paper of ['A4','A5']){await u.click({printSale:'2',paper});assert.match(u.get('#invoice-preview').srcdoc,/BH-FAKE-B/);}assert.ok(u.calls.every(x=>x.c==='list_sales'));});
test('legacy invoice without a printed identity refuses reprint without allocating a number',()=>{const u=fixture();assert.throws(()=>u.html({...sale(),printed_number:null}),/thiếu mã in gốc/);assert.equal(u.calls.length,0);});
test('amount in words uses exact integer groups',()=>{const u=fixture();for(const [n,words] of [[0,'Không đồng'],[150000,'Một trăm năm mươi nghìn đồng'],[1000000000,'Một tỷ đồng'],[1005,'Một nghìn không trăm lẻ năm đồng']])assert.equal(vm.runInContext(`amountInWords(${n})`,u.context),words);});
test('sale lookup retains visible below-cost and negative-stock warnings with line details',()=>{const u=fixture();u.context.rows=[{...sale(),lines:sale().lines.map(l=>({...l,below_cost:true,negative_stock:true}))}];vm.runInContext('sales=rows;renderSales()',u.context);const h=u.get('#sales').innerHTML;assert.match(h,/Dưới giá vốn/);assert.match(h,/Tồn âm/);assert.match(h,/Dây giả/);assert.match(h,/Kho giả/);});

test('both print sizes use the UI teal and preserve the approved invoice paper', () => {
  const ui = fixture();
  const css = fs.readFileSync(__dirname + '/styles.css', 'utf8');
  for (const size of ['A4', 'A5']) {
    const html = ui.html(sale(), size);
    for (const token of ['teal', 'paper']) {
      const value = css.match(new RegExp('--' + token + ':\\s*(#[a-f0-9]{6})', 'i'))[1];
      assert.ok(html.toLowerCase().includes(value.toLowerCase()), size + ' ' + token);
    }
  }
});
