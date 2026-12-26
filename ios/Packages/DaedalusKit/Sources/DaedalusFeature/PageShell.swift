import UIKit
import WebKit

/// The one web view, which is the app once it is paired, and everything it may do. The pages are files of this
/// app; what they ask for arrives as a message and leaves through `Box`, which adds the token. The page is
/// treated as if it were hostile: `PageDoor` reads what it says, and nothing it loads or opens leaves here
/// unread.
///
/// The web view is held weakly: its configuration holds this object, and the screen holds the web view.
@Observable
final class PageShell: NSObject {
    /// The page's process died again and again: the screen says so and stops.
    private(set) var gaveUp = false
    /// The app of the home that is open over the page.
    var opened: HomeApp?

    @ObservationIgnored private weak var web: WKWebView?
    @ObservationIgnored private let door: any PageBox
    @ObservationIgnored private let files: URL?
    @ObservationIgnored private let keeper: Keeper
    /// Pictures on their way. A task WebKit stopped must never be answered: that raises.
    @ObservationIgnored private var pictures: [ObjectIdentifier: Task<Void, Never>] = [:]
    @ObservationIgnored private var deaths: [Date] = []
    /// The page died out of sight: it loads again when it is seen.
    @ObservationIgnored private var gone = false

    static let home = URL(string: "\(PageDoor.scheme)://\(PageDoor.host)/")!

    init(door: any PageBox = Box.shared, files: URL? = Bundle.module.url(forResource: "Screens", withExtension: nil),
         keeper: Keeper = .shared) {
        self.door = door
        self.files = files
        self.keeper = keeper
    }

    func makeWebView() -> WKWebView {
        let configuration = WKWebViewConfiguration()
        // The page keeps nothing itself: what may be kept, `Keeper` keeps.
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(self, forURLScheme: PageDoor.scheme)
        configuration.setURLSchemeHandler(self, forURLScheme: PageDoor.pictureScheme)
        configuration.userContentController.addScriptMessageHandler(self, contentWorld: .page, name: "daedalus")
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        configuration.dataDetectorTypes = []
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = self
        web.uiDelegate = self
        web.allowsBackForwardNavigationGestures = true
        web.allowsLinkPreview = false
        // The page keeps clear of the edges itself (`env(safe-area-inset-*)`), so it can draw under them.
        web.scrollView.contentInsetAdjustmentBehavior = .never
        // The launch screen's colour until the page has drawn, and behind it when it is pulled.
        web.isOpaque = false
        web.backgroundColor = .canvas
        web.scrollView.backgroundColor = .canvas
        #if DEBUG
        web.isInspectable = true
        #endif
        self.web = web
        door.moved = { [weak self] in self?.look() }
        web.load(URLRequest(url: Self.home))
        return web
    }

    /// Back in the foreground.
    func returned() {
        guard gone else { return }
        gone = false
        web?.reload()
    }

    func tryAgain() {
        deaths = []
        gaveUp = false
    }

    /// The page looks for itself whether the server answers now.
    private func look() {
        web?.evaluateJavaScript("dispatchEvent(new Event('daedalus:look'))", completionHandler: nil)
    }

    private func open(_ url: URL) {
        UIApplication.shared.open(url)
    }
}

/// What the pages need of the app: `Box`, or a stand-in under test.
protocol PageBox: AnyObject {
    /// To be called when what this device can reach may have changed.
    var moved: (() -> Void)? { get set }
    /// Where the box is, once this device is paired.
    var appURL: URL? { get }
    /// One request of the pages', with this device's token on it.
    func carry(_ make: (URL, String) throws -> URLRequest) async throws -> (Data, HTTPURLResponse)
    /// This device, as it stands: no key and no token in it.
    func device() async -> JSONValue
    func repair() async
    /// Ask the person whether to unpair. The page is not told the answer: it is gone, or nothing happened.
    func askToUnpair()
}

// MARK: What the page says

