// macOS WebKit layout regression. No Tauri process, database or real data.
// Run from the repository root: swift ui/layout-check.swift
import Cocoa
import WebKit

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1366, height: 768),
                      styleMask: [.borderless], backing: .buffered, defer: false)
let web = WKWebView(frame: window.contentView!.bounds)
web.autoresizingMask = [.width, .height]
window.contentView!.addSubview(web)

final class LayoutCheck: NSObject, WKNavigationDelegate {
    let sizes = [(1366,768), (1280,720), (1024,768), (800,600), (640,720), (390,844), (320,640)]
    let modules = ["overview", "sales", "inventory", "purchasing", "debt", "expenses", "reports", "system"]
    var index = 0
    var checked = 0
    var failures = 0

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { next() }

    func next() {
        guard index < sizes.count else {
            print("WebKit: \(checked) layout checks; \(failures) failures")
            exit(failures == 0 ? 0 : 1)
        }
        let (width,height) = sizes[index]
        window.setContentSize(NSSize(width: width, height: height))
        web.setFrameSize(NSSize(width: width, height: height))
        let script = #"""
        (async () => {
          // Keep navigation read-free and insert only invented option labels.
          catalogApp.hidden=true;
          document.querySelector('#setup-card').hidden=true;
          for(const select of document.querySelectorAll('select')) {
            if(!select.options.length)select.add(new Option('WALK-IN · Khách lẻ văn bản giả để thử bố cục', 'FAKE'));
            const longest=[...select.options].sort((a,b)=>b.text.length-a.text.length)[0];
            select.value=longest.value;updateSelectValue(select);
          }
          const range=overviewRange(Date.parse('2027-01-01T12:00:00+07:00')/1000,{kind:'week'});
          const total={revenue:70000,expenses:7000,profit:63000,returns:0};
          const debt={total:1000n,rows:[],note:''};
          dashboard.innerHTML=revenuePanel(range,range.buckets.map(()=>({...total,revenue:10000})),total)
            +productPanel([{key_id:1,name:'Mặt hàng giả để kiểm tra bố cục',net_revenue:70000}],range)
            +balancePanels({customer:debt,supplier:debt,stock:{total:1000n,stores:[{id:'FAKE-W',name:'Kho giả',total:1000n,rows:[]}]}},range)
            +financePanel({available:false},range);
          await Promise.resolve();
          const failures=[];
          const check=(name)=>{
            const root=document.documentElement;
            if(root.scrollWidth>innerWidth+1)failures.push(name+': document overflow');
            for(const node of document.querySelectorAll('.module-content,.module-screen:not([hidden]),.module-screen:not([hidden]) form,.module-screen:not([hidden]) input,.module-screen:not([hidden]) select,.module-screen:not([hidden]) textarea,.module-screen:not([hidden]) button,.device-info')) {
              if(!node.getClientRects().length)continue;
              const rect=node.getBoundingClientRect();
              if(rect.right>innerWidth+1 || rect.left < -1)failures.push(name+': outside viewport '+(node.id||node.tagName));
              if(node.scrollWidth>node.clientWidth+1)failures.push(name+': content overflow '+(node.id||node.tagName));
            }
            const content=document.querySelector('.module-content').getBoundingClientRect();
            const footer=document.querySelector('.device-info').getBoundingClientRect();
            if(content.bottom>footer.top+1 || footer.bottom>innerHeight+1)failures.push(name+': footer overlap');
            if(name==='system · Nhập CSV') {
              const button=document.querySelector('#import-form button');
              const text=document.createRange();text.selectNodeContents(button);
              if(text.getClientRects().length!==1)failures.push('CSV preview text wraps');
            }
          };
          let checks=0;
          for(const module of MODULES) {
            catalogApp.hidden=true;showModule(module);catalogApp.hidden=false;
            if(module==='debt')document.querySelector('#loan-form').hidden=false;
            const screen=document.querySelector('#module-'+module);
            const names=[...new Set([...screen.querySelectorAll('[data-pane]')].map(p=>p.dataset.pane))];
            if(names.length)for(const pane of names){screen.activatePane(pane);check(module+' · '+pane);checks++;}
            else {check(module);checks++;}
          }
          const footer=document.querySelector('.device-info');
          footer.open=true;check('status open');footer.open=false;
          catalogApp.hidden=true;document.querySelector('#setup-card').hidden=false;
          if(document.documentElement.scrollWidth>innerWidth+1)failures.push('setup overflow');
          document.querySelector('#role-picker').hidden=true;
          document.querySelector('#auth-panel').hidden=false;
          if(document.documentElement.scrollWidth>innerWidth+1)failures.push('auth overflow');
          document.querySelector('#auth-panel').hidden=true;
          document.querySelector('#role-picker').hidden=false;
          return JSON.stringify({failures,checks:checks+3});
        })()
        """#.replacingOccurrences(of: "MODULES", with: String(data: try! JSONSerialization.data(withJSONObject: modules), encoding: .utf8)!)
        // callAsyncJavaScript awaits the promise before returning its result.
        web.callAsyncJavaScript("return await " + script, arguments: [:], in: nil, in: .page) { result in
            switch result {
            case .success(let value):
                let errors = (value as? String).flatMap { $0.data(using: .utf8) }
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String:Any] } ?? [:]
                let count=errors["checks"] as? Int ?? 0
                let failures=errors["failures"] as? [String] ?? ["Invalid result"]
                self.checked += count
                self.failures += failures.count
                print("\(width)x\(height): \(failures.isEmpty ? "PASS" : "FAIL")")
                for error in failures { print(error) }
            case .failure:
                self.failures += 1
                print("\(width)x\(height): FAIL JavaScript execution")
            }
            self.index += 1
            self.next()
        }
    }
}
let check = LayoutCheck()
web.navigationDelegate = check
let file = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent("ui/index.html")
web.loadFileURL(file, allowingReadAccessTo: file.deletingLastPathComponent())
DispatchQueue.main.asyncAfter(deadline: .now() + 45) { print("FAIL WebKit timeout"); exit(1) }
app.run()
