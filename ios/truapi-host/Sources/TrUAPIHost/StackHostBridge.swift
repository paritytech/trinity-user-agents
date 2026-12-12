import Foundation

/// Receives the status of the Trinity stack the runtime runs. Install it with
/// ``TrUAPIHostRuntime/setStack(_:)``.
public protocol StackHostBridge: AnyObject, Sendable {
    /// Called on install and on every change, on a core thread, so don't block.
    func stackChanged(status: StackStatus)

    /// Called when the chain config that `StackServices.chainConfig(config:databaseDirectory:)` writes changes, as
    /// when the core first reads the payment asset from its chains. Take it again, even while a sync that took it
    /// earlier is still running. Called on a core thread, so don't block.
    func chainConfigChanged()
}

public extension StackHostBridge {
    /// A host that writes no chain config with `StackServices.chainConfig(config:databaseDirectory:)` has nothing to
    /// take again.
    func chainConfigChanged() {}
}

/// Fetches the stack descriptor and the attester of the stack's DUB, and
/// passes each status to the host's ``StackHostBridge``.
final class StackCallbackAdapter: NativeStackCallbacks, Sendable {
    private let bridge: StackHostBridge
    private let client: StackHTTPClient

    /// Tests pass `protocolClasses` to answer the client's requests.
    init(bridge: StackHostBridge, protocolClasses: [URLProtocol.Type] = []) {
        self.bridge = bridge
        client = StackHTTPClient(protocolClasses: protocolClasses)
    }

    func fetchStackDescriptor(request: StackFetchRequest) async throws -> StackFetchResponse {
        try await client.fetch(request)
    }

    func stackChanged(status: StackStatus) {
        bridge.stackChanged(status: status)
    }

    func chainConfigChanged() {
        bridge.chainConfigChanged()
    }
}

/// Answers the core's `StackFetchRequest`s with URLSession.
final class StackHTTPClient: Sendable {
    private let session: URLSession

    init(protocolClasses: [URLProtocol.Type] = []) {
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

    /// Throws `HostRejection` with why the server gave no usable answer.
    func fetch(_ request: StackFetchRequest) async throws -> StackFetchResponse {
        do {
            return try await send(request)
        } catch {
            throw HostRejection.Rejected(reason: hostRejectionReason(error))
        }
    }
}

private extension StackHTTPClient {
    func send(_ request: StackFetchRequest) async throws -> StackFetchResponse {
        guard let url = URL(string: request.url) else {
            throw StackFetchError.invalidURL(request.url)
        }
        var urlRequest = URLRequest(url: url)
        urlRequest.setValue(request.ifNoneMatch, forHTTPHeaderField: "If-None-Match")
        let (body, response) = try await session.bytes(for: urlRequest)
        guard let response = response as? HTTPURLResponse else {
            throw StackFetchError.notHTTP
        }
        switch response.statusCode {
        case 200:
            let bytes = try await Self.read(body, upTo: Int(request.maxBytes))
            return .document(bytes: bytes, etag: response.value(forHTTPHeaderField: "ETag"))
        // A 304 vouches for the copy whose ETag the request sent, so without one it vouches for none.
        case 304 where request.ifNoneMatch != nil:
            return .notModified
        default:
            throw StackFetchError.status(response.statusCode)
        }
    }

    static func read(_ body: URLSession.AsyncBytes, upTo maxBytes: Int) async throws -> Data {
        var bytes = Data()
        for try await byte in body {
            guard bytes.count < maxBytes else {
                throw StackFetchError.tooLarge(maxBytes: maxBytes)
            }
            bytes.append(byte)
        }
        return bytes
    }
}

private enum StackFetchError: LocalizedError {
    case invalidURL(String)
    case notHTTP
    case status(Int)
    case tooLarge(maxBytes: Int)

    var errorDescription: String? {
        switch self {
        case let .invalidURL(url):
            "\(url) is not a URL"
        case .notHTTP:
            "the answer is not an HTTP response"
        case let .status(code):
            "the server answered HTTP \(code)"
        case let .tooLarge(maxBytes):
            "the body is larger than \(maxBytes) bytes"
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
