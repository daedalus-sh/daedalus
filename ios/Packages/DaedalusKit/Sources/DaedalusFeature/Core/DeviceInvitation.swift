import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The person enters the HTTPS origin separately. Neither a discovery
/// result nor a field in an invitation can redirect the proof or the token.
nonisolated struct DeviceInvitation: Sendable {
    enum Step: String, Sendable {
        case challenge, redeem
    }

    let origin: URL
    let text: String
    let remote: Bool
    let site: String

    private struct Envelope: Decodable {
        struct Scope: Decodable {
            var purpose: String
            var remote: Bool
            var site: String
        }
        var scope: Scope
    }

    init?(address: String, text: String) {
        let input = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let origin = Self.origin(address), input.utf8.count <= 8192,
              let hint = try? JSONDecoder().decode(Envelope.self, from: Data(input.utf8)),
              hint.scope.purpose == "device", !hint.scope.site.isEmpty, hint.scope.site.utf8.count <= 256
        else { return nil }
        self.origin = origin
        self.text = input
        // Hints only. Rust verifies the original text, role, key, purpose,
        // scope, clock and controller before the app sends any proof.
        remote = hint.scope.remote
        site = hint.scope.site
    }

    static func origin(_ address: String) -> URL? {
        let raw = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = URLComponents(string: raw), parts.scheme?.lowercased() == "https",
              let host = parts.host, !host.isEmpty, parts.user == nil, parts.password == nil,
              parts.port == nil || parts.port == 443, parts.query == nil, parts.fragment == nil,
              parts.percentEncodedPath.isEmpty || parts.percentEncodedPath == "/",
              !raw.contains("%"), !raw.contains("\\"), raw.utf8.count <= 512,
              let url = parts.url, url.host() != nil
        else { return nil }
        return url
    }

    func request(_ step: Step, body: Data) -> URLRequest {
        let url = origin.appending(path: "api/device/pair/\(step.rawValue)")
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.httpShouldHandleCookies = false
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = body
        return request
    }

    /// Only a bounded, successful response from exactly the requested URL
    /// reaches the Rust verifier. Never display a server response as an error.
    static func accepts(_ response: HTTPURLResponse, for request: URLRequest) -> Bool {
        response.url == request.url && response.statusCode == 200 &&
            response.mimeType?.lowercased() == "application/json" &&
            response.expectedContentLength <= 32 * 1024
    }
}

/// The link uses the pinned controller protocol. A manual LAN host is
/// never an HTTPS origin and receives no API requests, invitations or tokens.
nonisolated extension DeviceInvitation {
    func localAddress(override value: String) -> String? {
        let manual = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !remote, let host = (manual.isEmpty ? origin.host() : manual),
              !host.isEmpty, host.utf8.count <= 253,
              host.utf8.allSatisfy({ byte in
                  (48...57).contains(byte) || (65...90).contains(byte) ||
                      (97...122).contains(byte) || byte == 45 || byte == 46
              })
        else { return nil }
        return "\(host):7788"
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
