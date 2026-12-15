package io.paritytech.polkadotapp.common.data.stack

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
     * [config], the app's own chain list, with the stack's chains written in from this launch's services, and the
     * payment asset as the core last read it from those chains. Unchanged when the services could not be read. Fails
     * when [config] is not a list of chains.
     */
    suspend fun chainConfig(config: String): String
}
