package io.paritytech.polkadotapp.app.root.network

import io.paritytech.polkadotapp.common.data.network.IdentityBackendUrlProvider
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import javax.inject.Inject

class StackIdentityBackendUrlProvider @Inject constructor(
    private val stackServices: StackServicesProvider,
) : IdentityBackendUrlProvider {
    override suspend fun getBaseUrl(): Result<String> {
        return stackServices.services().map { it.dub }
    }

    override suspend fun getTurnUrl(): Result<String> {
        return stackServices.services().map { it.turn }
    }
}
