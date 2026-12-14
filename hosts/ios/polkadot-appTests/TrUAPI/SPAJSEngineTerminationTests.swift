import Foundation
import Testing
import WebKit
@testable import polkadot_app

@MainActor
struct SPAJSEngineTerminationTests {
    @Test func terminationLineNamesThePageWithoutItsQuery() throws {
        // Given
        let logger = RecordingLogger()
        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(SchemeHandlerProxy(), forURLScheme: "polkadot")
        let webView = WKWebView(frame: .zero, configuration: configuration)
        let engine = SPAJSEngine(webView: webView, logger: logger)
        try webView.load(URLRequest(url: #require(URL(string: "polkadot://dim2.paseo/play?open=new#x"))))

        // When
        engine.webViewWebContentProcessDidTerminate(webView)

        // Then
        #expect(logger.lines == [
            .error("WebView process terminated, attempting recovery reload: polkadot://dim2.paseo/play")
        ])
    }
}
