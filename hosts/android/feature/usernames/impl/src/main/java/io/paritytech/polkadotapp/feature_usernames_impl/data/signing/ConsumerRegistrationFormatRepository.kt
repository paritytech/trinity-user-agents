package io.paritytech.polkadotapp.feature_usernames_impl.data.signing

import io.novasama.substrate_sdk_android.runtime.metadata.moduleOrNull
import io.novasama.substrate_sdk_android.runtime.metadata.storageOrNull
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.getRuntime
import io.paritytech.polkadotapp.chains.util.Modules
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import javax.inject.Inject

interface ConsumerRegistrationFormatRepository {
    suspend fun getFormat(): Result<ConsumerRegistrationFormat>
}

class RealConsumerRegistrationFormatRepository @Inject constructor(
    private val chainRegistry: ChainRegistry,
    private val knownChains: KnownChains,
) : ConsumerRegistrationFormatRepository {
    companion object {
        // individuality-community#129 removed this storage together with usernames in the registration payload.
        private const val USERNAME_OWNER_STORAGE = "UsernameOwnerOf"
    }

    override suspend fun getFormat(): Result<ConsumerRegistrationFormat> = runCancellableCatching {
        val resources = chainRegistry.getRuntime(knownChains.people).metadata.moduleOrNull(Modules.RESOURCES)
        val hasUsernames = resources?.storageOrNull(USERNAME_OWNER_STORAGE) != null

        if (hasUsernames) ConsumerRegistrationFormat.WITH_USERNAME else ConsumerRegistrationFormat.WITHOUT_USERNAME
    }
}
