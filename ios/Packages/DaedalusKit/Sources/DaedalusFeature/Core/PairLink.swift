import Foundation

/// The box's WireGuard client config for this device, as the core hands it over and takes it back.
nonisolated struct WireguardConfig: Codable, Hashable, Sendable {
    var privateKey: String
    var address: String
    var serverPublicKey: String
    var presharedKey: String?
    var endpoint: String
    var allowedIps: [String]

    enum CodingKeys: String, CodingKey {
        case privateKey = "private_key"
        case address
        case serverPublicKey = "server_public_key"
        case presharedKey = "preshared_key"
        case endpoint
        case allowedIps = "allowed_ips"
    }
}

/// What the QR code in Devices › Add and manage says: `daedalus://pair?p=<base64url JSON>`. The Rust core reads
/// it; this only tells such a link from any other, and names the box before anything is sent to it.
///
/// A home's code is the other kind: `meet:1/<meeting server>/<room>/<secret>`, read by the core too.
nonisolated struct PairLink: Hashable, Sendable {
    let text: String
    /// The box's address, as the link gives it; for a home's code, the meeting server's.
    let host: String
    /// The two meet first, and each person says the other is theirs: no digits, no approval.
    let meets: Bool

    static let version = 2

    private struct Content: Decodable {
        var v: Int
        var app: String
    }

    init?(string: String) {
        let text = string.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.hasPrefix("meet:1/") {
            let parts = text.dropFirst(7).split(separator: "/", omittingEmptySubsequences: false)
            guard parts.count == 3, parts.allSatisfy({ !$0.isEmpty }) else { return nil }
            self.text = text
            host = String(parts[0])
            meets = true
            return
        }
        guard let url = URL(string: text), url.scheme == "daedalus", url.host() == "pair",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let payload = items.first(where: { $0.name == "p" })?.value,
              let data = Data(base64URL: payload),
              let content = try? JSONDecoder().decode(Content.self, from: data),
              content.v == Self.version,
              let app = URL(string: content.app), app.scheme == "https", let host = app.host(), !host.isEmpty
        else { return nil }
        self.text = text
        self.host = host
        meets = false
    }
}

nonisolated extension Data {
    /// Base64url, with or without padding.
    init?(base64URL: String) {
        var s = base64URL.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s.append("=") }
        self.init(base64Encoded: s)
    }
}
