import struct TrUAPIHost.ProductId
import Coinage
import Foundation
import IssueMonitoring
import Testing
@testable import polkadot_app

@Suite("Product payment diagnostics")
struct ProductPaymentDiagnosticsTests {
    private let recorder = RecordingHostEventRecorder()
    private let breadcrumbs = RecordingHostBreadcrumbRecorder()
    private let productId = try! ProductId("example.dot")

    private var diagnostics: ProductPaymentDiagnostics {
        ProductPaymentDiagnostics(recorder: recorder, breadcrumbs: breadcrumbs, origin: testHostEventOrigin)
    }

    @Test func aFailedPaymentNamesTheProductAndNotTheEnginesWords() {
        diagnostics.failed(productId: productId)

        #expect(recorder.events == [expectedPaymentMarkerEvent("failed", level: .warning)])
    }

    @Test func aRequestTheHostCouldNotNameIsAnErrorSayingWhichOfTheTwoItWas() {
        diagnostics.requestFailed(productId: productId, request: .payment, error: SampleFailure.boom)
        diagnostics.requestFailed(productId: productId, request: .topUp, error: SampleFailure.boom)

        #expect(recorder.events.map { $0.tags["request"] } == ["payment", "top_up"])
        #expect(
            recorder.events.first == expectedPaymentMarkerEvent(
                "request_failed",
                level: .error,
                tags: [
                    "request": "payment",
                    "error_type": String(reflecting: SampleFailure.self)
                ]
            )
        )
    }

    @Test func aFailedStreamNamesWhichStreamItWasAndTheBalanceStreamNamesNoProduct() {
        diagnostics.streamFailed(stream: .payment, error: SampleFailure.boom, productId: productId)
        diagnostics.streamFailed(stream: .topUp, error: SampleFailure.boom, productId: productId)
        diagnostics.streamFailed(stream: .balance, error: SampleFailure.boom)

        #expect(recorder.events.map { $0.tags["stream"] } == ["payment", "top_up", "balance"])
        #expect(recorder.events.map { $0.tags["product"] } == ["example.dot", "example.dot", nil])
        #expect(
            recorder.events.last == expectedPaymentMarkerEvent(
                "stream_failed",
                level: .warning,
                product: nil,
                tags: [
                    "stream": "balance",
                    "error_type": String(reflecting: SampleFailure.self)
                ]
            )
        )
    }

    @Test(arguments: [
        IncomingPaymentError.alreadyExists,
        .invalidSource(reason: "bad key"),
        .sourceBusy,
        .invalidAmount
    ])
    func aTopUpRefusalTheHostHasACaseForReportsNothing(error: IncomingPaymentError) {
        _ = RustPaymentsBridge.codedTopUpError(error, productId: productId, diagnostics: diagnostics)

        #expect(recorder.events.isEmpty)
        #expect(breadcrumbs.crumbs.isEmpty)
    }

    @Test func aMarkerTheTableExportsGoesOnTheTrailWithTheAttributesItDeclared() {
        diagnostics.failed(productId: productId)

        #expect(
            breadcrumbs.crumbs == [
                expectedHostMarkerCrumb(
                    "truapi.product_payment.failed",
                    level: .warning,
                    attributes: ["product": .text("example.dot")]
                )
            ]
        )
    }

    @Test func aMarkerTheTableExportsAtErrorGoesOnTheTrailAtError() {
        diagnostics.requestFailed(productId: productId, request: .payment, error: SampleFailure.boom)

        #expect(breadcrumbs.crumbs.map(\.level) == [.error])
    }

    @Test func aTopUpFailureTheHostCouldNotNameReportsTheMarker() {
        let coded = RustPaymentsBridge.codedTopUpError(
            SampleFailure.boom,
            productId: productId,
            diagnostics: diagnostics
        )

        guard case .Unknown = coded else {
            Issue.record("an unclassified failure should reach the product as Unknown")
            return
        }
        #expect(
            recorder.events == [
                expectedPaymentMarkerEvent(
                    "request_failed",
                    level: .error,
                    tags: [
                        "request": "top_up",
                        "error_type": String(reflecting: SampleFailure.self)
                    ]
                )
            ]
        )
    }

    private enum SampleFailure: Error {
        case boom
    }

    /// The event the table builds for a payment signal, which names the product except where the
    /// signal is scoped to none.
    private func expectedPaymentMarkerEvent(
        _ marker: String,
        level: HostLogLevel,
        product: String? = "example.dot",
        tags: [String: String] = [:]
    ) -> HostEvent {
        var expectedTags = tags
        expectedTags["product"] = product

        return expectedHostMarkerEvent("truapi.product_payment.\(marker)", level: level, tags: expectedTags)
    }
}
