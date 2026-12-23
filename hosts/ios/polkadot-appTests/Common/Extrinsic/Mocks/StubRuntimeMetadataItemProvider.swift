import Operation_iOS
import SubstrateMetadataHash
import SubstrateSdk

final class StubRuntimeMetadataItemProvider: RuntimeMetadataItemProviding, @unchecked Sendable {
    var item: RuntimeMetadataItemProtocol?
    private(set) var fetches = 0

    init(item: RuntimeMetadataItemProtocol?) {
        self.item = item
    }

    func createFetchWrapper(for _: ChainId) -> CompoundOperationWrapper<RuntimeMetadataItemProtocol?> {
        fetches += 1
        return .createWithResult(item)
    }
}
