import DaedalusShared
import Foundation
import Network
import Observation
import Security
import UIKit

/// What pairing left on this device: where the box is, the tunnel to it, the controller to link to, and
/// this node's API token. One Keychain item; nothing of it is kept anywhere else.
nonisolated struct Pairing: Codable, Hashable, Sendable {
    var app: String
    var boxName: String
    var nodeID: String
    var token: String
    var wireguard: WireguardConfig?
    var controller: API.Controller
    /// The box's id, for a device that joined with an approval. Nil on one from before that, whose key is
    /// under another Keychain account.
    var site: String?

    var appURL: URL? { URL(string: app) }
}

/// This device's link to its box: the pairing, the core that carries it, and every call through it.
///
/// A request goes URLSession → the core's loopback proxy → WireGuard → the box's own HTTPS, so the
/// certificate is checked as on any network and nothing else on the device is routed anywhere. Beside
/// it, the core keeps the node's link to the controller and reports this device over it.
@Observable
final class Box: PageBox {
    static let shared = Box()

    private(set) var pairing: Pairing?
    private(set) var isPairing = false
    private(set) var pairError: String?
    /// Shown here and on the box while the owner decides.
    private(set) var pairDigits: String?
    /// The home a scanned code led to, while the person says whether it is theirs.
    private(set) var metHome: String?
    @ObservationIgnored private var metAnswer: Bool?
    /// The server answered 401: this node was revoked or forgotten there. A later answer takes it back.
    private(set) var removed = false
    /// The page asked to unpair: the app asks the person.
    var askingToUnpair = false
    /// The last transport failure, cleared by the next answer.
    private(set) var unreachable: String?
    /// The way to the home's apps, while the core runs.
    private(set) var apps: ProxyAccess?
    /// Counts returns to the foreground: the reports start again with each.
    private(set) var epoch = 0

    /// Called when what this device can reach may have changed: another network, or the app is back.
    @ObservationIgnored var moved: (() -> Void)?
    @ObservationIgnored private let network = NWPathMonitor()
    @ObservationIgnored private var online = true
    @ObservationIgnored private var networkSince = Date.distantPast

    @ObservationIgnored private var session: URLSession?
    @ObservationIgnored private var opening: Task<URLSession, Error>?
    @ObservationIgnored private var joining: Task<Void, Never>?
    /// Out of the foreground: the screens make no calls. True from the start when iOS launched the app
    /// in the background (a refresh, or the watch asking).
    @ObservationIgnored private var suspended = false
    /// A background report is under way: it owns the core until it ends.
    @ObservationIgnored private var reporting = false

    init() {
        suspended = UIApplication.shared.applicationState == .background
        Keychain.openAfterFirstUnlock()
        pairing = Keychain.read(Pairing.self, account: Keychain.pairing)
        network.pathUpdateHandler = { @Sendable [weak self] path in
            let online = path.status != .unsatisfied
            Task { @MainActor in self?.moved(online: online) }
        }
        network.start(queue: .main)
    }

    private func moved(online: Bool) {
        // The first word is where the app started, not a move.
        networkSince = networkSince == .distantPast ? .distantPast.addingTimeInterval(1) : .now
        self.online = online
        moved?()
    }

    var isPaired: Bool { pairing != nil }

    // MARK: Pairing

    /// Join the box a scanned or opened link names: this device makes its own keys, the owner compares the
    /// digits and approves on the box, and only then does the box make this device's tunnel.
    func pair(_ link: PairLink) {
        guard !isPairing, !isPaired else { return }
        isPairing = true
        pairError = nil
        joining = Task {
            do {
                try await join(link)
            } catch is CancellationError {
                // The person stopped it.
            } catch {
                pairError = error.localizedDescription
            }
            pairDigits = nil
            metHome = nil
            isPairing = false
        }
    }

    func cancelPairing() { joining?.cancel() }

    func answerMet(mine: Bool) { metAnswer = mine }

