// The machine that runs the small Linux on a Mac, on Apple's Virtualization
// library. It knows nothing of apps. The agent calls it by these commands
// (src/os/macos/linux.rs), so another machine program can take its place by
// answering the same ones:
//
//   start DIR            make it run; running, take DIR/machine.json's folders
//   stop DIR             a clean stop: apps, then Linux, then this program
//   state DIR            one line of JSON
//   forward DIR PORT…    these ports, and no others, on 127.0.0.1
//   time DIR [MS]        give Linux the Mac's time (or MS), and say how far off it was
//   remove DIR           stop, and delete DIR with everything in it
//   run DIR              the machine itself: launchd's job, from `start`
//
// DIR/machine.json is what is wanted (`Wanted`); the agent writes it, and
// nothing in DIR but `own/` is this program's to change. DIR/own belongs to
// the person the machine runs as: the two disks, and `calls.sock`, which
// leads to the agent inside (vsock port 1024).
//
// The system disk is a fresh copy of the image at every start. The data disk is
// made once, empty, and never touched again. Both are "cached, full writes":
// what Linux was told is written has reached the disk. Never the automatic
// caching, which has damaged disks on Apple chips.
import Foundation
import IOKit.pwr_mgt
import Virtualization

let revision = 2
let callsPort: UInt32 = 1024
/// Takes a port as two bytes, then is a connection to it.
let doorPort: UInt32 = 1026
/// Places for shared folders: they cannot be added while Linux runs.
let folderPlaces = 16
/// How long Linux has to stop before it is switched off: more than the two
/// minutes an app may take to finish (os/linux/inside.rs `stop`).
let stopLimit = 150.0

struct Wanted: Codable {
    var label: String
    /// The app it is shown under in Login Items.
    var app: String
    var cpus: Int
    var memoryMb: UInt64
    /// Holds `kernel`, `initrd` and `root.img`.
    var image: String
    var dataGb: UInt64
    var caching: String
    var sync: String
    /// The folders a person picked, each at a place `folder0`, `folder1`… of
    /// its own (its virtiofs tag). Nothing else is shared.
    var folders: [String: String]
}

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ s: String) { description = s }
}

func log(_ s: String) { print(ISO8601DateFormatter().string(from: Date()), s) }

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("usage: \(args[0]) start|stop|state|forward|time|remove|run DIR\n", stderr)
    exit(2)
}
let dir = URL(fileURLWithPath: args[2])
let own = dir.appendingPathComponent("own")
func mine(_ n: String) -> URL { own.appendingPathComponent(n) }
func wanted() throws -> Wanted {
    let d = JSONDecoder()
    d.keyDecodingStrategy = .convertFromSnakeCase
    return try d.decode(Wanted.self, from: Data(contentsOf: dir.appendingPathComponent("machine.json")))
}

// ── sockets ───────────────────────────────────────────────────────────────

func unixAddress(_ path: String) throws -> sockaddr_un {
    var a = sockaddr_un()
    a.sun_family = sa_family_t(AF_UNIX)
    let size = MemoryLayout.size(ofValue: a.sun_path)
    guard path.utf8.count < size else { throw Failure("\(path) is too long for a socket") }
    withUnsafeMutableBytes(of: &a.sun_path) { $0.copyBytes(from: path.utf8) }
    return a
}

func with<A, R>(_ a: inout A, _ f: (UnsafePointer<sockaddr>, socklen_t) -> R) -> R {
    let size = socklen_t(MemoryLayout<A>.size)
    return withUnsafePointer(to: &a) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { f($0, size) }
    }
}

func listenUnix(_ url: URL) throws -> Int32 {
    var a = try unixAddress(url.path)
    unlink(url.path)
    let s = socket(AF_UNIX, SOCK_STREAM, 0)
    guard with(&a, { bind(s, $0, $1) }) == 0, listen(s, 64) == 0 else {
        throw Failure("\(url.path): \(String(cString: strerror(errno)))")
    }
    return s
}

func listenHere(_ port: UInt16) -> Int32? {
    let s = socket(AF_INET, SOCK_STREAM, 0)
    var one: Int32 = 1
    setsockopt(s, SOL_SOCKET, SO_REUSEADDR, &one, 4)
    var a = sockaddr_in()
    a.sin_family = sa_family_t(AF_INET)
    a.sin_port = port.bigEndian
    a.sin_addr.s_addr = inet_addr("127.0.0.1")
    guard with(&a, { bind(s, $0, $1) }) == 0, listen(s, 128) == 0 else {
        close(s)
        return nil
    }
    return s
}

