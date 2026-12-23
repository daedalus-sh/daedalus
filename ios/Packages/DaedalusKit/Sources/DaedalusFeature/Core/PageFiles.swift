import Foundation

/// The pages' files, carried inside the app (`Screens/`, the interface's own build), and how each is served.
nonisolated enum PageFiles {
    /// The interface draws and asks through the app, and reaches nothing by itself: no request, no frame, no
    /// form. Pictures are the exception, from the box through the app and from the web's https.
    static let policy = """
        default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
        img-src 'self' data: blob: https: box:; font-src 'self' data:; connect-src 'none'; frame-src 'none'; \
        worker-src 'none'; form-action 'none'; base-uri 'none'; object-src 'none'
        """

    /// The file an address means: one that is there, else the one page, which reads the address itself. Nil
    /// for an address that climbs out, or a part of the build that is not there.
    static func file(for url: URL, isThere: (String) -> Bool) -> String? {
        let parts = url.path(percentEncoded: false).split(separator: "/")
        guard parts.allSatisfy({ !$0.hasPrefix(".") && !$0.contains("\\") && !$0.contains("\0") }) else { return nil }
        let path = parts.joined(separator: "/")
        if !path.isEmpty, isThere(path) { return path }
        return parts.first == "assets" ? nil : "index.html"
    }

    static func kind(_ file: String) -> String {
        switch file.split(separator: ".").last {
        case "html": "text/html; charset=utf-8"
        case "js": "text/javascript; charset=utf-8"
        case "css": "text/css; charset=utf-8"
        case "json": "application/json"
        case "svg": "image/svg+xml"
        case "png": "image/png"
        case "webp": "image/webp"
        case "ico": "image/x-icon"
        case "woff2": "font/woff2"
        default: "application/octet-stream"
        }
    }

    static func headers(kind: String, count: Int) -> [String: String] {
        ["Content-Type": kind, "Content-Length": "\(count)", "Cache-Control": "no-store",
         "Content-Security-Policy": policy, "X-Content-Type-Options": "nosniff", "Referrer-Policy": "no-referrer"]
    }

    /// A picture is only ever drawn: opened by itself it may run nothing.
    static func pictureHeaders(kind: String, count: Int) -> [String: String] {
        ["Content-Type": kind, "Content-Length": "\(count)", "Cache-Control": "private, max-age=300",
         "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; sandbox",
         "X-Content-Type-Options": "nosniff"]
    }
}
