import Foundation

/// Records native host events, both the lifecycle ones and the issues a flow reports.
///
/// The event is an autoclosure so a recorder that drops events, as every build
/// without reporting support uses, never builds one. It is optional because a
/// signal the core's marker table keeps on the device builds no event at all.
public protocol HostEventRecording: Sendable {
    func record(_ event: @autoclosure () -> HostEvent?)
}

/// Drops every event without building it.
public struct NoopHostEventRecorder: HostEventRecording {
    public init() {}

    public func record(_: @autoclosure () -> HostEvent?) {}
}
