import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// What the pages inside the app may ask of it: an action by name, who may use what, four pictures, this
/// device's own facts, and a page of the box in Safari. Nothing here takes an address or gives a key away.
///
/// The page is not trusted. This reads each message whole, refuses anything it does not know, and builds
/// the request itself; the token is added here and never goes back.
nonisolated enum PageDoor {
    /// The pages' own scheme and the pictures', both served by the app (`PageShell`).
    static let scheme = "daedalus-app"
    static let pictureScheme = "box"
    /// A web view counts localhost as a secure place, which `crypto.randomUUID` asks for.
    static let host = "localhost"

    static let askLimit = 2 * 1024 * 1024
    static let answerLimit = 8 * 1024 * 1024
    static let pictureLimit = 16 * 1024 * 1024
    static let patience: TimeInterval = 15

    enum Ask: Equatable, Sendable {
        case bootstrap
        case act(id: String, body: Data)
        case device
        case openBox(path: String)
    }

    /// Words for the page. They name no address and no key.
    struct Refusal: Error, Equatable, LocalizedError, Sendable {
        var why: String
        var errorDescription: String? { why }
        init(_ why: String) { self.why = why }
    }

    // MARK: What was asked

    /// One message, as `phone.ts` writes it: JSON text with exactly the keys its kind has.
    static func read(_ message: String) throws -> Ask {
        guard message.utf8.count <= askLimit else { throw Refusal("That is too much to ask at once.") }
        let said = try object(try? JSONSerialization.jsonObject(with: Data(message.utf8)))
        switch said["do"] as? String {
        case "bootstrap":
            try only(["do"], in: said)
            return .bootstrap
        case "device":
            try only(["do"], in: said)
            return .device
        case "open_box":
            try only(["do", "path"], in: said)
            guard let path = said["path"] as? String else { throw unread }
            return .openBox(path: path)
        case "act":
            try only(["do", "question"], in: said)
            return try act(try object(said["question"]))
        default:
            throw unread
        }
    }

    private static func act(_ question: [String: Any]) throws -> Ask {
        try only(["id", "version", "requestId", "revision", "input"], in: question)
        guard let id = question["id"] as? String, PageAction.names.contains(id) else {
            throw Refusal("This app knows no such action.")
        }
        guard question["version"] is Int,
              let request = question["requestId"] as? String, UUID(uuidString: request) != nil,
              let revision = question["revision"] as? String, !revision.isEmpty, revision.utf8.count <= 256
        else { throw unread }
        return .act(id: id, body: try JSONSerialization.data(withJSONObject: question))
    }

    private static let unread = Refusal("The app could not read that.")

    private static func object(_ value: Any?) throws -> [String: Any] {
        guard let value = value as? [String: Any] else { throw unread }
        return value
    }

    private static func only(_ keys: Set<String>, in object: [String: Any]) throws {
        guard keys.isSuperset(of: object.keys) else { throw unread }
    }

    // MARK: What goes to the box

    static func bootstrap(app: URL, token: String) throws -> URLRequest {
        try request("/operations/bootstrap", app: app, token: token)
    }

    static func action(_ id: String, body: Data, app: URL, token: String) throws -> URLRequest {
        guard PageAction.names.contains(id) else { throw Refusal("This app knows no such action.") }
        var request = try request("/operations/\(id)", app: app, token: token)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = body
        return request
    }

    static func picture(_ url: URL, app: URL, token: String) throws -> URLRequest {
        guard let route = pictureRoute(url) else { throw Refusal("There is no such picture.") }
        return try request("/api/\(route)", app: app, token: token)
    }

    private static func request(_ path: String, app: URL, token: String) throws -> URLRequest {
        guard let url = boxURL(path, app: app) else { throw Refusal("The box has no address.") }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: patience)
        request.httpShouldHandleCookies = false
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        return request
    }

    // MARK: What comes back

    /// The box's answer for the page: its status, and its text when that is JSON.
    static func body(_ response: HTTPURLResponse, data: Data) throws -> String? {
        guard data.count <= answerLimit else { throw Refusal("The box's answer is too long.") }
        guard response.mimeType?.lowercased() == "application/json" else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// A picture's kind, or nil when what came is not one to draw.
    static func pictureKind(_ response: HTTPURLResponse, data: Data) -> String? {
        guard response.statusCode == 200, data.count <= pictureLimit,
              let kind = response.mimeType?.lowercased(), kind.hasPrefix("image/")
        else { return nil }
        return kind
    }

    // MARK: Addresses

    /// The four routes the box draws pictures on, and nothing else under /api.
    static func pictureRoute(_ url: URL) -> String? {
        guard url.scheme == pictureScheme, url.host() == host,
              let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.user == nil, parts.port == nil, parts.fragment == nil
        else { return nil }
        let path = String(parts.percentEncodedPath.dropFirst())
        let words = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        switch (words.first, words.count) {
        case ("profile-picture", 1): break
        case ("app-icon", 2), ("deploy-shot", 2), ("shot-run", 3):
            guard words.dropFirst().allSatisfy(isWord) else { return nil }
        default: return nil
        }
        guard let query = parts.percentEncodedQuery else { return path }
        return query.utf8.allSatisfy { plain($0) || $0 == UInt8(ascii: "=") || $0 == UInt8(ascii: "&") }
            ? "\(path)?\(query)" : nil
    }

    private static func isWord(_ word: String) -> Bool {
        guard !word.isEmpty, word.utf8.allSatisfy(plain), let read = word.removingPercentEncoding else { return false }
        return !read.hasPrefix(".") && !read.contains { "/\\?#\0".contains($0) }
    }

    private static func plain(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "a") ... UInt8(ascii: "z"), UInt8(ascii: "A") ... UInt8(ascii: "Z"),
             UInt8(ascii: "0") ... UInt8(ascii: "9"), UInt8(ascii: "-"), UInt8(ascii: "_"),
             UInt8(ascii: "."), UInt8(ascii: "%"): true
        default: false
        }
    }

    /// A path of the box, as an address at the box and nowhere else.
    static func boxURL(_ path: String, app: URL) -> URL? {
        guard app.scheme == "https", let home = app.host(), path.hasPrefix("/"), !path.hasPrefix("//"),
              path.unicodeScalars.allSatisfy({ $0.value > 0x20 && $0.value != 0x7F && $0 != "\\" }),
              let url = URL(string: path, relativeTo: app)?.absoluteURL,
              url.scheme == "https", url.host() == home, url.port == app.port, url.user() == nil
        else { return nil }
        return url
    }

    /// Where a link leads.
    enum Way: Equatable, Sendable {
        /// A page of the app's own: the web view may show it.
        case stay
        /// Out of the app, in Safari.
        case out(URL)
        case nowhere
    }

    static func way(_ url: URL, app: URL?) -> Way {
        switch url.scheme?.lowercased() {
        case scheme:
            guard isOurs(url) else { return .nowhere }
            let path = url.path(percentEncoded: true)
            // What only the box serves, spelled as if it were here.
            guard ["/api/", "/access/", "/auth/"].contains(where: path.hasPrefix) else { return .stay }
            return box(path + (url.query(percentEncoded: true).map { "?\($0)" } ?? ""), app: app)
        case pictureScheme:
            return pictureRoute(url).map { box("/api/\($0)", app: app) } ?? .nowhere
        case "https", "http":
            return url.host()?.isEmpty == false && url.user() == nil ? .out(url) : .nowhere
        default:
            return .nowhere
        }
    }

    private static func box(_ path: String, app: URL?) -> Way {
        app.flatMap { boxURL(path, app: $0) }.map(Way.out) ?? .nowhere
    }

    /// The app's own origin, whole.
    static func isOurs(_ url: URL) -> Bool {
        url.scheme == scheme && url.host() == host && url.port == nil && url.user() == nil
    }
}
