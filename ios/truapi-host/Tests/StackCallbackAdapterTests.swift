import Foundation
import os
import Testing
@testable import TrUAPIHost

@Suite(.serialized, .timeLimit(.minutes(1)))
struct StackCallbackAdapterTests {
    private static let descriptorURL = "https://stack.example/.well-known/trinity-stack.json"

    @Test
    func theAnswerComesBackWithItsETag() async throws {
        StubServer.answer { _ in .init(status: 200, headers: ["ETag": "\"7\""], body: Data("{}".utf8)) }

        let answer = try await Self.fetch(ifNoneMatch: nil)

        #expect(answer == StackFetchAnswer(status: 200, etag: "\"7\"", location: nil, body: Data("{}".utf8)))
        #expect(StubServer.requests().map { $0.value(forHTTPHeaderField: "If-None-Match") } == [nil])
    }

    @Test
    func theETagTheCoreHoldsIsSentAsIfNoneMatch() async throws {
        StubServer.answer { request in
            request.value(forHTTPHeaderField: "If-None-Match") == "\"7\""
                ? .init(status: 304)
                : .init(status: 200, body: Data("{}".utf8))
        }

        #expect(try await Self.fetch(ifNoneMatch: "\"7\"").status == 304)
    }

    /// The core refuses a body past `maxBytes`, so the rest of it is not read.
    @Test
    func readingStopsOnceTheBodyPassesTheLimit() async throws {
        StubServer.answer { _ in .init(status: 200, body: Data("abcdef".utf8)) }

        #expect(try await Self.fetch(ifNoneMatch: nil, maxBytes: 3).body == Data("abcd".utf8))
    }

    /// The core reads only a 200's body, so the host does not wait for an error
    /// page to finish.
    @Test
    func anErrorStatusComesBackWithoutItsBody() async throws {
        StubServer.answer { _ in .init(status: 503, body: Data("<html>".utf8)) }

        let answer = try await Self.fetch(ifNoneMatch: nil)

        #expect(answer == StackFetchAnswer(status: 503, etag: nil, location: nil, body: Data()))
    }

    /// The descriptor's URL rules cover only the URL in the stack's link, so
    /// the redirect itself is the answer.
    @Test
    func aRedirectIsAnsweredNotFollowed() async throws {
        let elsewhere = "https://elsewhere.example/trinity-stack.json"
        StubServer.answer { request in
            request.url?.absoluteString == elsewhere
                ? .init(status: 200, body: Data("{}".utf8))
                : .init(status: 302, headers: ["Location": elsewhere])
        }

        let answer = try await Self.fetch(ifNoneMatch: nil)

        #expect(answer == StackFetchAnswer(status: 302, etag: nil, location: elsewhere, body: Data()))
        #expect(StubServer.requests().map(\.url?.absoluteString) == [Self.descriptorURL])
    }

    /// The core puts the reason in the error an import shows a person.
    @Test
    func aRequestWithNoAnswerSaysWhy() async {
        let reason = "A server with the specified hostname could not be found."
        let error = URLError(.cannotFindHost, userInfo: [NSLocalizedDescriptionKey: reason])
        StubServer.answer { _ in .init(status: 0, error: error) }

        await #expect(throws: HostRejection.Rejected(reason: reason)) {
            try await Self.fetch(ifNoneMatch: nil)
        }
    }

    /// The bridge's default ignores the call, so an adapter that dropped it would leave the app with the old facts
    /// until the next launch with nothing failing.
    @Test
    func changedChainFactsReachTheBridge() {
        let bridge = ChainFactsChanges()
        let adapter = StackCallbackAdapter(bridge: bridge)

        adapter.chainFactsChanged()

        #expect(bridge.count.withLock { $0 } == 1)
    }
}

private extension StackCallbackAdapterTests {
    static func fetch(ifNoneMatch: String?, maxBytes: UInt32 = 1_024) async throws -> StackFetchAnswer {
        let adapter = StackCallbackAdapter(bridge: IgnoredStatus(), protocolClasses: [StubServer.self])
        return try await adapter.fetchStackDescriptor(
            request: StackFetchRequest(url: descriptorURL, ifNoneMatch: ifNoneMatch, maxBytes: maxBytes)
        )
    }
}

private final class IgnoredStatus: StackHostBridge {
    func stackChanged(status _: StackStatus) {}
}

private final class ChainFactsChanges: StackHostBridge {
    let count = OSAllocatedUnfairLock(initialState: 0)

    func stackChanged(status _: StackStatus) {}

    func chainFactsChanged() {
        count.withLock { $0 += 1 }
    }
}

/// Answers each request with the last `answer` handler and records it.
private final class StubServer: URLProtocol {
    struct Answer {
        var status: Int
        var headers: [String: String] = [:]
        var body = Data()
        var error: URLError?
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
        if let error = answer.error {
            client?.urlProtocol(self, didFailWithError: error)
            return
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
