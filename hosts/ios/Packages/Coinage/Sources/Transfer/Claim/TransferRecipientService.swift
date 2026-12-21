import BigInt
import Foundation
import NovaCrypto
import SDKLogger
import SubstrateSdk

protocol TransferClaimServicing: Actor {
    /// Recovers locally-spent coins that may still be on-chain:
    /// - Coins whose on-chain age has reached `coinMaxAge` are flipped back to
    ///   `.available` locally — the chain would reject a transfer for them, so we
    ///   leave them in place and rely on the recycling service to sweep them next.
    /// - Younger coins are revoked by transferring them to fresh destinations.
    /// Returns the total planks recovered across both paths.
    func recoverSpentCoins(
        spentCoins: [Coin],
        context: DenominationBreakdownContext
    ) async throws -> BigUInt
}

public enum TransferRecipientError: Error {
    case coinNotFound
}

actor TransferRecipientService {
    typealias OnChainCoin = CoinSyncResult.OnChainCoin

    private let coinMinter: any CoinMinting
    private let coinKeyFactory: any CoinKeyDeriving
    private let coinService: any CoinServiceProtocol
    private let coinOnChainQuery: any CoinOnChainQuerying
    private let transferSubmitter: any CoinTransferSubmitting
    private let snKeyFactory: any SNKeyFactoryProtocol
    private let logger: SDKLoggerProtocol?

    init(
        coinMinter: any CoinMinting,
        coinKeyFactory: any CoinKeyDeriving,
        coinService: any CoinServiceProtocol,
        coinOnChainQuery: any CoinOnChainQuerying,
        transferSubmitter: any CoinTransferSubmitting,
        snKeyFactory: any SNKeyFactoryProtocol,
        logger: SDKLoggerProtocol?
    ) {
        self.coinMinter = coinMinter
        self.coinKeyFactory = coinKeyFactory
        self.coinService = coinService
        self.coinOnChainQuery = coinOnChainQuery
        self.transferSubmitter = transferSubmitter
        self.snKeyFactory = snKeyFactory
        self.logger = logger
    }
}

// MARK: - TransferClaimServicing

extension TransferRecipientService: TransferClaimServicing {
    func recoverSpentCoins(
        spentCoins: [Coin],
        context: DenominationBreakdownContext
    ) async throws -> BigUInt {
        guard !spentCoins.isEmpty else { return .zero }

        let senderKeys: [SenderKey] = try spentCoins.enumerated().map { index, coin in
            let privateKey = try coinKeyFactory.derivePrivateKey(for: coin)
            let publicKey = try snKeyFactory.createPublicKey(fromSecret: privateKey).rawData()
            return (index, privateKey, publicKey)
        }

        let sourceCoins = try await coinOnChainQuery.fetchCoins(for: senderKeys.map(\.publicKey))

        let restoredPlanks = try await restoreMaxAgeCoins(
            spentCoins: spentCoins,
            sourceCoins: sourceCoins,
            context: context
        )

        let (transferableKeys, transferableSources) = filterTransferable(
            senderKeys: senderKeys,
            sourceCoins: sourceCoins
        )

        var failures: [EntryFailure] = []
        let (prepared, _) = await allocateDestinations(
            senderKeys: transferableKeys,
            sourceCoins: transferableSources,
            failures: &failures
        )

        guard !prepared.isEmpty else { return restoredPlanks }

        let (claimed, submitFailures) = await submitTransfers(prepared)
        failures.append(contentsOf: submitFailures)

        if !claimed.isEmpty {
            try await coinService.save(coins: claimed)
            logger?.debug("Saved \(claimed.count) revoked coins")
        }

        if !failures.isEmpty {
            logger?.error("Revoke had \(failures.count) failures")
        }

        let transferredPlanks = claimed.reduce(.zero) { $0 + context.valueInPlanks(for: $1.exponent) }
        return restoredPlanks + transferredPlanks
    }
}

// MARK: - Spent-coin recovery helpers

private extension TransferRecipientService {
    struct PreparedEntry {
        let index: Int
        let privateKey: Data
        let sourceCoin: OnChainCoin
        let destinationCoin: Coin
    }

