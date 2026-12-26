import Foundation

/// Receives the status of the Trinity stack the runtime runs. Install it with
/// ``TrUAPIHostRuntime/setStack(_:)``.
public protocol StackHostBridge: AnyObject, Sendable {
    /// Called on install and on every change, on a core thread, so don't block.
    func stackChanged(status: StackStatus)

    /// The result of `StackServices.chainFacts(databaseDirectory:bundled:)` changed: call it again and use the new facts. If a
    /// sync that called it is still running, sync again once it finishes. Called on a core thread, so don't block.
    func chainFactsChanged()
}

public extension StackHostBridge {
    /// A host that does not call `StackServices.chainFacts(databaseDirectory:bundled:)` can ignore this.
    func chainFactsChanged() {}
}

/// Sends the core's descriptor requests and passes each status to the host's
/// ``StackHostBridge``.
final class StackCallbackAdapter: NativeStackCallbacks, Sendable {
    private let bridge: StackHostBridge
    private let client: StackHTTPClient

    /// Tests pass `protocolClasses` to answer the client's requests.
    init(bridge: StackHostBridge, protocolClasses: [URLProtocol.Type] = []) {
        self.bridge = bridge
        client = StackHTTPClient(protocolClasses: protocolClasses)
    }

    func fetchStackDescriptor(request: StackFetchRequest) async throws -> StackFetchAnswer {
        try await client.fetchStackDescriptor(request: request)
    }

    func stackChanged(status: StackStatus) {
        bridge.stackChanged(status: status)
    }

    func chainFactsChanged() {
        bridge.chainFactsChanged()
    }
}

/// Sends the core's `StackFetchRequest`s with URLSession and hands back what
/// the server answered. An app passes one to `BundledStack.importStack(databaseDirectory:fetcher:)`.
public final class StackHTTPClient: NativeStackFetcher {
    private let session: URLSession

    public convenience init() {
        self.init(protocolClasses: [])
    }

    init(protocolClasses: [URLProtocol.Type]) {
        let configuration = URLSessionConfiguration.ephemeral
        // URLCache would answer a 304 with its own copy, and the core keeps the copy itself.
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        if !protocolClasses.isEmpty {
            configuration.protocolClasses = protocolClasses
        }
        session = URLSession(configuration: configuration, delegate: RedirectRefusal(), delegateQueue: nil)
    }

    deinit {
        session.invalidateAndCancel()
    }

    /// Throws `HostRejection` when no answer could be read.
    public func fetchStackDescriptor(request: StackFetchRequest) async throws -> StackFetchAnswer {
        do {
            return try await send(request)
        } catch {
            throw HostRejection.Rejected(reason: error.hostRejectionReason)
        }
    }
}

private extension StackHTTPClient {
    func send(_ request: StackFetchRequest) async throws -> StackFetchAnswer {
        guard let url = URL(string: request.url) else {
            throw StackFetchError.invalidURL(request.url)
        }
        var urlRequest = URLRequest(url: url)
        urlRequest.setValue(request.ifNoneMatch, forHTTPHeaderField: "If-None-Match")
        let (body, response) = try await session.bytes(for: urlRequest)
        defer { body.task.cancel() }
        guard let response = response as? HTTPURLResponse else {
            throw StackFetchError.notHTTP
        }
        let status = UInt16(clamping: response.statusCode)
        // The core reads only a 200's body, so don't wait for an error page to finish.
        let bytes = try await status == 200 ? Self.read(body, upTo: Int(request.maxBytes)) : Data()
        return StackFetchAnswer(
            status: status,
            etag: response.value(forHTTPHeaderField: "ETag"),
            location: response.value(forHTTPHeaderField: "Location"),
            body: bytes
        )
    }

    /// Stops once the body passes `maxBytes`, since the core refuses a longer one.
    static func read(_ body: URLSession.AsyncBytes, upTo maxBytes: Int) async throws -> Data {
        var bytes = Data()
        for try await byte in body {
            bytes.append(byte)
            if bytes.count > maxBytes {
                break
            }
        }
        return bytes
    }
}

private enum StackFetchError: LocalizedError {
    case invalidURL(String)
    case notHTTP

    var errorDescription: String? {
        switch self {
        case let .invalidURL(url):
            "\(url) is not a URL"
        case .notHTTP:
            "the answer is not an HTTP response"
        }
    }
}

/// Refuses redirects, because the descriptor's URL rules cover only the URL in
/// the stack's link.
private final class RedirectRefusal: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _: URLSession,
        task _: URLSessionTask,
        willPerformHTTPRedirection _: HTTPURLResponse,
        newRequest _: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}
