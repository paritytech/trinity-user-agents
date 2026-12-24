import Foundation
import Testing
import IssueMonitoring

struct HostEventTests {
    @Test func everyEventCarriesTheSharedOriginFieldsTyped() throws {
        let origin = try HostEventOrigin(
            launchID: #require(UUID(uuidString: "18a5320e-3a4d-46df-ad7a-ebba4ef3ee3f")),
            osVersion: "26.5.1",
            appVersion: "1.2.3",
            appBuild: 456,
            appVariant: "nightly"
        )

        let event = HostEvent.make(
            name: "host.test",
            origin: origin,
            monotonicMilliseconds: 42,
            level: .error,
            tags: ["its.own": "value"]
        )

        #expect(event.tags["its.own"] == "value")
        #expect(event.tags["host.app_variant"] == "nightly")
        #expect(event.tags["host.platform"] == "ios")
        #expect(event.tags["host.native_app_version"] == "1.2.3")
        // A measurement stays a number rather than becoming a string, so a
        // query can compare it.
        #expect(event.extras["host.app_build"] == .integer(456))
        #expect(event.extras["event.monotonic_ms"] == .integer(42))
    }

    @Test func anOriginWithoutAVersionLeavesTheKeysOutRatherThanEmpty() {
        let origin = HostEventOrigin(
            launchID: UUID(),
            osVersion: "26.5",
            appVersion: nil,
            appBuild: nil,
            appVariant: "debug"
        )

        let event = HostEvent.make(name: "host.test", origin: origin, monotonicMilliseconds: 84, level: .error)

        #expect(event.tags["host.native_app_version"] == nil)
        #expect(event.extras["host.app_build"] == nil)
    }

    @Test func aNoopRecorderNeverBuildsTheEvent() {
        var built = false

        NoopHostEventRecorder().record({
            built = true
            return HostEvent(name: "host.test", level: .error, tags: [:], extras: [:])
        }())

        #expect(!built)
    }
}
