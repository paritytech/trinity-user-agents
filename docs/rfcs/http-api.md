---
title: "HTTP API"
owner: "@pgherveou"
status: draft
---

# RFC — HTTP API

## Summary

Rust builds HTTP requests and handles responses. The host executes each request through its platform HTTP client.

## Motivation

On a network that requires a proxy, a direct connection to the archive gateway can fail. The host can reuse
[system proxy settings on iOS][ios-proxy] and [proxy selection on Android][android-proxy]. It also keeps
certificate validation consistent with the app’s trust settings on [iOS][ios-trust] and [Android][android-trust].
A separate Rust client would need to integrate with each platform to honor those settings.

Archive downloads and stack updates can share the same interface. As in [Crux HTTP][crux], Rust describes the
request and the host sends it. Rust decides when to follow redirects or retry.

[ios-proxy]: https://developer.apple.com/documentation/foundation/urlsessionconfiguration/connectionproxydictionary
[android-proxy]: https://developer.android.com/reference/android/net/ProxyInfo
[ios-trust]: https://developer.apple.com/documentation/Foundation/performing-manual-server-trust-authentication
[android-trust]: https://developer.android.com/privacy-and-security/security-config
[crux]: https://github.com/redbadger/crux/tree/master/crux_http

## Vocabulary

- **HTTP exchange.** One request and the response it receives, including a redirect or an error status.
- **Response body.** Bytes the host makes available through the [file storage API’s byte
  source](file-storage-api.md).

## Approach

### 1. Describe the request

The host implements this UniFFI interface.

```rust
/// Run one HTTP request on the host.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait HttpClient: Send + Sync {
    /// Return all HTTP statuses, including redirects and errors.
    /// Fail on transport errors or if the response exceeds the byte limit.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HostRejection>;
}

/// HTTP request built by Rust.
#[derive(uniffi::Record)]
pub struct HttpRequest {
    /// HTTP method, such as GET.
    pub method: String,
    /// Absolute URL, including any query parameters.
    pub url: String,
    /// Request headers in the order supplied by Rust.
    pub headers: Vec<HttpHeader>,
    /// Request bytes. Empty for a request without a body.
    pub body: Vec<u8>,
    /// Total time allowed for one request, including connection and body transfer.
    pub timeout: Duration,
    /// Maximum response body size, even without a Content-Length header.
    pub max_response_bytes: u64,
}

/// Preserve repeated headers as separate entries.
#[derive(uniffi::Record)]
pub struct HttpHeader {
    /// Case-insensitive field name.
    pub name: String,
    /// One field value.
    pub value: String,
}

/// Keep the response body readable until Rust releases it.
#[derive(uniffi::Record)]
pub struct HttpResponse {
    /// HTTP status code, including redirects and errors.
    pub status: u16,
    /// Response headers, including repeated fields.
    pub headers: Vec<HttpHeader>,
    /// Absent for responses without a body.
    pub body: Option<Arc<dyn ByteSource>>,
}
```

### 2. Execute one request

Rust sets a positive timeout for each attempt. The host sends the request once and cancels it if the timeout
expires before the last response byte arrives. Rust decides whether to retry or follow a redirect.

The host disables automatic cookie handling. It sends only cookies Rust explicitly supplies and returns
`Set-Cookie` headers without storing them. Requests share no cookie state with other requests or WebViews.

A response with status 404 or 500 is still an HTTP response. A timeout, connection failure or size limit
violation fails the call.

For example, [product code loading](product-code-loading-in-rust.md) requests a directory as a content-addressed
archive (CAR). Rust sets `?format=car` and `Accept: application/vnd.ipld.car`.

```rust
// Ask the gateway for a CAR archive.
let request: HttpRequest = gateway.archive_request(&archive_cid);
let response: HttpResponse = http_client.send(request).await?;
```

### 3. Read the response

The host enforces the byte limit as data arrives, even without a content length. It streams large bodies to
temporary storage and discards partial data on failure or cancellation. Rust can read the body in ranges. The host
releases temporary storage when Rust drops the last handle.

## Trade-offs

- Giving Rust control over redirects lets it check each destination. Each redirect adds a call across UniFFI.
- Temporary files bound memory usage at the cost of disk space.
