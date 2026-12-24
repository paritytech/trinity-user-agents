import Foundation
#if SENTRY_ENABLED
    import Sentry
#endif

public enum IssueMonitoringFactory {
    /// Returns the reporting service the current build can support. Callers stay
    /// unconditional: when no SDK is linked, or no DSN was injected, the result is a no-op.
    public static func createService(dsn: String) -> IssueMonitoringServiceProtocol {
        #if SENTRY_ENABLED
            guard !dsn.isEmpty else {
                return NoopIssueMonitoringService()
            }

            return SentryIssueMonitoringService(dsn: dsn)
        #else
            return NoopIssueMonitoringService()
        #endif
    }

    /// Whether this build links a reporting SDK; feature diagnostics are no-ops otherwise.
    public static var isReportingSupported: Bool {
        #if SENTRY_ENABLED
            true
        #else
            false
        #endif
    }

    /// Log sink for the service `createService(dsn:)` starts, or nil when that service is a no-op.
    /// The sink writes to the logger of whichever SDK is running when it logs.
    public static func createLogSink(dsn: String) -> HostLogSink? {
        #if SENTRY_ENABLED
            dsn.isEmpty ? nil : SentryHostLogSink()
        #else
            nil
        #endif
    }

    /// Builds the immutable product bootstrap only when this build links reporting support.
    public static func createNativeHostTelemetry(
        hostSessionID: UUID,
        truapiHostVersion: @autoclosure () -> String
    ) -> NativeHostTelemetry? {
        guard isReportingSupported else { return nil }

        return NativeHostTelemetry(
            hostSessionID: hostSessionID,
            origin: .current,
            truapiHostVersion: truapiHostVersion()
        )
    }

    /// Records typed native host events; builds without reporting support receive a no-op recorder.
    public static func createHostEventRecorder() -> HostEventRecording {
        #if SENTRY_ENABLED
            SentryHostEventRecorder()
        #else
            NoopHostEventRecorder()
        #endif
    }

    /// Records exported markers on the trail an issue carries; builds without
    /// reporting support receive a recorder that records none.
    ///
    /// Every caller receives the one recorder, because a repeat collapses
    /// against the marker before it and the core and the host routes have to
    /// agree on which that was.
    public static func createHostBreadcrumbRecorder() -> HostBreadcrumbRecording {
        hostBreadcrumbRecorder
    }

    private static let hostBreadcrumbRecorder: HostBreadcrumbRecording = {
        #if SENTRY_ENABLED
            CollapsingHostBreadcrumbRecorder(wrapping: SentryHostBreadcrumbRecorder())
        #else
            NoopHostBreadcrumbRecorder()
        #endif
    }()

    /// Writes a line of device readings to the given log once a minute in the foreground, and sends them
    /// as gauges. Builds without reporting support receive a monitor that takes no readings.
    ///
    /// Memory and storage totals do not change while the app runs, so their gauges go out once per launch.
    public static func createDeviceReadingsMonitor(log: @escaping (String) -> Void) -> DeviceReadingsMonitoring {
        #if SENTRY_ENABLED
            DeviceReadingsMonitor { readings in
                log("Device readings: \(readings.logLine)")
                readings.sendSentryGauges()
            }
        #else
            NoopDeviceReadingsMonitor()
        #endif
    }

    /// Reports through the SDK `IssueMonitoringServiceProtocol.setup()` started; a no-op until then and in Release.
    ///
    /// An issue leaves as a host event, so it carries the same origin tags as
    /// every other host event and reaches the backend through one sender.
    public static func createReporter() -> IssueReporting {
        guard isReportingSupported else { return NoopIssueReporter() }

        return HostEventIssueReporter(
            recorder: createHostEventRecorder(),
            origin: .current,
            monotonicMilliseconds: { HostEventClock.monotonicMilliseconds() }
        )
    }
}
