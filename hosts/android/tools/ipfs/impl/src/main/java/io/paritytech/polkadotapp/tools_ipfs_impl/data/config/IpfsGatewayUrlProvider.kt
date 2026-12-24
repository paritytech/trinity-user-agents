package io.paritytech.polkadotapp.tools_ipfs_impl.data.config

import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import javax.inject.Inject

internal interface IpfsGatewayUrlProvider {
    suspend fun getGatewayUrl(): Result<String>
}

internal class StackIpfsGatewayUrlProvider @Inject constructor(
    private val stackServices: StackServicesProvider,
) : IpfsGatewayUrlProvider {
    override suspend fun getGatewayUrl(): Result<String> {
        return stackServices.services().map { it.ipfsGateway }
    }
}
