import Foundation

/// Makes the requests of worker scripts with `URLSession`.
///
/// The core decides which addresses a product may reach and follows redirects itself,
/// so each request here is sent as given: without cookies, stored credentials or a
/// cache, and a redirecting response is returned and not followed.
public final class URLSessionWorkerHttpClient: WorkerHttpClient {
    public static let shared = URLSessionWorkerHttpClient()

    private let session: URLSession
    private let redirects = ReturnRedirects()

    public init(configuration: URLSessionConfiguration = .ephemeral) {
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        session = URLSession(configuration: configuration)
    }

    public func send(request: WorkerHttpRequest) async throws -> WorkerHttpResponse {
        guard let url = URL(string: request.url) else {
            throw WorkerHttpError.Failed(reason: "\(request.url) is not an address")
        }
        var urlRequest = URLRequest(url: url)
        urlRequest.httpMethod = request.method
        for header in request.headers {
            urlRequest.addValue(header.value, forHTTPHeaderField: header.name)
        }
        if !request.body.isEmpty {
            urlRequest.httpBody = request.body
        }

        let body: Data
        let response: URLResponse
        do {
            (body, response) = try await session.data(for: urlRequest, delegate: redirects)
        } catch {
            throw WorkerHttpError.Failed(reason: error.localizedDescription)
        }
        guard let http = response as? HTTPURLResponse else {
            throw WorkerHttpError.Failed(reason: "the response is not an HTTP response")
        }
        guard UInt64(body.count) <= request.maxResponseBytes else {
            throw WorkerHttpError.Failed(reason: "the response body is larger than the core accepts")
        }
        let headers = http.allHeaderFields.compactMap { name, value -> WorkerHttpHeader? in
            guard let name = name as? String, let value = value as? String else { return nil }
            return WorkerHttpHeader(name: name, value: value)
        }
        return WorkerHttpResponse(status: UInt16(clamping: http.statusCode), headers: headers, body: body)
    }
}

private final class ReturnRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _: URLSession,
        task _: URLSessionTask,
        willPerformHTTPRedirection _: HTTPURLResponse,
        newRequest _: URLRequest
    ) async -> URLRequest? {
        nil
    }
}
