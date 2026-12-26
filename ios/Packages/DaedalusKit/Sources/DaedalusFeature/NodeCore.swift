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
    /// Nil for a home without a tunnel: the core goes to it on its own network.
    var wireguard: WireguardConfig?
    var proxyPort: Int
    var node: Node?

    struct Node: Encodable, Sendable {
        var seed: String
        var controller: API.Controller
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

    struct Started: Decodable, Sendable {
        /// To the home's own pages.
        var proxy: ProxyAccess
        /// To its apps, once paired.
        var apps: ProxyAccess?
    }

    private struct Sent: Decodable {
        var sent: Bool
    }

    /// Bring the tunnel, its proxy and (with a node) the link up, replacing a running core.
    /// Nothing is sent until the first request or the link's first dial.
    @concurrent
    static func start(_ config: CoreConfig) async throws -> Started {
        let json = String(decoding: try JSONEncoder().encode(config), as: UTF8.self)
        let pointer = json.withCString { daedalus_start($0) }
        return try unwrap(pointer, as: Started.self, doing: "start the tunnel")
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

/// One step of joining a box (ios/core/src/ffi/pair.rs): what to send next, or how it ended. The core
/// holds the secrets and checks every answer; the app carries the bodies and shows the digits.
nonisolated struct JoinStep: Decodable, Sendable {
    struct Send: Decodable, Sendable {
        var path: String
        var body: String
    }

    struct Done: Decodable, Sendable {
        var site: String
        var pin: String
        var token: String
        var address: String
        var wireguard: WireguardConfig?
        var identity: NodeIdentity
    }

    var handle: String?
    var app: String?
    /// What the home is called, when its address does not say.
    var home: String?
    var send: Send?
    /// Six digits for the owner to compare, once the box has this device's key.
    var digits: String?
    /// The owner has not answered: send again in a moment.
    var wait: Bool?
    var declined: Bool?
    var done: Done?
}

/// One step of meeting a home by its code (ios/core/src/ffi/meet.rs), up to where the join goes on.
nonisolated struct MeetStep: Decodable, Sendable {
    struct Home: Decodable, Sendable {
        var name: String
    }

    var handle: String?
    var app: String?
    var send: JoinStep.Send?
    /// The home's name: the person says whether it is theirs.
    var met: Home?
    var joining: JoinStep?
    /// Over, and why, in words to show.
    var ended: String?
}

nonisolated extension NodeCore {
    private struct JoinInput: Encodable {
        var link: String
        var name: String
    }

    @concurrent
    static func beginJoin(_ link: PairLink, name: String) async throws -> JoinStep {
        let input = try JSONEncoder().encode(JoinInput(link: link.text, name: name))
        let pointer = String(decoding: input, as: UTF8.self).withCString { daedalus_pair_begin($0) }
        return try unwrap(pointer, as: JoinStep.self, doing: "read that code")
    }

    @concurrent
    static func nextJoin(_ handle: String, reply: String) async throws -> JoinStep {
        let pointer = handle.withCString { h in reply.withCString { daedalus_pair_next(h, $0) } }
        return try unwrap(pointer, as: JoinStep.self, doing: "check your home's answer")
    }

    private struct MeetInput: Encodable {
        var link: String
        var name: String
        var os: String
    }

    @concurrent
    static func beginMeeting(_ link: PairLink, name: String, os: String) async throws -> MeetStep {
        let input = try JSONEncoder().encode(MeetInput(link: link.text, name: name, os: os))
        let pointer = String(decoding: input, as: UTF8.self).withCString { daedalus_meet_begin($0) }
        return try unwrap(pointer, as: MeetStep.self, doing: "read that code")
    }

    @concurrent
    static func nextMeeting(_ handle: String, heard: Joining.Heard) async throws -> MeetStep {
        let reply = String(decoding: try JSONEncoder().encode(heard), as: UTF8.self)
        let pointer = handle.withCString { h in reply.withCString { daedalus_meet_next(h, $0) } }
        return try unwrap(pointer, as: MeetStep.self, doing: "check your home's answer")
    }

    @concurrent
    static func answerMeeting(_ handle: String, mine: Bool) async throws -> MeetStep {
        let pointer = handle.withCString { daedalus_meet_answer($0, mine) }
        return try unwrap(pointer, as: MeetStep.self, doing: "answer your home")
    }

    /// The goodbye to send, if one is due.
    @concurrent
    static func cancelMeeting(_ handle: String) async -> JoinStep.Send? {
        try? unwrap(handle.withCString { daedalus_meet_cancel($0) }, as: MeetStep.self, doing: "stop").send
    }

    static func cancelJoin(_ handle: String) {
        daedalus_free(handle.withCString { daedalus_pair_cancel($0) })
    }
}
