#if SENTRY_ENABLED
    import Foundation
    import Sentry

    extension HostLogLevel {
        /// The level a log line, a captured event and a breadcrumb all carry.
        var sentryLevel: SentryLevel {
            switch self {
            case .info: .info
            case .warning: .warning
            case .error: .error
            }
        }
    }

    extension HostLogAttribute {
        /// A declared attribute as the SDK holds it, so a number stays a number.
        var sentryValue: Any {
            switch self {
            case let .text(value): value
            case let .count(value): value
            case let .flag(value): value
            }
        }
    }
#endif