    private func isMine(_ home: String) async throws -> Bool {
        (metHome, metAnswer) = (home, nil)
        defer { metHome = nil }
        while true {
            if let metAnswer { return metAnswer }
            try await Task.sleep(for: .milliseconds(100))
        }
    }

    private func join(_ link: PairLink) async throws {
        let session = Self.direct()
        defer { session.invalidateAndCancel() }
        var step = link.meets
            ? try await Meeting.run(link, on: session, isMine: isMine)
            : try await NodeCore.beginJoin(link, name: DeviceFacts.current().name)
        guard let handle = step.handle, let app = step.app else {
            throw BoxError.server("That code could not be read.")
        }
        // A home without a domain is joined by now, and there is nothing left to send.
        defer { NodeCore.cancelJoin(handle) }
        while let send = step.send {
            let request = try Joining.request(app: app, path: send.path, body: send.body)
            let reply = try await carry(request, waiting: step.wait == true, on: session)
            step = try await NodeCore.nextJoin(handle, reply: reply)
            if !link.meets, let digits = step.digits { pairDigits = digits }
        }
        guard let done = step.done else {
            throw BoxError.server(step.declined == true
                ? "The owner declined it." : "Your home did not finish. Show a new code and scan it.")
        }
        let name = step.home ?? URL(string: app)?.host() ?? link.host
        let profile = Pairing(app: app, boxName: name, nodeID: done.identity.nodeID, token: done.token,
                              wireguard: done.wireguard, controller: .init(pin: done.pin, address: done.address),
                              site: done.site)
        guard Keychain.save(done.identity, account: Keychain.device), Keychain.save(profile, account: Keychain.pairing)
        else { throw BoxError.server("It joined but could not save its keys. Remove it at your home, then add it again.") }
        await close()
        await Keeper.shared.drop()
        pairing = profile
        removed = false
        unreachable = nil
    }

    /// One request of the join and its answer. While the owner decides, a lost connection is tried again
    /// (the app may have been in the background); a busy box is, always, since it did nothing.
    private func carry(_ request: URLRequest, waiting: Bool, on session: URLSession) async throws -> String {
        if waiting { try await Task.sleep(for: .seconds(2)) }
        let deadline = Date.now.addingTimeInterval(Joining.lifetime)
        while true {
            try Task.checkCancellation()
            do {
                let (data, response) = try await session.data(for: request)
                switch Joining.read(response, for: request, data: data) {
                case .answer(let text): return text
                case .busy: break
                case .refused: throw BoxError.refused(Joining.refusal(request))
                }
            } catch let error as URLError {
                if error.code == .cancelled { throw CancellationError() }
                guard waiting else {
                    throw BoxError.unreachable("\(Self.reason(error, through: "")) Connect to your home Wi-Fi or to its VPN, then scan again. If the code was used, show a new one.")
                }
            }
            guard Date.now < deadline else { throw BoxError.unreachable("Your home stopped answering. Show a new code and scan it.") }
            try await Task.sleep(for: .seconds(2))
        }
    }

