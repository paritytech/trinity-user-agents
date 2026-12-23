package io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer

import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey

/** Moves the data the core keeps to the user's next phone. */
interface CoreDeviceTransferUseCase {
    /** Reads the data that [key] names. Fails unless this phone is handing over to another one. */
    suspend fun export(key: CoreDeviceTransferEntityKey): Result<CoreDeviceTransferBatch>

    /** Stores data from the other phone. Fails while this phone is the active one. Storing the same data again changes nothing. */
    suspend fun apply(batch: CoreDeviceTransferBatch): Result<Unit>

    /**
     * Starts the core if it does not run yet. Call it before this phone becomes the active one without a transfer: the
     * core scans for the NFTs that the other phone received only if it saw that phone active.
     */
    suspend fun ensureCoreStarted(): Result<Unit>
}
