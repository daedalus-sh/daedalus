import Foundation

/// Which answers of an action may be kept, as its declaration says (`PageAction.kept`).
nonisolated struct Kept: Sendable {
    /// The inputs that decide it, joined by `/`; none when every answer may be.
    var by: [String]
    var only: [String]

    /// Whether the answer to this input may be kept.
    func covers(_ input: Any?) -> Bool {
        guard !by.isEmpty else { return true }
        let input = input as? [String: Any]
        var words: [String] = []
        for name in by {
            guard let value = input?[name] else { return false }
            // A JSON true is a number too; a flag is spelled as one.
            if let text = value as? String { words.append(text) }
            else if let flag = value as? Bool { words.append(flag ? "true" : "false") }
            else { return false }
        }
        return only.contains(words.joined(separator: "/"))
    }
}

/// The last answers of the actions that may be kept, for when the box cannot be reached. One file each,
/// closed while the device is locked, never in a backup, and all of them gone when the device is no longer
/// this person's at this level: unpaired, removed, or answering for someone else.
actor Keeper {
    struct Answer: Equatable, Sendable {
        var body: String
        var at: Date
    }

    static let shared = Keeper(
        folder: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appending(path: "Kept"))
    /// What the bootstrap is kept under: no action has such a name.
    static let bootstrap = "bootstrap"

    /// Everything together, and one answer.
    let most: Int
    let mostEach: Int
    private let folder: URL
    /// Moves when everything is dropped, so an answer asked for before that is not written after it.
    private(set) var turn = 0

    init(folder: URL, most: Int = 24 * 1024 * 1024, mostEach: Int = 2 * 1024 * 1024) {
        self.folder = folder
        self.most = most
        self.mostEach = mostEach
    }

    /// The file an answer is in. Nil when it may not be kept: nothing says so, or its input is too long to
    /// be a name.
    nonisolated static func name(_ id: String, input: Any?) -> String? {
        guard id != bootstrap else { return bootstrap }
        guard let rule = PageAction.kept[id], rule.covers(input) else { return nil }
        var name = id
        if let input, !(input is NSNull) {
            guard let data = try? JSONSerialization.data(withJSONObject: input, options: [.sortedKeys, .fragmentsAllowed])
            else { return nil }
            name += "~" + data.map { String(format: "%02x", $0) }.joined()
        }
        return name.utf8.count <= 240 ? name : nil
    }

    /// Whose answers these are now. Someone else's, or the same person's at another level, go first; with
    /// nobody named, nothing is kept.
    func belongs(to reader: String?) {
        guard owner != reader else { return }
        drop()
        guard let reader else { return }
        write(Data(reader.utf8), to: Self.ownerFile)
    }

    func keep(_ body: String, as name: String, turn: Int, at: Date = .now) {
        guard turn == self.turn, owner != nil else { return }
        let data = Data(body.utf8)
        guard data.count <= mostEach else { return forget(name) }
        write(data, to: name + Self.ending)
        try? FileManager.default.setAttributes([.modificationDate: at], ofItemAtPath: folder.appending(path: name + Self.ending).path)
        trim()
    }

    func answer(_ name: String) -> Answer? {
        let file = folder.appending(path: name + Self.ending)
        guard owner != nil, let data = try? Data(contentsOf: file), let body = String(data: data, encoding: .utf8),
              let at = try? FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date
        else { return nil }
        return Answer(body: body, at: at)
    }

    func forget(_ name: String) {
        try? FileManager.default.removeItem(at: folder.appending(path: name + Self.ending))
    }

    func drop() {
        turn += 1
        try? FileManager.default.removeItem(at: folder)
    }

    private static let ending = ".json"
    private static let ownerFile = "owner"

    private var owner: String? {
        (try? Data(contentsOf: folder.appending(path: Self.ownerFile))).flatMap { String(data: $0, encoding: .utf8) }
    }

    private func write(_ data: Data, to name: String) {
        do {
            if !FileManager.default.fileExists(atPath: folder.path) {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                #if canImport(Darwin)
                var place = folder
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                try place.setResourceValues(values)
                #endif
            }
            #if os(iOS)
            try data.write(to: folder.appending(path: name), options: [.atomic, .completeFileProtection])
            #else
            try data.write(to: folder.appending(path: name), options: .atomic)
            #endif
        } catch {
            // Locked, or full: nothing is kept, and nothing else breaks.
        }
    }

    /// The oldest go first.
    private func trim() {
        let manager = FileManager.default
        let names = (try? manager.contentsOfDirectory(atPath: folder.path)) ?? []
        var files: [(name: String, at: Date, size: Int)] = names.filter { $0.hasSuffix(Self.ending) }.compactMap { name in
            guard let facts = try? manager.attributesOfItem(atPath: folder.appending(path: name).path),
                  let at = facts[.modificationDate] as? Date, let size = facts[.size] as? NSNumber
            else { return nil }
            return (name, at, size.intValue)
        }
        var total = files.reduce(0) { $0 + $1.size }
        guard total > most else { return }
        files.sort { $0.at < $1.at }
        for file in files where total > most {
            try? manager.removeItem(at: folder.appending(path: file.name))
            total -= file.size
        }
    }
}
