const {test}=require('node:test');
const assert=require('node:assert/strict');
const {fixture}=require('./test-harness.cjs');
for(const kind of ['customer','supplier']) {
  async function submit(report, fail=false) {
    const u=fixture(async c=>{assert.equal(c,`${kind}_ageing_report`);if(fail)throw Error('Máy chủ chưa đồng bộ đủ dữ liệu');return report;});
    u.get('#ageing-result').innerHTML='Kết quả cũ 0 ₫';
    u.get('#ageing-form').values={kind,asOf:'2027-01-01'};
    await u.get('#ageing-form').listeners.submit({preventDefault(){},currentTarget:u.get('#ageing-form')});return u;
  }
  test(`${kind} cached server million shows per-party, total, snapshot and stale reason`,async()=>{
    const u=await submit({status:'stale',reasons:['Chưa đủ dữ liệu thời gian thực; đây là bản sao máy chủ.'],snapshot_at:1798768800,snapshot_id:'FAKE-SNAPSHOT',pending_openings:0,total:1000000,rows:[{code:'FAKE-PARTY',name:'Đối tượng giả',total:1000000,buckets:[{label:'chua_den_han',amount:1000000}]}]});
    const h=u.get('#ageing-result').innerHTML;assert.match(h,/1[.,]000[.,]000/);assert.match(h,/Tổng/);assert.match(h,/FAKE-PARTY/);assert.match(h,/Chưa đủ dữ liệu/);assert.match(h,/bản dữ liệu đã lưu/i);assert.doesNotMatch(h,/Kết quả cũ/);
  });
  test(`${kind} incomplete zero is withheld and opening reconciliation is explicit`,async()=>{
    const u=await submit({status:'incomplete',reasons:['Chưa đủ dữ liệu: 1 nợ đầu kỳ chờ đối soát; chưa tính toàn hệ thống.'],snapshot_at:null,snapshot_id:null,pending_openings:1,total:null,rows:[]});
    const h=u.get('#ageing-result').innerHTML;assert.match(h,/chờ đối soát/);assert.match(h,/Chưa đủ dữ liệu/);assert.doesNotMatch(h,/0\s*₫|Kết quả cũ/);
  });
  test(`${kind} failed report clears previous zero and explains incompleteness inline`,async()=>{
    const u=await submit(null,true);const h=u.get('#ageing-result').innerHTML;assert.match(h,/Chưa đủ dữ liệu/);assert.match(h,/chưa đồng bộ/);assert.doesNotMatch(h,/Kết quả cũ|0\s*₫/);
  });
}
