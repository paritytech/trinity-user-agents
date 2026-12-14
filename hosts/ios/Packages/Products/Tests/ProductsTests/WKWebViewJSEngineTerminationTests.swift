import Foundation
import Testing
import WebKit
@testable import Products

@MainActor
struct WKWebViewJSEngineTerminationTests {
    @Test func terminationLineNamesTheProductWithoutItsQuery() throws {
        // Given
        let logger = RecordingLogger()
        let engine = try WKWebViewJSEngine(
            engineBaseUrl: #require(URL(string: "polkadot://worker.dim2.paseo/?token=abc#frag")),
            scriptHandlers: [],
            hostWindowProvider: { nil },
            logger: logger
        )

        // When
        engine.webViewWebContentProcessDidTerminate(WKWebView())

        // Then
        #expect(logger.lines == [
            .error("JSEngine WebView process terminated: polkadot://worker.dim2.paseo/")
        ])
    }
}
