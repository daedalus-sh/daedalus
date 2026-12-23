@testable import DaedalusFeature
import Foundation
import Testing
import WebKit

/// The web view itself, against a stand-in for the box: the screens this app carries draw without it, and a
/// hostile page gets nothing it was not meant to.
@Suite(.serialized, .timeLimit(.minutes(2)))
struct PageShellTests {
    /// WebKit asks an optional delegate method by its Objective-C name: one that does not match is never
    /// called, and only a warning says so.
    @Test(arguments: [
        "webView:decidePolicyForNavigationAction:decisionHandler:",
        "webView:decidePolicyForNavigationResponse:decisionHandler:",
        "webViewWebContentProcessDidTerminate:",
        "webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:",
        "webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:",
        "webView:requestDeviceOrientationAndMotionPermissionForOrigin:initiatedByFrame:decisionHandler:",
        "webView:startURLSchemeTask:", "webView:stopURLSchemeTask:",
        "userContentController:didReceiveScriptMessage:replyHandler:",
    ])
    func webKitFindsEveryMethod(name: String) {
        #expect(PageShell(door: StandIn(), files: nil).responds(to: NSSelectorFromString(name)))
    }

    @Test func theScreensDrawWithoutTheBox() async throws {
        let box = StandIn()
        let shell = PageShell(door: box)
        defer { withExtendedLifetime(shell) {} }
        let web = shell.makeWebView()
        // WebKit counts no text as shown in a page without a size, and `innerText` is what is shown.
        web.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        try await until(web, "location.pathname === '/this-computer' && document.body.innerText.includes('Test iPhone')")
        #expect(box.asked.first?.url?.absoluteString == "https://box.invalid/operations/bootstrap")
        #expect(try await run(web, "return window.isSecureContext && typeof crypto.randomUUID === 'function'") as? Bool == true)
    }

    @Test func aHostilePageIsRefused() async throws {
        let (box, shell, web) = try await hostile()
        defer { withExtendedLifetime(shell) {} }
        let say = "return await webkit.messageHandlers.daedalus.postMessage(m).then(() => 'answered', e => 'refused: ' + e)"
        for message in [#"{"do":"token"}"#, #"{"do":"act","question":{"id":"nodes.command"}}"#,
                        #"{"do":"open_box","path":"https://x.example/"}"#, "x"] {
            let said = try await run(web, say, ["m": message]) as? String
            #expect(said?.hasPrefix("refused") == true, "\(message)")
        }
        // Nothing but a message leaves the page.
        for ask in ["fetch('https://example.com/')", "fetch('/operations/bootstrap')", "fetch('/index.html')",
                    "fetch('box://localhost/app-icon/iris')"] {
            #expect(try await run(web, "return await \(ask).then(() => 'answered', () => 'refused')") as? String == "refused",
                    "\(ask)")
        }
        #expect(box.asked.isEmpty)
        // No code from anywhere but the app's own files, and no frame.
        _ = try await run(web, """
            const s = document.createElement('script'); s.textContent = 'window.ran = 1'; document.body.append(s)
            const f = document.createElement('iframe'); f.src = '/index.html'; document.body.append(f)
            """)
        try await Task.sleep(for: .seconds(1))
        #expect(try await run(web, "return window.ran === undefined") as? Bool == true)
        #expect(try await run(web, "try { return frames[0].document.body.innerText.includes('hello') } catch { return false }") as? Bool == false)
    }

    @Test(arguments: ["https://example.com/", "http://example.com/", "data:text/html,x", "file:///etc/passwd",
                      "daedalus-app://other/", "/api/v1/me", "box://localhost/v1/me"])
    func aPageGoesNowhereElse(to address: String) async throws {
        let (_, shell, web) = try await hostile()
        defer { withExtendedLifetime(shell) {} }
        _ = try await run(web, "location.href = a", ["a": address])
        try await Task.sleep(for: .seconds(1))
        #expect(web.url == PageShell.home)
        #expect(try await run(web, "return document.body.innerText") as? String == "hello")
    }

    @Test func anAnswerHoldsNoToken() async throws {
        let (box, shell, web) = try await hostile()
        defer { withExtendedLifetime(shell) {} }
        box.answer = ("application/json", Data(#"{"value":1}"#.utf8))
        let said = try await run(web, "return JSON.stringify(await webkit.messageHandlers.daedalus.postMessage('{\"do\":\"bootstrap\"}'))")
        let text = try #require(said as? String)
        #expect(text.contains("box.invalid") && text.contains("200"))
        #expect(!text.contains(StandIn.token))
        #expect(box.asked.first?.value(forHTTPHeaderField: "Authorization") == "Bearer \(StandIn.token)")
    }

    @Test func aPictureIsDrawnAndNothingElseIsRead() async throws {
        let (box, shell, web) = try await hostile()
        defer { withExtendedLifetime(shell) {} }
        let draw = """
            const i = new Image(); i.src = a
            return await new Promise(done => { i.onload = () => done(i.naturalWidth); i.onerror = () => done(-1) })
            """
        let dot = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
        box.answer = ("image/png", try #require(Data(base64Encoded: dot)))
        #expect(try await run(web, draw, ["a": "box://localhost/app-icon/iris"]) as? Int == 1)
        #expect(box.asked.map(\.url?.path) == ["/api/app-icon/iris"])
        #expect(try await run(web, draw, ["a": "box://localhost/v1/me"]) as? Int == -1)
        #expect(box.asked.count == 1)
    }

    // MARK: Pieces

    private func hostile() async throws -> (StandIn, PageShell, WKWebView) {
        let files = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: files, withIntermediateDirectories: true)
        try Data("<!doctype html><p>hello</p>".utf8).write(to: files.appending(path: "index.html"))
        let box = StandIn()
        let shell = PageShell(door: box, files: files)
        let web = shell.makeWebView()
        try await until(web, "document.readyState === 'complete' && document.body.innerText === 'hello'")
        return (box, shell, web)
    }

    private func run(_ web: WKWebView, _ script: String, _ arguments: [String: Any] = [:]) async throws -> Any? {
        try await web.callAsyncJavaScript(script, arguments: arguments, in: nil, contentWorld: .page)
    }

    private func until(_ web: WKWebView, _ what: String) async throws {
        for _ in 0 ..< 150 {
            if (try? await run(web, "return \(what)")) as? Bool == true { return }
            try await Task.sleep(for: .milliseconds(200))
        }
        let seen = try? await run(web, "return location.href + ' ' + document.body.innerHTML")
        Issue.record("never: \(what). It showed \(String(describing: seen))")
    }
}

private final class StandIn: PageBox {
    static let token = "ddevice_stand-in"
    let appURL = URL(string: "https://box.invalid")
    var asked: [URLRequest] = []
    /// Nil: the box is out of reach.
    var answer: (kind: String, data: Data)?

    func carry(_ make: (URL, String) throws -> URLRequest) async throws -> (Data, HTTPURLResponse) {
        guard let appURL else { throw BoxError.notPaired }
        let request = try make(appURL, Self.token)
        asked.append(request)
        guard let answer, let url = request.url,
              let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil,
                                             headerFields: ["Content-Type": answer.kind])
        else { throw BoxError.unreachable("This device is offline.") }
        return (answer.data, response)
    }

    func device() async -> JSONValue {
        ["name": "Test iPhone", "model": "iPhone18,1", "os": "iOS 27.0", "app": "1.0 (1)", "memory": 8_000_000_000,
         "storage": .null, "battery": .null, "watch": .null, "box": "box.invalid", "link": .null, "handshake": .null,
         "error": .null]
    }
}
