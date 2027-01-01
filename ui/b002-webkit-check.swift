// Native macOS WebKit runner. Only invented fixtures; no business database.
import Cocoa
import WebKit
let app=NSApplication.shared
app.setActivationPolicy(.prohibited)
let window=NSWindow(contentRect:NSRect(x:0,y:0,width:1366,height:768),styleMask:[.borderless],backing:.buffered,defer:false)
let config=WKWebViewConfiguration()
config.userContentController.addUserScript(WKUserScript(source:"localStorage.clear(); window.fixtureCalls=[]; window.fixtureCommand=async()=>[]; window.__TAURI__={core:{invoke:(c,a)=>{fixtureCalls.push({c,a});return window.fixtureCommand(c,a);}}};",injectionTime:.atDocumentStart,forMainFrameOnly:true))
let web=WKWebView(frame:window.contentView!.bounds,configuration:config)
window.contentView!.addSubview(web)
let root=URL(fileURLWithPath:FileManager.default.currentDirectoryPath)
let scriptName=CommandLine.arguments.dropFirst().first ?? "ui/b002-recovery.dom.js"
final class Check:NSObject,WKNavigationDelegate {
    let sizes:[(Int,Int,Double)]=CommandLine.arguments.contains("--layouts") ? [(1366,768,1),(1280,720,1),(1024,768,1),(960,680,1),(720,520,1),(1366,768,1.5),(1280,720,1.5),(1024,768,1.5),(960,680,1.5),(720,520,1.5)] : [(1366,768,1)]
    var index=0,total=0,failures=0
    func webView(_ webView:WKWebView,didFinish navigation:WKNavigation!) {next()}
    func next(){
        guard index<sizes.count else {print("TOTAL: \(total) checks; \(failures) failures");exit(failures==0 ? 0:1)}
        let (width,height,zoom)=sizes[index]
        window.setContentSize(NSSize(width:width,height:height));web.setFrameSize(NSSize(width:width,height:height));web.pageZoom=zoom
        do {
            let script=try String(contentsOf:root.appendingPathComponent(scriptName),encoding:.utf8)
            web.callAsyncJavaScript(script,arguments:[:],in:nil,in:.page){result in
                switch result {
                case .success(let value):
                    guard let text=value as? String,let data=text.data(using:.utf8),let result=(try? JSONSerialization.jsonObject(with:data)) as? [String:Any],let errors=result["errors"] as? [String] else {print("FAIL invalid test result");exit(1)}
                    print("\(width)x\(height) zoom \(zoom): \(text)")
                    self.total += result["checks"] as? Int ?? 0;self.failures += errors.count
                    self.index += 1;self.next()
                case .failure(let error):print("FAIL WebKit: \(error)");exit(1)
                }
            }
        }catch{print("FAIL reading test script");exit(1)}
    }
}
let check=Check();web.navigationDelegate=check
let file=root.appendingPathComponent("ui/index.html")
web.loadFileURL(file,allowingReadAccessTo:root.appendingPathComponent("ui"))
DispatchQueue.main.asyncAfter(deadline:.now()+55){print("FAIL WebKit timeout");exit(1)}
app.run()