/// Every connection to `s`, until the source is cancelled.
func accepting(_ s: Int32, _ took: @escaping (Int32) -> Void) -> DispatchSourceRead {
    let src = DispatchSource.makeReadSource(fileDescriptor: s, queue: .main)
    src.setEventHandler {
        let c = accept(s, nil, nil)
        if c >= 0 { took(c) }
    }
    src.setCancelHandler { close(s) }
    src.resume()
    return src
}

func thread(_ work: @escaping () -> Void) {
    let t = Thread(block: work)
    t.stackSize = 256 << 10
    t.start()
}

func sendAll(_ fd: Int32, _ d: Data) -> Bool {
    d.withUnsafeBytes { b in
        var at = 0
        while at < b.count {
            let n = write(fd, b.baseAddress! + at, b.count - at)
            if n <= 0 { return false }
            at += n
        }
        return true
    }
}

/// One line, without its end; nil when the other side leaves or is too slow.
func readLine(_ fd: Int32, within: Double) -> Data? {
    var t = timeval(tv_sec: Int(within), tv_usec: 0)
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &t, socklen_t(MemoryLayout<timeval>.size))
    var out = Data()
    var b: UInt8 = 0
    while out.count < 1 << 16, read(fd, &b, 1) == 1 {
        if b == 10 { return out }
        out.append(b)
    }
    return nil
}

/// Two connections made one, each way closed on its own.
func join(_ a: Int32, _ b: Int32) {
    let left = DispatchGroup()
    for (from, to) in [(a, b), (b, a)] {
        left.enter()
        thread {
            let size = 128 << 10
            let buf = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 16)
            copy: while true {
                let r = read(from, buf, size)
                if r <= 0 { break }
                var at = 0
                while at < r {
                    let w = write(to, buf + at, r - at)
                    if w <= 0 { break copy }
                    at += w
                }
            }
            buf.deallocate()
            shutdown(to, SHUT_WR)
            shutdown(from, SHUT_RD)
            left.leave()
        }
    }
    left.notify(queue: .global()) {
        close(a)
        close(b)
    }
}

// ── the machine ───────────────────────────────────────────────────────────

final class Machine: NSObject, VZVirtualMachineDelegate {
    let vm: VZVirtualMachine
    let image: String
    var folders: [String: String]
    let since = Date()
    var stopping = false
    var doors: [UInt16: DispatchSourceRead] = [:]
    var taken: [UInt16] = []
    var held: [DispatchSourceProtocol] = []

    init(_ w: Wanted) throws {
        image = w.image
        let c = VZVirtualMachineConfiguration()
        c.cpuCount = w.cpus
        c.memorySize = w.memoryMb << 20
        c.platform = VZGenericPlatformConfiguration()
        let from = URL(fileURLWithPath: w.image)
        let boot = VZLinuxBootLoader(kernelURL: from.appendingPathComponent("kernel"))
        boot.initialRamdiskURL = from.appendingPathComponent("initrd")
        boot.commandLine = "console=hvc0 root=LABEL=linux-system rw quiet systemd.show_status=0"
        c.bootLoader = boot

        let system = mine("system.img"), data = mine("data.img")
        try? FileManager.default.removeItem(at: system)
        // A clone, on the one file system: no time and no space.
        try FileManager.default.copyItem(at: from.appendingPathComponent("root.img"), to: system)
        chmod(system.path, 0o600)
        if !FileManager.default.fileExists(atPath: data.path) {
            let fd = open(data.path, O_CREAT | O_EXCL | O_WRONLY, 0o600)
            guard fd >= 0, ftruncate(fd, off_t(w.dataGb << 30)) == 0 else {
                throw Failure("the apps' disk was not made: \(String(cString: strerror(errno)))")
            }
            close(fd)
        }
        for f in [data, system] {
            var u = f
            var v = URLResourceValues()
            // A copy of a disk in use is no backup.
            v.isExcludedFromBackup = true
            try? u.setResourceValues(v)
        }
        c.storageDevices = try [(system, "system"), (data, "data")].map { url, id in
            let d = VZVirtioBlockDeviceConfiguration(attachment: try VZDiskImageStorageDeviceAttachment(
                url: url, readOnly: false, cachingMode: Machine.caching(w.caching),
                synchronizationMode: Machine.sync(w.sync)))
            d.blockDeviceIdentifier = id
            return d
        }

        let net = VZVirtioNetworkDeviceConfiguration()
        net.attachment = VZNATNetworkDeviceAttachment()
        // Kept, or every start would take another of the Mac's leases.
        let kept = try? String(contentsOf: mine("mac"), encoding: .utf8)
        net.macAddress = kept.flatMap { VZMACAddress(string: $0) } ?? .randomLocallyAdministered()
        try net.macAddress.string.write(to: mine("mac"), atomically: true, encoding: .utf8)
        c.networkDevices = [net]
        c.socketDevices = [VZVirtioSocketDeviceConfiguration()]
        c.entropyDevices = [VZVirtioEntropyDeviceConfiguration()]
        c.directorySharingDevices = (0..<folderPlaces).map { n in
            let d = VZVirtioFileSystemDeviceConfiguration(tag: "folder\(n)")
            d.share = w.folders[d.tag].map(Machine.share)
            return d
        }
        folders = w.folders
        let console = VZVirtioConsoleDeviceSerialPortConfiguration()
        console.attachment = try VZFileSerialPortAttachment(url: mine("console.log"), append: false)
        c.serialPorts = [console]
        try c.validate()
        vm = VZVirtualMachine(configuration: c)
        super.init()
        vm.delegate = self
    }

