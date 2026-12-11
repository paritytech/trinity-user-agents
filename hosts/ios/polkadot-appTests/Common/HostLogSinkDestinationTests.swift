import Foundation
import IssueMonitoring
import SwiftyBeaver
import Testing
@testable import polkadot_app

struct HostLogSinkDestinationTests {
    @Test func onlyTruapiLinesReachTheSinkWithTheirTag() {
        let sink = RecordingHostLogSink()
        let destination = HostLogSinkDestination(sink: sink)

        send(.info, "[truapi.chain] chain connection 1 dialling wss://node.example", to: destination)
        send(.warning, "[truapi.chain] chain connection 1 closing", to: destination)
        send(.error, "[truapi.chain] chain connection 1 failed", to: destination)
        send(.warning, "[DeviceSync] peer lost", to: destination)
        send(.error, "App Version: 1.0", to: destination)

        #expect(sink.lines == [
            RecordingHostLogSink.Line(
                level: .info,
                tag: "truapi.chain",
                message: "chain connection 1 dialling wss://node.example"
            ),
            RecordingHostLogSink.Line(level: .warning, tag: "truapi.chain", message: "chain connection 1 closing"),
            RecordingHostLogSink.Line(level: .error, tag: "truapi.chain", message: "chain connection 1 failed")
        ])
    }

    /// SwiftyBeaver applies the level threshold before `send`, so the lines go through SwiftyBeaver itself.
    @Test func debugLinesStayOnTheDevice() {
        let sink = RecordingHostLogSink()
        let destination = HostLogSinkDestination(sink: sink)
        destination.asynchronously = false
        SwiftyBeaver.addDestination(destination)
        defer { SwiftyBeaver.removeDestination(destination) }
        let token = UUID().uuidString

        SwiftyBeaver.debug("[truapi.chain] debug \(token)")
        SwiftyBeaver.info("[truapi.chain] info \(token)")

        #expect(sink.lines.filter { $0.message.hasSuffix(token) } == [
            RecordingHostLogSink.Line(level: .info, tag: "truapi.chain", message: "info \(token)")
        ])
    }

    /// How many lines reach Sentry is decided at the SDK's gate, so every line this matches is handed
    /// to the sink and `HostLogFilterTests` covers what happens to it after.
    @Test func aCoreEventReachesTheSinkAsItsMarkerWithItsAttributes() {
        let sink = RecordingHostLogSink()
        let destination = HostLogSinkDestination(sink: sink)

        _ = destination.send(
            .warning,
            msg: "[truapi.core] ignored",
            thread: "",
            file: "",
            function: "",
            line: 0,
            context: CoreEventContext(
                marker: "truapi.chain.follow_budget_reached",
                attributes: ["held": .count(8)]
            )
        )

        #expect(sink.lines == [
            RecordingHostLogSink.Line(
                level: .warning,
                tag: "truapi.core",
                message: "truapi.chain.follow_budget_reached",
                attributes: ["held": .count(8)]
            )
        ])
    }

    /// The trail a crash carries. A marker reaches it with the attributes its
    /// table entry declared, which is what keeps free text off it.
    @Test func aCoreEventGoesOnTheTrail() {
        let breadcrumbs = RecordingHostBreadcrumbRecorder()
        let destination = HostLogSinkDestination(sink: RecordingHostLogSink(), breadcrumbs: breadcrumbs)

        _ = destination.send(
            .warning,
            msg: "[truapi.core] ignored",
            thread: "",
            file: "",
            function: "",
            line: 0,
            context: CoreEventContext(
                marker: "truapi.chain.follow_budget_reached",
                attributes: ["held": .count(8)]
            )
        )

        #expect(breadcrumbs.crumbs == [
            RecordingHostBreadcrumbRecorder.Crumb(
                marker: "truapi.chain.follow_budget_reached",
                level: .warning,
                attributes: ["held": .count(8)]
            )
        ])
    }

    /// A core line carries its detail as free text, which no table entry
    /// declared, so it reaches the sink and goes on no trail.
    @Test func aLineCarryingFreeTextGoesOnNoTrail() {
        let sink = RecordingHostLogSink()
        let breadcrumbs = RecordingHostBreadcrumbRecorder()
        let destination = HostLogSinkDestination(sink: sink, breadcrumbs: breadcrumbs)

        send(.error, "[truapi.core] truapi.chain.call_failed: kind=Unavailable seen=3", to: destination)
        send(.warning, "[truapi.chain] chain connection 1 dialling wss://node.example", to: destination)

        #expect(sink.lines.count == 2)
        #expect(breadcrumbs.crumbs.isEmpty)
    }

    @Test func aTaggedLineSplitsAtTheFirstClosingBracket() {
        #expect(TaggedLogLine("[truapi.core] marker: [nested] detail") == TaggedLogLine(
            tag: "truapi.core",
            message: "marker: [nested] detail"
        ))
        #expect(TaggedLogLine("no tag here") == nil)
    }
}

private extension HostLogSinkDestinationTests {
    func send(_ level: SwiftyBeaver.Level, _ message: String, to destination: HostLogSinkDestination) {
        _ = destination.send(level, msg: message, thread: "", file: "", function: "", line: 0)
    }
}

final class RecordingHostLogSink: HostLogSink, @unchecked Sendable {
    struct Line: Equatable {
        let level: HostLogLevel
        let tag: String
        let message: String
        var attributes: [String: HostLogAttribute] = [:]
    }

    private let lock = NSLock()
    private var recorded: [Line] = []

    var lines: [Line] {
        lock.withLock { recorded }
    }

    func log(level: HostLogLevel, tag: String, message: String, attributes: [String: HostLogAttribute]) {
        lock.withLock {
            recorded.append(Line(level: level, tag: tag, message: message, attributes: attributes))
        }
    }
}

final class RecordingHostBreadcrumbRecorder: HostBreadcrumbRecording, @unchecked Sendable {
    struct Crumb: Equatable {
        let marker: String
        let level: HostLogLevel
        let attributes: [String: HostLogAttribute]
    }

    private let lock = NSLock()
    private var recorded: [Crumb] = []

    var crumbs: [Crumb] {
        lock.withLock { recorded }
    }

    func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute]) {
        lock.withLock {
            recorded.append(Crumb(marker: marker, level: level, attributes: attributes))
        }
    }
}
