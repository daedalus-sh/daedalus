import SwiftUI
import WebKit

/// The box's own screens, the ones a browser and the desktop app show, inside this app. The web view is
/// made when the tab is first opened, so a start in the background makes none.
struct ScreensView: View {
    @State private var box = Box.shared
    @State private var shell = PageShell()

    var body: some View {
        if !box.opensScreens {
            ContentUnavailableView {
                Label("Pair again to see these screens", systemImage: "qrcode")
            } description: {
                Text("This device joined before the box asked an owner to approve it, and its key does not open them. In Overview, open Settings (the gear), unpair it, then scan a new code.")
            }
        } else if shell.gaveUp {
            ContentUnavailableView {
                Label("The page keeps stopping", systemImage: "exclamationmark.triangle")
            } description: {
                Text("The other tabs still work.")
            } actions: {
                Button("Try again") { shell.tryAgain() }
            }
        } else {
            PageView(shell: shell)
                // The keyboard too: the page scrolls its own field above it.
                .ignoresSafeArea()
                .onChange(of: box.epoch) { shell.returned() }
        }
    }
}

private struct PageView: UIViewRepresentable {
    let shell: PageShell

    func makeUIView(context: Context) -> WKWebView { shell.makeWebView() }
    func updateUIView(_ web: WKWebView, context: Context) {}
}
