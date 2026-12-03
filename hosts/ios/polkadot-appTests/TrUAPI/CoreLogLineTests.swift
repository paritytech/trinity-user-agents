import Testing
@testable import polkadot_app

struct CoreLogLineTests {
    /// A local marker is logged below the level the host log sink forwards,
    /// whether its detail describes what the person is doing, it only records
    /// that something went normally, or it is free text a `tracing` call site
    /// wrote for whoever reads a device.
    @Test func aLocalMarkerStaysOnTheDevice() {
        let logger = RecordingLogger()

        logger.logCoreLine(marker: "truapi.native.callback.push_notification", detail: "hello")
        logger.logCoreLine(marker: "truapi.core.started", detail: "truapi 0.0.0")
        logger.logCoreLine(marker: "truapi.ws_bridge.connection_open", detail: "one of eight")
        logger.logCoreLine(marker: "truapi.tracing.warn", detail: "truapi::runtime: retrying")

        #expect(logger.lines == [
            .debug("[truapi.core] truapi.native.callback.push_notification: hello"),
            .debug("[truapi.core] truapi.core.started: truapi 0.0.0"),
            .debug("[truapi.core] truapi.ws_bridge.connection_open: one of eight"),
            .debug("[truapi.core] truapi.tracing.warn: truapi::runtime: retrying")
        ])
    }

    /// The severity comes from the core's table, so an error is alerted on
    /// separately rather than arriving as one more info line.
    @Test func anExportedMarkerIsLoggedAtItsOwnSeverity() {
        let logger = RecordingLogger()

        logger.logCoreLine(marker: "truapi.chain.follow_budget_reached", detail: "four of four")
        logger.logCoreLine(marker: "truapi.chain.call_failed", detail: "kind=Unavailable seen=3")
        logger.logCoreLine(marker: "truapi.wire.unknown_discriminant", detail: "trait=7 method=2")

        #expect(logger.lines == [
            .warning("[truapi.core] truapi.chain.follow_budget_reached: four of four"),
            .warning("[truapi.core] truapi.chain.call_failed: kind=Unavailable seen=3"),
            .error("[truapi.core] truapi.wire.unknown_discriminant: trait=7 method=2")
        ])
    }

    /// Nothing downstream knows what an unlisted marker carries, so it is
    /// treated as local rather than exported on the strength of its prefix.
    @Test func aMarkerTheTableDoesNotListStaysOnTheDevice() {
        let logger = RecordingLogger()

        logger.logCoreLine(marker: "truapi.chain.not_registered", detail: "whatever this is")

        #expect(logger.lines == [
            .debug("[truapi.core] truapi.chain.not_registered: whatever this is")
        ])
    }
}
