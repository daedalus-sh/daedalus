@testable import DaedalusFeature
import Foundation
import Testing

/// What this device keeps of the server's answers: what the declaration allows, for one person, within a size.
struct CoreKeptTests {
    private func keeper(most: Int = 1000, mostEach: Int = 400) -> Keeper {
        Keeper(folder: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString), most: most, mostEach: mostEach)
    }

    @Test func onlyWhatIsDeclaredHasAName() throws {
        #expect(Keeper.name("apps.list", input: nil) == "apps.list")
        #expect(Keeper.name("apps.list", input: NSNull()) == "apps.list")
        let one = try #require(Keeper.name("offbox.get", input: ["name": "iris"]))
        #expect(one.hasPrefix("offbox.get~") && one != Keeper.name("offbox.get", input: ["name": "plutus"]))
        // The same question, whatever order its words came in, and nothing a path could be made of.
        #expect(!Keeper.name("offbox.get", input: ["name": "../../x"])!.contains("/"))
        for no in ["builds.get", "health.snapshot", "claude.sessions", "apps.save", "nodes.command", "../apps.list"] {
            #expect(Keeper.name(no, input: nil) == nil, "\(no)")
        }
        #expect(Keeper.name("offbox.get", input: ["name": String(repeating: "x", count: 200)]) == nil, "too long to be a file")
    }

    @Test func onlyTheDeclaredInputs() {
        #expect(Keeper.name("registry.app_tab", input: ["name": "iris", "tab": "deployments"]) != nil)
        #expect(Keeper.name("registry.app_tab", input: ["name": "iris", "tab": "logs"]) == nil)
        #expect(Keeper.name("registry.app_tab", input: ["name": "iris"]) == nil)
        let rule = Kept(by: ["category", "tab"], only: ["system/disks"])
        #expect(rule.covers(["category": "system", "tab": "disks"]))
        #expect(!rule.covers(["category": "system/disks", "tab": ""]))
        #expect(!rule.covers(["category": "system"]))
        #expect(!rule.covers(nil))
    }

    @Test func nothingIsKeptForNobody() async {
        let keeper = keeper()
        await keeper.keep("{}", as: "apps.list", turn: 0)
        #expect(await keeper.answer("apps.list") == nil)
    }

    @Test func theLastAnswerComesBackWithItsTime() async throws {
        let keeper = keeper()
        await keeper.belongs(to: "one Owner")
        let turn = await keeper.turn
        let then = Date(timeIntervalSince1970: 1_700_000_000)
        await keeper.keep("old", as: "apps.list", turn: turn, at: then)
        await keeper.keep("{\"a\":1}", as: "apps.list", turn: turn, at: then.addingTimeInterval(5))
        await keeper.belongs(to: "one Owner")
        let answer = try #require(await keeper.answer("apps.list"))
        #expect(answer.body == "{\"a\":1}")
        #expect(abs(answer.at.timeIntervalSince(then) - 5) < 1)
    }

    @Test(arguments: ["one Guest", "two Owner", nil])
    func anotherReaderFindsNothing(reader: String?) async {
        let keeper = keeper()
        await keeper.belongs(to: "one Owner")
        let turn = await keeper.turn
        await keeper.keep("{}", as: "apps.list", turn: turn)
        await keeper.belongs(to: reader)
        #expect(await keeper.answer("apps.list") == nil)
        // An answer asked for before the change, arriving after it, is the other person's.
        await keeper.keep("late", as: "apps.list", turn: turn)
        #expect(await keeper.answer("apps.list") == nil)
    }

    @Test func droppedIsGone() async {
        let keeper = keeper()
        await keeper.belongs(to: "one Owner")
        await keeper.keep("{}", as: "apps.list", turn: keeper.turn)
        await keeper.drop()
        #expect(await keeper.answer("apps.list") == nil)
        await keeper.keep("{}", as: "apps.list", turn: keeper.turn)
        #expect(await keeper.answer("apps.list") == nil, "and nothing is kept until someone is named again")
    }

    @Test func itIsBounded() async {
        let keeper = keeper()
        await keeper.belongs(to: "one Owner")
        let turn = await keeper.turn
        let start = Date(timeIntervalSince1970: 1_700_000_000)
        for n in 0 ..< 5 {
            await keeper.keep(String(repeating: "x", count: 300), as: "a\(n)", turn: turn, at: start.addingTimeInterval(Double(n) * 10))
        }
        var left: [Int] = []
        for n in 0 ..< 5 where await keeper.answer("a\(n)") != nil { left.append(n) }
        #expect(left == [2, 3, 4], "the oldest go")
        await keeper.keep(String(repeating: "x", count: 500), as: "a4", turn: turn)
        #expect(await keeper.answer("a4") == nil, "one too long replaces nothing with something old")
    }

    @Test func theReaderIsWhoTheServerSays() {
        #expect(PageDoor.reader(#"{"signedIn":true,"as":"one Owner"}"#) == "one Owner")
        #expect(PageDoor.reader(#"{"signedIn":false,"as":"one Owner"}"#) == nil)
        #expect(PageDoor.reader(#"{"signedIn":true}"#) == nil)
        #expect(PageDoor.reader("x") == nil)
    }
}

struct CoreTroubleTests {
    @Test func eachReasonIsItsOwn() {
        #expect(Trouble.of(online: false, handshakeAgo: 1, networkAge: 100) == .offline)
        #expect(Trouble.of(online: true, handshakeAgo: nil, networkAge: 100) == .tunnel)
        #expect(Trouble.of(online: true, tunnelled: false, handshakeAgo: nil, networkAge: 100) == .wifi)
        #expect(Trouble.of(online: false, tunnelled: false, handshakeAgo: nil, networkAge: 100) == .offline)
        #expect(Trouble.of(online: true, handshakeAgo: 200, networkAge: 1000) == .tunnel)
        #expect(Trouble.of(online: true, handshakeAgo: 60, networkAge: 1000) == .server)
        #expect(Trouble.of(online: true, handshakeAgo: 60, networkAge: 10) == .tunnel, "a session from the network before")
    }
}

struct CoreOverviewTests {
    private func troubles(_ json: String) throws -> [String] {
        try JSONDecoder().decode(Overview.self, from: Data(json.utf8)).troubles
    }

    @Test func aPartThatCouldNotBeReadIsNoTrouble() throws {
        #expect(try troubles("{}") == [])
        #expect(try troubles(#"{"host":{"error":"x"},"alerts":{"firing":null},"apply":{"rebootPending":false}}"#) == [])
    }

    @Test func whatNeedsALook() throws {
        let said = try troubles(#"""
            {"host":{"containers":{"down":["gatus"]},"failedUnits":[{"unit":"a"},{"unit":"b"}]},"health":{"failing":["iris"]},
             "alerts":{"firing":2},"storage":{"pools":[{"name":"tank","health":"DEGRADED"}],"disks":[{"passed":false}]},
             "jobs":{"trouble":[{"unit":"backup"}]},"apply":{"rebootPending":true}}
            """#)
        #expect(said == ["2 alerts firing", "iris is not answering", "gatus is down", "2 failed units", "tank is degraded",
                         "a drive failed SMART", "1 job in trouble", "a reboot is pending"])
    }
}
