const picker = document.querySelector("#role-picker");
const confirmation = document.querySelector("#role-confirmation");
const catalogApp = document.querySelector("#catalog-app");
const selectedRole = document.querySelector("#selected-role");
const status = document.querySelector("#catalog-status");
const roleNames = { server: "Máy chủ", client: "Máy trạm" };
// Navigation invalidates banner errors, including delayed IPC rejections.
let statusEpoch = 0;
const errorEpochs = new WeakMap();
// Public Tauri 2 API; retain the internal bridge as a startup fallback.
const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI_INTERNALS__?.invoke;

// One active event owns post-save cleanup. Uncertain outcomes survive reload.
const writeCommands=new Set(["save_warehouse", "retire_warehouse", "delete_warehouse", "save_group", "save_product", "retire_product", "delete_group", "delete_product", "add_unit", "save_supplier", "create_purchase", "replace_purchase", "resolve_sync_conflict", "mark_sync_refund_paid", "cancel_purchase", "save_customer", "set_product_prices", "close_period", "reopen_period", "approve_cancellation", "create_sale", "cancel_sale", "replace_sale", "confirm_cross_warehouse", "cancel_transfer", "create_transfer", "confirm_transfer_receipt", "create_return", "register_warranty_serial", "sell_warranty_serial", "create_customer_payment", "create_supplier_payment", "create_customer_opening_payment", "create_supplier_opening_payment", "cancel_customer_opening_payment", "cancel_supplier_opening_payment", "create_expense", "cancel_customer_payment", "cancel_supplier_payment", "cancel_expense", "create_stocktake", "import_legacy_csv", "post_loan"]);
const intentStorage="wise-p0-write-intent";
let activeWrite=null, draftRevision=0, sendingWrite=false, writeScope=null, recoveryDirector=false;
const heldStorage="wise-held-write-intents";
function heldWrites(){return JSON.parse(localStorage.getItem(heldStorage)||"[]");}
function sameDraft(a,b){const stable=v=>Array.isArray(v)?v.map(stable):v&&typeof v==="object"?Object.fromEntries(Object.keys(v).sort().map(k=>[k,stable(v[k])])):v;return JSON.stringify(stable(a))===JSON.stringify(stable(b));}
const scopeMessage="Giao dịch đang chờ thuộc hồ sơ, phiên đăng nhập, máy hoặc bộ dữ liệu khác. Không tự gửi lại; hãy kiểm tra giao dịch gốc.";
function requireWriteScope(record){if(!writeScope || (record && record.scope!==writeScope))throw Error(scopeMessage);}
function settledWrite(record){return ["complete","pending_approval","rejected"].includes(record?.state);}
function applyReceipt(record,receipt){
  record.result=receipt.result;record.code=receipt.voucher_code?.includes(record.command)?`Giao dịch #${typeof receipt.result==="number"?receipt.result:record.id}`:receipt.voucher_code;record.requestId=receipt.request_id;record.error=receipt.error;
  const outcome=receipt.outcome || (receipt.error?"uncertain":"posted");
  record.state=outcome==="posted"?"complete":outcome==="uncertain"?"pending":outcome;
  if(["complete","pending_approval"].includes(record.state))delete record.args;
}
function applyWriteError(record,error){
  let detail;try{detail=JSON.parse(typeof error==="string"?error:error.message);}catch{}
  if(detail?.outcome==="pending_approval" || detail?.outcome==="rejected"){
    record.state=detail.outcome;record.requestId=detail.request_id;record.error=detail.message;
    if(record.state==="pending_approval")delete record.args;
    if(record.state==="rejected")record.notFound=true;
    rememberWrite(record);renderWrite(record);return Error(receiptMessage(record));
  }
  renderWrite(record);return detail?.outcome==="uncertain"?Error(detail.message):error;
}
function storedWrite(){const raw=localStorage.getItem(intentStorage);return raw?JSON.parse(raw):null;}
function rememberWrite(record){localStorage.setItem(intentStorage,JSON.stringify(record));}
function receiptMessage(record){if(record.state==="pending_approval")return `Đã gửi yêu cầu · Chờ Giám đốc duyệt; chưa hủy phiếu/chưa đổi sổ. Yêu cầu #${record.requestId}`;if(record.state==="rejected")return `Đã từ chối · ${record.error}`;return record.state==="complete"?`Đã ghi · ${record.code||record.id}`:`Chưa xác định kết quả · ${record.id}. Tra cứu trước khi thử lại.`;}
function renderWrite(record){
  document.querySelector("#write-legacy-recovery").hidden=!record || !recoveryDirector;
  const el=document.querySelector("#write-result");
  el.textContent=record?receiptMessage(record):"";
  document.querySelector("#write-recovery").hidden=!record;
  document.querySelector("#write-new").disabled=!settledWrite(record);
  document.querySelector("#write-edit").disabled=!record?.notFound;
  document.querySelector("#write-retry").disabled=settledWrite(record) || record?.scope!==writeScope;
  document.querySelector("#write-quarantine").hidden=!record || (record.scope===writeScope && settledWrite(record));
}
function staleWrite(token){return token && (token.epoch!==statusEpoch || token.revision!==draftRevision);}
function onWrite(element,type,handler,keys){
  element?.addEventListener(type,async event=>{
    if(keys && !keys.some(k=>event?.target?.dataset?.[k]!==undefined))return;
    event?.preventDefault?.();
    if(activeWrite)return;
    const token={epoch:statusEpoch,revision:draftRevision,saved:null};
    activeWrite=token;
    const button=type==="submit"?element.querySelector?.("button[type=submit],button:not([type])"):event?.target?.closest?.("button");
    const disabled=button?.disabled;if(button)button.disabled=true;
    element.setAttribute?.("aria-busy","true");
    try{await handler(event);}finally{
      if(button)button.disabled=disabled;
      element.setAttribute?.("aria-busy","false");
      if(token.saved && !token.cleanupFailed && !token.stale){localStorage.removeItem(intentStorage);}
      activeWrite=null;
    }
  });
}
async function sendWrite(command,args){
  // Dry runs are reads; their ID is required only for the IPC signature.
  if(command==="import_legacy_csv" && args.dryRun)return invoke(command,{...args,intentId:newIntentId(),intentScope:writeScope||""});
  if(sendingWrite)throw Error("Đang ghi; vui lòng chờ kết quả.");
  const pending=storedWrite();
  requireWriteScope(pending);
  if(heldWrites().some(h=>h.isolated!==false && !h.reviewed && h.record.command===command && sameDraft(h.record.args,args)))throw Error("Giao dịch tương đương đang được giữ để đối soát. Không ghi lại trước khi kiểm tra kết quả gốc.");
  if(pending && !(pending.editable && pending.command===command)){renderWrite(pending);throw Error(receiptMessage(pending)+" Dùng Tra cứu / Thử lại hoặc Giao dịch mới.");}
  const record={id:pending?.id||newIntentId(),command,args,scope:writeScope,state:"pending"};
  // Storage errors abort before sending. Never send without a durable ID.
  rememberWrite(record);renderWrite(record);
  sendingWrite=true;
  try{
    const result=await invoke(command,{...args,intentId:record.id,intentScope:record.scope});
    record.state="complete";record.result=result;
    record.code=`Giao dịch #${typeof result==="number"?result:record.id}`;
    if(activeWrite)activeWrite.saved=receiptMessage(record);
    // A failed lookup cannot turn an acknowledged save into a failed save.
    try{const receipt=await invoke("lookup_write_intent",{intentId:record.id,intentScope:record.scope});if(receipt?.voucher_code)applyReceipt(record,receipt);}catch{}
    delete record.args;
    rememberWrite(record);renderWrite(record);
    if(activeWrite){
      activeWrite.saved=receiptMessage(record);
      if(staleWrite(activeWrite)){activeWrite.stale=true;throw Error(activeWrite.saved+" Bản nháp mới được giữ nguyên.");}
    }else{localStorage.removeItem(intentStorage);}
    return result;
  }catch(error){
    // An IPC error can mean lost ACK. Preserve the exact original payload and ID.
    throw applyWriteError(record,error);
  }finally{sendingWrite=false;}
}
function newIntentId(){
  if(!window.crypto?.randomUUID)throw Error("Không tạo được mã giao dịch an toàn. Hãy mở lại WISE.");
  return window.crypto.randomUUID();
}
document.addEventListener("input",()=>{draftRevision++;});
document.addEventListener("change",()=>{draftRevision++;});
onWrite(document.querySelector("#write-lookup"),"click",async()=>{
  const record=storedWrite();if(!record)return;
  try{
    requireWriteScope(record);
    const receipt=await invoke("lookup_write_intent",{intentId:record.id,intentScope:record.scope});
    if(!receipt){record.notFound=true;rememberWrite(record);renderWrite(record);document.querySelector("#write-result").textContent="Chưa tìm thấy kết quả đã ghi. Thử lại giữ nguyên mã và nội dung.";return;}
    applyReceipt(record,receipt);
    rememberWrite(record);renderWrite(record);
  }catch(error){showError(error);}
});
onWrite(document.querySelector("#write-retry"),"click",async()=>{
  const record=storedWrite();if(!record || settledWrite(record))return;
  try{
    requireWriteScope(record);
    const result=await invoke(record.command,{...record.args,intentId:record.id,intentScope:record.scope});
    record.state="complete";record.result=result;record.code=`Giao dịch #${typeof result==="number"?result:record.id}`;
    try{const r=await invoke("lookup_write_intent",{intentId:record.id,intentScope:record.scope});if(r?.voucher_code)applyReceipt(record,r);}catch{}
    delete record.args;
    rememberWrite(record);renderWrite(record);
  }catch(error){showError(applyWriteError(record,error));}
});
// Isolation never changes an old record or sends its business command.
async function isolateWrite(record,legacyNote=null){
  if(!writeScope)throw Error("Hãy đăng nhập trước khi giữ giao dịch để đối soát.");
  const expected=writeScope;
  // Archive first. Failed authorization or storage never releases the active slot.
  const archive=heldWrites();
  if(!archive.some(h=>h.record.id===record.id))archive.push({record,reviewed:false,isolated:false});
  localStorage.setItem(heldStorage,JSON.stringify(archive));
  const binding={intentId:record.id,originalScope:record.scope||"",command:record.command};
  if(legacyNote===null)await invoke("quarantine_write_intent",binding);
  else await invoke("recover_legacy_write_intent",{...binding,args:record.args||{},note:legacyNote});
  archive.find(h=>h.record.id===record.id).isolated=true;
  localStorage.setItem(heldStorage,JSON.stringify(archive));
  if(expected!==writeScope)return;
  if(storedWrite()?.id===record.id)localStorage.removeItem(intentStorage);
  renderWrite(storedWrite());
  document.querySelector("#write-legacy-note").value="";
  document.querySelector("#held-write-recovery").hidden=false;
  document.querySelector("#held-write-status").textContent="Đã giữ riêng giao dịch để đối soát. Không tự gửi lại. Bạn có thể làm các việc khác; giao dịch tương đương vẫn bị chặn.";
  await refreshHeldWrites();
}
onWrite(document.querySelector("#write-quarantine"),"click",async()=>{
  const record=storedWrite();if(!record)return;
  try{await isolateWrite(record);}catch(error){showError(error);}
});
onWrite(document.querySelector("#write-legacy-recovery"),"submit",async()=>{
  const record=storedWrite();if(!record)return;
  try{
    if(!recoveryDirector)throw Error("Chỉ Giám đốc được khôi phục bản chờ cũ.");
    const note=document.querySelector("#write-legacy-note").value.trim();
    if(!note)throw Error("Hãy ghi chú việc kiểm tra bằng chứng gốc trước khi khôi phục.");
    await isolateWrite(record,note);
  }catch(error){showError(error);}
});
let selectedHeld=null,selectedHeldUncertain=false;
async function refreshHeldWrites(){
  const expected=writeScope;
  const rows=await invoke("list_held_write_intents");
  if(expected!==writeScope)return;
  const archive=heldWrites();for(const row of rows||[])for(const h of archive)if(h.record.id===row.intent_id){h.reviewed=row.reviewed;h.isolated=true;}
  localStorage.setItem(heldStorage,JSON.stringify(archive));
  const panel=document.querySelector("#held-write-recovery");
  panel.hidden=!rows?.length && !heldWrites().length;
  document.querySelector("#held-write-list").innerHTML=(rows||[]).map(r=>`<li><button type="button" class="secondary" data-inspect-held="${esc(r.intent_id)}">Xem kết quả · ${esc(r.intent_id)}</button></li>`).join("");
}
document.addEventListener("click",async e=>{
  const id=e.target?.dataset?.inspectHeld;if(!id || activeWrite)return;
  const expected=writeScope;
  try{
    const r=await invoke("inspect_held_write_intent",{intentId:id});if(expected!==writeScope)return;selectedHeld=id;selectedHeldUncertain=r.outcome==="uncertain";
    document.querySelector("#held-write-uncertainty-label").hidden=!selectedHeldUncertain;
    document.querySelector("#held-write-uncertainty").checked=false;
    const labels={not_posted:"Chưa ghi trên máy này; mã giao dịch cũ đã được giữ và không thể gửi lại",posted:"Đã ghi giao dịch gốc",pending_approval:"Đã gửi yêu cầu, đang chờ Giám đốc duyệt",uncertain:"Chưa đủ bằng chứng xác định kết quả. Tiếp tục giữ để đối soát",rejected:"Giao dịch gốc đã bị từ chối"};
    document.querySelector("#held-write-status").textContent=(labels[r.outcome]||labels.uncertain)+(r.reviewed?" · Đã đối soát.":".");
    document.querySelector("#held-write-review").hidden=!r.can_review;
  }catch(error){showError(error);}
});
onWrite(document.querySelector("#held-write-review"),"submit",async e=>{
  const expected=writeScope;
  try{
    const acknowledgeUncertainty=selectedHeldUncertain && document.querySelector("#held-write-uncertainty").checked;
    if(selectedHeldUncertain && !acknowledgeUncertainty)throw Error("Hãy xác nhận kết quả vẫn chưa xác định trước khi kết thúc việc giữ giao dịch tương đương.");
    await invoke("review_held_write_intent",{intentId:selectedHeld,note:document.querySelector("#held-write-note").value,acknowledgeUncertainty});
    if(expected!==writeScope)return;
    const archive=heldWrites();for(const h of archive)if(h.record.id===selectedHeld)h.reviewed=true;
    localStorage.setItem(heldStorage,JSON.stringify(archive));
    document.querySelector("#held-write-status").textContent=(selectedHeldUncertain?"Kết quả vẫn chưa xác định. ":"")+"Đã ghi nhận đối soát. Giao dịch gốc và bằng chứng vẫn được giữ nguyên. Chỉ lập giao dịch mới khi có chủ đích.";
    document.querySelector("#held-write-review").hidden=true;
  }catch(error){showError(error);}
});
document.querySelector("#write-edit").addEventListener("click",()=>{
  const record=storedWrite();if(activeWrite || !record?.notFound)return;
  try{requireWriteScope(record);}catch(error){showError(error);return;}
  record.editable=true;rememberWrite(record);
  document.querySelector("#write-result").textContent="Sửa và gửi lại cùng nghiệp vụ. Mã giao dịch được giữ nguyên; nếu phiếu cũ đã ghi, nội dung khác sẽ bị chặn.";
});
document.querySelector("#write-new").addEventListener("click",()=>{
  if(activeWrite || !settledWrite(storedWrite()))return;
  localStorage.removeItem(intentStorage);renderWrite(null);
});
try{renderWrite(storedWrite());}catch{document.querySelector("#write-result").textContent="Không đọc được mã giao dịch đang chờ. Dừng ghi và kiểm tra bộ nhớ trên máy.";}

