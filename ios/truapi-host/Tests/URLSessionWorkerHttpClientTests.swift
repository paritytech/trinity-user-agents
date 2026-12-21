import Foundation
import Testing
@testable import TrUAPIHost

/// Answers requests inside the process, so the client is tested without a network.
private final class StubbedAnswers: URLProtocol, @unchecked Sendable {
    struct Answer {
        let status: Int
        let headers: [String: String]
        let body: Data
    }

    private static let lock = NSLock()
    private nonisolated(unsafe) static var answers: [String: Answer] = [:]
    private nonisolated(unsafe) static var received: [String: URLRequest] = [:]

    static func answer(_ path: String, with answer: Answer) {
        lock.withLock { answers[path] = answer }
    }

    static func request(to path: String) -> URLRequest? {
        lock.withLock { received[path] }
    }

    override static func canInit(with _: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        guard let url = request.url, let answer = Self.lock.withLock({ Self.answers[url.path] }) else {
            client?.urlProtocol(self, didFailWithError: URLError(.cannotConnectToHost))
            return
        }
        Self.lock.withLock { Self.received[url.path] = request }
        let response = HTTPURLResponse(
            url: url, statusCode: answer.status, httpVersion: "HTTP/1.1", headerFields: answer.headers
        )!
        if let location = answer.headers["Location"], let target = URL(string: location, relativeTo: url) {
            client?.urlProtocol(self, wasRedirectedTo: URLRequest(url: target), redirectResponse: response)
        }
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: answer.body)
        client?.urlProtocolDidFinishLoading(self)
    }
}

struct URLSessionWorkerHttpClientTests {
    private func makeClient() -> URLSessionWorkerHttpClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [StubbedAnswers.self]
        return URLSessionWorkerHttpClient(configuration: configuration)
    }

    private func request(_ path: String, method: String = "GET", body: Data = Data()) -> WorkerHttpRequest {
        WorkerHttpRequest(
            method: method,
            url: "https://api.example\(path)",
            headers: [WorkerHttpHeader(name: "X-Trace", value: "1")],
            body: body,
            maxResponseBytes: 16
        )
    }

    @Test(.timeLimit(.minutes(1)))
    func sendsTheRequestAsGivenAndReturnsAnErrorStatusAsAResponse() async throws {
        StubbedAnswers.answer(
            "/items", with: .init(status: 404, headers: ["Content-Type": "text/plain"], body: Data("missing".utf8))
        )

        let response = try await makeClient().send(request: request("/items", method: "POST", body: Data("new".utf8)))

        let sent = try #require(StubbedAnswers.request(to: "/items"))
        #expect(sent.httpMethod == "POST")
        #expect(sent.value(forHTTPHeaderField: "X-Trace") == "1")
        #expect(sent.value(forHTTPHeaderField: "Cookie") == nil)
        #expect(response.status == 404)
        #expect(response.body == Data("missing".utf8))
        #expect(response.headers.contains(WorkerHttpHeader(name: "Content-Type", value: "text/plain")))
    }

    /// The core asks whether the product may reach the next address, so the client must
    /// hand the redirect back and never request that address itself.
    @Test(.timeLimit(.minutes(1)))
    func returnsARedirectWithoutFollowingIt() async throws {
        StubbedAnswers.answer("/go", with: .init(status: 302, headers: ["Location": "/landing"], body: Data()))
        StubbedAnswers.answer("/landing", with: .init(status: 200, headers: [:], body: Data("landed".utf8)))

        let response = try await makeClient().send(request: request("/go"))

        #expect(response.status == 302)
        #expect(response.headers.contains(WorkerHttpHeader(name: "Location", value: "/landing")))
        #expect(StubbedAnswers.request(to: "/landing") == nil)
    }

    @Test(.timeLimit(.minutes(1)))
    func failsWhenNoResponseArrivesOrTheBodyIsLargerThanTheCoreAccepts() async throws {
        StubbedAnswers.answer(
            "/large", with: .init(status: 200, headers: [:], body: Data(repeating: 0, count: 17))
        )
        let client = makeClient()

        await #expect(throws: WorkerHttpError.self) { try await client.send(request: request("/unanswered")) }
        await #expect(throws: WorkerHttpError.self) { try await client.send(request: request("/large")) }
    }
}
