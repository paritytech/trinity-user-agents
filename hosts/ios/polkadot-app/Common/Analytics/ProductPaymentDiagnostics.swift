import Foundation
import IssueMonitoring
import TrUAPIHost

/// Reports the payment signals the core's marker table names.
///
/// The table settles each signal's name, the level it lands at and which of the offered attributes
/// survive, so what is offered here is only what this host knows about the failure.
struct ProductPaymentDiagnostics: Sendable {
    /// Which of the two a product asked for.
    enum Request: String {
        case payment
        case topUp = "top_up"
    }

    /// Which stream a product reads payment state from.
    enum Stream: String {
        case payment
        case topUp = "top_up"
        case balance
    }

    private let markers: HostMarkerReporter

    init(
        recorder: any HostEventRecording = NoopHostEventRecorder(),
        breadcrumbs: any HostBreadcrumbRecording = NoopHostBreadcrumbRecorder(),
        origin: HostEventOrigin = .current
    ) {
        markers = HostMarkerReporter(recorder: recorder, breadcrumbs: breadcrumbs, origin: origin)
    }

    /// A payment ran its course and ended in a failed status.
    ///
    /// The engine's reason is a sentence it built, and three of its sites pass a system error's own
    /// description, so nothing names it here and the marker says only that the payment failed.
    func failed(productId: ProductId) {
        markers.report(.productPaymentFailed, attributes: [
            CoreAttribute(key: "product", value: .text(value: productId.rawValue))
        ])
    }

    /// A request the host has no case for, so the product was told the failure is unknown.
    func requestFailed(productId: ProductId, request: Request, error: Error) {
        markers.report(.productPaymentRequestFailed, attributes: [
            CoreAttribute(key: "product", value: .text(value: productId.rawValue)),
            CoreAttribute(key: "request", value: .text(value: request.rawValue)),
            CoreAttribute(key: "error_type", value: .text(value: String(reflecting: type(of: error))))
        ])
    }

    /// A stream failed, so the product was told the state is unavailable. The balance stream is the
    /// one that names no product.
    func streamFailed(stream: Stream, error: Error, productId: ProductId? = nil) {
        var attributes = [
            CoreAttribute(key: "stream", value: .text(value: stream.rawValue)),
            CoreAttribute(key: "error_type", value: .text(value: String(reflecting: type(of: error))))
        ]

        if let productId {
            attributes.append(CoreAttribute(key: "product", value: .text(value: productId.rawValue)))
        }

        markers.report(.productPaymentStreamFailed, attributes: attributes)
    }
}
