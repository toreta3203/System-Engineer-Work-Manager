// 화면 동작 시험기 (macOS WebKit). 페이지를 열고 시험 스크립트를 넣은 뒤
// window.__uitest 에 담긴 결과를 출력한다. 실패가 하나라도 있으면 종료 코드 1.
// 사용: uitest <url> <test.js>   (창 너비: UITEST_WIDTH=390, 기본 1280)
// 시험 중 페이지가 옮겨 가면 새 페이지에도 시험 스크립트를 다시 넣는다.
import Cocoa
import WebKit

let args = CommandLine.arguments
guard args.count >= 3, let url = URL(string: args[1]), let script = try? String(contentsOfFile: args[2], encoding: .utf8) else {
    print("usage: uitest <url> <test.js>"); exit(2)
}

class D: NSObject, WKNavigationDelegate {
    let js: String
    init(_ js: String) { self.js = js }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
            webView.evaluateJavaScript(self.js) { _, err in
                if let err = err { print("script error:", err); exit(1) }
                self.poll(webView, 0)
            }
        }
    }
    func poll(_ web: WKWebView, _ n: Int) {
        web.evaluateJavaScript("window.__uitest ? JSON.stringify(window.__uitest) : ''") { r, _ in
            let s = (r as? String) ?? ""
            if s.isEmpty {
                if n > 250 { print("timeout"); exit(1) }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.poll(web, n + 1) }
                return
            }
            guard let data = s.data(using: .utf8),
                  let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else { print(s); exit(1) }
            var failed = 0
            for t in list {
                let ok = (t["ok"] as? Bool) ?? false
                if !ok { failed += 1 }
                print(ok ? "ok  " : "FAIL", t["name"] ?? "", (t["detail"] as? String).map { ok ? "" : "— \($0)" } ?? "")
            }
            print("\(list.count - failed) passed, \(failed) failed")
            exit(failed == 0 ? 0 : 1)
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let width = Double(ProcessInfo.processInfo.environment["UITEST_WIDTH"] ?? "") ?? 1280
let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 900), styleMask: [.borderless], backing: .buffered, defer: false)
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: width, height: 900))
win.contentView = web
let d = D(script)
web.navigationDelegate = d
web.load(URLRequest(url: url))
DispatchQueue.main.asyncAfter(deadline: .now() + 30) { print("timeout"); exit(2) }
app.run()
