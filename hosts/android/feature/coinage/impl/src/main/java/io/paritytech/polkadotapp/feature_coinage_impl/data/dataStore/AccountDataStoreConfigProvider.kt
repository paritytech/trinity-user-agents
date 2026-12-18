package io.paritytech.polkadotapp.feature_coinage_impl.data.dataStore

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_revive_api.EvmAccountId
import javax.inject.Inject

interface AccountDataStoreConfigProvider {
    suspend fun contractAddress(): Result<EvmAccountId>
}

class StackAccountDataStoreConfigProvider @Inject constructor(
    private val stackServices: StackServicesProvider,
) : AccountDataStoreConfigProvider {
    override suspend fun contractAddress(): Result<EvmAccountId> {
        return stackServices.services().mapCatching { services ->
            services.accountDataStore?.toDataByteArray() ?: error("The Trinity stack names no AccountDataStore contract")
        }
    }
}
