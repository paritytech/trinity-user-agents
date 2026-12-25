import Foundation
import SubstrateSdk

public struct RuntimeSnapshot {
    public let typeRegistryCatalog: TypeRegistryCatalogProtocol
    public let specVersion: UInt32
    public let txVersion: UInt32
    public let metadata: RuntimeMetadataProtocol
}
