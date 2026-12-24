import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("Host marker reporter")
struct HostMarkerReporterTests {
    private let recorder = RecordingHostEventRecorder()
    private let breadcrumbs = RecordingHostBreadcrumbRecorder()

    private var reporter: HostMarkerReporter {
        HostMarkerReporter(recorder: recorder, breadcrumbs: breadcrumbs, origin: testHostEventOrigin)
    }

    /// The trail is written past the table's answer rather than before it, so a
    /// marker the table keeps on the device reaches neither the trail nor an event.
    @Test func aMarkerTheTableKeepsOnTheDeviceGoesOnNoTrail() {
        reporter.report(.coreStarted, attributes: [])

        #expect(recorder.events.isEmpty)
        #expect(breadcrumbs.crumbs.isEmpty)
    }
}
