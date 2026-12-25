import CryptoKit
import SwiftUI
import WebKit

/// An app of the home, opened by its name (`http://photos.localhost`).
struct HomeApp: Identifiable, Hashable {
    var url: URL
    var id: URL { url }
    var name: String { url.host()?.split(separator: ".").first.map(String.init) ?? "" }
}

/// The app, whole screen, under a bar that says which it is and closes it.
struct AppScreen: View {
    let app: HomeApp
    @State private var box = Box.shared
    @State private var guide = AppGuide()
    /// The last one stays while the app is out of sight, so that the page does.
    @State private var way: ProxyAccess?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if let trouble = guide.trouble {
                    ContentUnavailableView {
                        Label("\(app.name) does not open", systemImage: "exclamationmark.triangle")
                    } description: {
                        Text(trouble)
                    } actions: {
                        Button("Try again") { Task { await open() } }
                            .buttonStyle(.borderedProminent)
                    }
                } else if let way, let node = box.pairing?.nodeID {
                    AppView(app: app, way: way, store: AppGuide.store(for: app, of: node), guide: guide)
                } else {
                    ProgressView()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .navigationTitle(app.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } }
            }
        }
        // The way there is new after each return to the foreground.
        .onChange(of: box.apps, initial: true) { _, apps in way = apps ?? way }
        .task(id: box.epoch) { await open() }
    }

    private func open() async {
        guide.trouble = nil
        await box.reportDevice()
        if box.apps == nil { guide.trouble = "Your home does not answer." }
    }
}

private struct AppView: UIViewRepresentable {
    let app: HomeApp
    let way: ProxyAccess
    let store: WKWebsiteDataStore
    let guide: AppGuide

    func makeUIView(context: Context) -> WKWebView {
        store.proxyConfigurations = Box.proxies(way, only: PageDoor.host)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = store
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = guide
        web.uiDelegate = guide
        web.allowsBackForwardNavigationGestures = true
        web.load(URLRequest(url: app.url))
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {
        web.configuration.websiteDataStore.proxyConfigurations = Box.proxies(way, only: PageDoor.host)
    }
}

/// Where an app's page may go: its own name in place, anywhere else in Safari and only through a link.
@Observable
final class AppGuide: NSObject, WKNavigationDelegate, WKUIDelegate {
    var trouble: String?

    /// What an app keeps on this device: cookies and all, apart from every other app's.
    static func store(for app: HomeApp, of node: String) -> WKWebsiteDataStore {
        let name = Array(SHA256.hash(data: Data("\(node) \(app.url.host() ?? "")".utf8)))
        let id = name.withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
        return WKWebsiteDataStore(forIdentifier: id)
    }

    /// The home was left: nothing its apps kept stays.
    static func forgetAll() async {
        for id in await WKWebsiteDataStore.allDataStoreIdentifiers {
            try? await WKWebsiteDataStore.remove(forIdentifier: id)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url, action.targetFrame?.isMainFrame != false else { return decisionHandler(.allow) }
        // The first page is the app's own; from then on its name is the page's.
        let own = webView.url?.host() ?? url.host()
        let stays = url.scheme == "http" && url.host() == own
        if stays, action.targetFrame != nil { return decisionHandler(.allow) }
        if stays {
            webView.load(action.request)
        } else if action.navigationType == .linkActivated, ["https", "http"].contains(url.scheme) {
            UIApplication.shared.open(url)
        }
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
        guard (error as? URLError)?.code != .cancelled, (error as NSError).domain != WKErrorDomain else { return }
        trouble = "Your home does not answer."
    }
}
