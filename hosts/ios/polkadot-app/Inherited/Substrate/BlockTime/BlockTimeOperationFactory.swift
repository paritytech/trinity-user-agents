import Foundation
import FoundationExt
import Operation_iOS
import SubstrateSdk
import SubstrateStorageQuery
import ChainRegistry

protocol BlockTimeOperationFactoryProtocol {
    func createExpectedBlockTimeWrapper(
        from runtimeService: RuntimeCodingServiceProtocol
    ) -> CompoundOperationWrapper<BlockTime>
}

final class BlockTimeOperationFactory {
    static let fallbackBlockRelaychainTime: BlockTime = 6_000
    static let fallbackBlockParachainTime: BlockTime = 2 * 6_000
    static let fallbackThreshold: BlockTime = 500

    let chain: ChainModel

    init(chain: ChainModel) {
        self.chain = chain
    }

    private var fallbackBlockTime: BlockTime {
        chain.isRelaychain ? Self.fallbackBlockRelaychainTime : Self.fallbackBlockParachainTime
    }

    private func createExpectedBlockTimeWrapper(
        dependingOn codingFactoryOperation: BaseOperation<RuntimeCoderFactoryProtocol>,
        chainDefaultTime: BlockTime?,
        fallbackTime: BlockTime,
        fallbackThreshold: BlockTime
    ) -> CompoundOperationWrapper<BlockTime> {
        if let chainDefaultTime {
            return CompoundOperationWrapper.createWithResult(chainDefaultTime)
        }

        let babeTimeOperation: BaseOperation<BlockTime> = PrimitiveConstantOperation.operation(
            for: BabePallet.babeBlockTime,
            dependingOn: codingFactoryOperation
        )

        let minBlockTimeOperation: BaseOperation<BlockTime> = PrimitiveConstantOperation.operation(
            for: TimestampPallet.minimumPeriodBetweenBlocksPath,
            dependingOn: codingFactoryOperation
        )

        let mapOperation = ClosureOperation<BlockTime> {
            let optBabeTime = try? babeTimeOperation.extractNoCancellableResultData()
            let optMinBlockTime = try? minBlockTimeOperation.extractNoCancellableResultData()

            let exptectedBlockTime = (optBabeTime ?? optMinBlockTime) ?? fallbackTime

            return exptectedBlockTime >= fallbackThreshold ? exptectedBlockTime : fallbackTime
        }

        mapOperation.addDependency(babeTimeOperation)
        mapOperation.addDependency(minBlockTimeOperation)

        return CompoundOperationWrapper(
            targetOperation: mapOperation,
            dependencies: [babeTimeOperation, minBlockTimeOperation]
        )
    }
}

extension BlockTimeOperationFactory: BlockTimeOperationFactoryProtocol {
    func createExpectedBlockTimeWrapper(
        from runtimeService: RuntimeCodingServiceProtocol
    ) -> CompoundOperationWrapper<BlockTime> {
        let codingFactoryOperation = runtimeService.fetchCoderFactoryOperation()
        let expectedWrapper = createExpectedBlockTimeWrapper(
            dependingOn: codingFactoryOperation,
            chainDefaultTime: chain.defaultBlockTimeMillis,
            fallbackTime: fallbackBlockTime,
            fallbackThreshold: Self.fallbackThreshold
        )

        expectedWrapper.addDependency(operations: [codingFactoryOperation])

        return expectedWrapper.insertingHead(operations: [codingFactoryOperation])
    }
}