    static func caching(_ s: String) throws -> VZDiskImageCachingMode {
        switch s {
        case "cached": return .cached
        case "uncached": return .uncached
        case "automatic": return .automatic
        default: throw Failure("no caching is called \(s)")
        }
    }

    static func sync(_ s: String) throws -> VZDiskImageSynchronizationMode {
        switch s {
        case "full": return .full
        case "fsync": return .fsync
        default: throw Failure("no writing is called \(s)")
        }
    }

    static func share(_ path: String) -> VZDirectoryShare {
        VZSingleDirectoryShare(directory: VZSharedDirectory(url: URL(fileURLWithPath: path), readOnly: false))
    }

    /// Only what changed is set: setting a share anew takes it from every app
    /// that has it open, even when it is the same folder.
    func share(_ want: [String: String]) {
        for (n, d) in vm.directorySharingDevices.enumerated() where folders["folder\(n)"] != want["folder\(n)"] {
            (d as? VZVirtioFileSystemDevice)?.share = want["folder\(n)"].map(Machine.share)
        }
        folders = want
    }

    func guestDidStop(_: VZVirtualMachine) {
        log("Linux stopped")
        // Not asked for: launchd starts it again.
        exit(stopping ? 0 : 1)
    }

    func virtualMachine(_: VZVirtualMachine, didStopWithError e: Error) {
        log("the machine failed: \(e)")
        exit(1)
    }

    /// A connection to a port of the Linux; nil when nobody answers there.
    func connect(_ port: UInt32, _ got: @escaping (Int32?) -> Void) {
        guard vm.state == .running, let d = vm.socketDevices.first as? VZVirtioSocketDevice else { return got(nil) }
        d.connect(toPort: port) { r in
            guard case .success(let c) = r else { return got(nil) }
            let fd = dup(c.fileDescriptor)
            c.close()
            got(fd < 0 ? nil : fd)
        }
    }

    /// One call to the agent inside, and its answer.
    func ask(_ line: String, within: Double, _ got: @escaping (Data?) -> Void) {
        connect(callsPort) { fd in
            guard let fd else { return got(nil) }
            thread {
                let said = sendAll(fd, Data((line + "\n").utf8)) ? readLine(fd, within: within) : nil
                close(fd)
                DispatchQueue.main.async { got(said) }
            }
        }
    }

    func giveTime(_ ms: Int64? = nil, _ got: @escaping (Data?) -> Void = { _ in }) {
        let now = ms ?? Int64(Date().timeIntervalSince1970 * 1000)
        ask("{\"time\":{\"ms\":\(now)}}", within: 5, got)
    }

    func stop() {
        guard !stopping else { return }
        stopping = true
        log("stopping")
        askToStop()
        DispatchQueue.main.asyncAfter(deadline: .now() + stopLimit) {
            log("Linux did not stop in time: switched off")
            exit(0)
        }
    }

