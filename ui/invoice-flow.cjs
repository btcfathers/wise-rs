// Executed by the Rust two-till fixture with actual serialized core results.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const {fixture}=require('./test-harness.cjs');
(async()=>{
  const rows=JSON.parse(fs.readFileSync(0,'utf8'));
  const u=fixture(async c=>{assert.equal(c,'list_sales','preview must only read');return rows;});
  u.context.rows=rows;vm.runInContext('sales=rows',u.context);
  for(const row of rows){
    assert.match(row.printed_number,/^BH-FAKE-[AB]-/);
    u.get('#invoice-search').value=row.printed_number.toLowerCase();
    await u.get('#invoice-search').listeners.input();
    assert.ok(u.get('#sales').innerHTML.includes(row.printed_number));
    for(const paper of ['A4','A5'])for(let repeat=0;repeat<2;repeat++){
      await u.click({printSale:String(row.id),paper});
      const h=u.get('#invoice-preview').srcdoc;
      assert.ok(h.includes(row.printed_number));assert.ok(h.includes(`size:${paper}`));
      assert.match(h,/đ \/ mét/);assert.match(h,/cuộn/);
      if(row.status==='cancelled')assert.match(h,/ĐÃ HỦY/);
      else {for(const text of ['50.000 đ','100.000 đ','60.000 đ','40.000 đ'])assert.ok(h.includes(text));}
      let printCount=0;
      u.get('#invoice-preview').contentWindow={focus(){},print(){printCount++;}};
      await u.get('#invoice-print').listeners.click();assert.equal(printCount,1);
    }
  }
  assert.equal(u.calls.length,8);assert.ok(u.calls.every(x=>x.c==='list_sales'));
  console.log('PASS: two offline tills, BH lookup, A4/A5 previews and reprints, read commands only');
})().catch(e=>{console.error(e);process.exitCode=1;});
