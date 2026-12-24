@testable import IssueMonitoring
import Testing

@Suite("Collapsing host breadcrumb recorder")
struct CollapsingHostBreadcrumbRecorderTests {
    private let wrapped = RecordingBreadcrumbs()
    private var recorder: CollapsingHostBreadcrumbRecorder {
        CollapsingHostBreadcrumbRecorder(wrapping: wrapped)
    }

    /// A reconnect loop raises the same marker over and over, and the trail
    /// holds a hundred places, so a run of them would leave room for nothing
    /// raised before it.
    @Test func aMarkerRaisedInALoopTakesOnePlaceOnTheTrail() {
        let recorder = recorder
        recorder.record(marker: "truapi.chain.follow_interrupted", level: .warning, attributes: ["chain": .text("c1")])

        for _ in 0 ..< 200 {
            recorder.record(
                marker: "truapi.chain.follow_interrupted",
                level: .warning,
                attributes: ["chain": .text("c1")]
            )
        }

        #expect(wrapped.crumbs.count == 1)
    }

    @Test func aMarkerRaisedAgainAfterAnotherTakesItsOwnPlace() {
        let recorder = recorder
        recorder.record(marker: "truapi.chain.follow_interrupted", level: .warning, attributes: [:])
        recorder.record(marker: "truapi.wire.unknown_discriminant", level: .error, attributes: [:])
        recorder.record(marker: "truapi.chain.follow_interrupted", level: .warning, attributes: [:])

        #expect(wrapped.crumbs.map(\.marker) == [
            "truapi.chain.follow_interrupted",
            "truapi.wire.unknown_discriminant",
            "truapi.chain.follow_interrupted"
        ])
    }

    /// Two chains failing in turn are two occurrences, so collapsing on the
    /// name alone would lose one of them.
    @Test func theSameMarkerCarryingDifferentAttributesIsNotARepeat() {
        let recorder = recorder
        recorder.record(marker: "truapi.chain.follow_interrupted", level: .warning, attributes: ["chain": .text("c1")])
        recorder.record(marker: "truapi.chain.follow_interrupted", level: .warning, attributes: ["chain": .text("c2")])

        #expect(wrapped.crumbs.count == 2)
    }
}

private final class RecordingBreadcrumbs: HostBreadcrumbRecording, @unchecked Sendable {
    struct Crumb {
        let marker: String
        let level: HostLogLevel
        let attributes: [String: HostLogAttribute]
    }

    private(set) var crumbs: [Crumb] = []

    func record(marker: String, level: HostLogLevel, attributes: [String: HostLogAttribute]) {
        crumbs.append(Crumb(marker: marker, level: level, attributes: attributes))
    }
}
