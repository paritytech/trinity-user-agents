#if SENTRY_ENABLED
    import Foundation
    import Sentry

    struct SentryHostEventRecorder: HostEventRecording {
        func record(_ event: @autoclosure () -> HostEvent?) {
            guard let event = event() else {
                return
            }

            let sentryEvent = Event(level: event.level.sentryLevel)
            sentryEvent.message = SentryMessage(formatted: event.name)
            sentryEvent.logger = HostEvent.logTag
            sentryEvent.fingerprint = event.fingerprint
            sentryEvent.tags = event.tags
            sentryEvent.extra = event.extras.mapValues(\.sentryValue)

            // The scope deep merges its own contexts into this one, so naming a
            // key here adds a section rather than replacing device, app and os.
            if !event.counters.isEmpty {
                sentryEvent.context = ["counters": event.counters]
            }

            // The trail a later crash carries. A host marker is on it as well as
            // in its own group, since a crash is read by what came before it.
            SentrySDK.addBreadcrumb(
                hostBreadcrumb(
                    marker: event.name,
                    level: event.level,
                    data: event.tags.merging(event.extras.mapValues(\.sentryValue)) { _, extra in extra }
                )
            )

            SentrySDK.capture(event: sentryEvent)
        }
    }

    private extension HostEventValue {
        var sentryValue: Any {
            switch self {
            case let .string(value): value
            case let .integer(value): value
            case let .double(value): value
            case let .boolean(value): value
            }
        }
    }
#endif