    typealias SenderKey = (index: Int, privateKey: Data, publicKey: Data)
    typealias EntryFailure = (entryIndex: Int, error: Error)

    /// Flips spent coins whose on-chain age has reached `coinMaxAge` back to `.available`
    /// locally and refreshes their stored age. Returns the total planks of restored coins.
    func restoreMaxAgeCoins(
        spentCoins: [Coin],
        sourceCoins: [OnChainCoin?],
        context: DenominationBreakdownContext
    ) async throws -> BigUInt {
        var coinsToRestore: [Coin] = []
        var totalPlanks: BigUInt = .zero

        for (spent, source) in zip(spentCoins, sourceCoins) {
            guard let source, source.age >= CoinageConstants.coinMaxAge else { continue }
            coinsToRestore.append(spent.changing(isOnchain: true).changing(age: source.age))
            totalPlanks += context.valueInPlanks(for: spent.exponent)
        }

        if !coinsToRestore.isEmpty {
            try await coinService.save(coins: coinsToRestore)
            logger?.debug("Restored \(coinsToRestore.count) max-age spent coins to .available")
        }

        return totalPlanks
    }

    /// Drops entries already handled by `restoreMaxAgeCoins`. Externally-spent entries
    /// (nil source) stay so `allocateDestinations` can still count them.
    func filterTransferable(
        senderKeys: [SenderKey],
        sourceCoins: [OnChainCoin?]
    ) -> (keys: [SenderKey], sources: [OnChainCoin?]) {
        var keys: [SenderKey] = []
        var sources: [OnChainCoin?] = []

        for (key, source) in zip(senderKeys, sourceCoins) {
            if let source, source.age >= CoinageConstants.coinMaxAge {
                continue
            }
            keys.append(key)
            sources.append(source)
        }

        return (keys, sources)
    }

    func allocateDestinations(
        senderKeys: [SenderKey],
        sourceCoins: [OnChainCoin?],
        failures: inout [EntryFailure]
    ) async -> (prepared: [PreparedEntry], externallySpent: Int) {
        var prepared: [PreparedEntry] = []
        var externallySpent = 0

        for (entry, optCoin) in zip(senderKeys, sourceCoins) {
            guard let sourceCoin = optCoin else {
                externallySpent += 1
                continue
            }

            do {
                // The transfer we are about to submit ages the coin by one.
                let newCoin = try await coinMinter.mintCoin(
                    exponent: Int16(sourceCoin.value),
                    provenance: .received(
                        ageAfterTransfer: sourceCoin.age + 1,
                        bundleSize: senderKeys.count
                    )
                )
                prepared.append(PreparedEntry(
                    index: entry.index,
                    privateKey: entry.privateKey,
                    sourceCoin: sourceCoin,
                    destinationCoin: newCoin
                ))
            } catch {
                failures.append((entry.index, error))
            }
        }

        return (prepared, externallySpent)
    }

    func submitTransfers(
        _ entries: [PreparedEntry]
    ) async -> (claimed: [Coin], failures: [EntryFailure]) {
        var claimed: [Coin] = []
        var failures: [EntryFailure] = []

        await withTaskGroup(of: (Int, Result<Coin, Error>).self) { group in
            for entry in entries {
                group.addTask { [transferSubmitter, logger] in
                    do {
                        let coin = try await transferSubmitter.submitTransfer(
                            senderPrivateKey: entry.privateKey,
                            destinationCoin: entry.destinationCoin
                        )
                        logger?.debug("Transfer extrinsic succeeded for entry \(entry.index)")
                        return (entry.index, .success(coin))
                    } catch {
                        logger?.error("Transfer extrinsic failed for entry \(entry.index): \(error)")
                        return (entry.index, .failure(error))
                    }
                }
            }

            for await (index, result) in group {
                switch result {
                case let .success(coin):
                    claimed.append(coin)
                case let .failure(error):
                    failures.append((index, error))
                }
            }
        }

        return (claimed, failures)
    }
}
