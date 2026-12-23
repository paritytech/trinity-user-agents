import Foundation
import SubstrateSdk

// MARK: - Model

extension Chat {
    struct DeviceSyncNftPurse: Equatable {
        let id: UInt32
        let name: String
        /// Names the owner; empty for a purse that belongs to no product.
        let ownerTag: Data
        let highestIndices: [DeviceSyncNftHighestItemIndex]
    }

    struct DeviceSyncNftHighestItemIndex: Equatable {
        let installationId: Data
        let index: UInt32
    }

    struct DeviceSyncNftHandoff: Equatable {
        let purseId: UInt32
        let installationId: Data
        let itemIndex: UInt32
        let handoffTag: Data
        let revision: DeviceSyncNftRevision?
    }

    struct DeviceSyncNftRevision: Equatable {
        let instance: UInt64
        let stateNonce: UInt64
    }

    /// `destination` and `cheque` stay in the encoding the core stores them in.
    struct DeviceSyncNftCheque: Equatable {
        let creator: String
        let purseId: UInt32
        let createdAt: UInt64
        let destination: Data
        let cheque: Data
    }
}

// MARK: - ScaleCodable

extension Chat.DeviceSyncNftPurse: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        id = try UInt32(scaleDecoder: scaleDecoder)
        name = try String(scaleDecoder: scaleDecoder)
        ownerTag = try Data(scaleDecoder: scaleDecoder)
        highestIndices = try [Chat.DeviceSyncNftHighestItemIndex](scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try id.encode(scaleEncoder: scaleEncoder)
        try name.encode(scaleEncoder: scaleEncoder)
        try ownerTag.encode(scaleEncoder: scaleEncoder)
        try highestIndices.encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.DeviceSyncNftHighestItemIndex: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        installationId = try scaleDecoder.readAndConfirm(count: ActiveInstallation.installationIdSize)
        index = try UInt32(scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try scaleEncoder.appendInstallationId(installationId)
        try index.encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.DeviceSyncNftHandoff: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        purseId = try UInt32(scaleDecoder: scaleDecoder)
        installationId = try scaleDecoder.readAndConfirm(count: ActiveInstallation.installationIdSize)
        itemIndex = try UInt32(scaleDecoder: scaleDecoder)
        handoffTag = try Data(scaleDecoder: scaleDecoder)
        revision = try ScaleOption<Chat.DeviceSyncNftRevision>(scaleDecoder: scaleDecoder).value
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try purseId.encode(scaleEncoder: scaleEncoder)
        try scaleEncoder.appendInstallationId(installationId)
        try itemIndex.encode(scaleEncoder: scaleEncoder)
        try handoffTag.encode(scaleEncoder: scaleEncoder)
        try ScaleOption(value: revision).encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.DeviceSyncNftRevision: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        instance = try UInt64(scaleDecoder: scaleDecoder)
        stateNonce = try UInt64(scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try instance.encode(scaleEncoder: scaleEncoder)
        try stateNonce.encode(scaleEncoder: scaleEncoder)
    }
}

extension Chat.DeviceSyncNftCheque: ScaleCodable {
    init(scaleDecoder: any ScaleDecoding) throws {
        creator = try String(scaleDecoder: scaleDecoder)
        purseId = try UInt32(scaleDecoder: scaleDecoder)
        createdAt = try UInt64(scaleDecoder: scaleDecoder)
        destination = try Data(scaleDecoder: scaleDecoder)
        cheque = try Data(scaleDecoder: scaleDecoder)
    }

    func encode(scaleEncoder: any ScaleEncoding) throws {
        try creator.encode(scaleEncoder: scaleEncoder)
        try purseId.encode(scaleEncoder: scaleEncoder)
        try createdAt.encode(scaleEncoder: scaleEncoder)
        try destination.encode(scaleEncoder: scaleEncoder)
        try cheque.encode(scaleEncoder: scaleEncoder)
    }
}

private extension ScaleEncoding {
    func appendInstallationId(_ installationId: Data) throws {
        guard installationId.count == ActiveInstallation.installationIdSize else {
            throw ScaleCodingError.unexpectedDecodedValue
        }
        appendRaw(data: installationId)
    }
}
