import SwiftUI
import UIKit

/// What little this app draws itself (pairing, and the words for a page that will not start) has the pages'
/// own look: their canvas and one accent.
enum DS {
    static let brand = Color(light: 0xE2795A, dark: 0xE2795A)
    static let canvas = Color(uiColor: .canvas)
    static let radius: CGFloat = 14
}

extension UIColor {
    /// The pages' background (ui/src/theme.css, `--background`), and the launch screen's (`LaunchBackground` in
    /// the app's assets): the three are one colour, so nothing flashes between them.
    nonisolated static var canvas: UIColor { UIColor(light: 0xFDFDFD, dark: 0x1C1C1E) }

    /// A colour that follows the light/dark appearance, from two `0xRRGGBB` values.
    ///
    /// The provider must stay `@Sendable` (nonisolated). SwiftUI resolves colors on its async render thread
    /// while something animates; a provider inferred as main-actor code (this package's default isolation)
    /// traps there with `_dispatch_assert_queue_fail`. `ThemeThreadingTests` guards it.
    nonisolated convenience init(light: UInt32, dark: UInt32) {
        self.init { @Sendable traits in
            let hex = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: CGFloat((hex >> 16) & 0xFF) / 255,
                           green: CGFloat((hex >> 8) & 0xFF) / 255,
                           blue: CGFloat(hex & 0xFF) / 255,
                           alpha: 1)
        }
    }
}

extension Color {
    nonisolated init(light: UInt32, dark: UInt32) { self.init(uiColor: UIColor(light: light, dark: dark)) }
}

/// The daedalus mark: a square labyrinth drawn as one unbroken line (the web app's icon.svg).
/// Nonisolated with plain values only: SwiftUI may ask a shape for its path off the main thread.
nonisolated struct LabyrinthMark: Shape {
    func path(in rect: CGRect) -> Path {
        let points: [(CGFloat, CGFloat)] = [
            (16, 16), (16, 20), (12, 20), (12, 12), (20, 12), (20, 24), (8, 24),
            (8, 8), (24, 8), (24, 28), (4, 28), (4, 4), (28, 4),
        ]
        let scale = min(rect.width, rect.height) / 32
        var path = Path()
        for (index, point) in points.enumerated() {
            let at = CGPoint(x: rect.minX + point.0 * scale, y: rect.minY + point.1 * scale)
            if index == 0 { path.move(to: at) } else { path.addLine(to: at) }
        }
        return path
    }
}
