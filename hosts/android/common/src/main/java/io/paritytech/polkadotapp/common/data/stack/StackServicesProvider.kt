package io.paritytech.polkadotapp.common.data.stack

import uniffi.truapi.ChainFacts
import uniffi.truapi.StackServices

/**
 * The services and contracts the app's own features use, such as the DUB and the dotNS contracts, from the copy of
 * the Trinity stack the core starts from. The app reads them once per launch and every read gets that answer, a
 * failure included, so a newer copy that changes one of them takes effect at the next launch.
 */
interface StackServicesProvider {
    /** The services of this launch, or why they could not be read. */
    suspend fun services(): Result<StackServices>

    /**
     * What the core last read of this launch's stack chains from the chains themselves, such as the payment asset, by
     * chain id. Fails when the services or the core database could not be read.
     */
    suspend fun chainFacts(): Result<Map<String, ChainFacts>>
}
