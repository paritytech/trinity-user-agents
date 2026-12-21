import Foundation
import IssueMonitoring
import Testing
import TrUAPIHost

@testable import polkadot_app

struct StackServicesStoreTests {
    /// Features such as Coinage capture the services when they start, so the store reads once per run and every runtime
    /// checks its copy against that read.
    @Test
    func theServicesAreReadOncePerRun() {
        let reads = CallCounter()
        let issues = RecordingIssueReporter()
        let store = StackServicesStore(
            read: {
                reads.increment()
                return Self.services
            },
            logger: StubLogger(),
            issues: issues
        )

        #expect([store.services(), store.services()] == [Self.services, Self.services])
        #expect(reads.count == 1)
        #expect(issues.reported.isEmpty)
    }

    /// A retry would read the same stack, so a failure is kept for the run. It is reported once as a critical issue,
    /// since the log line never leaves the device. The issue carries the error's type but not its text, which can hold
    /// the stack's URLs.
    @Test
    func aFailedReadGivesNoServicesForTheRunAndIsReportedOnce() {
        let reads = CallCounter()
        let issues = RecordingIssueReporter()
        let unreadable = StackServicesStore(
            read: {
                reads.increment()
                throw CoreRefusal()
            },
            logger: StubLogger(),
            issues: issues
        )

        #expect([unreadable.services(), unreadable.services()] == [nil, nil])
        #expect(reads.count == 1)
        #expect(issues.reported.map(ReportedIssue.init) == [
            ReportedIssue(
                flow: "trinity-stack",
                kind: "services-unreadable",
                errorType: String(reflecting: CoreRefusal.self),
                errorCode: nil
            )
        ])
    }

    /// A URL Foundation cannot read leaves the services unreadable for the run, so the launch stops on its error
    /// screen instead of trapping in the feature that opens the URL. The issue names which URL, since that URL in the
    /// stack's copy is what needs fixing.
    @Test(arguments: unreadableUrls)
    func aServiceUrlFoundationCannotReadGivesNoServices(services: StackServices, unreadable: String) {
        let issues = RecordingIssueReporter()
        let store = StackServicesStore(
            read: { services },
            logger: StubLogger(),
            issues: issues
        )

        #expect(store.services() == nil)
        #expect(store.urls() == nil)
        #expect(issues.reported.map(ReportedIssue.init) == [
            ReportedIssue(
                flow: "trinity-stack",
                kind: "services-unreadable",
                errorType: String(reflecting: StackServicesError.self),
                errorCode: unreadable
            )
        ])
    }

    /// On a fresh install the app runs on the stack this build ships, which must name every service the app needs.
    @Test
    func aFreshInstallGetsEveryServiceTheAppNeeds() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let services = try TrUAPIBundledStack.load().launchServices(databaseDirectory: directory.path)

        #expect((try? StackServiceUrls(services)) != nil, "the bundled stack names \(services)")
    }
}

private struct CoreRefusal: Error {}

private struct ReportedIssue: Equatable {
    let flow: String
    let kind: String
    let errorType: String?
    let errorCode: String?
}

private extension ReportedIssue {
    init(_ issue: CriticalIssue) {
        self.init(flow: issue.flow, kind: issue.kind, errorType: issue.errorType, errorCode: issue.errorCode)
    }
}

private extension StackServicesStoreTests {
    static let services = StackServices(
        chains: [],
        hopNodes: [],
        dub: "https://dub.example/",
        turn: "https://turn.example/",
        ipfsGateway: "https://ipfs.example/ipfs/",
        dotnsContentResolver: Data(repeating: 0x11, count: 20),
        dotnsRegistry: Data(repeating: 0x10, count: 20),
        accountDataStore: Data(repeating: 0x12, count: 20),
        coinageInstance: 3,
        paymentAsset: nil
    )

    /// The stack's services with one URL Foundation cannot read, and the code the issue reports for it.
    static let unreadableUrls: [(StackServices, String)] = [
        (changing { $0.dub = "" }, "unreadableDubUrl"),
        (changing { $0.turn = "" }, "unreadableTurnUrl"),
        (changing { $0.ipfsGateway = "" }, "unreadableIpfsGatewayUrl")
    ]

    static func changing(_ edit: (inout StackServices) -> Void) -> StackServices {
        var changed = services
        edit(&changed)
        return changed
    }
}
