const picker = document.querySelector("#role-picker");
const confirmation = document.querySelector("#role-confirmation");
const catalogApp = document.querySelector("#catalog-app");
const selectedRole = document.querySelector("#selected-role");
const status = document.querySelector("#catalog-status");
const roleNames = { server: "Máy chủ", client: "Máy trạm" };
// Public Tauri 2 API; retain the internal bridge as a startup fallback.
const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI_INTERNALS__?.invoke;
let warehouses = [], groups = [], products = [];
let suppliers = [], purchaseDraft = [], customers = [], productPrices = [], saleDraft = [], editingSaleId = null, sales = [];
const esc = (value) => String(value ?? "").replace(/[&<>"']/g, (c) => ({ "&":"&amp;", "<":"&lt;", ">":"&gt;", '"':"&quot;", "'":"&#39;" }[c]));
const call = async (command, args = {}) => { if (!invoke) throw new Error("Không có cầu nối với ứng dụng WISE. Hãy mở lại WISE; bạn có thể chọn lại vai trò máy."); return invoke(command, args); };
// Module navigation changes visibility only; form drafts and business handlers stay in place.
const moduleButtons = [...document.querySelectorAll("[data-module]")];
function showModule(module) {
  const button=moduleButtons.find(b=>b.dataset.module===module);
  if(!button)return;
  document.querySelectorAll("[data-module-screen]").forEach(screen=>{screen.hidden=screen.dataset.moduleScreen!==module;});
  moduleButtons.forEach(b=>b.setAttribute("aria-current",b===button?"page":"false"));
  document.querySelector("#screen-title").textContent=button.textContent;
  document.querySelector("#module-content").scrollTop=0;
}
moduleButtons.forEach(button=>button.addEventListener("click",()=>showModule(button.dataset.module)));
document.querySelectorAll("[data-open-module]").forEach(button=>button.addEventListener("click",()=>showModule(button.dataset.openModule)));
function showStoreName(){document.querySelector("#sidebar-store").textContent=localStorage.getItem("wise-store-name")||"Quản lý cửa hàng";}
showStoreName();
let authSetup=false, activeMachineRole=null;
function showAuth(s) {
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
  activeMachineRole=null;authSetup=false;
  localStorage.removeItem("wise-role");
  document.querySelector("#setup-card").hidden=false;
  confirmation.hidden=true;catalogApp.hidden=true;picker.hidden=false;
  document.querySelector("#auth-panel").hidden=true;
  document.querySelector("#auth-pin").value="";
  document.querySelector("#auth-pin-confirm").value="";
}
async function showRole(role) {
  if (!roleNames[role]) {showRolePicker();return;}
  activeMachineRole=role;
  picker.hidden=true; confirmation.hidden=false; catalogApp.hidden=true;
  document.querySelector("#auth-panel").hidden=true;
  selectedRole.textContent=`Vai trò đã chọn: ${roleNames[role]}.`;
  try {
    const s=await call("auth_status");
    if(activeMachineRole!==role)return;
    if(!s.actor){showAuth(s);return;}
    document.querySelector("#auth-panel").hidden=true;
    document.querySelector("#setup-card").hidden=true;
    confirmation.hidden=true;
    document.querySelector("#actor-summary").textContent=`${s.actor.name} · ${s.actor.role==="director"?"Giám đốc":"Kế toán"} · ${s.actor.machine_id}`;
    catalogApp.hidden=false;
    showModule("overview");
    const savedAddr=role==="client"?localStorage.getItem("wise-sync-addr"):null;if(savedAddr)document.querySelector("#sync-server-addr").value=savedAddr;
    await refresh();
  } catch(err) {
    if(activeMachineRole!==role)return;
    showAuth({setup_required:false,needs_login:false});
    document.querySelector("#auth-status").textContent=`Không thể đọc phiên đăng nhập: ${err}`;
    document.querySelector("#auth-submit").disabled=true;
  }
}
document.querySelector("#auth-form").addEventListener("submit",async e=>{
  e.preventDefault();catalogApp.hidden=true;
  const f=new FormData(e.currentTarget),pin=f.get("pin")||"";
  try {
    if(authSetup&&(!pin||pin!==f.get("pinConfirm")))throw new Error("Nhập PIN hai lần phải khớp nhau và không được để trống.");
    await call("set_current_user",{name:f.get("name"),machineId:f.get("machineId"),role:authSetup?"director":f.get("role"),pin:pin||null});
    await showRole(activeMachineRole);
  } catch(err) {
    document.querySelector("#auth-panel").hidden=false;
    document.querySelector("#auth-status").textContent=`Lỗi: ${err}`;
  } finally {
    document.querySelector("#auth-pin").value="";
    document.querySelector("#auth-pin-confirm").value="";
  }
});
document.querySelector("#switch-user").addEventListener("click",async()=>{
  catalogApp.hidden=true;
  try{showAuth(await call("auth_status"));}catch(err){showAuth({setup_required:false});document.querySelector("#auth-status").textContent=`Lỗi: ${err}`;}
});
async function refreshSync(role=localStorage.getItem("wise-role")) {
  let s;
  try{s=await call("sync_status",{role});}catch(err){document.querySelector("#topbar-sync").textContent="Chưa đọc được trạng thái đồng bộ; cần kiểm tra lại.";throw err;}
  document.querySelector("#topbar-sync").textContent=`${s.pending??"Chưa rõ"} phiếu chờ · ${s.conflicts??"chưa rõ"} xung đột`;

  const server=s.server;
  document.querySelector("#sync-server-status").textContent=[server?.listening_addr?`Máy chủ đồng bộ đang nghe tại ${server.listening_addr}.`:"Chưa mở máy chủ đồng bộ.",server?.error].filter(Boolean).join(" ");
  const address=document.querySelector("#sync-server-addr");
  if(server?.configured_addr&&!address.value)address.value=server.configured_addr;
  document.querySelector("#sync-summary").textContent=`${s.role==="server"?"Máy chủ":"Máy trạm"} · chưa đồng bộ: ${s.pending} phiếu · xung đột: ${s.conflicts} phiếu · đồng bộ thành công lần cuối: ${s.last_success_at?new Date(s.last_success_at*1000).toLocaleString("vi-VN"):"chưa có"} · tồn cập nhật lúc: ${s.stock_snapshot_at?new Date(s.stock_snapshot_at*1000).toLocaleString("vi-VN"):"chưa có"}`;
  document.querySelector("#system-sync-summary").textContent=document.querySelector("#sync-summary").textContent;
  document.querySelector("#sync-conflict-list").innerHTML=(s.rejected_documents??[]).map(d=>`<article><b>${esc(d.printed_number)}</b> · ${esc(d.reason)}<p>Chứng từ được giữ nguyên để đối soát với máy chủ. Tồn kho và công nợ trên máy trạm còn tạm tính; phiếu chưa được máy chủ ghi sổ.</p></article>`).join("");
  const money=n=>Number(n).toLocaleString("vi-VN")+" đ";
  document.querySelector("#sync-conflict-list").innerHTML+=(s.payment_conflicts??[]).map(c=>`<article><b>${esc(c.printed_number||c.global_id)}</b> · ${esc(c.party_code)} · ${c.kind==="supplier_payment"?"Phiếu trả nhà cung cấp":"Phiếu thu khách hàng"}<p>Chứng từ gốc: ${money(c.amount)} · dư nợ khi xung đột: ${money(c.owed_at_conflict)} · thừa cần đối soát: ${money(c.excess)}.</p>${c.status==="pending"?`<p>Đã giữ chứng từ để đối soát; phiếu xung đột chưa ghi sổ.</p>${s.role==="server"&&c.kind==="supplier_payment"?`<button data-resolve-payment="${esc(c.global_id)}" data-resolution="apply_partial_refund_excess">Ghi trong số dư, chờ nhận phần thừa</button><button data-resolve-payment="${esc(c.global_id)}" data-resolution="refund_full">Chọn hoàn toàn bộ, chờ nhận tiền</button>`:"<p>Chờ Giám đốc xử lý trên máy chủ.</p>"}`:`<p>Đã đối soát: ghi sổ ${money(c.applied_amount)} · chọn hoàn ${money(c.excess_amount)}. Việc chọn phương án hoàn chưa xác nhận đã nhận tiền.</p>`}</article>`).join("");
  document.querySelector("#sync-supplier-list").innerHTML=(s.supplier_balances??[]).map(x=>`<article>${esc(x.code)} · ${esc(x.name)}<p class="money">Còn phải trả: ${money(x.payable)} · NCC phải hoàn: ${money(x.refund)}.</p></article>`).join("");
  document.querySelector("#sync-refund-list").innerHTML=(s.refunds??[]).map(r=>`<article>${esc(r.party_code)} · ${esc(r.global_id)} · <span class="money">${money(r.amount)}</span> · ${r.status==="paid"?`Đã nhận tiền hoàn${r.paid_at?` lúc ${new Date(r.paid_at*1000).toLocaleString("vi-VN")}`:""}`:`Đã chọn phương án hoàn, chờ nhận tiền thực tế.${s.role==="server"?` <button data-confirm-refund="${esc(r.global_id)}">Xác nhận đã nhận tiền hoàn thực tế</button>`:""}`}</article>`).join("");
  const rows=await call("negative_stock_list");
  document.querySelector("#negative-stock-summary").textContent=rows.length?`Có ${rows.length} mặt hàng/kho tồn âm cần đối soát.`:"Không có mặt hàng/kho tồn âm đã đồng bộ.";
  document.querySelector("#negative-stock-list").innerHTML=rows.map(x=>`<article>${esc(x.product_code)} · ${esc(x.product_name)} · kho ${esc(x.warehouse_code)} · ${(x.quantity_milli/1000).toLocaleString("vi-VN")} đơn vị gốc · <span class="money">Giá trị tồn: ${x.value==null?"chưa có giá trị xác minh":money(x.value)}</span> · tạm tính theo bình quân gần nhất</article>`).join("");
}
function showError(error) { status.textContent = `Lỗi: ${error}`; status.className = "error"; }
function showMessage(message) { status.textContent = message; status.className = "success"; }
function warehouseOptions(select, emptyLabel, selected = "") {
  const current = warehouses.find(w => String(w.id) === String(selected));
  select.innerHTML = `<option value="">${esc(emptyLabel)}</option>` + warehouses.filter(w => !w.retired || w.id === current?.id).map(w => `<option value="${w.id}" ${String(w.id)===String(selected)?"selected":""}>${esc(w.code)} · ${esc(w.name)}${w.retired?" · Đã ngừng dùng":""}</option>`).join("");
}
document.querySelector("#sync-now")?.addEventListener("click",async()=>{try{const addr=document.querySelector("#sync-server-addr").value.trim();if(!addr)throw new Error("Hãy nhập địa chỉ máy chủ trên mạng Tailscale.");localStorage.setItem("wise-sync-addr",addr);const result=await call("sync_now_command",{serverAddr:addr});if(result.conflicts>0){showError(`Có ${result.conflicts} phiếu xung đột cần đối soát với máy chủ; chứng từ được giữ nguyên.`);}else if(result.pending>0){showError(`Đồng bộ chưa hoàn tất: còn ${result.pending} phiếu chưa được máy chủ xác nhận.`);}else{showMessage("Đã đồng bộ với máy chủ.");}await refreshSync();}catch(err){showError(err);try{await refreshSync();}catch{ /* Keep the original sync error visible. */ }}});
async function handleSyncAction(e){const b=e.target;try{
  if(b.dataset.resolvePayment){await call("resolve_sync_conflict",{globalId:b.dataset.resolvePayment,resolution:b.dataset.resolution,documentTime:Math.floor(Date.now()/1000)});showMessage("Đã chọn phương án đối soát; tiền hoàn còn chờ nhận thực tế.");await refreshSync();}
  if(b.dataset.confirmRefund){await call("mark_sync_refund_paid",{globalId:b.dataset.confirmRefund,documentTime:Math.floor(Date.now()/1000)});showMessage("Đã xác nhận nhận tiền hoàn thực tế.");await refreshSync();}
}catch(err){showError(err);}}
for(const id of ["#sync-panel","#sync-debt-panel"])document.querySelector(id)?.addEventListener("click",handleSyncAction);
document.querySelector("#sync-serve")?.addEventListener("click",async()=>{try{const addr=document.querySelector("#sync-server-addr").value.trim();if(!addr)throw new Error("Hãy nhập địa chỉ máy chủ trên mạng Tailscale.");const bound=await call("start_sync_server",{serverAddr:addr});document.querySelector("#sync-server-addr").value=bound;showMessage(`Máy chủ đồng bộ đang nghe tại ${bound}. Cấu hình đã lưu để tự mở lần sau.`);}catch(err){showError(err);}finally{try{await refreshSync();}catch{ /* Preserve the manual-start result. */ }}});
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
document.querySelector("#warehouse-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("save_warehouse",{code:f.get("code"),name:f.get("name"),id:f.get("id")?Number(f.get("id")):null});e.currentTarget.reset();showMessage("Đã lưu kho.");await refresh();}catch(err){showError(err);}});
document.querySelector("#group-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("save_group",{name:f.get("name"),defaultWarehouseId:f.get("defaultWarehouse")?Number(f.get("defaultWarehouse")):null,id:f.get("id")?Number(f.get("id")):null});e.currentTarget.reset();showMessage("Đã lưu nhóm hàng.");await refresh();}catch(err){showError(err);}});
document.querySelector("#product-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("save_product",{id:f.get("id")?Number(f.get("id")):null,code:f.get("code"),name:f.get("name"),baseUnit:f.get("baseUnit"),specification:f.get("specification"),barcode:f.get("barcode")||null,groupId:f.get("group")?Number(f.get("group")):null,defaultWarehouseId:f.get("defaultWarehouse")?Number(f.get("defaultWarehouse")):null});e.currentTarget.reset();e.currentTarget.elements.baseUnit.disabled=false;showMessage("Đã lưu mặt hàng và đơn vị gốc.");await refresh();}catch(err){showError(err);}});
document.querySelector("#product-form").addEventListener("reset",e=>{e.currentTarget.elements.baseUnit.disabled=false;});
document.querySelector("#unit-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("add_unit",{productId:Number(f.get("product")),name:f.get("name"),numerator:Number(f.get("numerator")),denominator:Number(f.get("denominator"))});showMessage("Đã thêm đơn vị quy đổi.");await loadUnits(Number(f.get("product")));}catch(err){showError(err);}});
document.querySelector("#supplier-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("save_supplier",{code:f.get("code"),name:f.get("name"),id:null});e.currentTarget.reset();showMessage("Đã lưu nhà cung cấp.");await refresh();}catch(err){showError(err);}});
document.querySelector("#transfer-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget),freight=Number(f.get("freight"));if(!Number.isSafeInteger(freight)||freight<0)throw new Error("Phí chuyển phải là số nguyên đồng không âm.");await call("create_transfer",{documentTime:Math.floor(Date.now()/1000),freight,lines:[{product_id:Number(f.get("product")),source_warehouse_id:Number(f.get("source")),receiving_warehouse_id:Number(f.get("receiving")),quantity_milli:parseMilli(f.get("quantity"))}]});e.currentTarget.reset();showMessage("Đã ghi phiếu xuất chuyển; hàng đang chuyển chờ kho nhận xác nhận.");await refresh();}catch(err){showError(err);}});
document.querySelector("#return-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget),saleLine=String(f.get("saleLine")).trim();await call("create_return",{documentTime:Math.floor(Date.now()/1000),customerId:f.get("customer")?Number(f.get("customer")):null,kind:f.get("kind"),lines:[{product_id:Number(f.get("product")),warehouse_id:Number(f.get("warehouse")),quantity_milli:parseMilli(f.get("quantity")),original_sale_line_id:saleLine?Number(saleLine):null,damaged:f.get("damaged")==="on"}]});e.currentTarget.reset();showMessage("Đã ghi phiếu trả; hàng hỏng vào kho riêng không bán.");await refresh();}catch(err){showError(err);}});
document.querySelector("#serial-intake-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("register_warranty_serial",{serial:f.get("serial"),productId:Number(f.get("product")),warehouseId:Number(f.get("warehouse")),documentTime:Math.floor(Date.now()/1000)});e.currentTarget.reset();showMessage("Đã ghi serial nhập kho.");}catch(err){showError(err);}});
document.querySelector("#serial-sale-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget),sale=sales.find(x=>x.id===Number(f.get("saleId")));if(!sale)throw new Error("Không tìm thấy phiếu bán.");await call("sell_warranty_serial",{serial:f.get("serial"),saleId:sale.id,customerId:Number(f.get("customer")),saleTime:sale.document_time});e.currentTarget.reset();showMessage("Đã gắn serial với phiếu bán.");}catch(err){showError(err);}});
document.querySelector("#serial-lookup-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget),s=await call("lookup_warranty_serial",{serial:f.get("serial")});document.querySelector("#serial-result").innerHTML=s?`<article>${esc(s.serial)} · ${esc(s.product_code)} · ${esc(s.status)} · ${s.sale_id?`Phiếu bán #${s.sale_id} · ${esc(s.customer_name)} · ${new Date(s.sale_time*1000).toLocaleString("vi-VN")}`:"Chưa bán"}</article>`:"<article>Không tìm thấy serial.</article>";}catch(err){showError(err);}});
document.addEventListener("click",async e=>{const b=e.target;try{if(b.dataset.confirmTransfer){await call("confirm_transfer_receipt",{id:Number(b.dataset.confirmTransfer),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã xác nhận nhận hàng; xác nhận đang chờ đồng bộ.");await refresh();}if(b.dataset.cancelTransfer){await call("cancel_transfer",{id:Number(b.dataset.cancelTransfer),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu chuyển bằng bút toán đảo.");await refresh();}}catch(err){showError(err);}});
async function loadUnits(id){const rows=await call("list_units",{productId:id});document.querySelector("#units").innerHTML=rows.map(u=>`<article>${esc(u.name)} · ${u.numerator}/${u.denominator} đơn vị gốc ${u.is_base?"· Đơn vị gốc":""}</article>`).join("");}
document.querySelector("#unit-form [name=product]").addEventListener("change",e=>e.target.value?loadUnits(Number(e.target.value)).catch(showError):document.querySelector("#units").replaceChildren());
document.querySelector("#purchase-line-form [name=product]").addEventListener("change",async e=>{try{const form=e.currentTarget.form,id=Number(e.target.value);if(!id){form.elements.unit.innerHTML="<option value=''>Đơn vị nhập</option>";return;}const [units,defaultWarehouse]=await Promise.all([call("list_units",{productId:id}),call("resolve_product_warehouse",{productId:id})]);form.elements.unit.innerHTML=units.map(u=>`<option value="${u.id}" data-n="${u.numerator}" data-d="${u.denominator}">${esc(u.name)} · ${u.numerator}/${u.denominator}</option>`).join("");warehouseOptions(form.elements.warehouse,"Chọn kho",defaultWarehouse??"");}catch(err){showError(err);}});
document.querySelector("#add-purchase-line").addEventListener("click",()=>{try{const f=document.querySelector("#purchase-line-form"),u=f.elements.unit.selectedOptions[0],paid=parseMilli(f.elements.paidQuantity.value),free=parseMilli(f.elements.freeQuantity.value||"0"),n=Number(u.dataset.n),d=Number(u.dataset.d);const toBase=q=>{const numerator=BigInt(q)*BigInt(n);if(numerator%BigInt(d)!==0n)throw new Error("Quy đổi không chính xác tới 0,001 đơn vị gốc.");const out=numerator/BigInt(d);if(out>BigInt(Number.MAX_SAFE_INTEGER))throw new Error("Số lượng quá lớn.");return Number(out);};const goodsValue=Number(f.elements.goodsValue.value);if(!Number.isSafeInteger(goodsValue)||goodsValue<0)throw new Error("Tiền hàng phải là số nguyên đồng không âm.");if(paid<=0)throw new Error("SL mua phải lớn hơn 0.");const product=products.find(p=>p.id===Number(f.elements.product.value));purchaseDraft.push({product_id:product.id,warehouse_id:Number(f.elements.warehouse.value),paid_quantity:toBase(paid),free_quantity:toBase(free),goods_value:goodsValue,value_weight:goodsValue,label:`${product.code} · mua ${f.elements.paidQuantity.value}, tặng ${f.elements.freeQuantity.value||"0"}`});renderPurchaseDraft();}catch(err){showError(err);}});
function renderPurchaseDraft(){document.querySelector("#purchase-draft").innerHTML=purchaseDraft.map((l,i)=>`<article>${esc(l.label)} · ${esc(warehouses.find(w=>w.id===l.warehouse_id)?.name??"")} <span class="money">${l.goods_value.toLocaleString("vi-VN")} đ</span> <button class="secondary" data-remove-purchase-line="${i}">Bỏ dòng</button></article>`).join("");}
document.querySelector("#purchase-form").addEventListener("submit",async e=>{e.preventDefault();try{if(!purchaseDraft.length)throw new Error("Thêm ít nhất một dòng hàng.");const f=new FormData(e.currentTarget),number=name=>{const n=Number(f.get(name));if(!Number.isSafeInteger(n)||n<0)throw new Error("Các khoản tiền phải là số nguyên đồng không âm.");return n;};await call("create_purchase",{supplierId:Number(document.querySelector("#purchase-line-form [name=supplier]").value),documentTime:Math.floor(Date.now()/1000),basis:f.get("basis"),freight:number("freight"),discount:number("discount"),paid:number("paid"),lines:purchaseDraft.map(({label,...line})=>line)});purchaseDraft=[];renderPurchaseDraft();showMessage("Đã ghi phiếu nhập, cập nhật tồn kho và công nợ nhà cung cấp.");await refresh();}catch(err){showError(err);}});
document.querySelector("#customer-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget);await call("save_customer",{id:null,code:f.get("code"),name:f.get("name"),kind:f.get("kind")});e.currentTarget.reset();showMessage("Đã lưu khách hàng.");await refresh();}catch(err){showError(err);}});
document.querySelector("#price-form").addEventListener("submit",async e=>{e.preventDefault();try{const f=new FormData(e.currentTarget),money=n=>{const v=Number(f.get(n));if(!Number.isSafeInteger(v)||v<0)throw new Error("Giá phải là số nguyên đồng không âm.");return v;};await call("set_product_prices",{productId:Number(f.get("product")),retail:money("retail"),trade:money("trade"),project:money("project")});productPrices=await call("list_prices");fillTierPrice();showMessage("Đã lưu ba bậc giá.");}catch(err){showError(err);}});
document.querySelector("#price-form [name=product]").addEventListener("change",e=>{const p=productPrices.find(x=>x.product_id===Number(e.target.value)),f=e.currentTarget.form;if(p){f.elements.retail.value=p.retail;f.elements.trade.value=p.trade;f.elements.project.value=p.project;}else{f.elements.retail.value="";f.elements.trade.value="";f.elements.project.value="";}});
document.querySelector("#sale-line-form [name=customer]").addEventListener("change",e=>{const c=customers.find(x=>String(x.id)===e.target.value);document.querySelector("#sale-line-form [name=tier]").value=c?.kind==="dealer"?"trade":"retail";fillTierPrice();});
document.querySelector("#sale-line-form [name=tier]").addEventListener("change",()=>{const f=document.querySelector("#sale-line-form");if(f.elements.product.value)fillTierPrice();});
document.querySelector("#sale-line-form [name=product]").addEventListener("change",async e=>{try{const f=e.currentTarget.form,id=Number(e.target.value);if(!id)return;const [units,defaultWarehouse]=await Promise.all([call("list_units",{productId:id}),call("resolve_product_warehouse",{productId:id})]);f.elements.unit.innerHTML=units.map(u=>`<option value="${u.id}" data-n="${u.numerator}" data-d="${u.denominator}">${esc(u.name)} · ${u.numerator}/${u.denominator}</option>`).join("");warehouseOptions(f.elements.warehouse,"Chọn kho",defaultWarehouse??"");fillTierPrice();}catch(err){showError(err);}});
function fillTierPrice(){const f=document.querySelector("#sale-line-form"),p=productPrices.find(x=>x.product_id===Number(f.elements.product.value));f.elements.unitPrice.value=p?.[f.elements.tier.value]??"";}
document.querySelector("#add-sale-line").addEventListener("click",()=>{try{const f=document.querySelector("#sale-line-form"),u=f.elements.unit.selectedOptions[0],qty=parseMilli(f.elements.quantity.value),base=toBaseSale(qty,Number(u.dataset.n),Number(u.dataset.d)),price=Number(f.elements.unitPrice.value);if(!Number.isSafeInteger(price)||price<0)throw new Error("Đơn giá phải là số nguyên đồng không âm.");if(!f.elements.warehouse.value)throw new Error("Chọn kho xuất cho dòng hàng.");const product=products.find(p=>p.id===Number(f.elements.product.value));saleDraft.push({product_id:product.id,warehouse_id:Number(f.elements.warehouse.value),unit_id:Number(u.value),quantity_milli:qty,base_quantity:base,unit_price:price,label:`${product.code} · ${f.elements.quantity.value} ${u.textContent.split("·")[0].trim()}`,warehouse_name:warehouses.find(w=>w.id===Number(f.elements.warehouse.value))?.name});renderSaleDraft();}catch(err){showError(err);}});
function toBaseSale(q,n,d){const x=BigInt(q)*BigInt(n);if(x%BigInt(d))throw new Error("Quy đổi không chính xác tới 0,001 đơn vị gốc.");const result=x/BigInt(d);if(result>BigInt(Number.MAX_SAFE_INTEGER))throw new Error("Số lượng quá lớn.");return Number(result);}
function renderSaleDraft(){document.querySelector("#sale-draft").innerHTML=saleDraft.map((l,i)=>`<article>${esc(l.label)} · kho ${esc(l.warehouse_name)} <span class="money">${l.unit_price.toLocaleString("vi-VN")} đ/đv gốc</span> <button class="secondary" data-remove-sale-line="${i}">Bỏ dòng</button></article>`).join("");}
document.querySelector("#sale-form").addEventListener("submit",async e=>{e.preventDefault();try{if(!saleDraft.length)throw new Error("Thêm ít nhất một dòng bán.");const formData=new FormData(e.currentTarget),paid=Number(formData.get("paid")),discount=Number(formData.get("discount"));if(!Number.isSafeInteger(paid)||paid<0||!Number.isSafeInteger(discount)||discount<0)throw new Error("Chiết khấu và đã trả phải là số nguyên đồng không âm.");const f=document.querySelector("#sale-line-form");const payload={customerId:Number(f.elements.customer.value),tier:f.elements.tier.value,documentTime:Math.floor(Date.now()/1000),discount,paid,lines:saleDraft.map(({label,base_quantity,warehouse_name,...line})=>line)};if(editingSaleId!==null){await call("replace_sale",{saleId:editingSaleId,...payload});editingSaleId=null;document.querySelector("#sale-submit").textContent="Ghi phiếu bán";document.querySelector("#cancel-sale-edit").hidden=true;showMessage("Đã đảo phiếu cũ và ghi phiếu bán thay thế.");}else{await call("create_sale",payload);showMessage("Đã ghi phiếu bán, cập nhật tồn kho và công nợ.");}saleDraft=[];renderSaleDraft();await refresh();}catch(err){showError(err);}});
document.querySelector("#cancel-sale-edit").addEventListener("click",()=>{editingSaleId=null;saleDraft=[];renderSaleDraft();document.querySelector("#sale-submit").textContent="Ghi phiếu bán";document.querySelector("#cancel-sale-edit").hidden=true;document.querySelector("#sale-form").reset();});
document.querySelector("#product-search").addEventListener("input",async e=>{try{const rows=await call("search_products",{query:e.target.value});document.querySelector("#search-results").innerHTML=rows.map(r=>`<article>${r.barcode_exact?"<b>Mã vạch chính xác · </b>":""}${esc(r.product.code)} · ${esc(r.product.name)} · ${esc(r.product.specification)}<button data-add-sale="${r.product.id}">Thêm vào phiếu bán</button></article>`).join("");}catch(err){showError(err);}});
document.addEventListener("click",async e=>{try{const b=e.target;if(b.dataset.removePurchaseLine!==undefined){purchaseDraft.splice(Number(b.dataset.removePurchaseLine),1);renderPurchaseDraft();}if(b.dataset.removeSaleLine!==undefined){saleDraft.splice(Number(b.dataset.removeSaleLine),1);renderSaleDraft();}if(b.dataset.editSale){const sale=(await call("list_sales")).find(x=>x.id===Number(b.dataset.editSale));if(sale){editingSaleId=sale.id;const f=document.querySelector("#sale-line-form"),form=document.querySelector("#sale-form");f.elements.customer.value=sale.customer_id;f.elements.tier.value=sale.tier;form.elements.paid.value=sale.paid;form.elements.discount.value=sale.discount;saleDraft=sale.lines.map(l=>({product_id:l.product_id,warehouse_id:l.warehouse_id,unit_id:l.unit_id,quantity_milli:l.quantity_milli,unit_price:l.unit_price,label:`${l.product_code} · ${(l.quantity_milli/1000).toLocaleString("vi-VN",{maximumFractionDigits:3})} ${l.unit_name}`,warehouse_name:l.warehouse_name}));renderSaleDraft();document.querySelector("#sale-submit").textContent="Ghi bản sửa";document.querySelector("#cancel-sale-edit").hidden=false;document.querySelector("#sales-section").scrollIntoView({behavior:"smooth"});}}if(b.dataset.cancelSale){await call("cancel_sale",{id:Number(b.dataset.cancelSale),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu bán bằng bút toán đảo.");await refresh();}if(b.dataset.printSale){sales=await call("list_sales");const sale=sales.find(x=>x.id===Number(b.dataset.printSale));if(sale)printInvoice(sale,b.dataset.paper||"A4");}if(b.dataset.addSale){showModule("sales");const p=products.find(x=>x.id===Number(b.dataset.addSale));document.querySelector("#sale-line-form [name=product]").value=p.id;document.querySelector("#sale-line-form [name=product]").dispatchEvent(new Event("change"));document.querySelector("#sales-section").scrollIntoView({behavior:"smooth"});}if(b.dataset.cancelPurchase){await call("cancel_purchase",{id:Number(b.dataset.cancelPurchase),documentTime:Math.floor(Date.now()/1000)});showMessage("Đã hủy phiếu bằng bút toán đảo; lịch sử gốc được giữ nguyên.");await refresh();}if(b.dataset.editWarehouse){const w=warehouses.find(x=>x.id===Number(b.dataset.editWarehouse));const f=document.querySelector("#warehouse-form");f.elements.id.value=w.id;f.elements.code.value=w.code;f.elements.name.value=w.name;}if(b.dataset.editGroup){const g=groups.find(x=>x.id===Number(b.dataset.editGroup));const f=document.querySelector("#group-form");f.elements.id.value=g.id;f.elements.name.value=g.name;warehouseOptions(f.elements.defaultWarehouse,"Chưa có kho mặc định",g.default_warehouse_id??"");}if(b.dataset.editProduct){const p=products.find(x=>x.id===Number(b.dataset.editProduct));const f=document.querySelector("#product-form");f.elements.id.value=p.id;f.elements.code.value=p.code;f.elements.name.value=p.name;f.elements.baseUnit.value="Đơn vị gốc đã giữ nguyên";f.elements.baseUnit.disabled=true;f.elements.specification.value=p.specification;f.elements.barcode.value=p.barcode??"";f.elements.group.value=p.group_id??"";warehouseOptions(f.elements.defaultWarehouse,"Theo nhóm / chưa có",p.default_warehouse_id??"");}if(b.dataset.retireWarehouse){await call("retire_warehouse",{id:Number(b.dataset.retireWarehouse),retired:true});await refresh();}if(b.dataset.deleteWarehouse){await call("delete_warehouse",{id:Number(b.dataset.deleteWarehouse)});await refresh();}if(b.dataset.retireProduct||b.dataset.restoreProduct){await call("retire_product",{id:Number(b.dataset.retireProduct||b.dataset.restoreProduct),retired:Boolean(b.dataset.retireProduct)});await refresh();}if(b.dataset.units){const select=document.querySelector("#unit-form [name=product]");select.value=b.dataset.units;await loadUnits(Number(b.dataset.units));}}catch(err){showError(err);}});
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
  @page{size:${paper};margin:${paper==="A5"?"8mm":"14mm"}}*{box-sizing:border-box}body{font:${paper==="A5"?"11":"14"}px Arial,sans-serif;color:#23413e;background:#fbf8ef;margin:0;padding:12px;print-color-adjust:exact;-webkit-print-color-adjust:exact}h1{font-size:2.8em;color:#087f7b;margin:0}header{border-bottom:3px solid #087f7b;padding-bottom:14px}small{display:block;font-size:.85em;margin-top:5px}.parties,.sign{display:flex;justify-content:space-between;gap:20px;margin:20px 0}.parties>div{flex:1}table{width:100%;border-collapse:collapse;table-layout:fixed}th{background:#087f7b;color:white;text-align:left}th:first-child{width:38%}th,td{padding:8px 5px;overflow-wrap:anywhere;border-bottom:1px solid #b9ceca}thead{display:table-header-group}tr{break-inside:avoid}.num{text-align:right}.totals{margin:16px 0 16px auto;max-width:360px}.totals p,.reconciliation p{display:flex;justify-content:space-between;gap:10px}.total{font-size:1.5em;color:#087f7b;font-weight:bold}.cancelled{border:4px solid #a32222;color:#a32222;font-size:2em;font-weight:bold;text-align:center;padding:12px;margin:12px 0}.reconciliation{border:1px dashed #087f7b;padding:12px;break-inside:avoid}.sign{margin-top:24px;break-inside:avoid}.sign>div{width:45%;text-align:center;padding-bottom:50px}footer{border-top:1px solid #087f7b;padding:12px 0;white-space:pre-wrap}h2{font-size:1.1em}p{margin:.5em 0}h2{margin:.4em 0 .6em}.parties{margin:14px 0}.sign>div{padding-bottom:35px}body{max-width:${paper==="A5"?"148mm":"210mm"};margin:auto}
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
  const label=s.source==="server_cache"?`Máy chủ quản lý khóa kỳ · bản sao trên máy trạm · cập nhật ${s.snapshot_at?invoiceDate(s.snapshot_at):"chưa có snapshot hoàn chỉnh"}. Máy trạm không được đóng/mở kỳ.`:"Trạng thái khóa kỳ tại máy chủ / máy độc lập.";
  document.querySelector("#period-list").innerHTML=`<p>${esc(label)}</p>`+s.periods.map(p=>`<article>${esc(p.period_key)} · ${p.status==="closed"?"Đã khóa":"Đang mở"} · [${invoiceDate(p.from_ts)}, ${invoiceDate(p.to_ts)})</article>`).join("")+(s.periods.length?"":"<p>Chưa có kỳ trong nguồn trạng thái này.</p>");
}catch(err){showError(err);}});
let reviewedImport=null;
document.querySelector("#import-form").addEventListener("input",()=>{reviewedImport=null;document.querySelector("#import-retry").disabled=true;});
function renderImport(r){document.querySelector("#import-result").innerHTML=`<p>${r.dry_run?"Xem trước, chưa ghi":"Kết quả ghi / thử lại"} · Dòng hợp lệ: ${r.accepted_rows} · Đã ghi lần này: ${r.imported_rows} · Bỏ qua: ${r.skipped_rows} · Lỗi: ${r.errors.length}</p>`+r.errors.map(e=>`<article class="error">Dòng ${e.row}: ${esc(e.message)}</article>`).join("");}
document.querySelector("#import-form").addEventListener("submit",async e=>{e.preventDefault();try{reviewedImport=null;document.querySelector("#import-retry").disabled=true;const f=new FormData(e.currentTarget),data={kind:f.get("kind"),csv:f.get("csv")};const r=await call("import_legacy_csv",{...data,dryRun:true,now:Math.floor(Date.now()/1000)});renderImport(r);reviewedImport=data;document.querySelector("#import-retry").disabled=false;}catch(err){showError(err);}});
document.querySelector("#import-retry").addEventListener("click",async()=>{if(!reviewedImport)return;try{const r=await call("import_legacy_csv",{...reviewedImport,dryRun:false,now:Math.floor(Date.now()/1000)});renderImport(r);}catch(err){showError(err);}});
document.querySelector("#ageing-form").addEventListener("submit",async e=>{
  e.preventDefault();const result=document.querySelector("#ageing-result");
  result.innerHTML='<p>Đang kiểm tra độ đầy đủ dữ liệu tuổi nợ…</p>';
  try {
    const f=new FormData(e.currentTarget),asOf=Date.parse(`${f.get("asOf")}T23:59:59+07:00`)/1000;
    if(!Number.isSafeInteger(asOf))throw new Error("Chọn mốc ngày hợp lệ.");
    const report=await call(f.get("kind")==="supplier"?"supplier_ageing_report":"customer_ageing_report",{asOf});
    const cached=report.status!=="complete";
    const status=cached?'<p><strong>Chưa đủ dữ liệu thời gian thực</strong> · '+(report.status==="incomplete"?'Chưa hoàn tất đối soát':'Bản sao có thể đã cũ')+'</p>':'<p>Dữ liệu tại máy chủ / máy độc lập.</p>';
    const snapshot=report.snapshot_at==null?'':`<p>Ảnh chụp máy chủ: ${esc(new Date(report.snapshot_at*1000).toLocaleString("vi-VN"))}. Số liệu bên dưới chỉ thuộc ảnh chụp này.</p>`;
    const rows=report.rows.filter(r=>!cached||r.total>0);
    result.innerHTML='<p>Số dư tuổi nợ đến cuối ngày đã chọn (giờ Việt Nam). Chỉ tính phát sinh và đảo/hủy có hiệu lực đến mốc này. Chưa có hạn riêng thì dùng ngày phát sinh.</p>'+status+(report.reasons||[]).map(r=>`<p>${esc(r)}</p>`).join("")+snapshot+
      `<p><strong>Tổng${cached?' trong ảnh chụp':''}: ${report.total==null?'Chưa đủ dữ liệu để kết luận':money(report.total)}</strong></p>`+
      rows.map(r=>`<article>${esc(r.code)} · ${esc(r.name)}<span class="money">Tổng: ${money(r.total)}</span>${r.buckets.filter(b=>!cached||b.amount>0).map(b=>`<span class="money">${esc(b.label)}: ${money(b.amount)}</span>`).join("")}</article>`).join("");
  }catch(err){result.innerHTML=`<p><strong>Chưa đủ dữ liệu tuổi nợ.</strong> ${esc(String(err))}</p>`;showError(err);}
});
document.querySelector("#audit-refresh").addEventListener("click",async()=>{try{const rows=await call("list_audit_log");document.querySelector("#audit-list").innerHTML=rows.map(r=>`<article>${invoiceDate(r.occurred_at)} · ${esc(r.actor_name)} (${esc(r.actor_role)}) · Máy ${esc(r.machine_id)} · ${esc(r.action)} · ${esc(r.object_type)} ${esc(r.object_id)}<small>${esc(r.metadata)}</small></article>`).join("")||"Chưa có sự kiện.";}catch(err){showError(err);}});
document.querySelector("#serial-sale-form [name=saleId]").addEventListener("change",e=>{const sale=sales.find(s=>s.id===Number(e.target.value));if(sale)document.querySelector("#serial-sale-form [name=customer]").value=String(sale.customer_id);});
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
  document.querySelector(id).addEventListener("submit",async e=>{
    e.preventDefault();if(saving)return;saving=true;document.querySelector(`${id} button`).disabled=true;
    try{
      const f=new FormData(e.currentTarget),key=kind==="customer"?"saleId":"purchaseId",documentId=Number(f.get(key));
      if(!Number.isSafeInteger(documentId)||documentId<=0)throw new Error("Chọn chứng từ gốc trên máy này.");
      const paymentId=await call(`create_${kind}_payment`,{[key]:documentId,paymentTime:businessTime(f.get("paymentTime")),amount:positiveDong(f.get("amount"))});
      e.currentTarget.reset();
      const message=`Đã ghi phiếu ${kind==="customer"?"thu khách hàng":"trả nhà cung cấp"} #${paymentId}. Chờ máy chủ xác nhận nếu làm việc trên máy trạm.`;
      showMessage(message);
      try{await refresh();}catch(err){showError(`${message} Chưa tải lại được danh sách: ${err}`);}
    }catch(err){showError(err);}finally{saving=false;document.querySelector(`${id} button`).disabled=false;}
  });
}
let savingExpense=false;
document.querySelector("#expense-form").addEventListener("submit",async e=>{
  e.preventDefault();if(savingExpense)return;savingExpense=true;document.querySelector("#expense-form button").disabled=true;
  const result=document.querySelector("#expense-result");result.textContent="Đang ghi chi phí…";
  try{
    const f=new FormData(e.currentTarget),memo=String(f.get("memo")||"").trim();
    if(!memo)throw new Error("Nhập diễn giải chi phí.");
    const id=await call("create_expense",{expenseType:f.get("expenseType"),expenseTime:businessTime(f.get("expenseTime")),amount:positiveDong(f.get("amount")),memo});
    e.currentTarget.reset();result.textContent=`Đã ghi chi phí #${id}. Giá trị và chi phí kỳ do backend ghi nhận; chờ máy chủ xác nhận nếu đang dùng máy trạm.`;
    showMessage(result.textContent);
  }catch(err){result.textContent=`Chưa ghi được chi phí: ${err}`;showError(err);}finally{savingExpense=false;document.querySelector("#expense-form button").disabled=false;}
});
function reportTable(headers,rows){
  if(!rows.length)return '<p>Không có dòng dữ liệu trong kỳ đã chọn trên máy này.</p>';
  return `<div class="report-table-wrap"><table><thead><tr>${headers.map(h=>`<th${h[1]?' class="num"':""}>${esc(h[0])}</th>`).join("")}</tr></thead><tbody>${rows.map(row=>`<tr>${row.map((v,i)=>`<td${headers[i][1]?' class="num"':""}>${esc(v)}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
}
let readingReport=false;
document.querySelector("#report-form").addEventListener("submit",async e=>{
  e.preventDefault();if(readingReport)return;readingReport=true;document.querySelector("#report-form button").disabled=true;
  const result=document.querySelector("#report-result");result.innerHTML="<p>Đang đọc báo cáo…</p>";
  try{
    const f=new FormData(e.currentTarget),from=Date.parse(`${f.get("from")}T00:00:00+07:00`)/1000,to=Date.parse(`${f.get("to")}T00:00:00+07:00`)/1000+86400;
    if(!Number.isSafeInteger(from)||!Number.isSafeInteger(to)||from>=to)throw new Error("Chọn khoảng ngày hợp lệ, ngày kết thúc không trước ngày bắt đầu.");
    const kind=f.get("kind"),commands={profit:"profit_report",product:"revenue_by_product_report",industry:"revenue_by_industry_report",movement:"stock_movement_report"};
    if(!commands[kind])throw new Error("Chọn loại báo cáo hợp lệ.");
    const r=await call(commands[kind],{from,to,...(kind==="movement"?{warehouseId:null,groupId:null}:{})});
    const scope=`<p>Dữ liệu trên máy này · ${esc(f.get("from"))} – ${esc(f.get("to"))} (giờ Việt Nam). Có thể tạm tính khi chưa đồng bộ / đối soát đủ.</p>`;
    if(kind==="profit"){
      const fields=[["Doanh thu","revenue"],["Trả hàng","returns"],["Giá vốn","cost_of_goods"],["Chi phí kỳ","expenses"],["Lợi nhuận","profit"]];
      result.innerHTML=scope+`<dl>${fields.map(([label,key])=>`<dt>${label}</dt><dd class="money">${money(r[key])}</dd>`).join("")}</dl>`;
    }else if(kind==="movement"){
      const qty=n=>(n/1000).toLocaleString("vi-VN",{maximumFractionDigits:3});
      result.innerHTML=scope+reportTable([["Mặt hàng",false],["Kho",false],["Đầu kỳ (đv gốc)",true],["Nhập (đv gốc)",true],["Xuất (đv gốc)",true],["Cuối kỳ (đv gốc)",true],["Giá trị đầu (đ)",true],["Giá trị nhập (đ)",true],["Giá trị xuất (đ)",true],["Giá trị cuối (đ)",true]],r.map(x=>[`${x.product_code} · ${x.product_name}`,x.warehouse_name,qty(x.opening_quantity_milli),qty(x.inbound_quantity_milli),qty(x.outbound_quantity_milli),qty(x.closing_quantity_milli),money(x.opening_value),money(x.inbound_value),money(x.outbound_value),money(x.closing_value)]));
    }else{
      result.innerHTML=scope+reportTable([[kind==="product"?"Mặt hàng":"Ngành hàng / kho xuất",false],["Doanh thu (đ)",true],["Trả hàng (đ)",true],["Doanh thu thuần (đ)",true]],r.map(x=>[`${x.code} · ${x.name}`,money(x.revenue),money(x.returns),money(x.net_revenue)]));
    }
  }catch(err){result.innerHTML=`<p class="error">Chưa có báo cáo: ${esc(String(err))}</p>`;showError(err);}finally{readingReport=false;document.querySelector("#report-form button").disabled=false;}
});
for(const [id,command] of [["#backup-status","backup_status"],["#backup-now","backup_now"]]){
  document.querySelector(id).addEventListener("click",async()=>{
    const result=document.querySelector("#backup-result"),button=document.querySelector(id);if(button.disabled)return;button.disabled=true;
    result.textContent="Đang kiểm tra sao lưu…";
    try{
      const r=await call(command);
      result.textContent=command==="backup_now"?`Đã sao lưu và xác minh lúc ${invoiceDate(r.created_at)}. Mã kiểm tra: ${r.checksum}.`:
        `${r.settings.directory?"Đã có thư mục sao lưu.":"Chưa cấu hình thư mục sao lưu; chưa thể sao lưu ngay."} ${r.last_backup?`Lần sao lưu gần nhất: ${invoiceDate(r.last_backup.created_at)}.`:"Chưa có bản sao lưu."}`;
    }catch(err){result.textContent=`Chưa thực hiện được: ${err}`;showError(err);}finally{button.disabled=false;}
  });
}