    private static func direct() -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForResource = 40
        // The first request makes iOS ask about the local network: wait for that answer, do not fail on it.
        config.waitsForConnectivity = true
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        return URLSession(configuration: config, delegate: RefuseRedirects(), delegateQueue: nil)
    }

    func clearPairError() { pairError = nil }

    /// Leave the box: tell it over the link (it deletes this node's token and tunnel), then forget it
    /// here.
    func unpair() async {
        guard pairing != nil, !isPairing else { return }
        isPairing = true
        defer { isPairing = false }
        await Keeper.shared.drop()
        var confirm = false
        if !removed {
            _ = try? await transport()
            // Heard means withdrawn: the box ends this device's access before it answers.
            confirm = !(await NodeCore.leave())
        }
        guard Keychain.delete(account: Keychain.pairing) else {
            unreachable = "Could not forget this pairing in Keychain. Unlock the screen and try again."
            await close()
            return
        }
        if confirm {
            pairError = "Your home was forgotten here, but your home did not confirm it. Remove it there too, under Computers."
        }
        await AppGuide.forgetAll()
        pairing = nil
        removed = false
        unreachable = nil
        await close()
    }

    // MARK: Calls

    /// Bring the core up if it is not, and hand the link a fresh sample of this device. The link sends
    /// it now if connected, else when it connects: this is what keeps the box's page for this device true.
    func reportDevice() async {
        guard isPaired, !removed, !suspended, (try? await transport()) != nil else { return }
        guard let sample = DeviceFacts.current().telemetry() else { return }
        await NodeCore.report(sample)
        _ = await coreStatus()
    }

    /// Hand the watch the box as it stands, if a watch with the app is there to show it.
    func tellWatch() async {
        guard let name = pairing?.boxName, WatchBridge.shared.hasWatchApp,
              let (data, response) = try? await carry({ API.overview(app: $0, token: $1) }), response.statusCode == 200,
              let overview = try? JSONDecoder().decode(Overview.self, from: data)
        else { return }
        WatchBridge.shared.send(BoxGlance(box: name, troubles: overview.troubles, at: .now))
    }

    /// One report with the app out of the foreground: bring the core up, hand the link a sample, wait for
    /// the link to carry it to the controller, and let the core go again. iOS gives a refresh about 30 s.
    /// Does nothing while the app is open: its own loop reports then.
    func reportInBackground() async {
        restorePairing()
        guard isPaired, !removed, !reporting, UIApplication.shared.applicationState == .background else { return }
        reporting = true
        defer { reporting = false }
        if (try? await transport()) != nil, let sample = DeviceFacts.current().telemetry() {
            await NodeCore.report(sample)
            await delivered()
        }
        // Opened meanwhile, the app keeps the core: it is the foreground's now.
        if UIApplication.shared.applicationState == .background { await close() }
    }

    /// The same, when nothing else holds the app awake (the watch asked): iOS is told the work is under
    /// way, and the work stops when iOS says time is up.
    func reportHeld() async {
        let work = Task { await reportInBackground() }
        let hold = UIApplication.shared.beginBackgroundTask(withName: "report") { work.cancel() }
        await work.value
        UIApplication.shared.endBackgroundTask(hold)
    }

    /// Wait until the link is up and approved (it pushes the sample at once then), and give that write a
    /// moment to leave through the tunnel. Gives up after 20 s, or when the task is cancelled.
    private func delivered() async {
        for _ in 0..<40 where !Task.isCancelled {
            if let link = await NodeCore.status()?.link, link.connected == true, link.state == "approved" {
                try? await Task.sleep(for: .seconds(2))
                UserDefaults.standard.set(Date.now, forKey: Self.reported)
                return
            }
            try? await Task.sleep(for: .milliseconds(500))
        }
    }

    /// A launch before the device's first unlock reads no Keychain: read the pairing again once it can be.
    private func restorePairing() {
        if pairing == nil { pairing = Keychain.read(Pairing.self, account: Keychain.pairing) }
    }

    /// The app left the foreground: iOS stops the core's sockets there, so let it go and start clean.
    /// A background report under way keeps the core and lets it go itself.
    func suspend() async {
        suspended = true
        if !reporting { await close() }
    }

    /// Back in the foreground: calls go out again, over a core the first of them starts.
    func resume() {
        restorePairing()
        guard suspended else { return }
        suspended = false
        epoch += 1
        moved?()
    }

    /// How the core stands. When the controller has rotated its key, the new pin is kept: the link
    /// followed the rotation, and the next start must trust what it trusts now.
    func coreStatus() async -> CoreStatus? {
        let status = await NodeCore.status()
        if let pin = status?.link?.pin, var pairing, Self.bare(pin) != Self.bare(pairing.controller.pin) {
            pairing.controller.pin = pin
            if Keychain.save(pairing, account: Keychain.pairing) { self.pairing = pairing }
        }
        if status?.link?.state == "revoked", !removed {
            removed = true
            await Keeper.shared.drop()
        }
        return status
    }

    private static func bare(_ fingerprint: String) -> String {
        fingerprint.lowercased().filter(\.isHexDigit)
    }

    // MARK: The pages inside the app

    /// Whether this device's key opens the pages: one that joined with an owner's approval has such a key.
    /// One from before that has a key for `/api/v1` alone, and pairs again.
    var opensPages: Bool { pairing?.site != nil }

    var appURL: URL? { pairing?.appURL }

    /// One request of the pages'. The page wakes a moment before the app does, so a call made then waits.
    /// A removed device still asks: only an answer can say it was let in again.
    func carry(_ make: (URL, String) throws -> URLRequest) async throws -> (Data, HTTPURLResponse) {
        for _ in 0 ..< 20 where suspended { try await Task.sleep(for: .milliseconds(100)) }
        guard !suspended else { throw BoxError.closed }
        guard opensPages, let pairing, let app = pairing.appURL else { throw BoxError.notPaired }
        let request = try make(app, pairing.token)
        guard online else { throw BoxError.away(.offline) }
        var used: URLSession?
        do {
            let session = try await transport()
            used = session
            let (data, response) = try await send(request, on: session)
            unreachable = nil
            removed = response.statusCode == 401
            return (data, response)
        } catch BoxError.unreachable(let why) {
            guard !suspended else { throw BoxError.closed }
            unreachable = why
            let trouble = Trouble.of(online: online, tunnelled: pairing.wireguard != nil, handshakeAgo: await NodeCore.status()?.tunnel?.handshakeAgoSecs,
                                     networkAge: Date.now.timeIntervalSince(networkSince))
            // A tunnel that leads nowhere is made again for the next question.
            if trouble == .tunnel || trouble == .wifi, used === session { await close() }
            throw BoxError.away(trouble)
        }
    }

    func device() async -> JSONValue {
        let status = await coreStatus()
        return DeviceFacts.current().page(.init(
            box: appURL?.host() ?? "", node: pairing?.nodeID, link: status?.link?.state,
            endpoint: status?.tunnel?.endpoint ?? pairing?.wireguard?.endpoint, address: pairing?.wireguard?.address,
            handshake: status?.tunnel?.handshakeAgoSecs,
            error: unreachable ?? status?.tunnel?.error ?? status?.link?.error,
            backgroundAllowed: UIApplication.shared.backgroundRefreshStatus == .available,
            backgroundAt: UserDefaults.standard.object(forKey: Self.reported) as? Date))
    }

    /// Bring the way home up again from nothing.
    func repair() async {
        await close()
        _ = try? await transport()
        moved?()
    }

    /// The page's button. The app asks, so no page can do it alone; a device already removed has nothing to lose.
    func askToUnpair() {
        if removed { Task { await unpair() } } else { askingToUnpair = true }
    }

    /// When a report last left with the app closed.
    private static let reported = "reported.at"

    // MARK: Transport

    private func transport() async throws -> URLSession {
        if let session { return session }
        if let opening { return try await opening.value }
        guard let pairing, let app = pairing.appURL else { throw BoxError.notPaired }
        let task = Task { try await self.open(pairing, app: app) }
        opening = task
        defer { opening = nil }
        let session = try await task.value
        self.session = session
        return session
    }

    private func open(_ pairing: Pairing, app: URL) async throws -> URLSession {
        let account = pairing.site == nil ? Keychain.identity : Keychain.device
        guard let identity = Keychain.read(NodeIdentity.self, account: account), identity.nodeID == pairing.nodeID
        else { throw BoxError.notPaired }
        let facts = DeviceFacts.current()
        let node = CoreConfig.Node(
            seed: identity.seed, controller: pairing.controller,
            hello: .init(hostname: facts.name, os: facts.os, arch: facts.arch, agentVersion: facts.version,
                         model: facts.model, osName: facts.os == "ipados" ? "iPadOS" : "iOS",
                         osVersion: facts.osVersion))
        let started = try await NodeCore.start(
            CoreConfig(wireguard: pairing.wireguard, proxyPort: app.port ?? (app.scheme == "http" ? 80 : 443), node: node))
        apps = started.apps
        return try Self.session(through: started.proxy)
    }

    /// A loopback proxy of the core's, for the hosts under `only`, or for all.
    static func proxies(_ access: ProxyAccess, only host: String? = nil) -> [ProxyConfiguration] {
        guard let port = NWEndpoint.Port(rawValue: UInt16(clamping: access.port)) else { return [] }
        var proxy = ProxyConfiguration(httpCONNECTProxy: .hostPort(host: "127.0.0.1", port: port))
        proxy.applyCredential(username: access.username, password: access.password)
        proxy.allowFailover = false
        if let host { proxy.matchDomains = [host] }
        return [proxy]
    }

    private static func session(through access: ProxyAccess) throws -> URLSession {
        let proxies = proxies(access)
        guard !proxies.isEmpty else { throw BoxError.unreachable("The tunnel gave no port.") }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.proxyConfigurations = proxies
        configuration.timeoutIntervalForRequest = 30
        configuration.timeoutIntervalForResource = 120
        configuration.waitsForConnectivity = false
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.httpCookieStorage = nil
        configuration.urlCache = nil
        return URLSession(configuration: configuration, delegate: RefuseRedirects(), delegateQueue: nil)
    }

    private func close() async {
        opening?.cancel()
        opening = nil
        session?.invalidateAndCancel()
        session = nil
        apps = nil
        await NodeCore.stop()
    }

    private func send(_ request: URLRequest, on session: URLSession) async throws -> (Data, HTTPURLResponse) {
        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw BoxError.server("Your home did not answer over HTTP.")
            }
            return (data, http)
        } catch let error as URLError {
            if error.code == .cancelled { throw CancellationError() }
            throw BoxError.unreachable(Self.reason(error))
        }
    }

    private static func reason(_ error: URLError, through: String = " through the tunnel") -> String {
        switch error.code {
        case .notConnectedToInternet, .networkConnectionLost, .dataNotAllowed:
            "You are offline."
        case .timedOut, .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed:
            "Your home did not answer\(through)."
        case .serverCertificateUntrusted, .serverCertificateHasBadDate, .serverCertificateHasUnknownRoot,
             .secureConnectionFailed:
            "Your home's certificate was not accepted."
        default:
            error.localizedDescription
        }
    }
}

