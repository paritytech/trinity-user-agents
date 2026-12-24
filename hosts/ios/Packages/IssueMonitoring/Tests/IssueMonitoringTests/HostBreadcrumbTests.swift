import Testing
@testable import IssueMonitoring

struct HostBreadcrumbTests {
    /// The automatic sources stay off, and the gate is what holds if one is
    /// turned back on, so the categories the SDK writes are named here.
    @Test func onlyTheMarkersThisHostWritesGoOnTheTrail() {
        #expect(HostBreadcrumb.admits(category: HostBreadcrumb.category))
        #expect(!HostBreadcrumb.admits(category: "http"))
        #expect(!HostBreadcrumb.admits(category: "ui.lifecycle"))
        #expect(!HostBreadcrumb.admits(category: "touch"))
        #expect(!HostBreadcrumb.admits(category: "device.event"))
        #expect(!HostBreadcrumb.admits(category: nil))
    }
}
