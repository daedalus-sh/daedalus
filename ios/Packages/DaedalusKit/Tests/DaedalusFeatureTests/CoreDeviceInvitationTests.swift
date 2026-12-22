@testable import DaedalusFeature
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing

struct CoreDeviceInvitationTests {
    // Only the preflight hints. The Rust tests use full signed exchanges.
    private let local = #"{"scope":{"site":"a","purpose":"device","remote":false}}"#
    private let address = "https://box.example.org"

    @Test func onlyAnExplicitHTTPSOrigin() throws {
        for wrong in ["http://host", "https://user@host", "https://user:pass@host",
                      "https://host:444", "https://host/path", "https://host?query",
                      "https://host#fragment", "https://host%2Fother", "host", ""] {
            #expect(DeviceInvitation(address: wrong, text: local) == nil)
        }
        let machine = local.replacingOccurrences(of: "device", with: "machine")
        #expect(DeviceInvitation(address: address, text: machine) == nil)
        #expect(DeviceInvitation(address: address, text: String(repeating: "x", count: 8193)) == nil)
        let input = try #require(DeviceInvitation(address: address, text: local))
        #expect(input.localAddress(override: "") == "box.example.org:7788")
        #expect(input.localAddress(override: "192.0.2.1") == "192.0.2.1:7788")
        #expect(input.localAddress(override: "other:443") == nil)
        #expect(input.localAddress(override: "https://other") == nil)
        #expect(input.origin.absoluteString == address)
        let remote = local.replacingOccurrences(of: "false", with: "true")
        let outside = try #require(DeviceInvitation(address: address, text: remote))
        #expect(outside.localAddress(override: "other") == nil)
    }

    @Test func sendsOnlyTheProtocolBodyToTheCorrectEndpoint() throws {
        let input = try #require(DeviceInvitation(address: address, text: local))
        let bytes = Data("{}".utf8)
        for step in [DeviceInvitation.Step.challenge, .redeem] {
            let request = input.request(step, body: bytes)
            let url = try #require(request.url)
            #expect(url.absoluteString == "\(address)/api/device/pair/\(step.rawValue)")
            #expect(request.httpMethod == "POST")
            #expect(request.httpBody == bytes)
            #expect(request.value(forHTTPHeaderField: "Content-Type") == "application/json")
            #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
            #expect(request.value(forHTTPHeaderField: "Cookie") == nil)
            #expect(!request.httpShouldHandleCookies)
            let other = try #require(URL(string: "https://different.example.org"))
            for (origin, status, size, allowed) in [
                (url, 200, 1024, true), (other, 200, 12, false), (url, 307, 10, false),
                (url, 401, 2, false), (url, 200, 32769, false),
            ] {
                let response = try #require(HTTPURLResponse(url: origin, statusCode: status, httpVersion: nil,
                    headerFields: ["Content-Type": "application/json", "Content-Length": String(size)]))
                #expect(DeviceInvitation.accepts(response, for: request) == allowed)
            }
        }
    }
}