/// Generic-password Keychain items, as JSON. This device only, never synced or restored to another: they
/// hold the tunnel's private key, the node's key and its token. Readable once the device has been unlocked
/// since it started, so a background report works with the screen locked.
enum Keychain {
    static let pairing = "box"
    static let identity = "node"
    static let device = "invited-device"

    private static let service = "com.santiagotoscanini.daedalus"

    private static func query(_ account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    static func read<Value: Decodable>(_ type: Value.Type, account: String) -> Value? {
        var query = query(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data
        else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    @discardableResult
    static func save<Value: Encodable>(_ value: Value, account: String) -> Bool {
        guard let data = try? JSONEncoder().encode(value) else { return false }
        let base = query(account)
        let status = SecItemUpdate(base as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        guard status == errSecItemNotFound else { return status == errSecSuccess }
        var item = base
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }

    /// Items saved before background reports were readable only while unlocked: move them over. Done at
    /// every launch; it changes nothing once moved, and waits for an unlocked launch if the device is locked.
    static func openAfterFirstUnlock() {
        for account in [pairing, identity] {
            _ = SecItemUpdate(query(account) as CFDictionary, [
                kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            ] as CFDictionary)
        }
    }

    static func delete(account: String) -> Bool {
        let result = SecItemDelete(query(account) as CFDictionary)
        return result == errSecSuccess || result == errSecItemNotFound
    }
}
