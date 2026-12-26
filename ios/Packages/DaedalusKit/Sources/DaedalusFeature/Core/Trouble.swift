/// Why the box gives no answer, as the page is told it (ui/src/lib/client/types.ts, `Trouble`). The page has
/// the sentences; only this side can know which one is true.
nonisolated enum Trouble: String, Sendable {
    /// This device has no network.
    case offline
    /// It has one, and the tunnel does not reach home from it.
    case tunnel
    /// This home has no way in from elsewhere: it answers on its own network, or it is off.
    case wifi
    /// The tunnel reaches home, and the server does not answer: off, or starting again.
    case server
    /// The server no longer knows this device.
    case removed

    /// WireGuard gives a session up after this many seconds without an answer.
    static let handshakeLasts: Double = 180

    /// `tunnelled`: whether this home has a way in from other networks.
    /// `networkAge`: seconds since this device changed networks. A session from before that proves nothing.
    static func of(online: Bool, tunnelled: Bool = true, handshakeAgo: Double?, networkAge: Double) -> Trouble {
        guard online else { return .offline }
        guard tunnelled else { return .wifi }
        guard let handshakeAgo, handshakeAgo < min(handshakeLasts, networkAge) else { return .tunnel }
        return .server
    }
}