let warehouses = [], groups = [], products = [];
let suppliers = [], purchaseDraft = [], customers = [], productPrices = [], saleDraft = [], editingSaleId = null, sales = [];
const esc = (value) => String(value ?? "").replace(/[&<>"']/g, (c) => ({ "&":"&amp;", "<":"&lt;", ">":"&gt;", '"':"&quot;", "'":"&#39;" }[c]));
const call = async (command, args = {}) => {
  const epoch = statusEpoch;
  try {
    if (!invoke) throw new Error("Không kết nối được với ứng dụng WISE. Hãy mở lại WISE; bạn có thể chọn lại vai trò máy.");
    return await (writeCommands.has(command) ? sendWrite(command,args) : invoke(command, args));
  } catch (error) {
    const failure = new Error(errorText(error));
    errorEpochs.set(failure, epoch);
    throw failure;
  }
};
// Use the same read-only reports as the Reports module. Vietnam has a fixed UTC+7 offset.
let overviewRequest = 0;
const dashboard = document.querySelector("#overview-data");
const overviewStamp = document.querySelector("#overview-stamp");
const metricNames = {revenue:"Doanh thu",profit:"Lợi nhuận",expenses:"Chi phí",returns:"Trả hàng"};
let overviewSnapshot = null;
let balanceFocus = null, chartFocus = null;
const detailPanel = document.querySelector("#metric-detail");
const detailContent = document.querySelector("#metric-content");

// Ageing includes its cutoff second. Stock movement excludes the upper bound.
const ageLabels = new Map([["chua_den_han","Chưa đến hạn / thiếu ngày"],["1-30","1–30 ngày"],
  ["31-60","31–60 ngày"],["61-90","61–90 ngày"],["tren_90","Trên 90 ngày"]]);
const sumDong = (rows,key) => rows.reduce((n,row)=>n+BigInt(row[key]),0n);
const positiveDongOrZero = n => Number.isSafeInteger(n) && n>=0;

function debtBalance(report) {
  const unknown = {total:null,rows:[],note:"Chưa đủ dữ liệu công nợ."};
  if (!report || !["complete","stale","incomplete"].includes(report.status)) return unknown;
  const cached = report.status !== "complete";
  const reasons = Array.isArray(report.reasons) ? report.reasons.map(userMessage).join(" ") : "";
  unknown.note += " "+reasons;
  if (cached && (!report.snapshot_id || !Number.isSafeInteger(report.snapshot_at) || !report.total)) return unknown;
  if (!positiveDongOrZero(report.total) || !Array.isArray(report.rows)) return unknown;
  for (const row of report.rows) {
    if (!positiveDongOrZero(row?.total) || !Array.isArray(row.buckets) ||
      row.buckets.some(b=>!ageLabels.has(b?.label) || !positiveDongOrZero(b.amount)) ||
      sumDong(row.buckets,"amount")!==BigInt(row.total)) return unknown;
  }
  if (sumDong(report.rows,"total")!==BigInt(report.total)) return unknown;
  const note = cached ? (report.status==="stale"?"Bản sao":"Chưa đối soát đủ · Bản sao")+
    " máy chủ "+ictDate(report.snapshot_at)+" "+ictClock(report.snapshot_at)+" (giờ Việt Nam)" : "";
  return {total:BigInt(report.total),rows:report.rows.filter(r=>r.total>0).sort((a,b)=>b.total-a.total),note,reasons};
}

function stockBalance(rows) {
  if (!Array.isArray(rows)) return null;
  const groups = new Map();
  for (const row of rows) {
    if (!row || !["warehouse_id","opening_value","inbound_value","outbound_value","closing_value","closing_quantity_milli"]
      .every(k=>Number.isSafeInteger(row[k]))) return null;
    if (BigInt(row.opening_value)+BigInt(row.inbound_value)-BigInt(row.outbound_value)!==BigInt(row.closing_value)) return null;
    if (!groups.has(row.warehouse_id)) groups.set(row.warehouse_id,{id:row.warehouse_id,name:row.warehouse_name,total:0n,rows:[]});
    const group = groups.get(row.warehouse_id);
    group.total += BigInt(row.closing_value);
    group.rows.push(row);
  }
  const stores = [...groups.values()].sort((a,b)=>a.total>b.total?-1:a.total<b.total?1:0);
  return {stores,total:sumDong(stores,"total")};
}

const loanKinds={rate:"Điều chỉnh lãi suất",draw:"Giải ngân",plan:"Lịch dự kiến",pay:"Thanh toán",accrue:"Ghi nhận lãi",reverse:"Đảo dòng cuối"};
const loanForm=document.querySelector("#loan-form");
const loanSelect=document.querySelector("#loan-select");
const loanKind=document.querySelector("#loan-kind");
const loanResult=document.querySelector("#loan-result");
const loanUnavailable="Sổ vay chỉ có trên máy chủ hoặc máy độc lập. Máy trạm chưa đồng bộ nợ vay và lãi vay.";
let loanView=null, loanGeneration=0, postingLoan=false;

function costFields(r){
  return Number.isSafeInteger(r?.interest_expense) && Number.isSafeInteger(r?.operating_expenses)
    ? [["Chi phí hoạt động","operating_expenses"],["Lãi vay trong kỳ","interest_expense"],["Tổng chi phí","expenses"]]
    : [["Chi phí kỳ","expenses"]];
}
function dueRows(report,to){
  const upcomingEnd=(Math.floor((to-1+ictOffset)/daySeconds)+8)*daySeconds-ictOffset;
  return report.rows.flatMap(l=>l.plan.map(p=>({...p,contract:l.contract,bank:l.bank})))
    .sort((a,b)=>a.due-b.due).map(p=>({...p,status:p.due<to-1?"Quá hạn":p.due<upcomingEnd?"Trong 7 ngày":"Sắp tới"}));
}
function financePanel(report,range){
  const header='<section class="card balance-panel finance-panel"><h2>Nợ tài chính · Vay ngân hàng</h2>';
  if(!report?.available)return header+'<p>'+ (report ? loanUnavailable : "Chưa đọc được sổ vay. Hãy làm mới.")+'</p></section>';
  const due=dueRows(report,range.to).filter(x=>x.status!=="Sắp tới");
  const urgent=due.filter(x=>x.status==="Quá hạn").length;
  const alert=due.length?`<p class="warning">${urgent} kỳ quá hạn · ${due.length-urgent} kỳ đến hạn trong 7 ngày</p>`:"";
  return header+`<small>Cuối kỳ · ${ictDate(range.to-1)} · Lịch dự kiến không cộng vào số dư</small>
    <button type="button" class="finance-summary" data-finance="report" aria-controls="metric-detail">
    <span>Dư nợ gốc<b>${money(report.principal)}</b></span>
    <span>Lãi chưa thanh toán<b>${money(report.interest)}</b></span>
    <span>Chi phí lãi trong kỳ<b>${money(report.expense)} ›</b></span></button>${alert}</section>`;
}
function annualRate(bp){return (bp/100).toLocaleString("vi-VN")+"%";}
function loanDetails(report,range){
  const rows=report.rows;
  const schedule=dueRows(report,range.to);
  const penalties=schedule.reduce((sum,p)=>sum+BigInt(p.penalty||0),0n);
  const changes=rows.flatMap(l=>(l.rates||[]).map(r=>[l.contract,ictDate(r.effective),annualRate(r.rate_bp),annualRate(r.extra_bp),annualRate(r.rate_bp+r.extra_bp)]));
  const estimate=schedule.reduce((sum,p)=>sum+BigInt(p.interest),0n);
  const events=rows.flatMap(l=>l.events.filter(e=>e.at>=range.from).map(e=>({...e,contract:l.contract}))).sort((a,b)=>b.at-a.at||b.id-a.id);
  return '<h3>Hợp đồng và số dư</h3>'+reportTable([["Mã vay"],["Ngân hàng"],["Lịch trả"],["Đáo hạn"],["Gốc còn lại",true],["Lãi phải trả",true]],
    rows.map(l=>[l.contract,l.bank,l.months?l.months+" kỳ · "+(l.rate_bp/100).toLocaleString("vi-VN")+"%/năm":"Thủ công",ictDate(l.maturity),money(l.principal),money(l.interest)]))+
    (changes.length?'<h3>Lịch sử và mốc lãi suất</h3>'+reportTable([["Mã vay"],["Áp dụng từ"],["Lãi năm",true],["Phạt cộng thêm",true],["Lãi năm trên gốc quá hạn",true]],changes):"")+
    '<h3>Lịch trả còn lại</h3><p>Lãi dự kiến <b>'+money(estimate)+'</b> · Trong đó phạt quá hạn <b>'+money(penalties)+'</b></p><p>Lãi phạt chỉ tính trên gốc quá hạn từ ngày sau hạn đến hết ngày đã qua. Đối chiếu với ngân hàng trước khi ghi chi phí.</p>'+
    (schedule.length?reportTable([["Hạn"],["Mã vay"],["Kỳ"],["Gốc",true],["Lãi thường",true],["Phạt",true],["Tổng trả",true],["Dư gốc sau kỳ",true],["Trạng thái"]],
      schedule.map(p=>[ictDate(p.due),p.contract,p.after?"Sau hạn":p.period||"—",money(p.principal),money(BigInt(p.interest)-BigInt(p.penalty||0)),money(p.penalty||0),money(BigInt(p.principal)+BigInt(p.interest)),p.remaining==null?"—":money(p.remaining),p.status])):"<p>Không có kỳ trả dự kiến còn lại.</p>")+
    '<h3>Giao dịch và lịch đã ghi trong kỳ</h3>'+reportTable([["Ngày"],["Mã vay"],["Chứng từ"],["Nghiệp vụ"],["Gốc",true],["Lãi",true],["Diễn giải"]],
      events.map(e=>[ictDate(e.at),e.contract,e.reference,loanKinds[e.kind],money(e.principal),money(e.interest),e.kind==="rate"?"Từ "+ictDate(e.due)+" · "+e.memo:e.memo]));
}
function openFinance(){
  if(catalogApp.hidden || !overviewSnapshot?.finance?.available)return;
  const {finance,range,stamp}=overviewSnapshot;
  showModule("reports");
  chartFocus={finance:true};
  detailPanel.hidden=false;
  document.querySelector("#period-reports").hidden=true;
  document.querySelector("#screen-title").textContent="Báo cáo · Nợ tài chính";
  detailContent.innerHTML=`<div class="metric-heading"><div><h2>Vay ngân hàng</h2><small>${esc(stamp)}</small></div>
    <strong>${money(BigInt(finance.principal)+BigInt(finance.interest))}</strong></div>
    <p>Tổng gốc và lãi còn phải trả cuối kỳ · Chi phí lãi trong kỳ ${money(finance.expense)}</p>`+loanDetails(finance,range);
  document.querySelector("#metric-back").focus?.();
}
function configureLoan({preserveDraft=false}={}){
  const kind=loanKind.value;
  const auto=kind==="draw" && document.querySelector("#loan-mode").value==="auto";
  const visible={mode:kind==="draw",rate:auto||kind==="rate",extra:auto||kind==="rate",effective:kind==="rate",months:auto,first:auto,code:kind==="draw",select:kind!=="draw",bank:kind==="draw",time:kind!=="reverse",
    due:!auto && ["draw","plan"].includes(kind),principal:["draw","plan","pay"].includes(kind),interest:["plan","pay","accrue"].includes(kind)};
  for(const [name,show] of Object.entries(visible)){
    const el=document.querySelector("#loan-"+name+"-wrap");
    el.hidden=!show;
    el.querySelector("input,select").disabled=!show;
  }
  const selected=loanView?.rows.find(l=>l.contract===loanSelect.value);
  const last=selected?.events.at(-1);
  const changing=kind==="rate";
  if(!preserveDraft && (changing || kind==="draw")){
    document.querySelector("#loan-rate").value=changing&&selected?.months?String(selected.rate_bp/100):"";
    document.querySelector("#loan-extra").value=changing&&selected?.months?String((selected.extra_bp||0)/100):"0";
  }
  const autoPlan=kind==="plan" && selected?.months>0;
  const suggest=kind==="accrue" && selected?.months>0;
  document.querySelector("#loan-post").disabled=!!autoPlan || (changing && !selected?.months);
  if(!preserveDraft)document.querySelector("#loan-interest").value=suggest && selected.suggested?groupDong(selected.suggested):"";
  document.querySelector("#loan-due-label").textContent=kind==="plan"?"Ngày đến hạn":"Ngày đáo hạn";
  document.querySelector("#loan-help").textContent={
    rate:selected?.months?"Nhập lãi suất mới và phần phạt cộng thêm theo thông báo ngân hàng. Ví dụ lãi 10% + phạt 5% = 15%/năm trên gốc quá hạn. Kỳ trước ngày áp dụng giữ nguyên.":"Chọn khoản vay có lịch tự động.",
    draw:auto?"Gốc chia đều, phần lẻ vào kỳ cuối. Lãi từng kỳ = dư gốc thực tế × lãi suất năm × số ngày / 365. Lãi phạt là phần cộng thêm trên gốc quá hạn. Để 0 nếu không áp dụng.":"Gốc vay không phải doanh thu. Ghi lãi suất và điều khoản trong diễn giải nếu cần.",
    plan:autoPlan?"Khoản vay này đã có lịch tự động. Xem lịch trả bên dưới.":"Nhập theo lịch ngân hàng. Mỗi ngày hạn một dòng. Lịch dự kiến không làm phát sinh chi phí.",
    accrue:suggest?"Lãi đến hạn chưa ghi đến hôm nay khoảng "+money(selected.suggested)+". Đối chiếu với ngân hàng và điều chỉnh nếu ghi cho ngày khác.":"Chỉ ghi phần lãi tính vào chi phí kỳ theo thông báo ngân hàng. Không nhập lãi vốn hóa hoặc ghi lại vào chi phí khác.",
    pay:"Tách gốc và lãi. Ghi nhận lãi trước khi thanh toán. Trả nợ không làm phát sinh chi phí lần hai.",
    reverse:last?"Đảo chứng từ "+last.reference+" · "+loanKinds[last.kind]+" tại ngày gốc. Bắt buộc nhập lý do.":"Chọn khoản vay cần đảo."
  }[kind];
  document.querySelector("#loan-post").textContent=kind==="plan"?"Lưu lịch":kind==="reverse"?"Đảo chứng từ":"Ghi sổ";
}
document.querySelector("#loan-mode").addEventListener("change",configureLoan);
loanKind.addEventListener("change",configureLoan);
loanSelect.addEventListener("change",configureLoan);
function clearLoanView(){
  loanGeneration++;
  loanView=null;
  loanForm.hidden=true;
  loanForm.reset?.();
  loanSelect.innerHTML="";
  loanResult.textContent="";
  for(const id of ["loan-current","loan-history","interest-summary"])document.querySelector("#"+id).innerHTML="";
}
async function readLoans(section){
  const generation=++loanGeneration;
  const dest=document.querySelector(section==="debt"?"#loan-current":"#interest-summary");
  const range=overviewRange(Math.floor(Date.now()/1000),{kind:"month"});
  loanForm.hidden=true;
  loanView=null;
  document.querySelector("#loan-history").innerHTML="";
  dest.textContent="Đang đọc sổ vay…";
  const data=activeMachineRole==="server"?await call("loan_report",{from:section==="debt"?0:range.from,to:range.to}).catch(()=>null):{available:false};
  if(generation!==loanGeneration || catalogApp.hidden)return;
  if(!data?.available){dest.textContent=data?loanUnavailable:"Không đọc được sổ vay.";return;}
  if(section==="expenses"){
    const lines=data.rows.flatMap(l=>l.events.filter(e=>e.kind==="accrue"&&e.at>=range.from).map(e=>[ictDate(e.at),l.contract,e.reference,money(e.interest)]));
    dest.innerHTML=`<p>Tháng này · <b>${money(data.expense)}</b> · Đã tính trong tổng chi phí.</p>`+
      reportTable([["Ngày"],["Khoản vay"],["Chứng từ"],["Lãi đã ghi",true]],lines);
    return;
  }
  loanView=data;
  dest.innerHTML=`<p>Dư gốc <b>${money(data.principal)}</b> · Lãi chưa trả <b>${money(data.interest)}</b></p>`;
  const selected=loanSelect.value;
  loanSelect.innerHTML='<option value="">Chọn khoản vay</option>'+data.rows.map(l=>`<option value="${esc(l.contract)}">${esc(l.contract)} · ${esc(l.bank)}</option>`).join("");
  if(data.rows.some(l=>l.contract===selected))loanSelect.value=selected;
  loanForm.hidden=false;
  configureLoan({preserveDraft:true});
  document.querySelector("#loan-history").innerHTML=loanDetails(data,{from:0,to:range.to});
}
function loanInput(f,view){
  const kind=f.get("kind");
  const selected=view.rows.find(l=>l.contract===f.get("contract"));
  const auto=kind==="draw" && f.get("mode")==="auto";
  const amount=k=>f.get(k) && f.get(k)!=="0"?positiveDong(f.get(k)):0;
  const entry={kind,contract:kind==="draw"?f.get("code"):selected?.contract,bank:f.get("bank")||"",
    reference:f.get("reference"),memo:f.get("memo")||"",at:kind==="reverse"?0:businessTime(f.get("at")),
    principal:amount("principal"),interest:amount("interest"),target:kind==="reverse"?selected?.last:0,
    due:!auto && ["draw","plan"].includes(kind)?businessTime(f.get("due")+"T23:59:59"):0};
  function parseRate(field){
    const rate=String(f.get(field)??"").trim().replace(",",".");
    if(!/^\d{1,3}(?:\.\d{1,2})?$/.test(rate))throw Error("Nhập lãi suất năm với tối đa hai chữ số thập phân.");
    const [whole,part=""]=rate.split(".");
    const bp=Number(whole)*100+Number(part.padEnd(2,"0"));
    if(bp>10000)throw Error("Lãi suất không vượt quá 100%/năm.");
    return bp;
  }
  if(auto||kind==="rate"){
    entry.rate_bp=parseRate("rate");
    entry.extra_bp=auto && f.get("extra")==null?0:parseRate("extra");
  }
  if(kind==="rate")entry.due=businessTime(f.get("effective")+"T00:00:00");
  if(auto){
    entry.months=Number(f.get("months"));
    entry.first_due=businessTime(f.get("first")+"T23:59:59");
    if(entry.rate_bp>10000 || !Number.isInteger(entry.months) || entry.months<1 || entry.months>600)throw Error("Kiểm tra lãi suất và số kỳ.");
  }
  if(!entry.contract?.trim() || !entry.reference?.trim())throw Error("Chọn khoản vay và nhập số chứng từ.");
  return entry;
}
onWrite(loanForm,"submit",async event=>{const submittedForm=event.currentTarget;
  event.preventDefault();
  if(!loanView || postingLoan || catalogApp.hidden || activeMachineRole!=="server")return;
  const generation=loanGeneration;
  const button=document.querySelector("#loan-post");
  postingLoan=button.disabled=true;
  try{
    const entry=loanInput(new FormData(loanForm),loanView);
    const id=await call("post_loan",{entry});
    if(generation!==loanGeneration)return;
    loanResult.textContent="Đã ghi "+loanKinds[entry.kind]+" #"+id+" · "+entry.reference;
    loanForm.reset();
    await readLoans("debt");
  }catch(err){if(generation===loanGeneration && !activeWrite?.stale)loanResult.textContent=activeWrite?.saved?activeWrite.saved+" Chưa tải lại được sổ vay.":"Chưa xác định kết quả. "+errorText(err);}
  finally{postingLoan=button.disabled=false;}
});

function balanceBar(key,name,value,max,accent=false) {
  const width = value==null || !max ? 0 : Number((value<0n?-value:value)*10000n/max)/100;
  return `<button type="button" class="balance-bar${accent?" accent":""}${value<0n?" deficit":""}" data-balance="${key}" aria-controls="metric-detail">
    <span><span>${esc(name)}</span><b>${value==null?"Chưa đủ dữ liệu":money(value)}</b></span>
    <i aria-hidden="true"><i style="width:${width}%"></i></i></button>`;
}
function balancePanels({customer,supplier,stock},range) {
  const cutoff = "Đến "+ictClock(range.to-1)+" · "+ictDate(range.to-1);
  const max = (customer.total??0n)>(supplier.total??0n)?customer.total:supplier.total;
  const debt = [["customer","Phải thu khách hàng",customer],["supplier","Phải trả nhà cung cấp",supplier]].map(([key,name,data],i)=>
    balanceBar(key,name,data.total,max,i===1)+(data.note?`<small class="warning">${esc(data.note)}</small>`:"")).join("");
  let stockBody = '<p class="warning">Chưa đọc được số dư kho. Hãy làm mới.</p>';
  if (stock) {
    const peak = stock.stores.reduce((m,s)=>s.total>m?s.total:-s.total>m?-s.total:m,0n);
    stockBody = `<button type="button" class="stock-total" data-balance="all" aria-controls="metric-detail">Tất cả kho <b>${money(stock.total)} ›</b></button>
      <div class="store-bars">${stock.stores.map(s=>balanceBar(s.id,s.name,s.total,peak)).join("") ||
      "<p>Chưa có phát sinh kho.</p>"}</div>`;
  }
  return `<section class="card balance-panel"><h2>Công nợ thương mại</h2><small>${cutoff}</small>${debt}</section>
    <section class="card balance-panel"><h2>Giá trị tồn kho theo kho</h2><small>Giá vốn · ${cutoff}</small>${stockBody}</section>`;
}

function debtTable(key,data) {
  const note = [data.note,data.reasons].filter(Boolean).map(text=>`<p class="warning">${esc(text)}</p>`).join("");
  if (data.total==null) return note;
  const lines = data.rows.map(r=>[r.code+" · "+r.name,money(r.total),
    r.buckets.filter(b=>b.amount>0).map(b=>ageLabels.get(b.label)+": "+money(b.amount)).join(" · ")]);
  return note + (lines.length ? reportTable([[key==="customer"?"Khách hàng":"Nhà cung cấp",false],["Số dư",true],["Tuổi nợ",false]],lines)
    : "<p>Không có dư nợ tại mốc đã chọn trên máy này.</p>");
}

function stockTable(store) {
  const lines = store.rows.filter(r=>r.closing_quantity_milli || r.closing_value || r.opening_value || r.inbound_value || r.outbound_value)
    .map(r=>[r.product_code+" · "+r.product_name,money(r.opening_value),money(r.inbound_value),money(r.outbound_value),
      (r.closing_quantity_milli/1000).toLocaleString("vi-VN",{maximumFractionDigits:3}),money(r.closing_value)]);
  return `<h3>${esc(store.name)} · ${money(store.total)}</h3>`+
    reportTable([["Mặt hàng",false],["Đầu kỳ (đ)",true],["Nhập (đ)",true],["Xuất (đ)",true],["Tồn (đv gốc)",true],["Cuối kỳ (đ)",true]],lines);
}

function openBalance(key) {
  if (!overviewSnapshot || catalogApp.hidden) return;
  const {balances,stamp} = overviewSnapshot;
  let title,amount,body;
  if (key==="customer" || key==="supplier") {
    title = key==="customer"?"Công nợ phải thu":"Công nợ phải trả";
    const data = balances[key];
    amount = data.total==null ? "Chưa đủ dữ liệu" : money(data.total);
    body = debtTable(key,data);
  } else {
    const stock = balances.stock;
    if (!stock) return;
    const store = stock.stores.find(s=>String(s.id)===key);
    if (key!=="all" && !store) return;
    title = key==="all"?"Tồn kho · Tất cả kho":"Tồn kho · "+store.name;
    amount = money(key==="all"?stock.total:store.total);
    body = key==="all" ? stock.stores.map(stockTable).join("") || "<p>Chưa có phát sinh kho.</p>" : stockTable(store);
  }
  showModule("reports");
  balanceFocus = key;
  detailPanel.hidden=false;
  document.querySelector("#period-reports").hidden=true;
  document.querySelector("#screen-title").textContent="Báo cáo · "+title;
  detailContent.innerHTML=`<div class="metric-heading"><div><h2>${esc(title)}</h2>
    <small>Số dư cuối kỳ · ${esc(stamp)}</small></div><strong>${amount}</strong></div>${body}`;
  document.querySelector("#metric-back").focus?.();
}

function dayBreakdown(key, snapshot) {
  const {range,rows,total} = snapshot;
  const lines = range.buckets.map(({label},i) => {
    const value = rows[i]?.[key];
    return [label, Number.isSafeInteger(value) ? money(value) : "—"];
  }).reverse();
  return `<h3>${metricNames[key]} theo ${range.unit}</h3>` +
    reportTable([[range.unit==="khung giờ"?"Khung giờ":"Ngày",false],[metricNames[key],true]],lines) +
    `<div class="metric-total"><span>Tổng kỳ</span><b>${total ? money(total[key]) : "—"}</b></div>`;
}

function productBreakdown(key, products, value) {
  const qty = key === "returns" ? "returned_quantity_milli" : "quantity_milli";
  if (!Array.isArray(products) || products.some(p => !Number.isSafeInteger(p?.[key]) || !Number.isSafeInteger(p[qty]))) {
    return '<p class="warning">Chưa đọc được chi tiết mặt hàng.</p>';
  }
  if (products.reduce((n,p) => n + BigInt(p[key]),0n) !== BigInt(value)) {
    return '<p class="warning">Chi tiết chưa khớp với số trên thẻ. Quay lại Tổng quan và làm mới để kiểm tra.</p>';
  }
  const lines = products.filter(p => p[key] || p[qty]).sort((a,b) => b[key]-a[key])
    .map(p => [p.code + " · " + p.name,(p[qty]/1000).toLocaleString("vi-VN",{maximumFractionDigits:3}),money(p[key])]);
  return reportTable([["Mặt hàng",false],[key==="returns"?"SL trả (đv gốc)":"SL bán (đv gốc)",true],[metricNames[key],true]],lines);
}

function openMetric(key) {
  if (!Object.hasOwn(metricNames,key) || !overviewSnapshot || catalogApp.hidden) return;
  const snapshot = overviewSnapshot;
  const {total,products} = snapshot;
  showModule("reports");
  detailPanel.hidden = false;
  document.querySelector("#period-reports").hidden = true;
  document.querySelector("#screen-title").textContent = "Báo cáo · " + metricNames[key];
  document.querySelector("#metric-back").focus?.();
  const amount = total ? money(total[key]) : "—";
  const heading = `<div class="metric-heading"><div><h2>${metricNames[key]}</h2>
    <small>${esc(snapshot.stamp)} · Tạm tính trên máy này${activeMachineRole==="client"?" · Chưa gồm lãi vay máy chủ":""}</small></div><strong class="${total?.[key]<0?"error":""}">${amount}</strong></div>`;
  const history = dayBreakdown(key,snapshot);
  let body = "";
  if (!total) {
    body = '<p class="warning">Chưa đọc được số liệu trong kỳ. Quay lại Tổng quan để thử lại.</p>';
  } else if (key === "profit") {
    const fields = [["Doanh thu","revenue"],["Trả hàng","returns"],["Giá vốn","cost_of_goods"],...costFields(total),["Lợi nhuận","profit"]];
    body = "<h3>Kết quả trong kỳ</h3>" + reportTable([["Khoản mục",false],["Số tiền",true]],
      fields.map(([name,id]) => [name, Number.isSafeInteger(total[id]) ? money(total[id]) : "—"]));
  } else if (key === "expenses") {
    body = reportTable([["Khoản mục",false],["Số tiền",true]],costFields(total).map(([name,id])=>[name,money(total[id])]));
  } else {
    body = "<h3>" + (key === "returns" ? "Mặt hàng trả lại" : "Doanh thu trước trả hàng") + "</h3>";
    body += productBreakdown(key,products,total[key]);
  }
  const note = snapshot.rows.includes(null) ? '<p class="warning">Dấu — là số liệu thiếu hoặc chưa khớp với tổng kỳ.</p>' : "";
  detailContent.innerHTML = heading + body + note + history;
}
function leadingProducts(products) {
  if (!Array.isArray(products) || products.some(p=>!Number.isSafeInteger(p?.net_revenue))) return [];
  return products.filter(p=>p.net_revenue>0).sort((a,b)=>b.net_revenue-a.net_revenue).slice(0,5);
}
const productFields = ["quantity_milli","returned_quantity_milli","revenue","returns","net_revenue"];
const validProductRow = p => productFields.every(k=>Number.isSafeInteger(p?.[k])) &&
  BigInt(p.revenue)-BigInt(p.returns)===BigInt(p.net_revenue);
const chartQuantity = n => (n/1000).toLocaleString("vi-VN",{maximumFractionDigits:3});
const chartWarning = '<p class="warning">Chi tiết chưa khớp hoặc chưa đủ dữ liệu. Hãy quay lại Tổng quan để cập nhật.</p>';
function revenueRows(products,value) {
  if (!Array.isArray(products) || !products.every(validProductRow) || sumDong(products,"revenue")!==BigInt(value)) return chartWarning;
  return reportTable([["Mặt hàng",false],["SL bán",true],["Doanh thu",true],["Trả hàng",true],["Thuần",true]],
    products.map(p=>[p.code+" · "+p.name,chartQuantity(p.quantity_milli),money(p.revenue),money(p.returns),money(p.net_revenue)]));
}
async function openChart(kind,index) {
  const snapshot = overviewSnapshot;
  if (!snapshot || catalogApp.hidden || !Number.isInteger(index)) return;
  const {range,rows,products,stamp} = snapshot;
  const isItem = kind==="item";
  const item = isItem ? leadingProducts(products)[index] : null;
  const slot = range.buckets[index];
  if (isItem ? !item : kind!=="column" || !slot) return;
  const title = isItem ? item.code+" · "+item.name : "Doanh thu · "+slot.label;
  const value = isItem ? item.net_revenue : rows[index]?.revenue;
  showModule("reports");
  const request = overviewRequest;
  chartFocus = isItem ? {product:item.key_id} : {from:slot.from};
  detailPanel.hidden=false;
  document.querySelector("#period-reports").hidden=true;
  document.querySelector("#screen-title").textContent=isItem?"Báo cáo · Mặt hàng":"Báo cáo · Doanh thu";
  document.querySelector("#metric-back").focus?.();
  const heading = `<div class="metric-heading"><div><h2>${esc(title)}</h2><small>${esc(stamp)} · Tạm tính trên máy này</small></div>
    <strong>${value==null?"—":money(value)}</strong></div>`;
  const current = () => request===overviewRequest && !catalogApp.hidden && !detailPanel.hidden;
  const read = ({from,to})=>call("revenue_by_product_report",{from,to}).catch(()=>null);
  if (!isItem) {
    const intro = heading+"<h3>Doanh thu trước trả hàng · Số lượng theo đơn vị gốc</h3>";
    detailContent.innerHTML=intro+"<p>Đang đọc chi tiết…</p>";
    const data = value==null ? null : await read(slot);
    if (current()) detailContent.innerHTML=intro+revenueRows(data,value);
    return;
  }
  if (!Number.isSafeInteger(item.key_id) || !validProductRow(item)) {
    detailContent.innerHTML=heading+chartWarning;
    return;
  }
  const summary=heading+"<h3>Doanh thu thuần · Số lượng theo đơn vị gốc</h3>"+
    reportTable([["SL bán",true],["SL trả",true],["Doanh thu",true],["Trả hàng",true],["Thuần",true]],
      [[chartQuantity(item.quantity_milli),chartQuantity(item.returned_quantity_milli),money(item.revenue),money(item.returns),money(item.net_revenue)]])+
    "<h3>Chi tiết theo "+range.unit+"</h3>";
  detailContent.innerHTML=summary+"<p>Đang đọc chi tiết…</p>";
  const parts=[];
  for (const bucket of range.buckets) {
    const data=await read(bucket);
    if (!current()) return;
    const hits=Array.isArray(data)?data.filter(p=>p?.key_id===item.key_id):null;
    if (!hits || hits.length>1 || (hits.length && !validProductRow(hits[0]))) {
      detailContent.innerHTML=summary+chartWarning;
      return;
    }
    if (hits.length) parts.push({...hits[0],label:bucket.label});
  }
  const matches=productFields.every(k=>sumDong(parts,k)===BigInt(item[k]));
  detailContent.innerHTML=summary+(matches ? reportTable([["Thời gian",false],["SL bán",true],["SL trả",true],["Doanh thu",true],["Trả hàng",true],["Thuần",true]],
    parts.map(p=>[p.label,chartQuantity(p.quantity_milli),chartQuantity(p.returned_quantity_milli),money(p.revenue),money(p.returns),money(p.net_revenue)])) : chartWarning);
}
dashboard.addEventListener("click",event => {
  if (event.target.closest("[data-finance]")) return openFinance();
  const chart = event.target.closest("button[data-chart]");
  if (chart) return openChart(chart.dataset.chart,Number(chart.dataset.index));
  const button = event.target.closest("button[data-metric]");
  if (button) return openMetric(button.dataset.metric);
  const bar = event.target.closest("button[data-balance]");
  if (bar) openBalance(bar.dataset.balance);
});
document.querySelector("#metric-back").addEventListener("click",() => {
  const target = balanceFocus, chart = chartFocus;
  showModule("overview");
  if (chart) chartFocus=chart;
  else if (target!==null) balanceFocus=target;
  else document.querySelector("#overview-refresh").focus?.();
});

function resetOverview() {
  chartFocus=null;
  balanceFocus=null;
  overviewSnapshot = null;
  detailPanel.hidden = true;
  detailContent.innerHTML = "";
  document.querySelector("#period-reports").hidden = false;
  overviewRequest++;
  dashboard.innerHTML = "";
  overviewStamp.textContent = "";
}
const periodLabels = {
  today:"Hôm nay", yesterday:"Hôm qua", week:"7 ngày qua",
  month:"Tháng này", previous:"Tháng trước", custom:"Tùy chọn"
};
let appliedPeriod = {kind:"today"};
const daySeconds = 86400, ictOffset = 25200;
const ictIso = seconds => new Date((seconds + ictOffset)*1000).toISOString().slice(0,10);
const ictDate = seconds => ictIso(seconds).split("-").reverse().join("/");
const ictClock = seconds => new Date((seconds + ictOffset)*1000).toISOString().slice(11,16);

function overviewRange(now, filter) {
  const today = Math.floor((now + ictOffset)/daySeconds)*daySeconds - ictOffset;
  const calendar = new Date((today+ictOffset)*1000);
  const month = delta => Date.UTC(calendar.getUTCFullYear(),calendar.getUTCMonth()+delta,1)/1000-ictOffset;
  let from = today, last = today;
  switch (filter.kind) {
    case "today": break;
    case "yesterday": from = last = today-daySeconds; break;
    case "week": from -= 6*daySeconds; break;
    case "month": from = month(0); break;
    case "previous": from = month(-1); last = month(0)-daySeconds; break;
    case "custom": {
      const parse = iso => {
        const seconds = Date.parse(iso+"T00:00:00+07:00")/1000;
        if (!Number.isSafeInteger(seconds) || ictIso(seconds)!==iso) throw Error("Chọn đủ hai ngày hợp lệ.");
        return seconds;
      };
      from = parse(filter.start);
      last = parse(filter.end);
      if (last < from) throw Error("Ngày kết thúc phải từ ngày bắt đầu trở đi.");
      if (last > today) throw Error("Chọn ngày kết thúc không sau hôm nay.");
      break;
    }
    default: throw Error("Kỳ báo cáo không hợp lệ.");
  }
  const to = Math.min(last+daySeconds,now+1);
  const count = 1+(last-from)/daySeconds;
  // Keep the number of bridge reads bounded even for multi-year selections.
  const stride = count===1 ? 21600 : Math.ceil(count/31)*daySeconds;
  const unit = count===1 ? "khung giờ" : stride===daySeconds ? "ngày" : "khoảng ngày";
  const buckets = [];
  for (let start=from; start<to; start+=stride) {
    const end = Math.min(start+stride,to);
    const label = count===1 ? ictClock(start)+" – "+ictClock(end-1)
      : stride===daySeconds ? ictDate(start) : ictDate(start)+" – "+ictDate(end-1);
    const tick = count===1 ? ictClock(start) : ictDate(start).slice(0,5);
    buckets.push({from:start,to:end,label,tick});
  }
  const dates = ictDate(from)+(count>1?" – "+ictDate(last):"");
  const stamp = periodLabels[filter.kind]+" · "+dates+(last===today?" đến "+ictClock(now):"")+" (giờ Việt Nam)";
  return {from,to,unit,buckets,stamp,count};
}

const periodForm = document.querySelector("#period-custom");
const periodStart = document.querySelector("#period-start");
const periodEnd = document.querySelector("#period-end");
const periodError = document.querySelector("#period-error");
function syncPeriodControls() {
  const custom = appliedPeriod.kind==="custom";
  for (const kind of Object.keys(periodLabels)) {
    document.querySelector("#period-"+kind+"-btn").setAttribute("aria-pressed",String(kind===appliedPeriod.kind));
  }
  periodForm.hidden = !custom;
  periodError.textContent = "";
  if (custom) {
    periodStart.value = appliedPeriod.start;
    periodEnd.value = appliedPeriod.end;
  }
  periodStart.max = periodEnd.max = ictIso(Math.floor(Date.now()/1000));
  periodStart.syncEditor?.();periodEnd.syncEditor?.();
}
for (const kind of Object.keys(periodLabels)) {
  document.querySelector("#period-"+kind+"-btn").addEventListener("click",()=>{
    if (kind==="custom") {
      const now = Math.floor(Date.now()/1000);
      const range = overviewRange(now,appliedPeriod);
      periodForm.hidden = false;
      periodStart.max = periodEnd.max = ictIso(now);
      periodStart.value = ictIso(range.from);
      periodEnd.value = ictIso(range.to-1);
      periodStart.syncEditor?.();periodEnd.syncEditor?.();
      periodError.textContent = "";
      for(const key of Object.keys(periodLabels))document.querySelector("#period-"+key+"-btn").setAttribute("aria-pressed",String(key==="custom"));
      (periodStart.editor||periodStart).focus?.();
      return;
    }
    appliedPeriod = {kind};
    return loadOverview();
  });
}
periodForm.addEventListener("submit",event=>{
  event.preventDefault();
  const filter = {kind:"custom",start:periodStart.value,end:periodEnd.value};
  try { overviewRange(Math.floor(Date.now()/1000),filter); }
  catch (error) { periodError.textContent = error.message; return; }
  appliedPeriod = filter;
  return loadOverview();
});
function revenuePanel(range, rows, total) {
  const cards = Object.entries(metricNames).map(([key,label]) => {
    const value = total?.[key];
    return `<button type="button" data-metric="${key}" aria-controls="metric-detail"><span>${label}</span><strong class="${value < 0 ? "error" : ""}">${Number.isSafeInteger(value) ? money(value) : "—"}</strong></button>`;
  }).join("");
  const max = Math.max(1, ...rows.map(row => row?.revenue ?? 0));
  const dense = range.buckets.length > 8;
  const last = range.buckets.length - 1;
  const ticks = new Set(Array.from({length:6}, (_,i) => Math.round(i*last/5)));
  const bars = range.buckets.map(({label,tick},i) => {
    const value = rows[i]?.revenue;
    const exact = value == null ? "Thiếu dữ liệu" : money(value);
    const amount = value == null ? "—" : value.toLocaleString("vi-VN", {notation:"compact",maximumFractionDigits:1});
    const height = value == null ? 0 : 100 * value / max;
    return `<button type="button" class="day-bar" data-chart="column" data-index="${i}" aria-controls="metric-detail" aria-label="${label} · ${exact}" title="${label} · ${exact}" data-exact="${dense?label+" · ":""}${exact}" style="--tip-shift:${-100*i/Math.max(1,last)}%">
      <span class="plot"><b>${amount}</b><i style="height:${height}%"></i></span><span class="tick">${!dense || ticks.has(i) ? tick : ""}</span></button>`;
  }).join("");
  return `<div class="today-grid">${cards}</div><section class="card week-chart">
    <h2>Doanh thu theo ${range.unit}</h2><small>Trước trả hàng · ${range.count} ngày${dense?" · Bấm cột xem chi tiết":""}</small>
    <div class="chart-scroll"><div class="week-bars${dense?" dense-bars":""}">${bars}</div></div>
    ${rows.includes(null) ? '<p class="warning">Dấu — là dữ liệu chưa đọc được.</p>' : ""}
    </section>`;
}
function productPanel(products,range) {
  let content;
  if (!Array.isArray(products) || products.some(p => !Number.isSafeInteger(p?.net_revenue))) {
    content = '<p class="warning">Chưa đọc được báo cáo mặt hàng.</p>';
  } else {
    const top = leadingProducts(products);
    content = top.map((p,i) => `<button type="button" class="rank-item" data-chart="item" data-index="${i}" aria-controls="metric-detail">
      <span><span title="${esc(p.code)} · ${esc(p.name)}">${esc(p.name || p.code)}</span><b>${money(p.net_revenue)}</b></span>
      <span aria-hidden="true"><i style="width:${100*p.net_revenue/top[0].net_revenue}%"></i></span>
      </button>`).join("") || "<p>Chưa có mặt hàng có doanh thu thuần dương.</p>";
  }
  return `<section class="card product-chart"><h2>Mặt hàng dẫn đầu</h2><small>Theo doanh thu thuần · ${range.count} ngày</small>${content}</section>`;
}
function validReport(row) {
  return Number.isSafeInteger(row?.revenue) && row.revenue >= 0 &&
    [row.profit,row.expenses,row.returns].every(Number.isSafeInteger) ? row : null;
}
async function loadOverview() {
  if (catalogApp.hidden || document.querySelector("#module-overview").hidden) return;
  resetOverview();
  syncPeriodControls();
  const request = overviewRequest;
  const range = overviewRange(Math.floor(Date.now()/1000),appliedPeriod);
  const {from,to,buckets,stamp} = range;
  overviewStamp.textContent = stamp+" · Đang đọc…";
  const read = async ({from,to}) => validReport(await call("profit_report",{from,to}).catch(()=>null));
  const total = await read(range);
  const rows = [];
  for (const bucket of buckets) {
    if (request !== overviewRequest) return;
    rows.push(buckets.length===1 ? total : await read(bucket));
  }
  if (request !== overviewRequest) return;
  const products = await call("revenue_by_product_report",{from,to}).catch(()=>null);
  if (request !== overviewRequest || catalogApp.hidden) return;
  const asOf = to-1;
  const [customer,supplier,stock,finance] = await Promise.all([
    call("customer_ageing_report",{asOf}).then(debtBalance).catch(()=>debtBalance(null)),
    call("supplier_ageing_report",{asOf}).then(debtBalance).catch(()=>debtBalance(null)),
    call("stock_movement_report",{from,to,warehouseId:null,groupId:null}).then(stockBalance).catch(()=>null),
    activeMachineRole==="server"?call("loan_report",{from,to}).catch(()=>null):{available:false}
  ]);
  if (request !== overviewRequest || catalogApp.hidden) return;
  const balances = {customer,supplier,stock};
  overviewStamp.textContent = stamp;
  document.querySelector("#overview-scope").textContent=activeMachineRole==="client" || finance?.available===false?"Dữ liệu máy trạm · Chưa gồm lãi vay máy chủ":"Dữ liệu trên máy này · Tạm tính khi chưa đối soát đủ";
  const mismatch = total && !rows.includes(null) && Object.keys(metricNames).some(key =>
    rows.reduce((n,r)=>n+BigInt(r[key]),0n)!==BigInt(total[key]));
  if (mismatch) rows.fill(null);
  overviewSnapshot = {range,total,rows,products,stamp,balances,finance};
  const warning = mismatch ? "Số liệu từng khoảng chưa khớp với tổng kỳ. Hãy làm mới."
    : !total ? "Chưa đọc được tổng kỳ. Hãy làm mới." : "";
  dashboard.innerHTML = revenuePanel(range,rows,total) + productPanel(products,range) + balancePanels(balances,range) + financePanel(finance,range)
    + (warning ? `<p class="warning">${warning}</p>` : "");
  if (chartFocus) {
    const isItem = "product" in chartFocus;
    const index = isItem ? leadingProducts(products).findIndex(p=>p.key_id===chartFocus.product)
      : range.buckets.findIndex(b=>b.from===chartFocus.from);
    const node=chartFocus.finance?dashboard.querySelector?.("[data-finance]"):dashboard.querySelector?.(`[data-chart="${isItem?"item":"column"}"][data-index="${index}"]`);
    (node || document.querySelector("#overview-refresh")).focus?.();
    chartFocus=null;
  }
  if (balanceFocus!==null) {
    const target = dashboard.querySelector?.(`[data-balance="${balanceFocus}"]`);
    (target || document.querySelector("#overview-refresh")).focus?.();
    balanceFocus=null;
  }
}
document.querySelector("#overview-refresh").addEventListener("click",loadOverview);

// Module navigation changes visibility only; form drafts and business handlers stay in place.
const moduleButtons = [...document.querySelectorAll("[data-module]")];
function showModule(module,tab) {
  const button=moduleButtons.find(b=>b.dataset.module===module);
  if(!button)return;
  clearStatus();
  document.querySelectorAll("[data-module-screen]").forEach(screen=>{screen.hidden=screen.dataset.moduleScreen!==module;});
  moduleButtons.forEach(b=>b.setAttribute("aria-current",b===button?"page":"false"));
  document.querySelector("#screen-title").textContent=button.textContent;
  document.querySelector("#module-content").scrollTop=0;
  openPane(module,tab);
  loanGeneration++;
  if (!catalogApp.hidden && (module==="debt" || module==="expenses")) void readLoans(module);
  if (module === "overview") void loadOverview();
  else resetOverview();
}
moduleButtons.forEach(button=>button.addEventListener("click",()=>showModule(button.dataset.module)));
document.querySelectorAll("[data-open-module]").forEach(button=>button.addEventListener("click",()=>showModule(button.dataset.openModule,button.dataset.tabTarget||"")));
function showStoreName(){document.querySelector("#sidebar-store").textContent=localStorage.getItem("wise-store-name")||"";}
showStoreName();
let authSetup=false, activeMachineRole=null;
function showAuth(s) {
  clearStatus();
  clearLoanView();
  writeScope=null;recoveryDirector=false;
  selectedHeld=null;selectedHeldUncertain=false;document.querySelector("#write-legacy-recovery").hidden=true;document.querySelector("#write-legacy-note").value="";document.querySelector("#held-write-uncertainty").checked=false;document.querySelector("#held-write-list").innerHTML="";document.querySelector("#held-write-status").textContent="";document.querySelector("#held-write-recovery").hidden=true;document.querySelector("#held-write-review").hidden=true;document.querySelector("#write-recovery").hidden=true;
  resetOverview();
  catalogApp.hidden=true;
  document.querySelector("#setup-card").hidden=false;
  confirmation.hidden=false;
  document.querySelector("#auth-panel").hidden=false;
  authSetup=s.setup_required;
  document.querySelector("#auth-heading").textContent=authSetup?"Tạo Giám đốc lần đầu":"Đăng nhập WISE";
  document.querySelector("#auth-name-label").textContent=authSetup?"Tên Giám đốc":"Tên hồ sơ";
  document.querySelector("#auth-status").textContent=authSetup
    ? "Phải thiết lập Giám đốc và PIN lần đầu trước khi sử dụng WISE. Tạo hồ sơ và nhập PIN hai lần."
    : s.needs_login?"Phiên cũ đã kết thúc sau khôi phục. Hãy đăng nhập lại bằng hồ sơ và quyền hiện tại.":"Hãy đăng nhập hoặc chọn hồ sơ hiện tại.";
  document.querySelector("#auth-confirm-label").hidden=!authSetup;
  document.querySelector("#auth-pin-confirm").required=authSetup;
  document.querySelector("#auth-pin").required=authSetup;
  document.querySelector("#auth-pin").autocomplete=authSetup?"new-password":"current-password";
  document.querySelector("#auth-role").disabled=authSetup;
  document.querySelector("#auth-role").value=authSetup?"director":"";
  document.querySelector("#auth-role-label").hidden=authSetup;
  document.querySelector("#auth-director-role").hidden=!authSetup;
  document.querySelector("#auth-submit").disabled=false;
  document.querySelector("#auth-submit").textContent=authSetup?"Tạo Giám đốc và đặt PIN":"Đăng nhập";
  if(s.setup_profile){
    document.querySelector("#auth-name").value=s.setup_profile.name;
    document.querySelector("#auth-machine").value=s.setup_profile.machine_id;
  }
}
function showRolePicker() {
  clearStatus();
  clearLoanView();
  resetOverview();
  activeMachineRole=null;authSetup=false;
  localStorage.removeItem("wise-role");
  document.querySelector("#setup-card").hidden=false;
  confirmation.hidden=true;catalogApp.hidden=true;picker.hidden=false;
  document.querySelector("#auth-panel").hidden=true;
  document.querySelector("#auth-pin").value="";
  document.querySelector("#auth-pin-confirm").value="";
}
async function showRole(role) {
  clearLoanView();
  if (!roleNames[role]) {showRolePicker();return;}
  activeMachineRole=role;
  picker.hidden=true; confirmation.hidden=false; catalogApp.hidden=true;
  document.querySelector("#auth-panel").hidden=true;
  selectedRole.textContent=`Vai trò đã chọn: ${roleNames[role]}.`;
  try {
    const s=await call("auth_status");
    if(activeMachineRole!==role)return;
    writeScope=s.write_scope||null;recoveryDirector=s.actor?.role==="director";
    if(!s.actor){showAuth(s);return;}
    const pending=storedWrite();renderWrite(pending);if(pending && pending.scope!==writeScope)document.querySelector("#write-result").textContent="Có giao dịch từ lần làm việc trước. Hãy giữ riêng để đối soát; không tự gửi lại.";
    await refreshHeldWrites();
    document.querySelector("#auth-panel").hidden=true;
    document.querySelector("#setup-card").hidden=true;
    confirmation.hidden=true;
    const nameTag=document.querySelector("#account-name");
    if(nameTag){nameTag.textContent=s.actor.name;nameTag.title=s.actor.name;}
    document.querySelector("#actor-summary").textContent=`${s.actor.name} · ${s.actor.role==="director"?"Giám đốc":"Kế toán"} · ${s.actor.machine_id}`;
    catalogApp.hidden=false;
    showModule("overview");
    const savedAddr=role==="client"?localStorage.getItem("wise-sync-addr"):null;if(savedAddr)document.querySelector("#sync-server-addr").value=savedAddr;
    await refresh();
  } catch(err) {
    if(activeMachineRole!==role)return;
    showAuth({setup_required:false,needs_login:false});
    document.querySelector("#auth-status").textContent=`Không thể đọc phiên đăng nhập: ${errorText(err)}`;
    document.querySelector("#auth-submit").disabled=true;
  }
}
document.querySelector("#auth-form").addEventListener("submit",async e=>{const submittedForm=e.currentTarget;
  e.preventDefault();catalogApp.hidden=true;writeScope=null;recoveryDirector=false;
  const f=new FormData(submittedForm),pin=f.get("pin")||"";
  try {
    if(authSetup&&(!pin||pin!==f.get("pinConfirm")))throw new Error("Nhập PIN hai lần phải khớp nhau và không được để trống.");
    await call("set_current_user",{name:f.get("name"),machineId:f.get("machineId"),role:authSetup?"director":f.get("role"),pin:pin||null});
    await showRole(activeMachineRole);
  } catch(err) {
    document.querySelector("#auth-panel").hidden=false;
    document.querySelector("#auth-status").textContent=`Lỗi: ${errorText(err)}`;
  } finally {
    document.querySelector("#auth-pin").value="";
    document.querySelector("#auth-pin-confirm").value="";
  }
});
document.querySelector("#switch-user").addEventListener("click",async()=>{
  clearLoanView();
  writeScope=null;recoveryDirector=false;
  selectedHeld=null;selectedHeldUncertain=false;document.querySelector("#write-legacy-recovery").hidden=true;document.querySelector("#write-legacy-note").value="";document.querySelector("#held-write-uncertainty").checked=false;document.querySelector("#held-write-list").innerHTML="";document.querySelector("#held-write-status").textContent="";document.querySelector("#held-write-recovery").hidden=true;document.querySelector("#held-write-review").hidden=true;document.querySelector("#write-recovery").hidden=true;
  resetOverview();
  catalogApp.hidden=true;
  try{showAuth(await call("auth_status"));}catch(err){showAuth({setup_required:false});document.querySelector("#auth-status").textContent=`Lỗi: ${errorText(err)}`;}
});
async function refreshSync(role=localStorage.getItem("wise-role")) {
  let s;
  try{s=await call("sync_status",{role});}catch(err){document.querySelector("#sync-summary").textContent=document.querySelector("#topbar-sync").textContent="Chưa đọc được trạng thái đồng bộ; cần kiểm tra lại.";throw err;}
  document.querySelector("#topbar-sync").textContent=`${s.pending??"Chưa rõ"} phiếu chờ · ${s.conflicts??"chưa rõ"} xung đột`;

  const server=s.server;
  document.querySelector("#sync-server-status").textContent=[server?.listening_addr?`Máy chủ đồng bộ đang hoạt động tại ${server.listening_addr}.`:"Chưa mở máy chủ đồng bộ.",server?.error?userMessage(server.error):null].filter(Boolean).join(" ");
  const address=document.querySelector("#sync-server-addr");
  if(server?.configured_addr&&!address.value)address.value=server.configured_addr;
  document.querySelector("#sync-summary").textContent=`${s.role==="server"?"Máy chủ":"Máy trạm"} · chưa đồng bộ: ${s.pending} phiếu · xung đột: ${s.conflicts} phiếu · đồng bộ thành công lần cuối: ${s.last_success_at?new Date(s.last_success_at*1000).toLocaleString("vi-VN"):"chưa có"} · tồn cập nhật lúc: ${s.stock_snapshot_at?new Date(s.stock_snapshot_at*1000).toLocaleString("vi-VN"):"chưa có"}`;
  document.querySelector("#system-sync-summary").textContent=document.querySelector("#sync-summary").textContent;
  document.querySelector("#sync-summary").classList?.toggle("attention",s.conflicts>0);
  document.querySelector("#sync-conflict-list").innerHTML=(s.rejected_documents??[]).map(d=>`<article><b>${esc(d.printed_number)}</b> · ${esc(userMessage(d.reason))}<p>Chứng từ được giữ nguyên để đối soát với máy chủ. Tồn kho và công nợ trên máy trạm còn tạm tính; phiếu chưa được máy chủ ghi sổ.</p></article>`).join("");
  const money=n=>Number(n).toLocaleString("vi-VN")+" đ";
  document.querySelector("#sync-conflict-list").innerHTML+=(s.payment_conflicts??[]).map(c=>`<article><b>${esc(c.printed_number||"Mã đối soát: "+c.global_id)}</b> · ${esc(c.party_code)} · ${c.kind==="supplier_payment"?"Phiếu trả nhà cung cấp":"Phiếu thu khách hàng"}<p>Chứng từ gốc: ${money(c.amount)} · dư nợ khi xung đột: ${money(c.owed_at_conflict)} · thừa cần đối soát: ${money(c.excess)}.</p>${c.status==="pending"?`<p>Đã giữ chứng từ để đối soát; phiếu xung đột chưa ghi sổ.</p>${s.role==="server"&&c.kind==="supplier_payment"?`<button data-resolve-payment="${esc(c.global_id)}" data-resolution="apply_partial_refund_excess">Ghi trong số dư, chờ nhận phần thừa</button><button data-resolve-payment="${esc(c.global_id)}" data-resolution="refund_full">Chọn hoàn toàn bộ, chờ nhận tiền</button>`:"<p>Chờ Giám đốc xử lý trên máy chủ.</p>"}`:`<p>Đã đối soát: ghi sổ ${money(c.applied_amount)} · chọn hoàn ${money(c.excess_amount)}. Việc chọn phương án hoàn chưa xác nhận đã nhận tiền.</p>`}</article>`).join("");
  document.querySelector("#sync-supplier-list").innerHTML=(s.supplier_balances??[]).map(x=>`<article>${esc(x.code)} · ${esc(x.name)}<p class="money">Còn phải trả: ${money(x.payable)} · NCC phải hoàn: ${money(x.refund)}.</p></article>`).join("");
  document.querySelector("#sync-refund-list").innerHTML=(s.refunds??[]).map(r=>`<article>${esc(r.party_code)} · Mã đối soát: ${esc(r.global_id)} · <span class="money">${money(r.amount)}</span> · ${r.status==="paid"?`Đã nhận tiền hoàn${r.paid_at?` lúc ${new Date(r.paid_at*1000).toLocaleString("vi-VN")}`:""}`:`Đã chọn phương án hoàn, chờ nhận tiền thực tế.${s.role==="server"?` <button data-confirm-refund="${esc(r.global_id)}">Xác nhận đã nhận tiền hoàn thực tế</button>`:""}`}</article>`).join("");
  const rows=await call("negative_stock_list");
  document.querySelector("#negative-stock-summary").textContent=rows.length?`Có ${rows.length} mặt hàng/kho tồn âm cần đối soát.`:"Không có mặt hàng/kho tồn âm đã đồng bộ.";
  document.querySelector("#negative-stock-summary").classList?.toggle("attention",rows.length>0);
  document.querySelector("#negative-stock-list").innerHTML=rows.map(x=>`<article>${esc(x.product_code)} · ${esc(x.product_name)} · kho ${esc(x.warehouse_code)} · ${(x.quantity_milli/1000).toLocaleString("vi-VN")} đơn vị gốc · <span class="money">Giá trị tồn: ${x.value==null?"chưa có giá trị xác minh":money(x.value)}</span> · tạm tính theo bình quân gần nhất</article>`).join("");
}
// Translate diagnostic vocabulary at the display boundary only. CSV contents,
// command arguments, identifiers and stored audit records remain untouched.
function userMessage(value) {
  const terms={source_id:"mã nguồn",debt_date:"ngày phát sinh nợ",code:"mã mặt hàng / khách hàng / nhà cung cấp",amount:"số tiền",
    name:"tên",kind:"loại",base_unit:"đơn vị gốc",specification:"quy cách",barcode:"mã vạch",
    yyyy_mm_dd:"năm-tháng-ngày (ví dụ 2027-01-01)",backend:"hệ thống",snapshot:"bản dữ liệu đã lưu",
    hold:"tạm dừng xử lý",id:"mã tham chiếu",dealer:"đại lý",retail:"khách lẻ",serial:"số sê-ri"};
  return String(value??"")
    .replace(/Tiêu đề CSV phải là:/g,"Tên và thứ tự cột phải khớp mẫu CSV; giữ nguyên tên cột trong tệp. Ý nghĩa lần lượt:")
    .replace(/\bdebt_date\s*\(ngày phát sinh nợ\)/g,"ngày phát sinh nợ")
    .replace(/\bsource_id\s*\(mã nguồn công nợ\)/g,"mã nguồn công nợ")
    .replace(/\b(?:source_id|debt_date|code|amount|name|kind|base_unit|specification|barcode|YYYY-MM-DD|backend|snapshot|HOLD|ID|dealer|retail|serial)\b/gi,
    term=>terms[term.toLowerCase().replaceAll("-","_")]);
}
const auditLabels={
  recover_legacy_write_intent:"Khôi phục bản chờ cũ để đối soát",quarantine_write_intent:"Giữ riêng giao dịch để đối soát",review_write_intent:"Xác nhận đối soát giao dịch",write_intent:"Giao dịch đang chờ",
  posted:"Đã ghi",pending_approval:"Chờ Giám đốc duyệt",uncertain:"Chưa xác định",not_posted:"Chưa ghi trên máy này",rejected:"Đã từ chối",
  director:"Giám đốc",accountant:"Kế toán",create:"Tạo mới",create_sale:"Ghi phiếu bán",cancel:"Hủy",replace:"Thay thế",
  request_cancellation:"Yêu cầu hủy / thay thế",approve_cancellation:"Duyệt hủy / thay thế",reject_cancellation:"Từ chối hủy / thay thế",
  close_period:"Khóa kỳ",reopen_period:"Mở lại kỳ",setup_director_pin:"Đặt PIN Giám đốc",change_director_pin:"Đổi PIN Giám đốc",
  failed_director_auth:"Đăng nhập Giám đốc không thành công",invalid_pin:"PIN không đúng",edit_price:"Sửa giá",
  resolve_sync_conflict:"Đối soát chứng từ đồng bộ",pay_sync_refund:"Xác nhận nhận tiền hoàn",
  create_opening_stocktake:"Ghi tồn kho đầu kỳ",create_stocktake_adjustment:"Điều chỉnh sau kiểm kê",restore:"Khôi phục dữ liệu",
  sale:"Phiếu bán",purchase:"Phiếu nhập",customer_payment:"Phiếu thu khách hàng",supplier_payment:"Phiếu trả nhà cung cấp",
  customer_opening_payment:"Phiếu thu nợ đầu kỳ",supplier_opening_payment:"Phiếu trả nợ đầu kỳ",expense:"Chi phí",
  transfer:"Phiếu chuyển kho",return:"Phiếu trả hàng",stocktake:"Phiếu kiểm kê",product:"Mặt hàng",app_user:"Hồ sơ người dùng",
  period:"Kỳ kế toán",database:"Dữ liệu ứng dụng",sync_conflict:"Chứng từ cần đối soát",bank_loan:"Khoản vay ngân hàng",
  confirm_receipt:"Xác nhận nhận hàng",apply_partial_refund_excess:"Ghi trong số dư, hoàn phần thừa",refund_full:"Hoàn toàn bộ",
  ...loanKinds
};
const auditDetailLabels={request_id:"Mã yêu cầu",action:"Thao tác",direct:"Giám đốc thực hiện trực tiếp",from_ts:"Từ thời điểm",
  to_ts:"Đến trước thời điểm",lines:"Số dòng",resolution:"Phương án",applied:"Số tiền ghi sổ",excess:"Số tiền thừa",
  reason:"Lý do",reference:"Số chứng từ",reverses:"Đảo chứng từ",at:"Thời điểm ghi sổ",effective:"Mốc áp dụng",
  base:"Lãi suất năm (%)",extra:"Lãi phạt cộng thêm (%)",total:"Tổng tiền",
  original_archive_attested:"Đã kiểm tra bằng chứng gốc",outcome:"Kết quả đối soát",acknowledge_uncertainty:"Đã xác nhận kết quả chưa xác định"};
function auditDetail(raw) {
  let detail;
  try {detail=JSON.parse(raw);}catch{return userMessage(raw);}
  if(!detail||typeof detail!=="object"||Array.isArray(detail))return "Chưa có diễn giải chi tiết.";
  return Object.entries(detail).map(([key,value],i)=>{
    const label=auditDetailLabels[key]||`Thông tin bổ sung ${i+1}`;
    const text=typeof value==="boolean"?(value?"Có":"Không")
      :["from_ts","to_ts","at","effective"].includes(key)&&Number.isSafeInteger(value)?(value?invoiceDate(value):"Chưa có")
      :["base","extra"].includes(key)&&Number.isSafeInteger(value)?(value/100).toLocaleString("vi-VN")
      :key==="reference"?String(value)
      :["action","resolution","reason","outcome"].includes(key)?(Object.hasOwn(auditLabels,value)?auditLabels[value]:userMessage(value))
      :userMessage(value);
    return `${label}: ${text}`;
  }).join(" · ");
}
function errorText(error) {
  return userMessage(error?.message ?? error ?? "Chưa thực hiện được thao tác.")
    .trim().replace(/^(?:(?:Lỗi|Error)\s*:\s*)+/i, "").trim();
}
function clearStatus() {
  statusEpoch++;
  status.textContent = "";
  status.className = "";
}
function showError(error, epoch = errorEpochs.get(error) ?? statusEpoch) {
  if (epoch !== statusEpoch || activeWrite?.stale || (activeWrite && activeWrite.epoch!==statusEpoch)) return;
  if(activeWrite?.saved){activeWrite.cleanupFailed=true;error=`${activeWrite.saved} Chưa hoàn tất tải lại / dọn biểu mẫu: ${errorText(error)}`;}
  status.textContent = `Lỗi: ${errorText(error)}`;
  status.className = "error";
}
function showMessage(message) { if(activeWrite && (activeWrite.epoch!==statusEpoch || activeWrite.stale))return; status.textContent = message+(activeWrite?.saved?" · "+activeWrite.saved:""); status.className = "success"; }
function warehouseOptions(select, emptyLabel, selected = "") {
  const current = warehouses.find(w => String(w.id) === String(selected));
  select.innerHTML = `<option value="">${esc(emptyLabel)}</option>` + warehouses.filter(w => !w.retired || w.id === current?.id).map(w => `<option value="${w.id}" ${String(w.id)===String(selected)?"selected":""}>${esc(w.code)} · ${esc(w.name)}${w.retired?" · Đã ngừng dùng":""}</option>`).join("");
}
document.querySelector("#sync-now")?.addEventListener("click",async()=>{try{const addr=document.querySelector("#sync-server-addr").value.trim();if(!addr)throw new Error("Hãy nhập địa chỉ và cổng máy chủ trong mạng nội bộ an toàn do người quản lý cung cấp.");localStorage.setItem("wise-sync-addr",addr);const result=await call("sync_now_command",{serverAddr:addr});if(result.conflicts>0){showError(`Có ${result.conflicts} phiếu xung đột cần đối soát với máy chủ; chứng từ được giữ nguyên.`);}else if(result.pending>0){showError(`Đồng bộ chưa hoàn tất: còn ${result.pending} phiếu chưa được máy chủ xác nhận.`);}else{showMessage("Đã đồng bộ với máy chủ.");}await refreshSync();}catch(err){showError(err);try{await refreshSync();}catch{ /* Keep the original sync error visible. */ }}});
async function handleSyncAction(e){const submittedForm=e.currentTarget;const b=e.target;try{
  if(b.dataset.resolvePayment){await call("resolve_sync_conflict",{globalId:b.dataset.resolvePayment,resolution:b.dataset.resolution,documentTime:Math.floor(Date.now()/1000)});showMessage("Đã chọn phương án đối soát; tiền hoàn còn chờ nhận thực tế.");await refreshSync();}
  if(b.dataset.confirmRefund){await call("mark_sync_refund_paid",{globalId:b.dataset.confirmRefund,documentTime:Math.floor(Date.now()/1000)});showMessage("Đã xác nhận nhận tiền hoàn thực tế.");await refreshSync();}
}catch(err){showError(err);}}
for(const id of ["#sync-panel","#sync-debt-panel"])onWrite(document.querySelector(id),"click",handleSyncAction,["resolvePayment","confirmRefund"]);
document.querySelector("#sync-serve")?.addEventListener("click",async()=>{try{const addr=document.querySelector("#sync-server-addr").value.trim();if(!addr)throw new Error("Hãy nhập địa chỉ và cổng máy chủ trong mạng nội bộ an toàn do người quản lý cung cấp.");const bound=await call("start_sync_server",{serverAddr:addr});document.querySelector("#sync-server-addr").value=bound;showMessage(`Máy chủ đồng bộ đang hoạt động tại ${bound}. Cấu hình đã lưu để tự mở lần sau.`);}catch(err){showError(err);}finally{try{await refreshSync();}catch{ /* Preserve the manual-start result. */ }}});
async function refresh() {
  [warehouses, groups, products, suppliers] = await Promise.all([call("list_warehouses"),call("list_groups"),call("list_products"),call("list_suppliers")]);
  document.querySelector("#warehouses").innerHTML = warehouses.map(w => `<article><b>${esc(w.code)} · ${esc(w.name)}</b> ${w.retired?"<span>Đã ngừng</span>":`<button data-edit-warehouse="${w.id}">Sửa</button><button data-retire-warehouse="${w.id}">Ngừng dùng</button>`} ${w.retired?"":`<button class="secondary" data-delete-warehouse="${w.id}">Xóa nếu kho trống</button>`}</article>`).join("");
  document.querySelector("#groups").innerHTML = groups.map(g => `<article>${esc(g.name)} <span>${esc(warehouses.find(w=>w.id===g.default_warehouse_id)?.name ?? "Chưa có kho mặc định")}</span><button data-edit-group="${g.id}">Sửa</button></article>`).join("");
  warehouseOptions(document.querySelector("#group-form [name=defaultWarehouse]"),"Chưa có kho mặc định");
  warehouseOptions(document.querySelector("#product-form [name=defaultWarehouse]"),"Theo nhóm / chưa có");
  document.querySelector("#product-form [name=group]").innerHTML = `<option value="">Chưa phân nhóm</option>` + groups.map(g=>`<option value="${g.id}">${esc(g.name)}</option>`).join("");
  document.querySelector("#unit-form [name=product]").innerHTML = `<option value="">Chọn mặt hàng</option>` + products.map(p=>`<option value="${p.id}">${esc(p.code)} · ${esc(p.name)}</option>`).join("");
  document.querySelector("#purchase-line-form [name=product]").innerHTML = `<option value="">Chọn mặt hàng</option>` + products.filter(p=>!p.retired).map(p=>`<option value="${p.id}">${esc(p.code)} · ${esc(p.name)}</option>`).join("");
  document.querySelector("#purchase-line-form [name=supplier]").innerHTML = `<option value="">Chọn nhà cung cấp</option>` + suppliers.map(s=>`<option value="${s.id}">${esc(s.code)} · ${esc(s.name)}</option>`).join("");
  [customers,productPrices] = await Promise.all([call("list_customers"),call("list_prices")]);
  const customerSelect=document.querySelector("#sale-line-form [name=customer]");customerSelect.innerHTML=customers.map(c=>`<option value="${c.id}">${esc(c.code)} · ${esc(c.name)}${c.kind==="dealer"?" · đại lý":" · lẻ"}</option>`).join("");
  const productSelects=[document.querySelector("#sale-line-form [name=product]"),document.querySelector("#price-form [name=product]")];for(const select of productSelects)select.innerHTML=`<option value="">Chọn mặt hàng</option>`+products.filter(p=>!p.retired).map(p=>`<option value="${p.id}">${esc(p.code)} · ${esc(p.name)}</option>`).join("");
  document.querySelector("#customers").innerHTML=customers.map(c=>`<article>${esc(c.code)} · ${esc(c.name)} · ${c.kind==="dealer"?"Đại lý":"Khách lẻ"}<span class="money">Công nợ: ${c.receivable.toLocaleString("vi-VN")} đ</span></article>`).join("");
  document.querySelector("#sale-line-form [name=tier]").value=customers.find(c=>String(c.id)===customerSelect.value)?.kind==="dealer"?"trade":"retail";
  sales=await call("list_sales");renderSales();
  renderSaleDraft();
  document.querySelector("#suppliers").innerHTML = suppliers.map(s=>`<article>${esc(s.code)} · ${esc(s.name)} <span class="money">Công nợ: ${s.payable.toLocaleString("vi-VN")} đ</span></article>`).join("");
  const purchaseRows = await call("list_purchases");
  document.querySelector("#purchases").innerHTML = purchaseRows.map(p=>`<article>Phiếu #${p.id} · ${p.status==="posted"?"Đã ghi sổ":"Đã hủy"} <span class="money">Tổng ${p.total.toLocaleString("vi-VN")} đ · Đã trả ${p.paid.toLocaleString("vi-VN")} đ</span> ${p.status==="posted"?`<button data-cancel-purchase="${p.id}">Hủy bằng bút toán đảo</button>`:""}</article>`).join("");
  document.querySelector("#customer-payment-form [name=saleId]").innerHTML='<option value="">Chọn hóa đơn gốc</option>'+sales.filter(s=>s.status==="posted"&&s.printed_number).map(s=>`<option value="${s.id}">${esc(s.printed_number)} · ${esc(s.customer_name)} · còn nợ ${money(s.receivable)}</option>`).join("");
  document.querySelector("#supplier-payment-form [name=purchaseId]").innerHTML='<option value="">Chọn phiếu nhập gốc</option>'+purchaseRows.filter(p=>p.status==="posted").map(p=>`<option value="${p.id}">Phiếu nhập #${p.id} · NCC ${esc(suppliers.find(s=>s.id===p.supplier_id)?.name||"chưa có tên")}</option>`).join("");
  const productOptions=`<option value="">Chọn mặt hàng</option>`+products.filter(p=>!p.retired).map(p=>`<option value="${p.id}">${esc(p.code)} · ${esc(p.name)}</option>`).join("");
  for(const id of ["#transfer-form [name=product]","#return-form [name=product]","#serial-intake-form [name=product]"])document.querySelector(id).innerHTML=productOptions;
  for(const id of ["#transfer-form [name=source]","#transfer-form [name=receiving]","#return-form [name=warehouse]","#serial-intake-form [name=warehouse]"])warehouseOptions(document.querySelector(id),"Chọn kho");
  for(const id of ["#return-form [name=customer]","#serial-sale-form [name=customer]"])document.querySelector(id).innerHTML=`<option value="">${id.includes("return")?"Khách (nếu có)":"Chọn khách"}</option>`+customers.map(c=>`<option value="${c.id}">${esc(c.code)} · ${esc(c.name)}</option>`).join("");
  const transfers=await call("list_transfers");document.querySelector("#transfers").innerHTML=transfers.map(t=>`<article>Phiếu chuyển #${t.id} · ${t.status==="awaiting_receipt"?"Đang chuyển / chờ kho nhận":t.status==="received"?"Đã nhận":"Đã hủy"} <span class="money">Phí ${t.freight.toLocaleString("vi-VN")} đ</span>${t.lines.map(l=>`<div>${esc(products.find(p=>p.id===l.product_id)?.code??"")} · ${(l.quantity_milli/1000).toLocaleString("vi-VN")} · ${esc(warehouses.find(w=>w.id===l.source_warehouse_id)?.name??"")} → ${esc(warehouses.find(w=>w.id===l.receiving_warehouse_id)?.name??"")}</div>`).join("")}${t.status==="awaiting_receipt"?`<button data-confirm-transfer="${t.id}">Kho nhận xác nhận</button><button class="secondary" data-cancel-transfer="${t.id}">Hủy bằng bút toán đảo</button>`:""}</article>`).join("");
  document.querySelector("#products").innerHTML = products.map(p=>`<article><b>${esc(p.code)} · ${esc(p.name)}</b> <span>${esc(p.specification)}${p.barcode?` · ${esc(p.barcode)}`:""}${p.retired?" · Đã ngừng":""}</span> <button data-edit-product="${p.id}">Sửa</button><button data-units="${p.id}">Đơn vị</button> ${p.retired?`<button data-restore-product="${p.id}">Dùng lại</button>`:`<button data-retire-product="${p.id}">Ngừng dùng</button>`}</article>`).join("");
  await refreshSync();
}
function parseMilli(text) {
  const value=String(text??"").trim().replace(",",".");
  if(!/^\d+(?:\.\d{1,3})?$/.test(value)) throw new Error("Số lượng cần tối đa 3 chữ số thập phân.");
  const [whole,frac=""]=value.split(".");
  const n=BigInt(whole)*1000n+BigInt((frac+"000").slice(0,3));
  if(n>BigInt(Number.MAX_SAFE_INTEGER)) throw new Error("Số lượng quá lớn.");
  return Number(n);
}
document.querySelectorAll("[data-role]").forEach(button => button.addEventListener("click",()=>{localStorage.setItem("wise-role",button.dataset.role);showRole(button.dataset.role);}));
document.querySelector("#change-role").addEventListener("click",showRolePicker);
document.querySelector("#role-back").addEventListener("click",showRolePicker);
onWrite(document.querySelector("#warehouse-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("save_warehouse",{code:f.get("code"),name:f.get("name"),id:f.get("id")?Number(f.get("id")):null});submittedForm.reset();showMessage("Đã lưu kho.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#group-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("save_group",{name:f.get("name"),defaultWarehouseId:f.get("defaultWarehouse")?Number(f.get("defaultWarehouse")):null,id:f.get("id")?Number(f.get("id")):null});submittedForm.reset();showMessage("Đã lưu nhóm hàng.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#product-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("save_product",{id:f.get("id")?Number(f.get("id")):null,code:f.get("code"),name:f.get("name"),baseUnit:f.get("baseUnit"),specification:f.get("specification"),barcode:f.get("barcode")||null,groupId:f.get("group")?Number(f.get("group")):null,defaultWarehouseId:f.get("defaultWarehouse")?Number(f.get("defaultWarehouse")):null});submittedForm.reset();submittedForm.elements.baseUnit.disabled=false;showMessage("Đã lưu mặt hàng và đơn vị gốc.");await refresh();}catch(err){showError(err);}});
document.querySelector("#product-form").addEventListener("reset",e=>{e.currentTarget.elements.baseUnit.disabled=false;});
onWrite(document.querySelector("#unit-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("add_unit",{productId:Number(f.get("product")),name:f.get("name"),numerator:Number(f.get("numerator")),denominator:Number(f.get("denominator"))});showMessage("Đã thêm đơn vị quy đổi.");await loadUnits(Number(f.get("product")));}catch(err){showError(err);}});
onWrite(document.querySelector("#supplier-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("save_supplier",{code:f.get("code"),name:f.get("name"),id:null});submittedForm.reset();showMessage("Đã lưu nhà cung cấp.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#transfer-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm),freight=Number(f.get("freight"));if(!Number.isSafeInteger(freight)||freight<0)throw new Error("Phí chuyển phải là số nguyên đồng không âm.");await call("create_transfer",{documentTime:Math.floor(Date.now()/1000),freight,lines:[{product_id:Number(f.get("product")),source_warehouse_id:Number(f.get("source")),receiving_warehouse_id:Number(f.get("receiving")),quantity_milli:parseMilli(f.get("quantity"))}]});submittedForm.reset();showMessage("Đã ghi phiếu xuất chuyển; hàng đang chuyển chờ kho nhận xác nhận.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#return-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm),saleLine=String(f.get("saleLine")).trim();await call("create_return",{documentTime:Math.floor(Date.now()/1000),customerId:f.get("customer")?Number(f.get("customer")):null,kind:f.get("kind"),lines:[{product_id:Number(f.get("product")),warehouse_id:Number(f.get("warehouse")),quantity_milli:parseMilli(f.get("quantity")),original_sale_line_id:saleLine?Number(saleLine):null,damaged:f.get("damaged")==="on"}]});submittedForm.reset();showMessage("Đã ghi phiếu trả; hàng hỏng vào kho riêng không bán.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#serial-intake-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("register_warranty_serial",{serial:f.get("serial"),productId:Number(f.get("product")),warehouseId:Number(f.get("warehouse")),documentTime:Math.floor(Date.now()/1000)});submittedForm.reset();showMessage("Đã ghi số sê-ri nhập kho.");}catch(err){showError(err);}});
onWrite(document.querySelector("#serial-sale-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm),sale=sales.find(x=>x.id===Number(f.get("saleId")));if(!sale)throw new Error("Không tìm thấy phiếu bán.");await call("sell_warranty_serial",{serial:f.get("serial"),saleId:sale.id,customerId:Number(f.get("customer")),saleTime:sale.document_time});submittedForm.reset();showMessage("Đã gắn số sê-ri với phiếu bán.");}catch(err){showError(err);}});
document.querySelector("#serial-lookup-form").addEventListener("submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm),s=await call("lookup_warranty_serial",{serial:f.get("serial")});document.querySelector("#serial-result").innerHTML=s?`<article>${esc(s.serial)} · ${esc(s.product_code)} · ${esc(({available:"Có thể bán",sold:"Đã bán",returned:"Đã trả lại",cancelled:"Đã hủy"})[s.status]||"Chưa xác định trạng thái")} · ${s.sale_id?`Phiếu bán #${s.sale_id} · ${esc(s.customer_name)} · ${new Date(s.sale_time*1000).toLocaleString("vi-VN")}`:"Chưa bán"}</article>`:"<article>Không tìm thấy số sê-ri.</article>";}catch(err){showError(err);}});
onWrite(document,"click",async e=>{const submittedForm=e.currentTarget;const b=e.target;try{if(b.dataset.confirmTransfer){await call("confirm_transfer_receipt",{id:Number(b.dataset.confirmTransfer),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã xác nhận nhận hàng; xác nhận đang chờ đồng bộ.");await refresh();}if(b.dataset.cancelTransfer){await call("cancel_transfer",{id:Number(b.dataset.cancelTransfer),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu chuyển bằng bút toán đảo.");await refresh();}}catch(err){showError(err);}},["confirmTransfer", "cancelTransfer"]);
async function loadUnits(id){const rows=await call("list_units",{productId:id});document.querySelector("#units").innerHTML=rows.map(u=>`<article>${esc(u.name)} · ${u.numerator}/${u.denominator} đơn vị gốc ${u.is_base?"· Đơn vị gốc":""}</article>`).join("");}
document.querySelector("#unit-form [name=product]").addEventListener("change",e=>e.target.value?loadUnits(Number(e.target.value)).catch(showError):document.querySelector("#units").replaceChildren());
document.querySelector("#purchase-line-form [name=product]").addEventListener("change",async e=>{const submittedForm=e.currentTarget;try{const form=submittedForm.form,id=Number(e.target.value);if(!id){form.elements.unit.innerHTML="<option value=''>Đơn vị nhập</option>";return;}const [units,defaultWarehouse]=await Promise.all([call("list_units",{productId:id}),call("resolve_product_warehouse",{productId:id})]);form.elements.unit.innerHTML=units.map(u=>`<option value="${u.id}" data-n="${u.numerator}" data-d="${u.denominator}">${esc(u.name)} · ${u.numerator}/${u.denominator}</option>`).join("");warehouseOptions(form.elements.warehouse,"Chọn kho",defaultWarehouse??"");}catch(err){showError(err);}});
document.querySelector("#add-purchase-line").addEventListener("click",()=>{try{const f=document.querySelector("#purchase-line-form"),u=f.elements.unit.selectedOptions[0],paid=parseMilli(f.elements.paidQuantity.value),free=parseMilli(f.elements.freeQuantity.value||"0"),n=Number(u.dataset.n),d=Number(u.dataset.d);const toBase=q=>{const numerator=BigInt(q)*BigInt(n);if(numerator%BigInt(d)!==0n)throw new Error("Quy đổi không chính xác tới 0,001 đơn vị gốc.");const out=numerator/BigInt(d);if(out>BigInt(Number.MAX_SAFE_INTEGER))throw new Error("Số lượng quá lớn.");return Number(out);};const goodsValue=Number(rawDong(f.elements.goodsValue.value));if(!Number.isSafeInteger(goodsValue)||goodsValue<0)throw new Error("Tiền hàng phải là số nguyên đồng không âm.");if(paid<=0)throw new Error("Số lượng mua phải lớn hơn 0.");const product=products.find(p=>p.id===Number(f.elements.product.value));purchaseDraft.push({product_id:product.id,warehouse_id:Number(f.elements.warehouse.value),paid_quantity:toBase(paid),free_quantity:toBase(free),goods_value:goodsValue,value_weight:goodsValue,label:`${product.code} · mua ${f.elements.paidQuantity.value}, tặng ${f.elements.freeQuantity.value||"0"}`});renderPurchaseDraft();}catch(err){showError(err);}});
function renderPurchaseDraft(){draftRevision++;document.querySelector("#purchase-draft").innerHTML=purchaseDraft.map((l,i)=>`<article>${esc(l.label)} · ${esc(warehouses.find(w=>w.id===l.warehouse_id)?.name??"")} <span class="money">${l.goods_value.toLocaleString("vi-VN")} đ</span> <button class="secondary" data-remove-purchase-line="${i}">Bỏ dòng</button></article>`).join("");}
onWrite(document.querySelector("#purchase-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{if(!purchaseDraft.length)throw new Error("Thêm ít nhất một dòng hàng.");const f=new FormData(submittedForm),number=name=>{const n=Number(f.get(name));if(!Number.isSafeInteger(n)||n<0)throw new Error("Các khoản tiền phải là số nguyên đồng không âm.");return n;};await call("create_purchase",{supplierId:Number(document.querySelector("#purchase-line-form [name=supplier]").value),documentTime:Math.floor(Date.now()/1000),basis:f.get("basis"),freight:number("freight"),discount:number("discount"),paid:number("paid"),lines:purchaseDraft.map(({label,...line})=>line)});purchaseDraft=[];renderPurchaseDraft();showMessage("Đã ghi phiếu nhập, cập nhật tồn kho và công nợ nhà cung cấp.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#customer-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm);await call("save_customer",{id:null,code:f.get("code"),name:f.get("name"),kind:f.get("kind")});submittedForm.reset();showMessage("Đã lưu khách hàng.");await refresh();}catch(err){showError(err);}});
onWrite(document.querySelector("#price-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{const f=new FormData(submittedForm),money=n=>{const v=Number(f.get(n));if(!Number.isSafeInteger(v)||v<0)throw new Error("Giá phải là số nguyên đồng không âm.");return v;};await call("set_product_prices",{productId:Number(f.get("product")),retail:money("retail"),trade:money("trade"),project:money("project")});productPrices=await call("list_prices");fillTierPrice();showMessage("Đã lưu ba bậc giá.");}catch(err){showError(err);}});
document.querySelector("#price-form [name=product]").addEventListener("change",e=>{const p=productPrices.find(x=>x.product_id===Number(e.target.value)),f=e.currentTarget.form;if(p){f.elements.retail.value=groupDong(p.retail);f.elements.trade.value=groupDong(p.trade);f.elements.project.value=groupDong(p.project);}else{f.elements.retail.value="";f.elements.trade.value="";f.elements.project.value="";}});
document.querySelector("#sale-line-form [name=customer]").addEventListener("change",e=>{const c=customers.find(x=>String(x.id)===e.target.value);document.querySelector("#sale-line-form [name=tier]").value=c?.kind==="dealer"?"trade":"retail";fillTierPrice();});
document.querySelector("#sale-line-form [name=tier]").addEventListener("change",()=>{const f=document.querySelector("#sale-line-form");if(f.elements.product.value)fillTierPrice();});
document.querySelector("#sale-line-form [name=product]").addEventListener("change",async e=>{const submittedForm=e.currentTarget;try{const f=submittedForm.form,id=Number(e.target.value);if(!id)return;const [units,defaultWarehouse]=await Promise.all([call("list_units",{productId:id}),call("resolve_product_warehouse",{productId:id})]);f.elements.unit.innerHTML=units.map(u=>`<option value="${u.id}" data-n="${u.numerator}" data-d="${u.denominator}">${esc(u.name)} · ${u.numerator}/${u.denominator}</option>`).join("");warehouseOptions(f.elements.warehouse,"Chọn kho",defaultWarehouse??"");fillTierPrice();}catch(err){showError(err);}});
function fillTierPrice(){const f=document.querySelector("#sale-line-form"),p=productPrices.find(x=>x.product_id===Number(f.elements.product.value));f.elements.unitPrice.value=groupDong(p?.[f.elements.tier.value]??"");}
document.querySelector("#add-sale-line").addEventListener("click",()=>{try{const f=document.querySelector("#sale-line-form"),u=f.elements.unit.selectedOptions[0],qty=parseMilli(f.elements.quantity.value),base=toBaseSale(qty,Number(u.dataset.n),Number(u.dataset.d)),price=Number(rawDong(f.elements.unitPrice.value));if(!Number.isSafeInteger(price)||price<0)throw new Error("Đơn giá phải là số nguyên đồng không âm.");if(!f.elements.warehouse.value)throw new Error("Chọn kho xuất cho dòng hàng.");const product=products.find(p=>p.id===Number(f.elements.product.value));saleDraft.push({product_id:product.id,warehouse_id:Number(f.elements.warehouse.value),unit_id:Number(u.value),quantity_milli:qty,base_quantity:base,unit_price:price,label:`${product.code} · ${f.elements.quantity.value} ${u.textContent.split("·")[0].trim()}`,warehouse_name:warehouses.find(w=>w.id===Number(f.elements.warehouse.value))?.name});renderSaleDraft();}catch(err){showError(err);}});
function toBaseSale(q,n,d){const x=BigInt(q)*BigInt(n);if(x%BigInt(d))throw new Error("Quy đổi không chính xác tới 0,001 đơn vị gốc.");const result=x/BigInt(d);if(result>BigInt(Number.MAX_SAFE_INTEGER))throw new Error("Số lượng quá lớn.");return Number(result);}
function renderSaleDraft(){draftRevision++;document.querySelector("#sale-draft").innerHTML=saleDraft.map((l,i)=>`<article>${esc(l.label)} · kho ${esc(l.warehouse_name)} <span class="money">${l.unit_price.toLocaleString("vi-VN")} đ/đv gốc</span> <button class="secondary" data-remove-sale-line="${i}">Bỏ dòng</button></article>`).join("");}
onWrite(document.querySelector("#sale-form"),"submit",async e=>{const submittedForm=e.currentTarget;e.preventDefault();try{if(!saleDraft.length)throw new Error("Thêm ít nhất một dòng bán.");const formData=new FormData(submittedForm),paid=Number(formData.get("paid")),discount=Number(formData.get("discount"));if(!Number.isSafeInteger(paid)||paid<0||!Number.isSafeInteger(discount)||discount<0)throw new Error("Chiết khấu và đã trả phải là số nguyên đồng không âm.");const f=document.querySelector("#sale-line-form");const payload={customerId:Number(f.elements.customer.value),tier:f.elements.tier.value,documentTime:Math.floor(Date.now()/1000),discount,paid,lines:saleDraft.map(({label,base_quantity,warehouse_name,...line})=>line)};if(editingSaleId!==null){await call("replace_sale",{saleId:editingSaleId,...payload});editingSaleId=null;document.querySelector("#sale-submit").textContent="Ghi phiếu bán";document.querySelector("#cancel-sale-edit").hidden=true;showMessage("Đã đảo phiếu cũ và ghi phiếu bán thay thế.");}else{await call("create_sale",payload);showMessage("Đã ghi phiếu bán, cập nhật tồn kho và công nợ.");}saleDraft=[];renderSaleDraft();await refresh();}catch(err){showError(err);}});
document.querySelector("#cancel-sale-edit").addEventListener("click",()=>{editingSaleId=null;saleDraft=[];renderSaleDraft();document.querySelector("#sale-submit").textContent="Ghi phiếu bán";document.querySelector("#cancel-sale-edit").hidden=true;document.querySelector("#sale-form").reset();});
document.querySelector("#product-search").addEventListener("input",async e=>{const submittedForm=e.currentTarget;try{const rows=await call("search_products",{query:e.target.value});document.querySelector("#search-results").innerHTML=rows.map(r=>`<article>${r.barcode_exact?"<b>Mã vạch chính xác · </b>":""}${esc(r.product.code)} · ${esc(r.product.name)} · ${esc(r.product.specification)}<button data-add-sale="${r.product.id}">Thêm vào phiếu bán</button></article>`).join("");}catch(err){showError(err);}});
onWrite(document,"click",async e=>{const submittedForm=e.currentTarget;try{const b=e.target;if(b.dataset.removePurchaseLine!==undefined){purchaseDraft.splice(Number(b.dataset.removePurchaseLine),1);renderPurchaseDraft();}if(b.dataset.removeSaleLine!==undefined){saleDraft.splice(Number(b.dataset.removeSaleLine),1);renderSaleDraft();}if(b.dataset.editSale){const sale=(await call("list_sales")).find(x=>x.id===Number(b.dataset.editSale));if(sale){openPane("sales","Lập phiếu");editingSaleId=sale.id;const f=document.querySelector("#sale-line-form"),form=document.querySelector("#sale-form");f.elements.customer.value=sale.customer_id;f.elements.tier.value=sale.tier;form.elements.paid.value=groupDong(sale.paid);form.elements.discount.value=groupDong(sale.discount);saleDraft=sale.lines.map(l=>({product_id:l.product_id,warehouse_id:l.warehouse_id,unit_id:l.unit_id,quantity_milli:l.quantity_milli,unit_price:l.unit_price,label:`${l.product_code} · ${(l.quantity_milli/1000).toLocaleString("vi-VN",{maximumFractionDigits:3})} ${l.unit_name}`,warehouse_name:l.warehouse_name}));renderSaleDraft();document.querySelector("#sale-submit").textContent="Ghi bản sửa";document.querySelector("#cancel-sale-edit").hidden=false;document.querySelector("#sales-section").scrollIntoView({behavior:"smooth"});}}if(b.dataset.cancelSale){await call("cancel_sale",{id:Number(b.dataset.cancelSale),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu bán bằng bút toán đảo.");await refresh();}if(b.dataset.printSale){sales=await call("list_sales");const sale=sales.find(x=>x.id===Number(b.dataset.printSale));if(sale)printInvoice(sale,b.dataset.paper||"A4");}if(b.dataset.addSale){showModule("sales","Lập phiếu");const p=products.find(x=>x.id===Number(b.dataset.addSale));document.querySelector("#sale-line-form [name=product]").value=p.id;document.querySelector("#sale-line-form [name=product]").dispatchEvent(new Event("change"));document.querySelector("#sales-section").scrollIntoView({behavior:"smooth"});}if(b.dataset.cancelPurchase){await call("cancel_purchase",{id:Number(b.dataset.cancelPurchase),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu bằng bút toán đảo; lịch sử gốc được giữ nguyên.");await refresh();}if(b.dataset.editWarehouse){const w=warehouses.find(x=>x.id===Number(b.dataset.editWarehouse));const f=document.querySelector("#warehouse-form");f.elements.id.value=w.id;f.elements.code.value=w.code;f.elements.name.value=w.name;}if(b.dataset.editGroup){const g=groups.find(x=>x.id===Number(b.dataset.editGroup));const f=document.querySelector("#group-form");f.elements.id.value=g.id;f.elements.name.value=g.name;warehouseOptions(f.elements.defaultWarehouse,"Chưa có kho mặc định",g.default_warehouse_id??"");}if(b.dataset.editProduct){const p=products.find(x=>x.id===Number(b.dataset.editProduct));const f=document.querySelector("#product-form");f.elements.id.value=p.id;f.elements.code.value=p.code;f.elements.name.value=p.name;f.elements.baseUnit.value="Đơn vị gốc đã giữ nguyên";f.elements.baseUnit.disabled=true;f.elements.specification.value=p.specification;f.elements.barcode.value=p.barcode??"";f.elements.group.value=p.group_id??"";warehouseOptions(f.elements.defaultWarehouse,"Theo nhóm / chưa có",p.default_warehouse_id??"");}if(b.dataset.retireWarehouse){await call("retire_warehouse",{id:Number(b.dataset.retireWarehouse),retired:true});await refresh();}if(b.dataset.deleteWarehouse){await call("delete_warehouse",{id:Number(b.dataset.deleteWarehouse)});await refresh();}if(b.dataset.retireProduct||b.dataset.restoreProduct){await call("retire_product",{id:Number(b.dataset.retireProduct||b.dataset.restoreProduct),retired:Boolean(b.dataset.retireProduct)});await refresh();}if(b.dataset.units){openPane("inventory","Quy đổi");const select=document.querySelector("#unit-form [name=product]");select.value=b.dataset.units;await loadUnits(Number(b.dataset.units));}}catch(err){showError(err);}},["removePurchaseLine", "removeSaleLine", "editSale", "cancelSale", "printSale", "paper", "addSale", "cancelPurchase", "editWarehouse", "editGroup", "editProduct", "retireWarehouse", "deleteWarehouse", "retireProduct", "restoreProduct", "units"]);
const money = value => BigInt(value).toLocaleString("vi-VN") + " đ";
function amountInWords(value) {
  let n=BigInt(value);if(n===0n)return "Không đồng";
  const digits=["không","một","hai","ba","bốn","năm","sáu","bảy","tám","chín"];
  function group(v,full){const h=Math.floor(v/100),t=Math.floor(v%100/10),u=v%10;let a=[];if(h||full)a.push(digits[h],"trăm");if(t>1)a.push(digits[t],"mươi");else if(t===1)a.push("mười");else if(u&&(h||full))a.push("lẻ");if(u)a.push(u===1&&t>1?"mốt":u===5&&t>0?"lăm":digits[u]);return a.join(" ");}
  const parts=[];let i=0;while(n){const v=Number(n%1000n);if(v){const scale=["","nghìn","triệu"][i%3]+(i>=3?" tỷ".repeat(Math.floor(i/3)):"");parts.unshift(group(v,n>=1000n)+" "+scale.trim());}n/=1000n;i++;}
  const text=parts.join(" ").trim();return text[0].toUpperCase()+text.slice(1)+" đồng";
}
function renderSerialSales(){document.querySelector("#serial-sale-form [name=saleId]").innerHTML='<option value="">Chọn hóa đơn theo mã BH</option>'+sales.filter(s=>s.status==="posted"&&s.printed_number).map(s=>`<option value="${s.id}">${esc(s.printed_number)}</option>`).join("");}
function renderSales(){
  renderSerialSales();
  const query=document.querySelector("#invoice-search").value.trim().toUpperCase();
  const rows=sales.filter(s=>(s.printed_number||"").toUpperCase().includes(query));
  document.querySelector("#sales").innerHTML=rows.length?rows.map(s=>`<article class="sale-card"><b>${esc(s.printed_number||"Thiếu mã in gốc")}</b> · ${esc(s.customer_name)} · ${invoiceDate(s.document_time)} · ${s.status==="posted"?"Đã ghi sổ":"ĐÃ HỦY"}<span class="money">Tổng ${money(s.total)} · Đã trả ngay lúc bán ${money(s.paid)} · Còn nợ lúc bán ${money(s.original_receivable??BigInt(s.total)-BigInt(s.paid))}</span><span>Đối soát công nợ cục bộ: còn nợ hiện tại ${money(s.receivable)}. Số liệu máy trạm có thể còn tạm tính.</span>${s.lines.map(l=>`<div>${esc(l.product_name)} · ${(l.quantity_milli/1000).toLocaleString("vi-VN",{maximumFractionDigits:3})} ${esc(l.unit_name)} · Kho ${esc(l.warehouse_name)}${l.below_cost?'<strong class="warning"> · Dưới giá vốn</strong>':""}${l.negative_stock?'<strong class="warning"> · Tồn âm</strong>':""}</div>`).join("")}<button data-print-sale="${s.id}" data-paper="A4">Xem trước / in lại A4</button><button data-print-sale="${s.id}" data-paper="A5">Xem trước / in lại A5</button>${s.status==="posted"?`<button data-edit-sale="${s.id}">Sửa phiếu bằng bút toán đảo</button><button class="secondary" data-cancel-sale="${s.id}">Hủy bằng bút toán đảo</button>`:""}</article>`).join(""):"Không tìm thấy hóa đơn trên máy này. Có thể tra cứu hóa đơn đã đồng bộ tại máy chủ.";
}
// Older UI documents used milliseconds; current core documents use Unix seconds.
function invoiceDate(time){return new Date(Math.abs(time)>100000000000?time:time*1000).toLocaleString("vi-VN");}
function invoiceHtml(sale,paper){
  if(!sale.printed_number)throw new Error("Phiếu cũ thiếu mã in gốc. Cần đối soát chứng từ; không tự cấp số khi in lại.");
  paper=paper==="A5"?"A5":"A4";
  const store=localStorage.getItem("wise-store-name")||"Tên cửa hàng (chưa cấu hình)";
  const footer=localStorage.getItem("wise-store-footer")||"";
  const rows=sale.lines.map(l=>`<tr><td>${esc(l.product_name)}<small>${esc(l.product_code)} · Kho xuất: ${esc(l.warehouse_name)}</small>${l.negative_stock?"<small>Tồn âm · giá vốn tạm tính</small>":""}${l.below_cost?"<small>Bán dưới giá vốn</small>":""}</td><td>${(l.quantity_milli/1000).toLocaleString("vi-VN",{maximumFractionDigits:3})} ${esc(l.unit_name)}</td><td class="num">${money(l.unit_price)} / ${esc(l.price_unit_name||"đơn vị gốc (chưa có tên)")}</td><td class="num">${money(l.line_total)}</td></tr>`).join("");
  return `<!doctype html><html lang="vi"><head><meta charset="utf-8"><title>Hóa đơn ${esc(sale.printed_number)}</title><style>
  @page{size:${paper};margin:${paper==="A5"?"8mm":"14mm"}}*{box-sizing:border-box}body{font:${paper==="A5"?"11":"14"}px Arial,sans-serif;color:#23413e;background:#fbf8ef;margin:0;padding:12px;print-color-adjust:exact;-webkit-print-color-adjust:exact}h1{font-size:2.8em;color:#005B58;margin:0}header{border-bottom:3px solid #005B58;padding-bottom:14px}small{display:block;font-size:.85em;margin-top:5px}.parties,.sign{display:flex;justify-content:space-between;gap:20px;margin:20px 0}.parties>div{flex:1}table{width:100%;border-collapse:collapse;table-layout:fixed}th{background:#005B58;color:white;text-align:left}th:first-child{width:38%}th,td{padding:8px 5px;overflow-wrap:anywhere;border-bottom:1px solid #b9ceca}thead{display:table-header-group}tr{break-inside:avoid}.num{text-align:right}.totals{margin:16px 0 16px auto;max-width:360px}.totals p,.reconciliation p{display:flex;justify-content:space-between;gap:10px}.total{font-size:1.5em;color:#005B58;font-weight:bold}.cancelled{border:4px solid #a32222;color:#a32222;font-size:2em;font-weight:bold;text-align:center;padding:12px;margin:12px 0}.reconciliation{border:1px dashed #005B58;padding:12px;break-inside:avoid}.sign{margin-top:24px;break-inside:avoid}.sign>div{width:45%;text-align:center;padding-bottom:50px}footer{border-top:1px solid #005B58;padding:12px 0;white-space:pre-wrap}h2{font-size:1.1em}p{margin:.5em 0}h2{margin:.4em 0 .6em}.parties{margin:14px 0}.sign>div{padding-bottom:35px}body{max-width:${paper==="A5"?"148mm":"210mm"};margin:auto}
  </style></head><body><header><h1>HOÁ ĐƠN</h1><b>${esc(sale.printed_number)}</b><p>Ngày bán: ${invoiceDate(sale.document_time)}</p></header>${sale.status==="cancelled"?'<div class="cancelled">ĐÃ HỦY</div>':""}<div class="parties"><div><h2>Hoá đơn cho</h2>${esc(sale.customer_name)}</div><div><h2>Thanh toán cho</h2>${esc(store)}</div></div><table><thead><tr><th>Mô tả</th><th>Số lượng</th><th>Đơn giá</th><th>Thành tiền</th></tr></thead><tbody>${rows}</tbody></table><section class="totals"><h2>Hóa đơn gốc · tại thời điểm bán</h2><p>Tạm tính <span>${money(sale.subtotal)}</span></p><p>Chiết khấu <span>${money(sale.discount)}</span></p><p class="total">Tổng cộng <span>${money(sale.total)}</span></p><p>Đã trả ngay lúc bán <span>${money(sale.paid)}</span></p><p>Còn nợ lúc bán <b>${money(sale.original_receivable??BigInt(sale.total)-BigInt(sale.paid))}</b></p></section><p>Bằng chữ: ${esc(amountInWords(sale.total))}</p><section class="reconciliation"><h2>Đối soát công nợ · ${sale.invoice_scope==="server"?"máy chủ":"cục bộ / máy trạm"}</h2><p>Thu thêm sau bán (ròng) <span>${money(sale.payment_net??0)}</span></p><p>Còn nợ hiện tại <b>${money(sale.receivable)}</b></p><small>${sale.status==="cancelled"?"Phiếu đã hủy; số liệu gốc chỉ để tra cứu lịch sử.":"Đối soát tại thời điểm xem lại; có thể còn tạm tính nếu chưa đồng bộ đủ. Không thay đổi hóa đơn gốc."} Các điều chỉnh, trả hàng và phiếu thu đảo có thể thay đổi công nợ hiện tại.</small></section><div class="sign"><div>Người mua hàng<small>(Ký, ghi rõ họ tên)</small></div><div>Người bán hàng<small>(Ký, ghi rõ họ tên)</small></div></div><footer>${esc(footer)}</footer></body></html>`;
}
let previewSale=null;
function printInvoice(sale,paper="A4"){
  const html=invoiceHtml(sale,paper);previewSale=sale;
  document.querySelector("#invoice-paper").value=paper;
  document.querySelector("#invoice-preview").srcdoc=html;
  document.querySelector("#invoice-preview-panel").hidden=false;
  document.querySelector("#invoice-preview-panel").scrollIntoView({behavior:"smooth"});
}
document.querySelector("#invoice-search").addEventListener("input",renderSales);
document.querySelector("#invoice-reload").addEventListener("click",async()=>{try{sales=await call("list_sales");renderSales();}catch(err){showError(err);}});
document.querySelector("#invoice-paper").addEventListener("change",e=>{if(previewSale)printInvoice(previewSale,e.target.value);});
document.querySelector("#invoice-print").addEventListener("click",()=>{const frame=document.querySelector("#invoice-preview");frame.contentWindow.focus();frame.contentWindow.print();});
document.querySelector("#invoice-close").addEventListener("click",()=>{document.querySelector("#invoice-preview-panel").hidden=true;});
document.querySelector("#period-refresh").addEventListener("click",async()=>{try{
  const s=await call("period_status");
  const label=s.source==="server_cache"?`Máy chủ quản lý khóa kỳ · bản sao trên máy trạm · cập nhật ${s.snapshot_at?invoiceDate(s.snapshot_at):"chưa nhận đủ dữ liệu từ máy chủ"}. Máy trạm không được đóng/mở kỳ.`:"Trạng thái khóa kỳ tại máy chủ / máy độc lập.";
  document.querySelector("#period-list").innerHTML=`<p>${esc(label)}</p>`+s.periods.map(p=>`<article>${esc(p.period_key)} · ${p.status==="closed"?"Đã khóa":"Đang mở"} · Từ ${invoiceDate(p.from_ts)} đến trước ${invoiceDate(p.to_ts)}</article>`).join("")+(s.periods.length?"":"<p>Chưa có kỳ nào được ghi nhận trong dữ liệu này.</p>");
}catch(err){showError(err);}});
const unsupportedCsv="WISE chưa hỗ trợ Excel (.xlsx). Xuất thành CSV UTF-8 rồi chọn lại.";
function validateCsvText(text){
  if(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\ufffd]/u.test(text))throw Error("Tệp chứa nội dung không hợp lệ. "+unsupportedCsv);
  const csv=text.replace(/^\ufeff/,"");
  if(!csv.trim())throw Error("Tệp CSV trống. Hãy chọn tệp có hàng tên cột và nội dung cần kiểm tra.");
  return csv;
}
async function readCsvFile(file){
  if(!/\.csv$/i.test(file.name||""))throw Error(unsupportedCsv);
  const bytes=new Uint8Array(await file.arrayBuffer());
  if(bytes[0]===0x50 && bytes[1]===0x4b && [3,5,7].includes(bytes[2]) && [4,6,8].includes(bytes[3]))throw Error(unsupportedCsv);
  let text;try{text=new TextDecoder("utf-8",{fatal:true}).decode(bytes);}catch{throw Error("Tệp có mã hóa hỏng. "+unsupportedCsv);}
  return validateCsvText(text);
}
const importTemplates={products:["Mặt hàng","mat-hang","code,name,base_unit"],customers:["Khách hàng","khach-hang","code,name,kind"],suppliers:["Nhà cung cấp","nha-cung-cap","code,name"],customer_debts:["Nợ khách hàng","no-khach-hang","source_id,code,amount,debt_date"],supplier_debts:["Nợ nhà cung cấp","no-nha-cung-cap","source_id,code,amount,debt_date"]};
function csvTemplate(kind){const template=importTemplates[kind];if(!template)throw Error("Chọn loại dữ liệu cần nhập trước khi tải mẫu.");return template[2]+"\r\n";}
document.querySelector("#import-template").addEventListener("click",()=>{
  const kind=document.querySelector("#import-form [name=kind]").value;
  const url=URL.createObjectURL(new Blob([csvTemplate(kind)],{type:"text/csv;charset=utf-8"}));
  const link=document.createElement("a");link.href=url;link.download="wise-mau-"+importTemplates[kind][1]+".csv";link.click();
  setTimeout(()=>URL.revokeObjectURL(url),0);
});
let reviewedImport=null, importRevision=0, importFileRead=0, importFirstResult=null, importInvalidSelection=false;
function invalidateImport(event) {
  // The chooser owns both native file events. A bubbling form listener must
  // never invalidate the revision captured by that same asynchronous read.
  if(event?.target?.matches?.("#import-file"))return;
  if(event?.target?.matches?.("textarea[name=csv],select[name=kind]")){
    importFileRead++; // A manual edit or kind change cancels every older read.
    importInvalidSelection=false;document.querySelector("#import-preview").disabled=false;
    document.querySelector("#import-file").value="";
    document.querySelector("#import-filename").textContent="Nội dung đang nhập trực tiếp; hãy xem trước lại trước khi ghi.";
  }
  importRevision++;
  importFirstResult=null;
  document.querySelector("#import-first-result").innerHTML="";
  reviewedImport=null;
  document.querySelector("#import-retry").disabled=true;
  document.querySelector("#import-result").innerHTML="";
}
document.querySelector("#import-form").addEventListener("input",invalidateImport);
document.querySelector("#import-form").addEventListener("change",invalidateImport);
document.querySelector("#import-file").addEventListener("change",async event=>{const submittedForm=event.currentTarget;
  const file=submittedForm.files?.[0];
  invalidateImport();
  if(!file){importFileRead++;importInvalidSelection=false;document.querySelector("#import-preview").disabled=false;document.querySelector("#import-filename").textContent="Chưa chọn tệp";return;}
  importInvalidSelection=true;
  document.querySelector("#import-filename").textContent="Đã chọn tệp: "+file.name;
  const revision=importRevision, epoch=statusEpoch, read=++importFileRead;
  const button=document.querySelector("#import-preview");
  button.disabled=true;
  try {
    const csv=await readCsvFile(file);
    if(revision!==importRevision || read!==importFileRead)return;
    importInvalidSelection=false;
    document.querySelector("#import-form [name=csv]").value=csv;
    document.querySelector("#import-result").textContent="Đã đọc CSV. Bấm Xem trước để kiểm tra từng dòng trước khi ghi.";
  } catch(error) {
    if(read===importFileRead && revision===importRevision){
      submittedForm.value="";importInvalidSelection=true;
      document.querySelector("#import-filename").textContent="Tệp không hợp lệ: "+file.name;
      showError(error,epoch);
    }
  } finally {
    // A newer chooser read owns the button until that read finishes.
    if(read===importFileRead)button.disabled=importInvalidSelection;
  }
});
function renderImport(r){document.querySelector("#import-result").innerHTML=`<p>${r.dry_run?"Xem trước, chưa ghi":"Kết quả ghi / thử lại"} · Dòng hợp lệ: ${r.accepted_rows} · Đã ghi lần này: ${r.imported_rows} · Bỏ qua: ${r.skipped_rows} · Lỗi: ${r.errors.length}</p>`+r.errors.map(e=>`<article class="error">Dòng ${e.row}: ${esc(userMessage(e.message))}</article>`).join("");}
document.querySelector("#import-form").addEventListener("submit",async event=>{const submittedForm=event.currentTarget;
  event.preventDefault();
  if(importInvalidSelection || document.querySelector("#import-preview").disabled)return;
  invalidateImport();
  const revision=importRevision;
  document.querySelector("#import-preview").disabled=true;
  try {
    const form=new FormData(submittedForm),data={kind:form.get("kind"),csv:validateCsvText(form.get("csv")||"")};
    const result=await call("import_legacy_csv",{...data,dryRun:true,now:Math.floor(Date.now()/1000)});
    if(revision!==importRevision)return;
    renderImport(result);
    reviewedImport=data;
    document.querySelector("#import-retry").disabled=false;
  } catch(error) {if(revision===importRevision)showError(error);}
  finally{if(revision===importRevision)document.querySelector("#import-preview").disabled=importInvalidSelection;}
});
onWrite(document.querySelector("#import-retry"),"click",async()=>{
  if(!reviewedImport || (importFirstResult && !importFirstResult.errors.length))return;
  const revision=importRevision;
  try {
    const result=await call("import_legacy_csv",{...reviewedImport,dryRun:false,now:Math.floor(Date.now()/1000)});
    if(revision===importRevision){if(!importFirstResult){renderImport(result);importFirstResult=result;document.querySelector("#import-first-result").innerHTML="<h3>Kết quả ghi lần đầu</h3>"+document.querySelector("#import-result").innerHTML;}renderImport(result);document.querySelector("#import-retry").disabled=!result.errors.length;}
  } catch(error) {if(revision===importRevision)showError(error);}
});
document.querySelector("#ageing-form").addEventListener("submit",async e=>{const submittedForm=e.currentTarget;
  e.preventDefault();const result=document.querySelector("#ageing-result");
  result.innerHTML='<p>Đang kiểm tra độ đầy đủ dữ liệu tuổi nợ…</p>';
  try {
    const f=new FormData(submittedForm),asOf=Date.parse(`${f.get("asOf")}T23:59:59+07:00`)/1000;
    if(!Number.isSafeInteger(asOf))throw new Error("Chọn mốc ngày hợp lệ.");
    const report=await call(f.get("kind")==="supplier"?"supplier_ageing_report":"customer_ageing_report",{asOf});
    const cached=report.status!=="complete";
    const status=cached?'<p><strong>Chưa đủ dữ liệu thời gian thực</strong> · '+(report.status==="incomplete"?'Chưa hoàn tất đối soát':'Bản sao có thể đã cũ')+'</p>':'<p>Dữ liệu tại máy chủ / máy độc lập.</p>';
    const snapshot=report.snapshot_at==null?'':`<p>Dữ liệu máy chủ được lưu lúc: ${esc(new Date(report.snapshot_at*1000).toLocaleString("vi-VN"))}. Số liệu bên dưới chỉ phản ánh bản dữ liệu đã lưu này.</p>`;
    const rows=report.rows.filter(r=>!cached||r.total>0);
    result.innerHTML='<p>Số dư tuổi nợ đến cuối ngày đã chọn (giờ Việt Nam). Chỉ tính phát sinh và đảo/hủy có hiệu lực đến mốc này. Chưa có hạn riêng thì dùng ngày phát sinh.</p>'+status+(report.reasons||[]).map(r=>`<p>${esc(userMessage(r))}</p>`).join("")+snapshot+
      `<p><strong>Tổng${cached?' trong bản dữ liệu đã lưu':''}: ${report.total==null?'Chưa đủ dữ liệu để kết luận':money(report.total)}</strong></p>`+
      rows.map(r=>`<article>${esc(r.code)} · ${esc(r.name)}<span class="money">Tổng: ${money(r.total)}</span>${r.buckets.filter(b=>!cached||b.amount>0).map(b=>`<span class="money">${esc(ageLabels.get(b.label)||"Chưa xác định nhóm tuổi nợ")}: ${money(b.amount)}</span>`).join("")}</article>`).join("");
  }catch(err){result.innerHTML=`<p><strong>Chưa đủ dữ liệu tuổi nợ.</strong> ${esc(errorText(err))}</p>`;showError(err);}
});
document.querySelector("#audit-refresh").addEventListener("click",async()=>{try{const rows=await call("list_audit_log");document.querySelector("#audit-list").innerHTML=rows.map(r=>`<article>${invoiceDate(r.occurred_at)} · ${esc(r.actor_name)} (${esc(auditLabels[r.actor_role]||"Chưa xác định quyền")}) · Máy ${esc(r.machine_id)} · ${esc(auditLabels[r.action]||"Thao tác khác")} · ${esc(auditLabels[r.object_type]||"Đối tượng khác")} · Mã tham chiếu: ${esc(r.object_id)}<small>${esc(auditDetail(r.metadata))}</small></article>`).join("")||"Chưa có sự kiện.";}catch(err){showError(err);}});
document.querySelector("#serial-sale-form [name=saleId]").addEventListener("change",e=>{const sale=sales.find(s=>s.id===Number(e.target.value));if(sale){const select=document.querySelector("#serial-sale-form [name=customer]");select.value=String(sale.customer_id);updateSelectValue(select);}});
document.querySelector("#invoice-store-form").addEventListener("submit",e=>{e.preventDefault();const f=new FormData(e.currentTarget);localStorage.setItem("wise-store-name",f.get("store").trim());localStorage.setItem("wise-store-footer",f.get("footer").trim());showStoreName();if(previewSale)printInvoice(previewSale,document.querySelector("#invoice-paper").value);showMessage("Đã lưu cấu hình in trên máy này.");});
document.querySelector("#invoice-store-form [name=store]").value=localStorage.getItem("wise-store-name")||"";
document.querySelector("#invoice-store-form [name=footer]").value=localStorage.getItem("wise-store-footer")||"";
showRole(localStorage.getItem("wise-role"));

// Integer dong is validated before IPC; all ledger/cost calculations remain in Rust.
function positiveDong(value){
  const text=String(value??"").trim();
  if(!/^\d+$/.test(text))throw new Error("Số tiền phải là số nguyên đồng dương.");
  const amount=Number(text);
  if(!Number.isSafeInteger(amount)||amount<=0)throw new Error("Số tiền phải là số nguyên đồng dương trong giới hạn an toàn.");
  return amount;
}
function businessTime(value){
  const time=Date.parse(`${value}+07:00`)/1000;
  if(!/^\d{4}-\d\d-\d\dT\d\d:\d\d(?::\d\d)?$/.test(String(value))||!Number.isSafeInteger(time))throw new Error("Chọn ngày giờ nghiệp vụ hợp lệ (giờ Việt Nam).");
  return time;
}
for(const kind of ["customer","supplier"]){
  const id=`#${kind}-payment-form`;let saving=false;
  onWrite(document.querySelector(id),"submit",async e=>{const submittedForm=e.currentTarget;
    e.preventDefault();if(saving)return;saving=true;document.querySelector(`${id} button`).disabled=true;
    try{
      const f=new FormData(submittedForm),key=kind==="customer"?"saleId":"purchaseId",documentId=Number(f.get(key));
      if(!Number.isSafeInteger(documentId)||documentId<=0)throw new Error("Chọn chứng từ gốc trên máy này.");
      const paymentId=await call(`create_${kind}_payment`,{[key]:documentId,paymentTime:businessTime(f.get("paymentTime")),amount:positiveDong(f.get("amount"))});
      submittedForm.reset();
      const message=`Đã ghi phiếu ${kind==="customer"?"thu khách hàng":"trả nhà cung cấp"} #${paymentId}. Chờ máy chủ xác nhận nếu làm việc trên máy trạm.`;
      showMessage(message);
      try{await refresh();}catch(err){showError(`${message} Chưa tải lại được danh sách: ${errorText(err)}`);}
    }catch(err){showError(err);}finally{saving=false;document.querySelector(`${id} button`).disabled=false;}
  });
}
let savingExpense=false;
onWrite(document.querySelector("#expense-form"),"submit",async e=>{const submittedForm=e.currentTarget;
  e.preventDefault();if(savingExpense)return;savingExpense=true;document.querySelector("#expense-form button").disabled=true;
  const result=document.querySelector("#expense-result");result.textContent="Đang ghi chi phí…";
  try{
    const f=new FormData(submittedForm),memo=String(f.get("memo")||"").trim();
    if(!memo)throw new Error("Nhập diễn giải chi phí.");
    const id=await call("create_expense",{expenseType:f.get("expenseType"),expenseTime:businessTime(f.get("expenseTime")),amount:positiveDong(f.get("amount")),memo});
    submittedForm.reset();result.textContent=`Đã ghi chi phí #${id}. Chờ máy chủ xác nhận nếu đang dùng máy trạm.`;
    showMessage(result.textContent);
  }catch(err){if(activeWrite?.stale)return;result.textContent=activeWrite?.saved?`${activeWrite.saved} Chưa dọn được biểu mẫu: ${errorText(err)}`:`${storedWrite()?"Chưa xác định kết quả chi phí":"Chưa ghi được chi phí"}: ${errorText(err)}`;showError(err);}finally{savingExpense=false;document.querySelector("#expense-form button").disabled=false;}
});
function reportTable(headers,rows){
  if(!rows.length)return '<p>Không có dòng dữ liệu trong kỳ đã chọn trên máy này.</p>';
  return `<div class="report-table-wrap"><table><thead><tr>${headers.map(h=>`<th${h[1]?' class="num"':""}>${esc(h[0])}</th>`).join("")}</tr></thead><tbody>${rows.map(row=>`<tr>${row.map((v,i)=>`<td${headers[i][1]?' class="num"':""}>${esc(v)}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
}
let readingReport=false;
document.querySelector("#report-form").addEventListener("submit",async e=>{const submittedForm=e.currentTarget;
  e.preventDefault();if(readingReport)return;readingReport=true;document.querySelector("#report-form button").disabled=true;
  const result=document.querySelector("#report-result");result.innerHTML="<p>Đang đọc báo cáo…</p>";
  try{
    const f=new FormData(submittedForm),from=Date.parse(`${f.get("from")}T00:00:00+07:00`)/1000,to=Date.parse(`${f.get("to")}T00:00:00+07:00`)/1000+86400;
    if(!Number.isSafeInteger(from)||!Number.isSafeInteger(to)||from>=to)throw new Error("Chọn khoảng ngày hợp lệ, ngày kết thúc không trước ngày bắt đầu.");
    const kind=f.get("kind"),commands={profit:"profit_report",product:"revenue_by_product_report",industry:"revenue_by_industry_report",movement:"stock_movement_report"};
    if(!commands[kind])throw new Error("Chọn loại báo cáo hợp lệ.");
    const r=await call(commands[kind],{from,to,...(kind==="movement"?{warehouseId:null,groupId:null}:{})});
    const scope=`<p>Dữ liệu trên máy này · ${esc(f.get("from"))} – ${esc(f.get("to"))} (giờ Việt Nam). Có thể tạm tính khi chưa đồng bộ / đối soát đủ.</p>`;
    if(kind==="profit"){
      const fields=[["Doanh thu","revenue"],["Trả hàng","returns"],["Giá vốn","cost_of_goods"],...costFields(r),["Lợi nhuận","profit"]];
      result.innerHTML=scope+(activeMachineRole==="client"?"<p>Chưa gồm lãi vay máy chủ.</p>":"")+`<dl>${fields.map(([label,key])=>`<dt>${label}</dt><dd class="money">${money(r[key])}</dd>`).join("")}</dl>`;
    }else if(kind==="movement"){
      const qty=n=>(n/1000).toLocaleString("vi-VN",{maximumFractionDigits:3});
      result.innerHTML=scope+reportTable([["Mặt hàng",false],["Kho",false],["Đầu kỳ (đv gốc)",true],["Nhập (đv gốc)",true],["Xuất (đv gốc)",true],["Cuối kỳ (đv gốc)",true],["Giá trị đầu (đ)",true],["Giá trị nhập (đ)",true],["Giá trị xuất (đ)",true],["Giá trị cuối (đ)",true]],r.map(x=>[`${x.product_code} · ${x.product_name}`,x.warehouse_name,qty(x.opening_quantity_milli),qty(x.inbound_quantity_milli),qty(x.outbound_quantity_milli),qty(x.closing_quantity_milli),money(x.opening_value),money(x.inbound_value),money(x.outbound_value),money(x.closing_value)]));
    }else{
      result.innerHTML=scope+reportTable([[kind==="product"?"Mặt hàng":"Ngành hàng / kho xuất",false],["Doanh thu (đ)",true],["Trả hàng (đ)",true],["Doanh thu thuần (đ)",true]],r.map(x=>[`${x.code} · ${x.name}`,money(x.revenue),money(x.returns),money(x.net_revenue)]));
    }
  }catch(err){result.innerHTML=`<p class="error">Chưa có báo cáo: ${esc(errorText(err))}</p>`;showError(err);}finally{readingReport=false;document.querySelector("#report-form button").disabled=false;}
});
for(const [id,command] of [["#backup-status","backup_status"],["#backup-now","backup_now"]]){
  document.querySelector(id).addEventListener("click",async()=>{
    const result=document.querySelector("#backup-result"),button=document.querySelector(id);if(button.disabled)return;button.disabled=true;
    result.textContent="Đang kiểm tra sao lưu…";
    try{
      const r=await call(command);
      result.textContent=command==="backup_now"?`Đã sao lưu và xác minh lúc ${invoiceDate(r.created_at)}. Mã kiểm tra: ${r.checksum}.`:
        `${r.settings.directory?"Đã có thư mục sao lưu.":"Chưa cấu hình thư mục sao lưu; chưa thể sao lưu ngay."} ${r.last_backup?`Lần sao lưu gần nhất: ${invoiceDate(r.last_backup.created_at)}.`:"Chưa có bản sao lưu."}`;
    }catch(err){result.textContent=`Chưa thực hiện được: ${errorText(err)}`;showError(err);}finally{button.disabled=false;}
  });
}

// A native select cannot wrap its selected option. Show long labels in normal flow.
function updateSelectValue(select) {
  const note=select.closest("label")?.querySelector(".select-value")||select.nextElementSibling;
  if(!note?.classList.contains("select-value"))return;
  const text=select.selectedOptions[0]?.textContent.trim()||"";
  select.title=text;
  note.textContent=text;
  note.hidden=text.length<=24;
}
document.querySelectorAll("select").forEach(select=>{
  const note=document.createElement("small");
  note.className="select-value";
  select.insertAdjacentElement("afterend",note);
  const update=()=>updateSelectValue(select);
  select.addEventListener("change",update);
  new MutationObserver(update).observe(select,{childList:true,subtree:true,characterData:true});
  update();
});
document.addEventListener("reset",event=>{
  // Reset events fire before the native controls restore their default values.
  Promise.resolve().then(()=>event.target.querySelectorAll("select").forEach(updateSelectValue));
});

function openPane(module,name){
  const screen=document.querySelector("#module-"+module);
  screen?.activatePane?.(name);
}
function installPanes(screen){
  const panels=[...screen.querySelectorAll("[data-pane]")];
  if(!panels.length)return;
  const names=[...new Set(panels.map(p=>p.dataset.pane))];
  if(screen.dataset.moduleScreen==="expenses")names.reverse();
  const nav=document.createElement("nav");
  nav.className="work-tabs";
  nav.setAttribute("aria-label",screen.getAttribute("aria-label")+" · Nghiệp vụ");
  const buttons=names.map(name=>{
    const b=document.createElement("button");
    b.type="button";b.textContent=name;
    b.addEventListener("click",()=>screen.activatePane(name));
    nav.append(b);
    return b;
  });
  screen.prepend(nav);
  screen.activatePane=name=>{
    const selected=name===undefined?(screen.dataset.selected||names[0]):names.includes(name)?name:names[0];
    screen.dataset.selected=selected;
    panels.forEach(p=>p.hidden=p.dataset.pane!==selected);
    buttons.forEach(b=>b.setAttribute("aria-pressed",String(b.textContent===selected)));
    document.querySelector("#module-content").scrollTop=0;
  };
  screen.activatePane();
}
function rawDong(value){
  const s=String(value??"").trim();
  if(!s)return "";
  if(!/^(?:\d+|\d{1,3}(?:\.\d{3})+)$/.test(s))throw Error("Nhập số nguyên đồng, ví dụ 10.000.000.");
  const raw=s.replaceAll(".","");
  if(!Number.isSafeInteger(Number(raw)))throw Error("Số tiền vượt giới hạn.");
  return raw;
}
function groupDong(value){
  return rawDong(value).replace(/^0+(?=\d)/,"").replace(/\B(?=(\d{3})+(?!\d))/g,".");
}
function installMoney(input){
  input.type="text";
  input.inputMode="numeric";
  input.value=groupDong(input.value);
  input.addEventListener("input",event=>{
    if(event.isComposing)return;
    const before=input.value;
    if(event.data==="." && event.inputType==="insertText"){input.setCustomValidity("Chỉ nhập chữ số. Dấu chấm được thêm tự động.");return;}
    const right=before.slice(input.selectionStart).replace(/\D/g,"").length;
    try{
      const digits=event.inputType==="insertFromPaste"?rawDong(before):before.replaceAll(".","");
      input.value=groupDong(digits);
      let pos=input.value.length;
      for(let n=right;n && pos>0;)if(input.value[--pos]!==".")n--;
      if(right && input.value[pos-1]===".")pos--;
      input.setSelectionRange(pos,pos);
      input.setCustomValidity(input.value==="0"&&input.min==="1"?"Số tiền phải lớn hơn 0 đồng.":"");
    }catch(err){input.setCustomValidity(err.message);}
  });
  input.addEventListener("paste",event=>{
    if(!event.clipboardData)return;
    event.preventDefault();
    try{
      const pasted=rawDong(event.clipboardData.getData("text"));
      const left=input.value.slice(0,input.selectionStart).replaceAll(".","");
      const right=input.value.slice(input.selectionEnd).replaceAll(".","");
      const grouped=groupDong(left+pasted+right);
      input.value=grouped;
      let pos=grouped.length;
      for(let n=right.length;n && pos>0;)if(grouped[--pos]!==".")n--;
      if(right && input.value[pos-1]===".")pos--;
      input.setSelectionRange(pos,pos);
      input.setCustomValidity(input.value==="0"&&input.min==="1"?"Số tiền phải lớn hơn 0 đồng.":"");
      input.dispatchEvent(new Event("change",{bubbles:true}));
    }catch(error){input.setCustomValidity(error.message);}
  });
  input.addEventListener("keydown",e=>{
    const pos=input.selectionStart;
    if(pos!==input.selectionEnd||e.metaKey||e.ctrlKey||e.altKey)return;
    if(e.key==="Backspace" && input.value[pos-1]===".")input.setSelectionRange(pos-1,pos-1);
    if(e.key==="Delete" && input.value[pos]===".")input.setSelectionRange(pos+1,pos+1);
  });
  input.form?.addEventListener("formdata",e=>{
    if(!input.disabled && e.formData.has(input.name)){
      try{e.formData.set(input.name,rawDong(input.value));}
      catch{e.formData.set(input.name,"invalid");}
    }
  });
  input.form?.addEventListener("reset",()=>input.setCustomValidity(""));
}
function installDate(native){
  const timed=native.type==="datetime-local";
  const box=document.createElement("span");
  box.className="local-date";
  const text=document.createElement("input");
  text.type="text";text.autocomplete="off";
  text.placeholder=timed?"DD/MM/YYYY HH:mm:ss":"DD/MM/YYYY";
  const title=native.closest("label")?.textContent.trim()||"Ngày";
  text.setAttribute("aria-label",title);
  native.setAttribute("aria-label","Chọn lịch · "+title);
  native.before(box);
  box.append(native,text);
  native.editor=text;
  function syncDisabled(){text.disabled=native.disabled;}
  new MutationObserver(syncDisabled).observe(native,{attributes:true,attributeFilter:["disabled"]});
  syncDisabled();
  native.syncEditor=()=>{
    const [date,time]=native.value.split("T");
    text.value=date?date.split("-").reverse().join("/")+(time?" "+time:""):"";
    text.setCustomValidity("");
  };
  text.required=native.required;
  native.required=false;
  text.addEventListener("input",()=>{
    const match=text.value.trim().match(/^(\d{1,2})\/(\d{1,2})\/(\d{4})(?:[ ,]+(\d{1,2}):(\d{2})(?::(\d{2}))?)?$/);
    const pad=n=>String(n).padStart(2,"0");
    native.value="";
    if(match && timed===Boolean(match[4])){
      const [,d,m,y,h,min,sec]=match;
      native.value=y+"-"+pad(m)+"-"+pad(d)+(timed?"T"+pad(h)+":"+min+":"+(sec||"00"):"");
    }
    text.setCustomValidity(text.value && (!native.value||!native.validity.valid)?"Ngày giờ không hợp lệ. Nhập "+text.placeholder:"");
  });
  text.addEventListener("blur",()=>{if(native.value&&native.validity.valid)native.syncEditor();});
  native.addEventListener("input",native.syncEditor);
  native.addEventListener("change",native.syncEditor);
  native.form?.addEventListener("reset",()=>queueMicrotask(native.syncEditor));
  native.syncEditor();
}
if(typeof HTMLInputElement!=="undefined"){
  document.querySelectorAll(".module-screen").forEach(installPanes);
  const amounts=new Set(["freight","paid","unitPrice","discount","retail","trade","project","goodsValue","principal","interest","amount"]);
  document.querySelectorAll(".catalog-app input").forEach(input=>{
    if(amounts.has(input.name))installMoney(input);
    if(["date","datetime-local"].includes(input.type))installDate(input);
  });
  const account=document.querySelector(".account");
  const placeAccount=()=>{
    if(!account?.open)return;
    const menu=account.querySelector(".topbar-actions"),anchor=account.querySelector("summary").getBoundingClientRect();
    const width=Math.min(330,window.innerWidth-16);
    menu.style.width=width+"px";menu.style.maxHeight=(window.innerHeight-16)+"px";
    const height=menu.getBoundingClientRect().height;
    const left=anchor.right+8+width<=window.innerWidth-8?anchor.right+8:Math.max(8,Math.min(anchor.left,window.innerWidth-width-8));
    menu.style.left=left+"px";menu.style.top=Math.max(8,Math.min(anchor.bottom-height,window.innerHeight-height-8))+"px";
  };
  account?.addEventListener("toggle",placeAccount);
  window.addEventListener("resize",placeAccount);
  document.querySelector(".sidebar")?.addEventListener("scroll",placeAccount);

  document.addEventListener("click",e=>{
    if(account && (!account.contains(e.target)||e.target.closest("button")))account.open=false;
  });
  document.addEventListener("keydown",e=>{if(account?.open && e.key==="Escape"){account.open=false;account.querySelector("summary").focus();}});
}

// Shared label/control/help tracks keep every field in a visual row aligned.
function installFormRows(form){
  for(const label of form.querySelectorAll(":scope > label")){
    if(label.hidden || label.querySelector("input[type=hidden]"))continue;
    const heading=document.createElement("span"),help=document.createElement("span");
    heading.className="field-label";help.className="field-help";
    const control=[...label.children].find(el=>el.matches("input,select,textarea,.local-date"));
    if(!control)continue;
    if(control.matches("[type=checkbox]")){
      const box=document.createElement("span");box.className="field-control checkbox-control";
      box.append(...label.childNodes);label.append(heading,box,help);
    }else{
      let past=false;
      for(const node of [...label.childNodes]){
        if(node===control){past=true;continue;}
        (past?help:heading).append(node);
      }
      label.prepend(heading);label.append(help);
    }
  }
  for(const button of form.querySelectorAll(":scope > button")){
    const box=document.createElement("span");box.className="form-action";
    button.before(box);box.append(button);
  }
}
if(typeof HTMLInputElement!=="undefined")document.querySelectorAll("form").forEach(installFormRows);
document.querySelector("#import-choose").addEventListener("click",()=>{const file=document.querySelector("#import-file");file.value="";file.click();});
document.querySelector("#import-file").addEventListener("input",()=>{
  document.querySelector("#import-filename").textContent=document.querySelector("#import-file").files?.[0]?.name||"Chưa chọn tệp";
});
