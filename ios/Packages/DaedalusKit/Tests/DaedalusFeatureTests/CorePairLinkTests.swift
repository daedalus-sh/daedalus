@testable import DaedalusFeature
import Foundation
import Testing

struct CorePairLinkTests {
    static let payload = #"{"v":2,"app":"https://daedalus-app.example.org","pin":"p","secret":"s"}"#

    static func link(_ json: String = payload) -> String {
        let encoded = Data(json.utf8).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        return "daedalus://pair?p=\(encoded)"
    }

    @Test func namesTheBoxAndKeepsTheLinkAsItIs() throws {
        let link = try #require(PairLink(string: "  \(Self.link())\n"))
        #expect(link.host == "daedalus-app.example.org")
        #expect(link.text == Self.link())
        #expect(!link.meets)
    }

    @Test func aHomesCodeNamesItsMeetingServer() throws {
        let link = try #require(PairLink(string: " meet:1/meet.example.org:8443/K7QF/abc "))
        #expect(link.meets)
        #expect(link.host == "meet.example.org:8443")
        #expect(link.text == "meet:1/meet.example.org:8443/K7QF/abc")
        for other in ["meet:2/h/r/s", "meet:1/h/r", "meet:1//r/s", "meet:1/h/r/s/x"] {
            #expect(PairLink(string: other) == nil)
        }
    }

    @Test func refusesOtherLinksAndOtherVersions() {
        for (from, to) in [("\"v\":2", "\"v\":1"), ("https://", "http://")] {
            #expect(PairLink(string: Self.link(Self.payload.replacingOccurrences(of: from, with: to))) == nil)
        }
        for other in ["https://example.org/pair?p=abc", "daedalus://other?p=abc", "daedalus://pair?p=not-json",
                      "daedalus://pair", ""] {
            #expect(PairLink(string: other) == nil)
        }
    }
}
