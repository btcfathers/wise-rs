const errors=[];let checks=0;
const check=(condition,label)=>{checks++;if(!condition)errors.push(label);};
const tick=()=>new Promise(r=>setTimeout(r,20));
catalogApp.hidden=true;document.querySelector('#setup-card').hidden=true;showModule('system','Nhập CSV');catalogApp.hidden=false;
const form=document.querySelector('#import-form'),file=document.querySelector('#import-file'),preview=document.querySelector('#import-preview'),write=document.querySelector('#import-retry');
const choose=(name,bytes)=>{const transfer=new DataTransfer();transfer.items.add(new File([new Uint8Array(bytes)],name));file.files=transfer.files;file.dispatchEvent(new Event('change',{bubbles:true}));};
const encoder=new TextEncoder();
fixtureCommand=async()=>{throw Error('Validation must not invoke a business command');};
for(const [name,bytes] of [['invented.xlsx',encoder.encode('code,name')],['invented.csv',[80,75,3,4,0]],['invented.csv',[255,254,0,1]],['invented.csv',[195,40]],['invented.txt',encoder.encode('code,name')]]){
  reviewedImport={kind:'customers',csv:'code,name,kind\n0007,Invented,retail'};write.disabled=false;
  choose(name,bytes);await tick();
  check(write.disabled && preview.disabled && reviewedImport===null,name+' invalid selection locks old preview');
  check(document.querySelector('#catalog-status').textContent.includes('WISE chưa hỗ trợ Excel (.xlsx). Xuất thành CSV UTF-8 rồi chọn lại.'),name+' Vietnamese correction guidance');
  check(file.value==='' && document.querySelector('#import-filename').textContent.startsWith('Tệp không hợp lệ:'),name+' invalid choice cleared and labeled');
  form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await tick();
  check(fixtureCalls.length===0,name+' no stale preview IPC');
}
check([...document.querySelectorAll('#import-steps li')].map(x=>x.textContent).join(' / ')==='Chọn tệp CSV / Xem trước / Ghi (chỉ sau kiểm tra)','three visible import steps');
check(!document.body.textContent.includes('source_id'),'exchange header not exposed as interface terminology');
// Capture the actual downloadable Blob via the native anchor path, without saving files.
const downloads=[],savedClick=HTMLAnchorElement.prototype.click;
HTMLAnchorElement.prototype.click=function(){downloads.push({name:this.download,text:fetch(this.href).then(r=>r.text())});};
const expected={products:'code,name,base_unit\r\n',customers:'code,name,kind\r\n',suppliers:'code,name\r\n',customer_debts:'source_id,code,amount,debt_date\r\n',supplier_debts:'source_id,code,amount,debt_date\r\n'};
for(const [kind,text] of Object.entries(expected)){
  form.elements.kind.value=kind;document.querySelector('#import-template').click();
  const actual=downloads.at(-1);check(actual?.name.endsWith('.csv'),'template filename '+kind);check(await actual.text===text,'blank exact header '+kind);
}
HTMLAnchorElement.prototype.click=savedClick;
return JSON.stringify({checks,errors});
