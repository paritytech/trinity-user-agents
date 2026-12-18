package io.paritytech.polkadotapp.feature_dotns_impl.data.config

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_dotns_impl.data.contract.DotNsConfig
import javax.inject.Inject

interface DotNsConfigProvider {
    suspend fun getDotNsConfig(): Result<DotNsConfig>
}

internal class StackDotNsConfigProvider @Inject constructor(
    private val stackServices: StackServicesProvider,
) : DotNsConfigProvider {
    override suspend fun getDotNsConfig(): Result<DotNsConfig> {
        return stackServices.services().map { services ->
            DotNsConfig(
                resolverContractAddress = services.dotnsContentResolver.toDataByteArray(),
                registryContractAddress = services.dotnsRegistry?.toDataByteArray(),
            )
        }
    }
}
