/// The part of the box's overview (`GET /api/v1/overview`) the watch is told. Each part answers for itself:
/// one the box could not read is left out, and is no trouble.
nonisolated struct Overview: Decodable, Sendable {
    var host: Host?
    var health: Health?
    var alerts: Alerts?
    var storage: Storage?
    var jobs: Jobs?
    var apply: Apply?

    struct Host: Decodable, Sendable {
        var containers: Containers
        var failedUnits: [Named]
    }

    struct Containers: Decodable, Sendable { var down: [String] }
    /// Counted, not named.
    struct Named: Decodable, Sendable { var unit: String }
    struct Health: Decodable, Sendable { var failing: [String] }
    struct Alerts: Decodable, Sendable { var firing: Int? }
    struct Jobs: Decodable, Sendable { var trouble: [Named] }
    struct Apply: Decodable, Sendable { var rebootPending: Bool }

    struct Storage: Decodable, Sendable {
        var pools: [Pool]
        var disks: [Disk]

        struct Pool: Decodable, Sendable {
            var name: String
            var health: String
        }

        struct Disk: Decodable, Sendable { var passed: Bool? }
    }

    private enum Keys: String, CodingKey { case host, health, alerts, storage, jobs, apply }

    init(from decoder: Decoder) throws {
        let parts = try decoder.container(keyedBy: Keys.self)
        host = try? parts.decode(Host.self, forKey: .host)
        health = try? parts.decode(Health.self, forKey: .health)
        alerts = try? parts.decode(Alerts.self, forKey: .alerts)
        storage = try? parts.decode(Storage.self, forKey: .storage)
        jobs = try? parts.decode(Jobs.self, forKey: .jobs)
        apply = try? parts.decode(Apply.self, forKey: .apply)
    }

    /// What needs a look, each as a few words; empty when everything is fine.
    var troubles: [String] {
        var list: [String] = []
        func say(_ names: [String], one: (String) -> String, many: String) {
            guard !names.isEmpty else { return }
            list.append(names.count == 1 ? one(names[0]) : "\(names.count) \(many)")
        }
        if let firing = alerts?.firing, firing > 0 { list.append(firing == 1 ? "1 alert firing" : "\(firing) alerts firing") }
        say(health?.failing ?? [], one: { "\($0) is not answering" }, many: "apps not answering")
        say(host?.containers.down ?? [], one: { "\($0) is down" }, many: "containers down")
        say(host?.failedUnits.map(\.unit) ?? [], one: { _ in "1 failed unit" }, many: "failed units")
        for pool in storage?.pools ?? [] where pool.health != "ONLINE" { list.append("\(pool.name) is \(pool.health.lowercased())") }
        if storage?.disks.contains(where: { $0.passed == false }) == true { list.append("a drive failed SMART") }
        say(jobs?.trouble.map(\.unit) ?? [], one: { _ in "1 job in trouble" }, many: "jobs in trouble")
        if apply?.rebootPending == true { list.append("a reboot is pending") }
        return list
    }
}
