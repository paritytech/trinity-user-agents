import Foundation
import IssueMonitoring
@testable import polkadot_app

extension ProductNotificationDiagnostics {
    /// Diagnostics whose events land in `recorder` with a fixed origin.
    static func recording(into recorder: RecordingHostEventRecorder) -> ProductNotificationDiagnostics {
        ProductNotificationDiagnostics(
            recorder: recorder,
            breadcrumbs: NoopHostBreadcrumbRecorder(),
            origin: testHostEventOrigin
        )
    }
}
