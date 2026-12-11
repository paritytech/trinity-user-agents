import Foundation
import os
import Testing
@testable import TrUAPIHost

@Suite(.serialized, .timeLimit(.minutes(1)))
struct StackCallbackAdapterTests {
    private static let descriptorURL = "https://stack.example/.well-known/trinity-stack.json"

    @Test
    func aDocumentComesWithTheETagTheNextFetchSendsBack() async throws {
        StubServer.answer { _ in .init(status: 200, headers: ["ETag": "\"7\""], body: Data("{}".utf8)) }

        let response = try await Self.fetch(ifNoneMatch: nil)

        #expect(response == .document(bytes: Data("{}".utf8), etag: "\"7\""))
        #expect(StubServer.requests().map { $0.value(forHTTPHeaderField: "If-None-Match") } == [nil])
    }

    @Test
    func anUnchangedDescriptorCostsNoBody() async throws {
        StubServer.answer { request in
            request.value(forHTTPHeaderField: "If-None-Match") == "\"7\""
                ? .init(status: 304)
                : .init(status: 200, body: Data("{}".utf8))
        }

        #expect(try await Self.fetch(ifNoneMatch: "\"7\"") == .notModified)
    }

    /// The core takes a 304 as the server vouching for the copy it holds, which
    /// only the ETag sent with the request names.
    @Test
    func aNotModifiedNobodyAskedForFails() async throws {
        StubServer.answer { _ in .init(status: 304) }

        let error = await #expect(throws: HostRejection.self) { try await Self.fetch(ifNoneMatch: nil) }

        #expect(error == .Rejected(reason: "the server answered HTTP 304"))
    }

    @Test
    func aBodyPastTheLimitFails() async throws {
        StubServer.answer { _ in .init(status: 200, body: Data("abcd".utf8)) }
        #expect(try await Self.fetch(ifNoneMatch: nil, maxBytes: 4) == .document(bytes: Data("abcd".utf8), etag: nil))

        let error = await #expect(throws: HostRejection.self) {
            try await Self.fetch(ifNoneMatch: nil, maxBytes: 3)
        }
        #expect(error == .Rejected(reason: "the body is larger than 3 bytes"))
    }

    @Test
    func anotherStatusFailsWithItsCode() async throws {
        StubServer.answer { _ in .init(status: 503) }

        let error = await #expect(throws: HostRejection.self) { try await Self.fetch(ifNoneMatch: nil) }

        #expect(error == .Rejected(reason: "the server answered HTTP 503"))
    }

    /// The descriptor's URL rules cover only the URL in the stack's link.
    @Test
    func aRedirectIsNotFollowed() async throws {
        let elsewhere = "https://elsewhere.example/trinity-stack.json"
        StubServer.answer { request in
            request.url?.absoluteString == elsewhere
                ? .init(status: 200, body: Data("{}".utf8))
                : .init(status: 302, headers: ["Location": elsewhere])
        }

        let error = await #expect(throws: HostRejection.self) { try await Self.fetch(ifNoneMatch: nil) }

        #expect(error == .Rejected(reason: "the server answered HTTP 302"))
        #expect(StubServer.requests().map(\.url?.absoluteString) == [Self.descriptorURL])
    }

    /// The bridge's default ignores the call, so an adapter that dropped it would leave the app's chain config as it
    /// was until the next launch with nothing failing.
    @Test
    func aChangedChainConfigReachesTheBridge() {
        let bridge = ChainConfigChanges()
        let adapter = StackCallbackAdapter(bridge: bridge)

        adapter.chainConfigChanged()

        #expect(bridge.count.withLock { $0 } == 1)
    }
}

private extension StackCallbackAdapterTests {
    static func fetch(ifNoneMatch: String?, maxBytes: UInt32 = 1_024) async throws -> StackFetchResponse {
        let adapter = StackCallbackAdapter(bridge: IgnoredStatus(), protocolClasses: [StubServer.self])
        return try await adapter.fetchStackDescriptor(
            request: StackFetchRequest(url: descriptorURL, ifNoneMatch: ifNoneMatch, maxBytes: maxBytes)
        )
    }
}

private final class IgnoredStatus: StackHostBridge {
    func stackChanged(status _: StackStatus) {}
}

private final class ChainConfigChanges: StackHostBridge {
    let count = OSAllocatedUnfairLock(initialState: 0)

    func stackChanged(status _: StackStatus) {}

    func chainConfigChanged() {
        count.withLock { $0 += 1 }
    }
}

/// Answers each request with the last `answer` handler and records it.
private final class StubServer: URLProtocol {
    struct Answer {
        var status: Int
        var headers: [String: String] = [:]
        var body = Data()
    }

    private struct State {
        var answer: @Sendable (URLRequest) -> Answer = { _ in Answer(status: 500) }
        var requests: [URLRequest] = []
    }

    private static let state = OSAllocatedUnfairLock(initialState: State())

    static func answer(_ answer: @escaping @Sendable (URLRequest) -> Answer) {
        state.withLock { $0 = State(answer: answer) }
    }

    static func requests() -> [URLRequest] {
        state.withLock { $0.requests }
    }

    override class func canInit(with _: URLRequest) -> Bool {
        true
    }

    override class func canonicalRequest(for request: URLRequest) -> URLRequest {
        request
    }

    override func startLoading() {
        let request = request
        let answer = Self.state.withLock { state in
            state.requests.append(request)
            return state.answer(request)
        }
        guard let client, let url = request.url,
              let response = HTTPURLResponse(
                  url: url,
                  statusCode: answer.status,
                  httpVersion: "HTTP/1.1",
                  headerFields: answer.headers
              ) else {
            return
        }
        if let location = answer.headers["Location"].flatMap(URL.init(string:)) {
            client.urlProtocol(self, wasRedirectedTo: URLRequest(url: location), redirectResponse: response)
        }
        client.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client.urlProtocol(self, didLoad: answer.body)
        client.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}
