import Foundation
import Individuality
import Testing
import TrUAPIHost
@testable import polkadot_app

struct PairedHostAllowanceFilterTests {
    @Test func unpairingReleasesOnlyTheMatchingDeviceRecord() async throws {
        let accountId = Data(repeating: 1, count: 32)
        let device = record(accountId: accountId, domain: .device)
        let otherDevice = record(accountId: Data(repeating: 2, count: 32), domain: .device)
        let chat = record(accountId: accountId, domain: .chat)
        let filter = PairedHostAllowanceFilter.account(accountId)

        let released = try await filter.recordsToRelease(from: [device, otherDevice, chat])

        #expect(released == [device])
    }

    @Test func startupReleasesOnlyTheSlotsOfUnpairedDevices() async throws {
        let paired = record(accountId: Data(repeating: 1, count: 32), domain: .device)
        let orphan = record(accountId: Data(repeating: 2, count: 32), domain: .device)
        let chat = record(accountId: orphan.accountId, domain: .chat)
        let filter = PairedHostAllowanceFilter.unpaired { [.desktop(accountId: paired.accountId)] }

        let released = try await filter.recordsToRelease(from: [paired, orphan, chat])

        #expect(released == [orphan])
    }

    private func record(accountId: Data, domain: AllowanceRecord.Domain) -> AllowanceRecord {
        AllowanceRecord(
            accountId: accountId,
            allocatedAt: Date(timeIntervalSince1970: 0),
            kind: .statementStore,
            domain: domain,
            priority: .high,
            latestRenewedPeriod: 100
        )
    }
}
