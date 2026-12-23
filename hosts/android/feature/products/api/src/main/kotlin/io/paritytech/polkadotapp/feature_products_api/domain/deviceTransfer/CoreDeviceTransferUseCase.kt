package io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer

import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey

/** Moves the data the core keeps to the user's next phone. */
interface CoreDeviceTransferUseCase {
    /** Reads the data that [key] names. Fails unless this phone is handing over to another one. */
    suspend fun export(key: CoreDeviceTransferEntityKey): Result<CoreDeviceTransferBatch>

    /**
     * Stores data from the other phone. Storing the same data again changes nothing. Fails while this phone is active or
     * handing over, and when no user is signed in.
     */
    suspend fun apply(batch: CoreDeviceTransferBatch): Result<Unit>

    /**
     * Starts the core if it does not run yet. Call it before this phone becomes the active one without a transfer. The
     * core scans for NFTs that the other phone received only if it ran while that phone was active.
     */
    suspend fun ensureCoreStarted(): Result<Unit>
}