    /// Until Linux takes it: one that is still starting does not hear it yet.
    private func askToStop() {
        ask("\"stop\"", within: stopLimit) { said in
            guard said == nil else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.askToStop() }
        }
    }

    func forward(_ ports: [UInt16]) {
        for (p, s) in doors where !ports.contains(p) {
            s.cancel()
            doors[p] = nil
        }
        taken = []
        for p in ports where doors[p] == nil {
            guard let s = listenHere(p) else {
                taken.append(p)
                continue
            }
            doors[p] = accepting(s) { c in
                var one: Int32 = 1
                setsockopt(c, IPPROTO_TCP, TCP_NODELAY, &one, 4)
                self.connect(doorPort) { fd in
                    guard let fd, sendAll(fd, Data([UInt8(p >> 8), UInt8(p & 255)])) else {
                        fd.map { _ = close($0) }
                        close(c)
                        return
                    }
                    join(c, fd)
                }
            }
        }
        try? JSONEncoder().encode(ports).write(to: mine("ports.json"), options: .atomic)
    }

    func state() -> [String: Any] {
        ["running": vm.state == .running && !stopping, "image": image, "revision": revision,
         "since": Int(since.timeIntervalSince1970), "ports": doors.keys.sorted().map(Int.init),
         "taken": taken.map(Int.init)]
    }

    /// One command from the same program run with other words.
    func command(_ c: Int32) {
        thread {
            let answer = { (o: [String: Any]) in
                var d = (try? JSONSerialization.data(withJSONObject: o, options: .sortedKeys)) ?? Data()
                d.append(10)
                _ = sendAll(c, d)
                close(c)
            }
            guard let line = readLine(c, within: 5),
                  let o = try? JSONSerialization.jsonObject(with: line) as? [String: Any],
                  let what = o["do"] as? String
            else {
                close(c)
                return
            }
            DispatchQueue.main.async {
                switch what {
                case "state":
                    answer(self.state())
                case "folders":
                    guard let w = try? wanted() else {
                        return answer(["error": "machine.json cannot be read"])
                    }
                    self.share(w.folders)
                    answer(self.state())
                case "forward":
                    self.forward((o["ports"] as? [Int] ?? []).compactMap { UInt16(exactly: $0) })
                    answer(self.state())
                case "time":
                    self.giveTime((o["ms"] as? NSNumber)?.int64Value) { said in
                        let read = said.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
                        answer(read ?? ["error": "Linux did not answer"])
                    }
                default:
                    answer(["error": "no command \(what)"])
                }
            }
        }
    }

    func start() throws {
        held.append(accepting(try listenUnix(mine("control.sock")), command))
        held.append(accepting(try listenUnix(mine("calls.sock"))) { c in
            self.connect(callsPort) { fd in
                guard let fd else {
                    close(c)
                    return
                }
                join(c, fd)
            }
        })
        if let d = try? Data(contentsOf: mine("ports.json")), let ports = try? JSONDecoder().decode([UInt16].self, from: d) {
            forward(ports)
        }
        signal(SIGTERM, SIG_IGN)
        let term = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        term.setEventHandler { self.stop() }
        term.resume()
        held.append(term)
        let clock = DispatchSource.makeTimerSource(queue: .main)
        clock.schedule(deadline: .now() + 5, repeating: 60, leeway: .seconds(10))
        clock.setEventHandler { self.giveTime() }
        clock.resume()
        held.append(clock)
        onWake { self.giveTime() }
        vm.start { r in
            if case .failure(let e) = r {
                log("the machine did not start: \(e)")
                exit(1)
            }
            log("started \(self.image)")
        }
    }
}

// ── the Mac wakes ─────────────────────────────────────────────────────────

var woke: () -> Void = {}
var power: io_connect_t = 0

func onWake(_ f: @escaping () -> Void) {
    woke = f
    var port: IONotificationPortRef?
    var token: io_object_t = 0
    power = IORegisterForSystemPower(nil, &port, { _, _, message, id in
        // IOMessage.h's macros, which Swift does not see.
        switch message {
        case 0xE000_0270, 0xE000_0280: IOAllowPowerChange(power, Int(bitPattern: id))
        case 0xE000_0300: woke()
        default: break
        }
    }, &token)
    if let port { IONotificationPortSetDispatchQueue(port, .main) }
}

// ── the commands ──────────────────────────────────────────────────────────