extension PageShell: WKScriptMessageHandlerWithReply {
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void) {
        let origin = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, origin.protocol == PageDoor.scheme, origin.host == PageDoor.host,
              let text = message.body as? String
        else { return replyHandler(nil, "The app could not read that.") }
        Task {
            do {
                replyHandler(try await answer(text), nil)
            } catch {
                replyHandler(nil, error.localizedDescription)
            }
        }
    }

    private func answer(_ text: String) async throws -> Any {
        switch try PageDoor.read(text) {
        case .bootstrap(kept: true):
            return await recall(Keeper.bootstrap)
        case .bootstrap:
            return try await ask(Keeper.bootstrap) { try PageDoor.bootstrap(app: $0, token: $1) }
        case .act(_, _, let name, kept: true):
            return await recall(name)
        case .act(let id, let body, let name, _):
            return try await ask(name) { try PageDoor.action(id, body: body, app: $0, token: $1) }
        case .device:
            return try JSONSerialization.jsonObject(with: JSONEncoder().encode(await door.device()))
        case .openBox(let path):
            guard let app = door.appURL, !PageDoor.overTheLink(app), let url = PageDoor.boxURL(path, app: app) else {
                throw PageDoor.Refusal("Your home has no such page.")
            }
            open(url)
        case .repair:
            await door.repair()
        case .unpair:
            door.askToUnpair()
        case .haptic(let kind):
            UINotificationFeedbackGenerator().notificationOccurred(kind == .done ? .success : .error)
        }
        return NSNull()
    }

    /// The server's answer, kept under `name` when it is one to keep.
    private func ask(_ name: String?, _ make: (URL, String) throws -> URLRequest) async throws -> [String: Any] {
        let turn = await keeper.turn
        let data: Data, response: HTTPURLResponse
        do {
            (data, response) = try await door.carry(make)
        } catch let refusal as PageDoor.Refusal {
            throw refusal
        } catch BoxError.away(let trouble) {
            return said(0, nil, trouble: trouble)
        } catch {
            // The app was closed, or starts again: that says nothing of the server.
            return said(0, nil)
        }
        let body = try PageDoor.body(response, data: data)
        if response.statusCode == 401 {
            await keeper.drop()
            return said(401, body, trouble: .removed)
        }
        if response.statusCode == 200, let body {
            if name == Keeper.bootstrap {
                await keeper.belongs(to: PageDoor.reader(body))
                await keeper.keep(body, as: Keeper.bootstrap, turn: keeper.turn)
            } else if let name {
                await keeper.keep(body, as: name, turn: turn)
            }
        }
        return said(response.statusCode, body)
    }

    /// The last answer this device holds. Nothing is sent.
    private func recall(_ name: String?) async -> Any {
        guard let name, let kept = await keeper.answer(name) else { return NSNull() }
        var said = said(200, kept.body)
        said["asOf"] = (kept.at.timeIntervalSince1970 * 1000).rounded()
        return said
    }

    private func said(_ status: Int, _ body: String?, trouble: Trouble? = nil) -> [String: Any] {
        var said: [String: Any] = ["status": status, "body": body ?? NSNull(), "host": door.appURL?.host() ?? NSNull()]
        if let trouble { said["trouble"] = trouble.rawValue }
        return said
    }
}

// MARK: What the page loads

extension PageShell: WKURLSchemeHandler {
    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return task.didFailWithError(URLError(.badURL)) }
        if url.scheme == PageDoor.pictureScheme {
            let key = ObjectIdentifier(task)
            pictures[key] = Task {
                let found = await self.picture(url)
                guard pictures.removeValue(forKey: key) != nil else { return }
                guard let found else { return Self.answer(task, status: 404, headers: [:], data: Data()) }
                Self.answer(task, status: 200, headers: PageFiles.pictureHeaders(kind: found.kind, count: found.data.count),
                            data: found.data)
            }
        } else {
            file(url, for: task)
        }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        pictures.removeValue(forKey: ObjectIdentifier(task))?.cancel()
    }

    private func file(_ url: URL, for task: any WKURLSchemeTask) {
        guard let files, PageDoor.isOurs(url),
              let name = PageFiles.file(for: url, isThere: { Self.isFile(files.appending(path: $0)) }),
              let data = try? Data(contentsOf: files.appending(path: name))
        else { return Self.answer(task, status: 404, headers: PageFiles.headers(kind: "text/plain", count: 0), data: Data()) }
        Self.answer(task, status: 200, headers: PageFiles.headers(kind: PageFiles.kind(name), count: data.count), data: data)
    }

    private static func isFile(_ url: URL) -> Bool {
        (try? url.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile == true
    }

    private func picture(_ url: URL) async -> (kind: String, data: Data)? {
        guard let (data, response) = try? await door.carry({ try PageDoor.picture(url, app: $0, token: $1) }),
              let kind = PageDoor.pictureKind(response, data: data)
        else { return nil }
        return (kind, data)
    }

    private static func answer(_ task: any WKURLSchemeTask, status: Int, headers: [String: String], data: Data) {
        guard let url = task.request.url,
              let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)
        else { return task.didFailWithError(URLError(.badServerResponse)) }
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }
}

// MARK: Where the page goes

extension PageShell: WKNavigationDelegate, WKUIDelegate {
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        let inPlace = action.targetFrame?.isMainFrame == true
        guard let url = action.request.url, inPlace || action.targetFrame == nil else { return decisionHandler(.cancel) }
        switch PageDoor.way(url, app: door.appURL) {
        case .stay where inPlace && !action.shouldPerformDownload:
            return decisionHandler(.allow)
        // A link that asked for a window of its own.
        case .stay where action.targetFrame == nil && action.navigationType == .linkActivated:
            webView.load(URLRequest(url: url))
        case .inside(let page) where action.navigationType == .linkActivated:
            webView.load(URLRequest(url: page))
        case .app(let url) where action.navigationType == .linkActivated:
            opened = HomeApp(url: url)
        // Out of the app only through a link. A script can press one too: WebKit calls that a tap, and Safari
        // coming to the front is what shows it.
        case .out(let link) where action.navigationType == .linkActivated:
            open(link)
        default:
            break
        }
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationResponsePolicy) -> Void) {
        decisionHandler(response.canShowMIMEType ? .allow : .cancel)
    }

    /// iOS ends a page's process to get its memory back, mostly out of sight.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        guard UIApplication.shared.applicationState != .background else {
            gone = true
            return
        }
        deaths = deaths.filter { $0.timeIntervalSinceNow > -60 } + [.now]
        // It keeps its address, its history and its scroll: the person comes back to where they were.
        if deaths.count > 3 { gaveUp = true } else { webView.reload() }
    }

    /// No second window: a link that asked for one was read above.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? { nil }

    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin,
                 initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
                 decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void) {
        decisionHandler(.deny)
    }

    func webView(_ webView: WKWebView, requestDeviceOrientationAndMotionPermissionFor origin: WKSecurityOrigin,
                 initiatedByFrame frame: WKFrameInfo,
                 decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void) {
        decisionHandler(.deny)
    }
}
