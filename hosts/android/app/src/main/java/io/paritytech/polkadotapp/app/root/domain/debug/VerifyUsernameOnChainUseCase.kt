package io.paritytech.polkadotapp.app.root.domain.debug

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.getWalletAccountIdIn
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import javax.inject.Inject

class VerifyUsernameOnChainUseCase @Inject constructor(
    private val accountRepository: AccountRepository,
    private val dotNsGatewayRepository: DotNsGatewayRepository,
    private val knownChains: KnownChains,
    private val chainRegistry: ChainRegistry,
) {
    suspend operator fun invoke(): Result<Boolean> = runCancellableCatching {
        val chain = chainRegistry.getChain(knownChains.assetHub)
        accountRepository.getWalletAccountIdIn(chain)
    }.flatMap { accountId ->
        dotNsGatewayRepository.getAccountName(accountId)
            .map { names -> names?.liteLabel != null }
    }
}
