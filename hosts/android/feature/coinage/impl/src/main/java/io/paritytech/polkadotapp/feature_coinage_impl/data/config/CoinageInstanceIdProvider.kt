package io.paritytech.polkadotapp.feature_coinage_impl.data.config

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageInstanceId
import javax.inject.Inject

class CoinageInstanceIdProvider @Inject constructor(
    private val stackServices: StackServicesProvider,
) {
    suspend fun instanceId(): Result<CoinageInstanceId> {
        return stackServices.services().map { it.coinageInstance }
    }
}
