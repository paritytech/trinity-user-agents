package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.getWalletAccountIdIn
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.data.LocalUsernameStorage
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.liteUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.RecoverUsernameUseCase
import javax.inject.Inject

class RealRecoverUsernameUseCase @Inject constructor(
    private val knownChains: KnownChains,
    private val chainRegistry: ChainRegistry,
    private val localUsernameStorage: LocalUsernameStorage,
    private val dotNsGatewayRepository: DotNsGatewayRepository,
    private val accountRepository: AccountRepository
) : RecoverUsernameUseCase {
    override suspend fun invoke(): Result<Boolean> {
        val chain = chainRegistry.getChain(knownChains.assetHub)
        val accountId = accountRepository.getWalletAccountIdIn(chain)

        return dotNsGatewayRepository.getAccountName(accountId)
            .map { names -> saveLiteUsername(names) }
    }

    private suspend fun saveLiteUsername(names: DotNsAccountNames?): Boolean {
        val lite = names?.liteUsername() ?: return false
        localUsernameStorage.saveValue(lite)
        return true
    }
}
