import Foundation
import IssueMonitoring
import Testing
import TrUAPIHost

@testable import polkadot_app

struct StackServicesStoreTests {
    /// The app reads the copy its core will start from, so both call the same stack. Features such as Coinage capture
    /// what they read when they start, so the store reads once and keeps it for the run, and each runtime checks its
    /// copy against that same read.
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

    /// A failed read stops setup on the services screen, which has no Try Again because another read in the same
    /// launch reads the same stack. The store keeps the failure for the run and reports it once as a critical issue,
    /// because the line it writes to the device log stays on the device. The issue carries the error's type and leaves
    /// out its text, which can hold the stack's URLs.
    @Test
    func aFailedReadGivesNoServicesForTheRunAndIsReportedOnce() {
        let reads = CallCounter()
        let issues = RecordingIssueReporter()
        let unreadable = StackServicesStore(
            read: {
                reads.increment()
                throw StackServicesUnavailable()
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
                errorType: String(reflecting: StackServicesUnavailable.self),
                errorCode: nil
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

        // The URL accessors trap on a URL Foundation cannot read.
        let urls = [services.dub, services.turn, services.ipfsGateway].map { URL(string: $0) }
        #expect(!urls.contains(nil), "the bundled stack names \(services)")
    }
}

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
}
