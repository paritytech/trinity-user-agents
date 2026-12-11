import Foundation

/// Records one exported marker on the trail an issue carries.
///
/// A crash arrives with a stack trace and nothing before it, and a trail is the
/// only thing the reporting backend attaches to one. Only a marker the core's
/// table exports reaches it, carrying the attributes that table declares, so a
/// trail says what the core and the host were doing without carrying anything a
/// provider, a product, a peer or an operating system wrote.
public protocol HostBreadcrumbRecording: Sendable {
    /// Adds `marker` to the trail, under the level and the attributes the table
    /// declared for it.
    func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute])
}

/// The fields every breadcrumb this host writes carries.
public enum HostBreadcrumb {
    /// The category of a breadcrumb built from an exported marker, and the only
    /// one the gate admits, so a source turned on elsewhere is turned away here
    /// rather than trailing request URLs and what the person touched.
    public static let category = "truapi.marker"

    /// Whether a breadcrumb carrying `category` goes on the trail. Only the one
    /// this host writes does, so a source turned on elsewhere, which would
    /// carry request URLs and what the person touched, trails nothing.
    public static func admits(category: String?) -> Bool {
        category == Self.category
    }
}

/// Records nothing.
public struct NoopHostBreadcrumbRecorder: HostBreadcrumbRecording {
    public init() {}

    public func record(marker _: String, level _: HostLogLevel, attributes _: [String: HostLogAttribute]) {}
}
