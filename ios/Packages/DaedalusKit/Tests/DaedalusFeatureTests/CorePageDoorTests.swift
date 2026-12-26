@testable import DaedalusFeature
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing

/// What a page may ask of the app, and mostly what it may not: the page is not trusted.
nonisolated struct CorePageDoorTests {
    private let app = URL(string: "https://box.example.org")!
    private static let request = "5B0F0C52-6E0E-4D0B-9C39-0D9B1B8B3A11"

    private static func act(_ question: String) -> String { #"{"do":"act","question":\#(question)}"# }
    private static func question(id: String = "apps.list", more: String = "") -> String {
        act(#"{"id":"\#(id)","version":1,"requestId":"\#(request)","revision":"r1"\#(more)}"#)
    }

    private func u(_ text: String) throws -> URL { try #require(URL(string: text)) }

    @Test func anActionByNameGoesToItsOwnAddressWithTheTokenAddedHere() throws {
        guard case .act(let id, let body, let name, false) = try PageDoor.read(Self.question(more: #","input":{"n":3,"on":true,"x":1.5}"#))
        else { Issue.record("not an action"); return }
        #expect(name?.hasPrefix("apps.list~") == true)
        let sent = try PageDoor.action(id, body: body, app: app, token: "ddevice_x")
        #expect(sent.url?.absoluteString == "https://box.example.org/operations/apps.list")
        #expect(sent.httpMethod == "POST")
        #expect(sent.value(forHTTPHeaderField: "Authorization") == "Bearer ddevice_x")
        #expect(sent.value(forHTTPHeaderField: "Content-Type") == "application/json")
        #expect(!sent.httpShouldHandleCookies)
        let text = String(decoding: body, as: UTF8.self)
        #expect(text.contains(#""n":3"#) && text.contains(#""on":true"#) && text.contains(#""x":1.5"#))
        #expect(!text.contains("ddevice_x"))
    }

    @Test(arguments: [
        "nodes.command", "apps", "", "../bootstrap", "apps.list/../../api/v1/me", "apps.list?x=1", "APPS.LIST",
    ])
    func anUndeclaredNameIsRefused(id: String) {
        #expect(throws: PageDoor.Refusal("This app knows no such action.")) { try PageDoor.read(Self.question(id: id)) }
        #expect(throws: PageDoor.Refusal.self) { try PageDoor.action(id, body: Data(), app: app, token: "t") }
    }

    @Test(arguments: [
        "", "null", "[]", "1", #""bootstrap""#, "{}", #"{"do":"token"}"#, #"{"do":"fetch","url":"https://x.example"}"#,
        #"{"do":"bootstrap","url":"https://x.example"}"#, #"{"do":"device","token":true}"#,
        #"{"do":"bootstrap","kept":"yes"}"#, #"{"do":"repair","endpoint":"x.example:1"}"#, #"{"do":"unpair","ask":false}"#,
        #"{"do":"haptic"}"#, #"{"do":"haptic","kind":"long"}"#, #"{"do":"keep","name":"apps.list","body":"{}"}"#,
        #"{"do":"open_box"}"#, #"{"do":"open_box","path":1}"#, #"{"do":"act"}"#,
        act("null"), act(#"{"id":"apps.list"}"#), question(more: #","token":"x""#),
        question(more: #","headers":{"Authorization":"x"}"#),
        act(#"{"id":"apps.list","version":"1","requestId":"\#(request)","revision":"r"}"#),
        act(#"{"id":"apps.list","version":1,"requestId":"mine","revision":"r"}"#),
        act(#"{"id":"apps.list","version":1,"requestId":"\#(request)","revision":""}"#),
    ])
    func aMessageTheAppDoesNotKnowIsRefused(message: String) {
        #expect(throws: PageDoor.Refusal.self) { try PageDoor.read(message) }
    }

    @Test func aMessageIsBounded() {
        let long = Self.question(more: #","input":"\#(String(repeating: "x", count: PageDoor.askLimit))""#)
        #expect(throws: PageDoor.Refusal.self) { try PageDoor.read(long) }
    }

    @Test(arguments: [
        ("box://localhost/app-icon/iris", "/api/app-icon/iris"),
        ("box://localhost/part-picture/own-1f?v=a1", "/api/part-picture/own-1f?v=a1"),
        ("box://localhost/profile-picture?v=3", "/api/profile-picture?v=3"),
        ("box://localhost/deploy-shot/iris?v=a1", "/api/deploy-shot/iris?v=a1"),
        ("box://localhost/shot-run/2026-12-22_iris/01.png", "/api/shot-run/2026-12-22_iris/01.png"),
    ])
    func theFourPictures(url: String, path: String) throws {
        let sent = try PageDoor.picture(try u(url), app: app, token: "t")
        #expect(sent.url?.absoluteString == "https://box.example.org\(path)")
        #expect(sent.httpMethod == "GET")
        #expect(PageDoor.way(try u(url), app: app) == .out(try u("https://box.example.org\(path)")))
    }

    @Test(arguments: [
        "box://localhost/v1/me", "box://localhost/healthz", "box://localhost/", "box://localhost/app-icon/",
        "box://localhost/app-icon/../v1/me", "box://localhost/app-icon/%2e%2e", "box://localhost/app-icon/a%2Fb",
        "box://localhost/app-icon/iris/extra", "box://localhost/shot-run/a", "box://localhost//app-icon/iris",
        "box://elsewhere/app-icon/iris", "box://localhost/profile-picture?v=a/b", "box://localhost/app-icon/iris#x",
        "https://localhost/app-icon/iris",
    ])
    func noOtherPicture(url: String) throws {
        guard let url = URL(string: url) else { return }
        #expect(throws: PageDoor.Refusal.self) { try PageDoor.picture(url, app: app, token: "t") }
    }

    @Test(arguments: ["https://x.example/", "//x.example/", "x", "", "/\\x.example", "/a b", "/a\nb", "javascript:1"])
    func aPathOfTheBoxLeadsNowhereElse(path: String) {
        #expect(PageDoor.boxURL(path, app: app) == nil)
    }

    @Test func aPathOfTheBoxOpensAtTheBox() throws {
        #expect(PageDoor.boxURL("/access?tab=keys", app: app) == (try u("https://box.example.org/access?tab=keys")))
        #expect(PageDoor.boxURL("/@x.example/", app: app)?.host() == "box.example.org")
        #expect(PageDoor.boxURL("/", app: try u("http://box.example.org")) == nil)
        // A home without a domain: its own name, over the link, and never in Safari.
        let own = try u("http://daedalus.localhost")
        #expect(PageDoor.boxURL("/operations/a", app: own) == (try u("http://daedalus.localhost/operations/a")))
        #expect(PageDoor.way(try u("daedalus-app://localhost/access"), app: own) == .nowhere)
        for no in ["http://daedalus.localhost:81", "http://localhost", "http://daedalus.localhost.evil.example"] {
            #expect(PageDoor.boxURL("/", app: try u(no)) == nil)
        }
        #expect(throws: PageDoor.Refusal.self) { try PageDoor.bootstrap(app: u("http://box"), token: "t") }
    }

    @Test func onlyTheAppsOwnPagesAreShown() throws {
        for ours in ["daedalus-app://localhost/", "daedalus-app://localhost/apps/iris?tab=env"] {
            #expect(PageDoor.way(try u(ours), app: app) == .stay)
        }
        for web in ["https://github.com/a/b", "http://192.168.0.1/", "http://box.example.org/apps",
                    "https://box.example.org:8443/apps", "https://box.example.org/api/x", "https://box.example.org/auth",
                    "https://box.example.org/access/keys", "https://other.example.org/apps"] {
            #expect(PageDoor.way(try u(web), app: app) == .out(try u(web)))
        }
        // The server's own address for a page of the app: the page is here.
        for (there, here) in [("https://box.example.org/apps/iris?tab=env#x", "/apps/iris?tab=env#x"),
                              ("https://box.example.org", "/"), ("https://box.example.org/apiary", "/apiary")] {
            #expect(PageDoor.way(try u(there), app: app) == .inside(try u("daedalus-app://localhost\(here)")))
        }
        #expect(PageDoor.way(try u("http://photos.localhost/"), app: app) == .app(try u("http://photos.localhost/")))
        for no in ["http://localhost/", "http://photos.localhost/a?delete=1", "http://photos.localhost:81/", "https://photos.localhost/",
                   "http://a.b.localhost/", "http://photos.localhost/#x"] {
            #expect(PageDoor.way(try u(no), app: app) == .nowhere, "\(no)")
        }
        #expect(PageDoor.way(try u("https://box.example.org/apps"), app: nil) == .out(try u("https://box.example.org/apps")))
        #expect(PageDoor.way(try u("daedalus-app://localhost/api/shot-run/a/b.png?x=1"), app: app)
            == .out(try u("https://box.example.org/api/shot-run/a/b.png?x=1")))
        for no in ["daedalus-app://other/", "daedalus-app://localhost:8/", "daedalus-app://me@localhost/",
                   "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "about:blank", "blob:x",
                   "tel:123", "daedalus://pair?p=x", "https://me:pw@x.example/", "box://localhost/v1/me"] {
            #expect(PageDoor.way(try u(no), app: app) == .nowhere, "\(no)")
        }
        #expect(PageDoor.way(try u("daedalus-app://localhost/api/x"), app: nil) == .nowhere)
    }

    @Test func onlyJSONAndOnlyPicturesComeBack() throws {
        func answer(_ kind: String, _ status: Int = 200) throws -> HTTPURLResponse {
            try #require(HTTPURLResponse(url: app, statusCode: status, httpVersion: nil,
                                         headerFields: ["Content-Type": kind]))
        }
        #expect(try PageDoor.body(answer("application/json"), data: Data("{}".utf8)) == "{}")
        #expect(try PageDoor.body(answer("text/html"), data: Data("<p>".utf8)) == nil)
        #expect(throws: PageDoor.Refusal.self) {
            try PageDoor.body(answer("application/json"), data: Data(count: PageDoor.answerLimit + 1))
        }
        #expect(PageDoor.pictureKind(try answer("image/png"), data: Data()) == "image/png")
        #expect(PageDoor.pictureKind(try answer("text/html"), data: Data()) == nil)
        #expect(PageDoor.pictureKind(try answer("image/png", 404), data: Data()) == nil)
        #expect(PageDoor.pictureKind(try answer("image/png"), data: Data(count: PageDoor.pictureLimit + 1)) == nil)
    }

    @Test func aPageIsAFileOfTheAppsOrTheOnePage() throws {
        let there: Set = ["index.html", "assets/index-a.js", "icon.svg"]
        func file(_ path: String) throws -> String? {
            PageFiles.file(for: try u("daedalus-app://localhost\(path)"), isThere: there.contains)
        }
        #expect(try file("/") == "index.html")
        #expect(try file("/icon.svg") == "icon.svg")
        #expect(try file("/assets/index-a.js") == "assets/index-a.js")
        #expect(try file("/apps/iris.app?tab=x") == "index.html")
        #expect(try file("/assets/gone.js") == nil)
        for no in ["/../secret", "/%2e%2e/secret", "/assets/%2e%2e/%2e%2e/x", "/.env", "/a%5Cb"] {
            #expect(try file(no) == nil, "\(no)")
        }
        #expect(PageFiles.kind("assets/index-a.js").hasPrefix("text/javascript"))
        #expect(!PageFiles.policy.contains("\n"))
    }
}
