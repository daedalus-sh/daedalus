import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The requests of a join (ios/docs/api.md): the core writes each body and reads each answer, and this
/// only decides where a body goes and what may come back to the core.
nonisolated enum Joining {
    /// A code lives five minutes, and an approval at the last second one more.
    static let lifetime: TimeInterval = 6 * 60
    static let limit = 32 * 1024
    /// The meeting server's own paths. It holds some requests for 20 seconds.
    static let meeting = "/meet/v1/"

    /// What a meeting server answered, whatever it was: the core trusts none of it. Status 0 is no answer.
    struct Heard: Codable, Equatable {
        var status = 0
        var body = ""
    }

    static func hear(_ response: URLResponse, for request: URLRequest, data: Data) -> Heard {
        guard let http = response as? HTTPURLResponse, http.url == request.url, data.count <= limit,
              let text = String(data: data, encoding: .utf8), !text.contains("\0")
        else { return Heard() }
        return Heard(status: http.statusCode, body: text)
    }

    enum Reply: Equatable {
        case answer(String)
        /// Nothing was done: the same request may go again.
        case busy
        case refused
    }

    static func request(app: String, path: String, body: String) throws -> URLRequest {
        guard let url = URL(string: app + path), url.scheme == "https", path.hasPrefix("/api/device/pair/") || path.hasPrefix(meeting)
        else { throw URLError(.badURL) }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData,
                                 timeoutInterval: path.hasPrefix(meeting) ? 35 : 20)
        request.httpMethod = "POST"
        request.httpShouldHandleCookies = false
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = Data(body.utf8)
        return request
    }

    /// Only a bounded JSON answer from exactly the requested address reaches the core. What a server wrote
    /// in a refusal is never shown.
    static func read(_ response: URLResponse, for request: URLRequest, data: Data) -> Reply {
        guard let http = response as? HTTPURLResponse, http.url == request.url else { return .refused }
        if http.statusCode == 503 || http.statusCode == 429 { return .busy }
        guard http.statusCode == 200, http.mimeType?.lowercased() == "application/json", data.count <= limit,
              let text = String(data: data, encoding: .utf8), !text.contains("\0")
        else { return .refused }
        return .answer(text)
    }

    /// What a refusal means for the person holding the device, by the step it came at.
    static func refusal(_ request: URLRequest) -> String {
        switch request.url?.lastPathComponent {
        case "ask", "claim":
            "This code was already used, or it ran out. Show a new one at your home and scan it."
        case "pickup":
            "The code ran out before it was approved. Show a new one at your home and scan it."
        default:
            "Your home did not let it in. If it is listed there, remove it, then add it again."
        }
    }
}

/// Do not allow URLSession to forward a POST or bearer, even to another
/// path at the same origin. TLS uses the system's normal trust evaluation.
nonisolated final class RefuseRedirects: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest,
                    completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}
