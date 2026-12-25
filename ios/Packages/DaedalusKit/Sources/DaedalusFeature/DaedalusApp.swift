import BackgroundTasks
import SwiftUI
import WebKit

/// The app's one product. The app target embeds `DaedalusApp.rootView`, calls `launch()` when it starts
/// and forwards its background refresh to `refresh()`.
public enum DaedalusApp {
    public static var rootView: some View { AppRoot() }

    /// The background refresh's identifier. Config/Info.plist permits it by the same spelling.
    public static var refreshTask: String { (Bundle.main.bundleIdentifier ?? "") + ".report" }

    /// Every start of the app, in the foreground or not: listen to the watch, which may be why iOS
    /// started it.
    public static func launch() {
        WatchBridge.shared.start()
    }

    /// iOS woke the app for a refresh: ask for the next one, and report this device (and its watch).
    public static func refresh() async {
        scheduleRefresh()
        await Box.shared.reportInBackground()
    }

    /// Ask iOS for a refresh, no sooner than a quarter of an hour from now. When it comes is iOS's
    /// call: a few times a day for an app opened now and then, never once the app is swiped away.
    static func scheduleRefresh() {
        Task {
            let request = BGAppRefreshTaskRequest(identifier: refreshTask)
            request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
            try? await BGTaskScheduler.shared.submitTaskRequest(request)
        }
    }
}

/// Unpaired, the app is one screen: scan the code. Paired, it is the page, whole screen, server or not.
struct AppRoot: View {
    @State private var box = Box.shared
    @State private var offered: PairLink?
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        Group {
            if !box.isPaired {
                PairView()
            } else if box.opensPages {
                PageScreen()
                    // The node reports itself while the app is open: now, then every minute, and the watch is
                    // told how the server is as often. Closed, the node reports when iOS grants a refresh
                    // (`DaedalusApp.refresh`) or the watch asks.
                    .task(id: box.epoch) {
                        while !Task.isCancelled {
                            await box.reportDevice()
                            await box.tellWatch()
                            try? await Task.sleep(for: .seconds(60))
                        }
                    }
            } else {
                ContentUnavailableView {
                    Label("Pair again", systemImage: "qrcode")
                } description: {
                    Text("It was added before a home asked its owner to approve each one. Add it again with a new code.")
                } actions: {
                    Button("Pair again") { Task { await box.unpair() } }
                        .buttonStyle(.borderedProminent)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(DS.canvas, ignoresSafeAreaEdges: .all)
        .tint(DS.brand)
        // A link can come from anywhere, so the server it names is confirmed; a scan is its own confirmation.
        .onOpenURL { offered = PairLink(string: $0.absoluteString) }
        .confirmationDialog("Pair with \(offered?.host ?? "this home")?",
                            isPresented: Binding(get: { offered != nil }, set: { if !$0 { offered = nil } }),
                            titleVisibility: .visible) {
            Button("Pair with \(offered?.host ?? "it")") {
                guard let link = offered else { return }
                Task {
                    await box.unpair()
                    box.pair(link)
                }
            }
        } message: {
            Text(box.pairing.map { "This app forgets \($0.boxName)." } ?? "Only if you asked for this code at your own home.")
        }
        .alert("Unpair this app?", isPresented: $box.askingToUnpair) {
            Button("Unpair", role: .destructive) { Task { await box.unpair() } }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It forgets \(box.pairing?.boxName ?? "your home") and everything it kept from it. To use it again, scan a new code.")
        }
        // From the first value on: an app iOS started in the background may meet its scene late.
        .onChange(of: scenePhase, initial: true) { _, phase in
            switch phase {
            case .background:
                DaedalusApp.scheduleRefresh()
                Task { await box.suspend() }
            case .active: box.resume()
            default: break
            }
        }
    }
}

/// The page, under the clock and behind the keyboard: it keeps clear of both itself.
private struct PageScreen: View {
    @State private var box = Box.shared
    @State private var shell = PageShell()

    var body: some View {
        if shell.gaveUp {
            ContentUnavailableView {
                Label("Daedalus keeps stopping", systemImage: "exclamationmark.triangle")
            } description: {
                Text("It may be short of memory. Nothing is lost.")
            } actions: {
                Button("Try again") { shell.tryAgain() }
                    .buttonStyle(.borderedProminent)
            }
        } else {
            PageView(shell: shell)
                .ignoresSafeArea()
                .onChange(of: box.epoch) { shell.returned() }
                .fullScreenCover(item: $shell.opened) { AppScreen(app: $0) }
        }
    }
}

private struct PageView: UIViewRepresentable {
    let shell: PageShell

    func makeUIView(context: Context) -> WKWebView { shell.makeWebView() }
    func updateUIView(_ web: WKWebView, context: Context) {}
}
