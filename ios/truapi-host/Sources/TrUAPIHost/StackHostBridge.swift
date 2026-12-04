import Foundation

/// Follows the Trinity stack the runtime runs.
///
/// Installed once on the runtime with ``TrUAPIHostRuntime/setStack(_:)``.
public protocol StackHostBridge: AnyObject, Sendable {
    /// The stack's status, once when the bridge is installed and again
    /// whenever it changes. Arrives on a core thread: hand it off rather than
    /// blocking.
    func stackChanged(status: StackStatus)
}

/// Serves the core's stack callbacks: fetches the stack's descriptor with
/// URLSession, under the rules `StackFetchRequest` sets, and hands each
/// status the core reports to the host's ``StackHostBridge``.
final class StackCallbackAdapter: NativeStackCallbacks, Sendable {
    private let bridge: StackHostBridge
    private let session: URLSession

    /// `protocolClasses` replaces the session's protocol handlers, so tests can
    /// answer its requests.
    init(bridge: StackHostBridge, protocolClasses: [AnyClass]? = nil) {
        self.bridge = bridge
        let configuration = URLSessionConfiguration.ephemeral
        // URLCache would answer a 304 with its own copy, and the core keeps the copy itself.
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        if let protocolClasses {
            configuration.protocolClasses = protocolClasses
        }
        session = URLSession(configuration: configuration, delegate: RedirectRefusal(), delegateQueue: nil)
    }

    deinit {
        session.invalidateAndCancel()
    }

    func fetchStackDescriptor(request: StackFetchRequest) async throws -> StackFetchResponse {
        do {
            return try await fetch(request)
        } catch {
            throw HostRejection.Rejected(reason: error.localizedDescription)
        }
    }

    func stackChanged(status: StackStatus) {
        bridge.stackChanged(status: status)
    }
}

private extension StackCallbackAdapter {
    func fetch(_ request: StackFetchRequest) async throws -> StackFetchResponse {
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
        case 304:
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

/// Hands a redirect back as the answer: the descriptor's URL rules hold only
/// for the URL the stack's link names.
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
