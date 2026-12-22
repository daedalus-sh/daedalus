import DaedalusCoreFFI
import Foundation

/// Where the app's requests enter its WireGuard tunnel: a loopback HTTP CONNECT proxy the core runs
/// inside this process, with a credential made at every start (loopback is shared between apps).
nonisolated struct ProxyAccess: Decodable, Hashable, Sendable {
    var port: Int
    var username: String
    var password: String
}

/// This device as a node: an ed25519 key. The seed is the secret, kept in the Keychain; the rest follows
/// from it.
nonisolated struct NodeIdentity: Codable, Hashable, Sendable {
    var seed: String
    var publicKey: String
    var nodeID: String
    var fingerprint: String

    enum CodingKeys: String, CodingKey {
        case seed, fingerprint
        case publicKey = "public_key"
        case nodeID = "node_id"
    }
}

/// What the core says about itself: the tunnel, and the link to the controller.
nonisolated struct CoreStatus: Decodable, Hashable, Sendable {
    var running: Bool
    var connections: Int?
    var tunnel: TunnelStatus?
    var link: Link?

    struct TunnelStatus: Decodable, Hashable, Sendable {
        var endpoint: String?
        /// Seconds since the last WireGuard handshake; nil before the first.
        var handshakeAgoSecs: Double?
        var error: String?

        enum CodingKeys: String, CodingKey {
            case endpoint, error
            case handshakeAgoSecs = "last_handshake_secs"
        }
    }

    struct Link: Decodable, Hashable, Sendable {
        /// off | connecting | pending | approved | revoked | refused | key-changed
        var state: String
        var connected: Bool?
        /// The controller key trusted now: it moves when the controller rotates its key.
        var pin: String?
        var error: String?
    }
}

/// What the core needs to run: the tunnel, the one port its proxy dials, and (once paired) the node.
nonisolated struct CoreConfig: Encodable, Sendable {
    var wireguard: WireguardConfig
    var proxyPort: Int
    var node: Node?

    struct Node: Encodable, Sendable {
        var seed: String
        var controller: API.Paired.Controller
        var hello: Hello
    }

    struct Hello: Encodable, Sendable {
        var hostname: String
        var os: String
        var arch: String
        var agentVersion: String
        var model: String
        var osName: String
        var osVersion: String

        enum CodingKeys: String, CodingKey {
            case hostname, os, arch, model
            case agentVersion = "agent_version"
            case osName = "os_name"
            case osVersion = "os_version"
        }
    }

    enum CodingKeys: String, CodingKey {
        case wireguard, node
        case proxyPort = "proxy_port"
    }
}

/// The Rust core (ios/core): the agent's node link, its userspace WireGuard tunnel and a TCP stack, in
/// this process. No VPN profile, no Network Extension: only this app's traffic rides it, and only to the
/// box. Every call blocks briefly (a bind, a thread join), so each runs off the main actor.
nonisolated enum NodeCore {
    private struct Answer<Value: Decodable>: Decodable {
        var ok: Value?
        var error: String?
    }

    private struct StartedProxy: Decodable {
        var proxy: ProxyAccess
    }

    private struct Sent: Decodable {
        var sent: Bool
    }

    @concurrent
    static func newIdentity() async throws -> NodeIdentity {
        try unwrap(daedalus_identity_new(), as: NodeIdentity.self, doing: "make this device's key")
    }

    /// Bring the tunnel, its proxy and (with a node) the link up, replacing a running core.
    /// Nothing is sent until the first request or the link's first dial.
    @concurrent
    static func start(_ config: CoreConfig) async throws -> ProxyAccess {
        let json = String(decoding: try JSONEncoder().encode(config), as: UTF8.self)
        let pointer = json.withCString { daedalus_start($0) }
        return try unwrap(pointer, as: StartedProxy.self, doing: "start the tunnel").proxy
    }

    /// Hand the link a fresh sample of this device (DeviceReport) to send.
    @concurrent
    static func report(_ telemetry: Data) async {
        let json = String(decoding: telemetry, as: UTF8.self)
        daedalus_free(json.withCString { daedalus_report($0) })
    }

    @concurrent
    static func status() async -> CoreStatus? {
        try? JSONDecoder().decode(CoreStatus.self, from: take(daedalus_status()))
    }

    /// Tell the box this node is leaving (it deletes the token and the tunnel), then stop.
    @concurrent
    static func leave() async -> Bool {
        (try? unwrap(daedalus_leave(), as: Sent.self, doing: "leave"))?.sent ?? false
    }

    @concurrent
    static func stop() async {
        daedalus_stop()
    }

    private static func unwrap<Value: Decodable>(_ pointer: UnsafeMutablePointer<CChar>?, as type: Value.Type,
                                                 doing what: String) throws -> Value {
        guard let answer = try? JSONDecoder().decode(Answer<Value>.self, from: take(pointer)) else {
            throw BoxError.unreachable("The app could not \(what).")
        }
        guard let value = answer.ok else {
            throw BoxError.unreachable("The app could not \(what): \(answer.error ?? "no reason given").")
        }
        return value
    }

    /// The core's string, copied and handed back to it to free.
    private static func take(_ pointer: UnsafeMutablePointer<CChar>?) -> Data {
        guard let pointer else { return Data() }
        defer { daedalus_free(pointer) }
        return Data(String(cString: pointer).utf8)
    }
}

