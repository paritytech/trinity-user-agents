#if SENTRY_ENABLED
    import Foundation
    import Sentry

    /// Holds no state: the SDK owns the trail and keeps the newest `maxBreadcrumbs` of it.
    struct SentryHostBreadcrumbRecorder: HostBreadcrumbRecording {
        func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute]) {
            SentrySDK.addBreadcrumb(
                hostBreadcrumb(marker: marker, level: level, data: attributes.mapValues(\.sentryValue))
            )
        }
    }

    /// The one shape a breadcrumb this host writes takes, and so the one the
    /// gate in `SentryIssueMonitoringService` admits. `data` carries the
    /// attributes the marker's table entry declares and nothing else.
    func hostBreadcrumb(marker: String, level: HostLogLevel, data: [String: Any]) -> Breadcrumb {
        let crumb = Breadcrumb(level: level.sentryLevel, category: HostBreadcrumb.category)
        crumb.message = marker

        for (key, value) in data {
            crumb.setData(value: value, key: key)
        }

        return crumb
    }
#endif
