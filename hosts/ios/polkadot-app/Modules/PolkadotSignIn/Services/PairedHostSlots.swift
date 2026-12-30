import Foundation
import Individuality
import SubstrateSdk
import TrUAPIHost

/// The statement store slot of each paired host. The core asks for one when a
/// host pairs and gives it back when the host is gone.
protocol PairedHostSlotAllocating: Sendable {
    /// Throws `PairedHostSlotError`.
    func allocate(for peer: PairedSsoPeer) async throws
    func release(for peer: PairedSsoPeer) async throws
}

final class PairedHostSlots: @unchecked Sendable {
    private let allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder>
    private let pendingPairing: PendingHostPairing
    private let logger: LoggerProtocol

    init(
        allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder>,
        pendingPairing: PendingHostPairing,
        logger: LoggerProtocol
    ) {
        self.allowanceManager = allowanceManager
        self.pendingPairing = pendingPairing
        self.logger = logger
    }

    func releaseUnused(in runtime: TrUAPIHostRuntime) async {
        await pendingPairing.releaseSlotsIfIdle {
            do {
                let filter = PairedHostAllowanceFilter.unpaired(runtime.pairedHosts)
                try await self.allowanceManager.release(with: .filter(filter))
            } catch {
                self.logger.warning("[paired hosts] slots of unpaired hosts were not released: \(error)")
            }
        }
    }
}

extension PairedHostSlots: PairedHostSlotAllocating {
    func allocate(for peer: PairedSsoPeer) async throws {
        do {
            try await allowanceManager.ensureCanSubmit(
                holder: .remote(accountId: peer.statementAccountId),
                priority: .high,
                domain: .device
            )
        } catch AllowanceSlotAssignmentError.noSlotsAvailable,
            StatementStoreAllowanceError.noSlotsAvailable,
            StatementStoreAllowanceError.noEvictableSlots {
            throw PairedHostSlotError.NoFreeSlot
        } catch {
            throw PairedHostSlotError.Failed(reason: "\(error)")
        }
    }

    func release(for peer: PairedSsoPeer) async throws {
        try await allowanceManager.release(with: .filter(PairedHostAllowanceFilter.account(peer.statementAccountId)))
    }
}

enum PairedHostAllowanceFilter: AllowanceReleaseFiltering {
    case account(AccountId)
    case unpaired(() async throws -> [PairedHost])

    func recordsToRelease(from records: [AllowanceRecord]) async throws -> [AllowanceRecord] {
        let devices = records.filter { $0.domain == .device }
        guard !devices.isEmpty else { return [] }

        switch self {
        case let .account(accountId):
            return devices.filter { $0.accountId == accountId }
        case let .unpaired(pairedHosts):
            let paired = try await Set(pairedHosts().map(\.peer.statementAccountId))
            return devices.filter { !paired.contains($0.accountId) }
        }
    }
}