/// Ask the running machine; nil when there is none.
func tell(_ o: [String: Any], within: Double = 10) throws -> [String: Any]? {
    var a = try unixAddress(mine("control.sock").path)
    let s = socket(AF_UNIX, SOCK_STREAM, 0)
    defer { close(s) }
    guard with(&a, { connect(s, $0, $1) }) == 0 else { return nil }
    var d = try JSONSerialization.data(withJSONObject: o)
    d.append(10)
    guard sendAll(s, d), let line = readLine(s, within: within) else { throw Failure("the machine does not answer") }
    let r = try JSONSerialization.jsonObject(with: line) as? [String: Any] ?? [:]
    if let e = r["error"] ?? r["Err"] { throw Failure("\(e)") }
    return r["Ok"] as? [String: Any] ?? r
}

func show(_ o: [String: Any]) throws {
    print(String(decoding: try JSONSerialization.data(withJSONObject: o, options: [.sortedKeys, .withoutEscapingSlashes]), as: UTF8.self))
}

func launchctl(_ a: [String]) throws -> (Int32, String) {
    let p = Process(), out = Pipe()
    p.executableURL = URL(fileURLWithPath: "/bin/launchctl")
    p.arguments = a
    p.standardOutput = out
    p.standardError = out
    try p.run()
    let said = out.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    return (p.terminationStatus, String(decoding: said, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines))
}

/// The session of the person `own/` belongs to.
func domain() throws -> String {
    let a = try FileManager.default.attributesOfItem(atPath: own.path)
    guard let uid = a[.ownerAccountID] as? NSNumber else { throw Failure("whose \(own.path) is cannot be read") }
    return "gui/\(uid)"
}

func start() throws {
    if try tell(["do": "folders"]) != nil { return }
    let w = try wanted(), to = try domain()
    if try launchctl(["print", "\(to)/\(w.label)"]).0 == 0 { return }
    let job: [String: Any] = [
        "Label": w.label,
        "ProgramArguments": [Bundle.main.executablePath ?? args[0], "run", dir.path],
        "AssociatedBundleIdentifiers": [w.app],
        "RunAtLoad": true,
        // A crash is started again; a stop that was asked for is not.
        "KeepAlive": ["SuccessfulExit": false],
        "ThrottleInterval": 5,
        "ExitTimeOut": Int(stopLimit) + 10,
        "ProcessType": "Interactive",
        "StandardOutPath": mine("helper.log").path,
        "StandardErrorPath": mine("helper.log").path,
    ]
    let plist = dir.appendingPathComponent("job.plist")
    try PropertyListSerialization.data(fromPropertyList: job, format: .xml, options: 0).write(to: plist, options: .atomic)
    chmod(plist.path, 0o644)
    let (code, said) = try launchctl(["bootstrap", to, plist.path])
    if code != 0 {
        if try launchctl(["print", to]).0 != 0 { throw Failure("nobody is signed in to this Mac") }
        throw Failure("launchd: \(said)")
    }
}

func stop() throws {
    let target = "\(try domain())/\(try wanted().label)"
    _ = try launchctl(["bootout", target])
    let until = Date() + stopLimit + 15
    while try launchctl(["print", target]).0 == 0 {
        if Date() > until { throw Failure("the machine did not stop") }
        usleep(100_000)
    }
}

func run() throws {
    umask(0o077)
    signal(SIGPIPE, SIG_IGN)
    setbuf(stdout, nil)
    var files = rlimit(rlim_cur: 8192, rlim_max: 8192)
    setrlimit(RLIMIT_NOFILE, &files)
    // One machine to a disk.
    let lock = open(mine("lock").path, O_CREAT | O_RDWR | O_CLOEXEC, 0o600)
    guard flock(lock, LOCK_EX | LOCK_NB) == 0 else { throw Failure("it runs already") }
    let machine = try Machine(wanted())
    try machine.start()
    withExtendedLifetime(machine) { dispatchMain() }
}

do {
    switch args[1] {
    case "start": try start()
    case "stop": try stop()
    case "state": try show(try tell(["do": "state"]) ?? ["running": false, "revision": revision])
    case "forward":
        guard let r = try tell(["do": "forward", "ports": args.dropFirst(3).compactMap { Int($0) }]) else { throw Failure("it does not run") }
        try show(r)
    case "time":
        var o: [String: Any] = ["do": "time"]
        if args.count > 3 { o["ms"] = Int64(args[3]) }
        guard let r = try tell(o) else { throw Failure("it does not run") }
        try show(r)
    case "remove":
        try stop()
        try FileManager.default.removeItem(at: dir)
    case "run": try run()
    default: throw Failure("no command \(args[1])")
    }
} catch {
    fputs("\(error)\n", stderr)
    exit(1)
}
