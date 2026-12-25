@testable import DaedalusFeature
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing

struct CoreJoiningTests {
    private let app = "https://box.example.org"

    @Test func aBodyGoesOnlyToTheJoinsOwnPathsOverHTTPS() throws {
        let request = try Joining.request(app: app, path: "/api/device/pair/ask", body: "{}")
        #expect(request.url?.absoluteString == "\(app)/api/device/pair/ask")
        #expect(request.httpMethod == "POST")
        #expect(request.httpBody == Data("{}".utf8))
        #expect(request.value(forHTTPHeaderField: "Content-Type") == "application/json")
        #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
        #expect(!request.httpShouldHandleCookies)
        #expect(throws: URLError.self) {
            try Joining.request(app: "http://box", path: "/api/device/pair/ask", body: "")
        }
        #expect(throws: URLError.self) { try Joining.request(app: app, path: "/api/v1/me", body: "") }
    }

    @Test func whatAMeetingServerSaysGoesToTheCoreWhateverItsStatus() throws {
        let request = try Joining.request(app: app, path: "/meet/v1/hear", body: "{}")
        #expect(request.timeoutInterval == 35)
        let url = try #require(request.url)
        let no = try #require(HTTPURLResponse(url: url, statusCode: 410, httpVersion: nil, headerFields: nil))
        #expect(Joining.hear(no, for: request, data: Data("{}".utf8)) == .init(status: 410, body: "{}"))
        #expect(Joining.hear(no, for: request, data: Data(count: Joining.limit + 1)) == .init())
        let elsewhere = try #require(URL(string: "https://other.example.org/meet/v1/hear"))
        let moved = try #require(HTTPURLResponse(url: elsewhere, statusCode: 200, httpVersion: nil, headerFields: nil))
        #expect(Joining.hear(moved, for: request, data: Data("{}".utf8)) == .init())
    }

    @Test func onlyAWholeAnswerFromTheSameAddressReachesTheCore() throws {
        let request = try Joining.request(app: app, path: "/api/device/pair/claim", body: "{}")
        let url = try #require(request.url)
        let other = try #require(URL(string: "https://different.example.org/api/device/pair/claim"))
        func read(_ from: URL, _ status: Int, _ data: Data = Data("{}".utf8),
                  type: String = "application/json") throws -> Joining.Reply {
            let response = try #require(HTTPURLResponse(url: from, statusCode: status, httpVersion: nil,
                                                        headerFields: ["Content-Type": type]))
            return Joining.read(response, for: request, data: data)
        }
        #expect(try read(url, 200) == .answer("{}"))
        #expect(try read(url, 503) == .busy)
        #expect(try read(url, 429) == .busy)
        #expect(try read(url, 403) == .refused)
        #expect(try read(url, 307) == .refused)
        #expect(try read(other, 200) == .refused)
        #expect(try read(url, 200, type: "text/html") == .refused)
        #expect(try read(url, 200, Data(count: Joining.limit + 1)) == .refused)
        #expect(Joining.refusal(request).contains("already used"))
    }
}
