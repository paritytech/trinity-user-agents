import Foundation
import SubstrateSdk
import SubstrateStorageQuery
import Individuality

struct RecyclerAliasStateKey: NMapKeyStorageKeyProtocol {
    let instanceId: CoinageInstanceId
    let exponent: Int16
    let ringIndex: MembersPallet.RingIndex
    let publicKey: Data

    func appendSubkey(to encoder: any DynamicScaleEncoding, type: String, index: Int) throws {
        switch index {
        case 0:
            try encoder.append(StringCodable(wrappedValue: instanceId), ofType: type)
        case 1:
            try encoder.append(StringCodable(wrappedValue: exponent), ofType: type)
        case 2:
            try encoder.append(StringCodable(wrappedValue: ringIndex), ofType: type)
        case 3:
            try encoder.append(BytesCodable(wrappedValue: publicKey), ofType: type)
        default:
            break
        }
    }
}
