import struct TrUAPIHost.ProductId
import Foundation
import IssueMonitoring
import Testing
@testable import polkadot_app

@Suite("Product payment diagnostics")
struct ProductPaymentDiagnosticsTests {
    private let recorder = RecordingHostEventRecorder()
    private let productId = try! ProductId("example.dot")

    private var diagnostics: ProductPaymentDiagnostics {
        ProductPaymentDiagnostics(recorder: recorder, origin: GameReminderDiagnostics.testOrigin)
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

    private enum SampleFailure: Error {
        case boom
    }

    /// The event the table builds for a payment signal, spelled out field by field, so a key the
    /// table stops declaring or one it never declared fails the test that asserts it.
    private func expectedPaymentMarkerEvent(
        _ marker: String,
        level: HostLogLevel,
        product: String? = "example.dot",
        tags: [String: String] = [:]
    ) -> HostEvent {
        let name = "truapi.product_payment.\(marker)"

        var expectedTags = [
            "host.platform": "ios",
            "host.app_variant": "test",
            "host.native_app_version": "1.2.3",
            "host.os_version": "26.5",
            "host.launch_id": "d93fe846-8f3c-4cfa-a440-402b6f7b43d3"
        ]
        expectedTags["product"] = product
        expectedTags.merge(tags) { _, new in new }

        return HostEvent(
            name: name,
            level: level,
            fingerprint: [name],
            tags: expectedTags,
            extras: ["host.app_build": .integer(456)],
            counters: [:]
        )
    }
}
