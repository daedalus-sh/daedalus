import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking // URLRequest, when the pure layer is checked on Linux
#endif

/// What the app itself asks the box, beside what its pages ask: how it is, in a few words, for the watch.
nonisolated enum API {
    static func overview(app: URL, token: String) -> URLRequest {
        var request = URLRequest(url: app.appending(path: "api/v1/overview"))
        request.httpShouldHandleCookies = false
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        return request
    }

    /// The controller this device links to: its key to pin, and its address through the tunnel.
    struct Controller: Codable, Hashable, Sendable {
        var pin: String
        var address: String
    }
}

nonisolated enum BoxError: Error, Equatable, LocalizedError, Sendable {
    case refused(String)
    case server(String)
    /// Nothing answered: no network, or the tunnel could not reach the server.
    case unreachable(String)
    /// The same for the pages, with the one reason that is true.
    case away(Trouble)
    /// The app is out of sight, where it makes no calls. It says nothing of the box.
    case closed
    case notPaired

    var errorDescription: String? {
        switch self {
        case .refused(let why), .server(let why), .unreachable(let why): why
        case .away: "The server did not answer."
        case .closed: "The app is closed."
        case .notPaired: "This device is not paired with a server."
        }
    }
}