nonisolated extension NodeCore {
    struct DeviceReceipt: Decodable, Sendable {
        let site: String
        let pin: String
        let exchange: String
        let token: String
        let address: String?
        let wireguard: WireguardConfig?
    }

    private struct BeginDevice: Encodable {
        let seed: String
        let invitation: String
        let site: String?
        let pin: String?
        let remote: Bool
    }

    /// Forward only the indicated child, never the handle, seed or invitation.
    /// JSONSerialization preserves the signed integer fields as integers.
    private static func message(_ pointer: UnsafeMutablePointer<CChar>?, field: String) throws -> (String?, Data) {
        guard let reply = try? JSONSerialization.jsonObject(with: take(pointer)) as? [String: Any],
              let ok = reply["ok"] as? [String: Any], let child = ok[field] as? [String: Any]
        else { throw BoxError.server("Check this device’s key, the invitation and the box fingerprint.") }
        return (ok["handle"] as? String, try JSONSerialization.data(withJSONObject: child))
    }

    @concurrent
    static func beginDevice(_ invitation: DeviceInvitation, identity: NodeIdentity,
                            site: String?, pin: String?) async throws -> (String, Data) {
        let input = BeginDevice(seed: identity.seed, invitation: invitation.text, site: site, pin: pin,
                                remote: invitation.remote)
        let json = String(decoding: try JSONEncoder().encode(input), as: UTF8.self)
        let (handle, hello) = try message(json.withCString { daedalus_pair_begin($0) }, field: "hello")
        guard let handle else { throw BoxError.server("The invitation could not be opened.") }
        return (handle, hello)
    }

    @concurrent
    static func proveDevice(_ handle: String, challenge: String) async throws -> Data {
        let pointer = handle.withCString { h in challenge.withCString { daedalus_pair_prove(h, $0) } }
        return try message(pointer, field: "proof").1
    }

    @concurrent
    static func finishDevice(_ handle: String, receipt: String) async throws -> DeviceReceipt {
        let pointer = handle.withCString { h in receipt.withCString { daedalus_pair_finish(h, $0) } }
        return try unwrap(pointer, as: DeviceReceipt.self, doing: "verify the pairing receipt")
    }

    static func cancelDevice(_ handle: String) {
        daedalus_free(handle.withCString { daedalus_pair_cancel($0) })
    }
}

nonisolated extension NodeCore {
    @concurrent
    static func startLocal(_ node: CoreConfig.Node) async throws {
        let input = String(decoding: try JSONEncoder().encode(node), as: UTF8.self)
        let pointer = input.withCString { daedalus_start_local($0) }
        _ = try unwrap(pointer, as: Bool.self, doing: "start the local reporting link")
    }
}
