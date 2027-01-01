// Real macOS WebKit controls, invented data, no Tauri bridge or database.
import Cocoa
import WebKit
let app=NSApplication.shared
app.setActivationPolicy(.prohibited)
let window=NSWindow(contentRect:NSRect(x:0,y:0,width:1366,height:900),styleMask:[.borderless],backing:.buffered,defer:false)
let web=WKWebView(frame:window.contentView!.bounds)
window.contentView!.addSubview(web)
final class ControlsCheck:NSObject,WKNavigationDelegate {
    func webView(_ webView:WKWebView,didFinish navigation:WKNavigation!) {
        let script = #"""
        const errors=[];let checks=0;
        const check=(condition,label)=>{checks++;if(!condition)errors.push(label);};
        const change=(input,value,type='insertText',position=value.length)=>{
          input.value=value;input.setSelectionRange(position,position);
          input.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:type,data:type==='insertText'?'1':null}));
        };
        const amounts=new Set(['freight','paid','unitPrice','discount','retail','trade','project','goodsValue','principal','interest','amount']);
        const moneyInputs=[...document.querySelectorAll('.catalog-app input')].filter(i=>amounts.has(i.name));
        check(moneyInputs.length===16,'exactly 16 money inputs');
        for(const [index,input] of moneyInputs.entries()){
          input.disabled=false;
          const label='money '+index;
          check(input.type==='text'&&input.inputMode==='numeric',label+' text editor');
          for(const digits of ['1','12','123','1234','12345','123456','1234567']){
            change(input,digits);check(input.value===BigInt(digits).toLocaleString('vi-VN'),label+' typing '+digits);
          }
          change(input,'10.000.000','insertFromPaste');check(input.value==='10.000.000',label+' grouped paste');
          change(input,'129.345','insertText',3);check(input.value==='129.345'&&input.selectionStart===3,label+' middle edit caret');
          input.value='12.345';input.setSelectionRange(2,2);
          const paste=new Event('paste',{bubbles:true,cancelable:true});Object.defineProperty(paste,'clipboardData',{value:{getData:()=> '1.000'}});input.dispatchEvent(paste);
          check(input.value==='121.000.345'&&input.selectionStart===7,label+' middle grouped paste caret');
          check(new FormData(input.form).get(input.name)==='121000345',label+' exact integer form data');
          change(input,'1.5','insertFromPaste');check(!input.validity.valid,label+' invalid decimal');
          change(input,'9007199254740992','insertFromPaste');check(!input.validity.valid,label+' unsafe integer');
          change(input,'0');if(input.min==='1')check(!input.validity.valid,label+' positive minimum');
          input.form.reset();await Promise.resolve();check(!input.validity.customError,label+' reset clears validity');
        }
        for(const input of document.querySelectorAll('[name=quantity],[name=paidQuantity],[name=freeQuantity],[name=rate],[name=extra],[name=code]')){
          if(input.type==='number'){input.value='1.25';input.dispatchEvent(new Event('input',{bubbles:true}));check(input.value==='1.25','non-money decimal unchanged');}
          else{input.value='FAKE-001';input.dispatchEvent(new Event('input',{bubbles:true}));check(input.value==='FAKE-001','non-money code/rate unchanged');}
        }
        const dates=[...document.querySelectorAll('.local-date input:is([type=date],[type=datetime-local])')];
        check(dates.length===12,'exactly 12 date/time inputs');
        document.querySelector('#setup-card').hidden=true;
        for(const [index,native] of dates.entries()){
          const screen=native.closest('.module-screen');
          catalogApp.hidden=true;showModule(screen.dataset.moduleScreen);catalogApp.hidden=false;
          if(native.closest('[data-pane]'))screen.activatePane(native.closest('[data-pane]').dataset.pane);
          if(native.form)native.form.hidden=false;
          native.closest('label').hidden=false;
          native.disabled=false;native.min='';native.max='';await Promise.resolve();
          const text=native.editor,timed=native.type==='datetime-local',label='date '+index;
          const enter=value=>{text.value=value;text.dispatchEvent(new Event('input',{bubbles:true}));};
          const tail=timed?' 13:20:09':'';
          enter('29/02/2028'+tail);check(native.value.startsWith('2028-02-29')&&text.validity.valid,label+' valid leap date');
          if(timed)check(native.value.endsWith('13:20:09'),label+' seconds');
          for(const value of ['29/02/2027','31/04/2027','32/01/2027','01/13/2027']){enter(value+tail);check(!native.value&&!text.validity.valid,label+' invalid '+value);}
          if(timed){enter('01/01/2027 24:00');check(!native.value&&!text.validity.valid,label+' invalid hour');enter('01/01/2027 13:20');check(businessTime(native.value)===1798784400,label+' Vietnam timestamp');}
          enter('01/');text.focus();check(document.activeElement===text&&!native.value&&!text.validity.valid,label+' focused partial invalid');
          check(getComputedStyle(native).opacity==='0',label+' no native separator bleed');
          check(getComputedStyle(text).opacity==='1',label+' editor retains full opacity');
          check(getComputedStyle(text,'::placeholder').opacity==='1',label+' uniform placeholder opacity');
          check(getComputedStyle(text,'::placeholder').color!==getComputedStyle(text).color,label+' entered separators stay clear');
          enter('');check(!native.value&&!text.value,label+' cleared');
          check(text.placeholder===(timed?'DD/MM/YYYY HH:mm:ss':'DD/MM/YYYY'),label+' placeholder contains all muted separators');
          const muted=getComputedStyle(text,'::placeholder').color;
          check(muted==='rgb(120, 140, 139)',label+' focused empty placeholder color');
          text.blur();check(getComputedStyle(text,'::placeholder').color===muted,label+' unfocused empty placeholder color');
          native.value=timed?'2028-02-29T13:20:09':'2028-02-29';native.dispatchEvent(new Event('change',{bubbles:true}));check(text.value.startsWith('29/02/2028'),label+' calendar updates editor');
          if(native.form){native.form.reset();await Promise.resolve();check(!text.validity.customError&&text.value===(native.value?native.value.split('T')[0].split('-').reverse().join('/')+(native.value.includes('T')?' '+native.value.split('T')[1]:''):''),label+' form reset synchronizes editor');}
          native.value='';native.syncEditor();
        }
        // All panes preserve the same form elements and existing drafts.
        const sale=document.querySelector('#sale-line-form [name=quantity]');sale.value='1.25';
        const screen=document.querySelector('#module-sales');
        for(const pane of ['Hóa đơn','Khách hàng','Bảng giá','Bảo hành','Lập phiếu']){screen.activatePane(pane);check(sale.value==='1.25','pane draft '+pane);}
        catalogApp.hidden=true;showModule('inventory');showModule('sales','Lập phiếu');catalogApp.hidden=false;
        check(sale.value==='1.25'&&screen.dataset.selected==='Lập phiếu','module switch draft and target');
        for(const button of document.querySelectorAll('[data-open-module]')){
          catalogApp.hidden=true;button.click();catalogApp.hidden=false;
          const target=document.querySelector('#module-'+button.dataset.openModule);
          check(!target.hidden&&(!button.dataset.tabTarget||target.dataset.selected===button.dataset.tabTarget),'shortcut target');
        }
        // Preserve every form control and cart object while traversing all panes.
        const draftFields=[...document.querySelectorAll('.catalog-app input:not([type=file]),.catalog-app textarea,.catalog-app select')];
        const draftValues=draftFields.map(field=>field.value);
        saleDraft=[{product_id:1,label:'Invented sale draft',unit_price:1000}];
        purchaseDraft=[{product_id:1,label:'Invented purchase draft',goods_value:2000}];
        const carts=JSON.stringify([saleDraft,purchaseDraft]);
        for(const screen of document.querySelectorAll('.module-screen')){
          catalogApp.hidden=true;showModule(screen.dataset.moduleScreen);catalogApp.hidden=false;
          for(const pane of screen.querySelectorAll('[data-pane]'))screen.activatePane(pane.dataset.pane);
          draftFields.forEach((field,i)=>check(field.isConnected&&field.value===draftValues[i],'retained draft '+i+' in '+screen.id));
          check(JSON.stringify([saleDraft,purchaseDraft])===carts,'retained carts in '+screen.id);
        }
        catalogApp.hidden=true;showModule('inventory','Mặt hàng');catalogApp.hidden=false;
        check(getComputedStyle(document.querySelector('#product-form')).gridTemplateColumns.split(' ').length===4,'desktop four-column product form');
        for(const selector of ['.sidebar-note','.device-info']){
          const element=document.querySelector(selector);
          const ratio=parseFloat(getComputedStyle(element).fontSize)/parseFloat(getComputedStyle(element.parentElement).fontSize);
          check(Math.abs(ratio-.6)<.01,selector+' 60 percent text size');
        }
        catalogApp.hidden=true;showModule('expenses','Ghi chi phí');catalogApp.hidden=false;
        document.querySelector('#setup-card').hidden=true;
        document.querySelector('#actor-summary').textContent='Hồ sơ giả · Kế toán';
        document.querySelector('#account-name').textContent='Hồ sơ giả';
        const native=document.querySelector('#expense-form [name=expenseTime]');
        // Keep a focused empty editor in the local snapshot for separator inspection.
        native.value='';native.syncEditor();native.editor.focus();
        const amount=document.querySelector('#expense-form [name=amount]');change(amount,'10000000');
        document.querySelector('#sync-summary').textContent='Máy thử · 1 phiếu chờ · 1 xung đột cần đối soát';document.querySelector('#sync-summary').classList.add('attention');
        return JSON.stringify({checks,money:moneyInputs.length,dates:dates.length,errors});
        """#
        web.callAsyncJavaScript(script,arguments:[:],in:nil,in:.page){result in
            switch result {
            case .success(let value):
                print(value)
                guard let text=value as? String,let data=text.data(using:.utf8),let result=(try? JSONSerialization.jsonObject(with:data)) as? [String:Any],let errors=result["errors"] as? [String],errors.isEmpty else{exit(1)}
                let config=WKSnapshotConfiguration()
                web.takeSnapshot(with:config){image,error in
                    guard let image=image,let tiff=image.tiffRepresentation,let bitmap=NSBitmapImageRep(data:tiff),let png=bitmap.representation(using:.png,properties:[:]) else{print("FAIL screenshot");exit(1)}
                    let path=URL(fileURLWithPath:FileManager.default.currentDirectoryPath).appendingPathComponent(".local-logs/v12-webkit-controls.png")
                    do{try png.write(to:path);print("PASS WebKit controls and screenshot");exit(0)}catch{print("FAIL screenshot write");exit(1)}
                }
            case .failure(let error):print("FAIL WebKit controls: \(error)");exit(1)
            }
        }
    }
}
let check=ControlsCheck();web.navigationDelegate=check
let file=URL(fileURLWithPath:FileManager.default.currentDirectoryPath).appendingPathComponent("ui/index.html")
web.loadFileURL(file,allowingReadAccessTo:file.deletingLastPathComponent())
DispatchQueue.main.asyncAfter(deadline:.now()+45){print("FAIL WebKit timeout");exit(1)}
app.run()
