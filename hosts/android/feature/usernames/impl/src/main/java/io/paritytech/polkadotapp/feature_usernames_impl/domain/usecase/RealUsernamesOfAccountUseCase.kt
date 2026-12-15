package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.data.LocalUsernameStorage
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.StoredUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.fullUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.liteUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.UsernameOfAccountUseCase
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.transformLatest
import javax.inject.Inject

class RealUsernamesOfAccountUseCase @Inject constructor(
    private val localUsernameStorage: LocalUsernameStorage,
    private val dotNsGatewayRepository: DotNsGatewayRepository,
    private val accountRepository: AccountRepository,
    private val chainRegistry: ChainRegistry,
    private val knownChains: KnownChains
) : UsernameOfAccountUseCase {
    override operator fun invoke(): Flow<StoredUsername?> {
        return accountRepository.areAccountsInitializedFlow()
            .flatMapLatest { accountsInitialized ->
                if (accountsInitialized) {
                    onChain().transformLatest {
                        if (it != null) {
                            emit(it)
                        } else {
                            emitAll(local())
                        }
                    }.catch { emitAll(local()) }
                } else {
                    flowOf { null }
                }
            }
    }

    override fun initiallyClaimedLightUsername(): Flow<Username?> {
        return localUsernameStorage.valueFlow()
    }

    override suspend fun getUsername(): Result<StoredUsername?> {
        return runCatching {
            onChain().first() ?: getLocallyStoredUsername()
        }
    }

    private fun local(): Flow<StoredUsername?> = localUsernameStorage.valueFlow()
        .map { it?.toStoredLightUsername() }

    private suspend fun getLocallyStoredUsername(): StoredUsername? {
        return localUsernameStorage.getValue()?.toStoredLightUsername()
    }

    private fun onChain(): Flow<StoredUsername?> = accountRepository.walletAccountFlow()
        .flatMapLatest { account ->
            val assetHub = chainRegistry.getChain(knownChains.assetHub)
            val accountId = account.accountIdIn(assetHub)

            dotNsGatewayRepository.observeCachedAccountNames(accountId)
                .map { names -> names?.toStoredUsername() }
        }

    private fun DotNsAccountNames.toStoredUsername(): StoredUsername? {
        val lite = liteUsername() ?: return null

        return StoredUsername(
            liteUsername = lite,
            fullUsername = fullUsername(),
            isOnChain = true
        )
    }

    private fun Username.toStoredLightUsername(): StoredUsername {
        return StoredUsername(
            liteUsername = this,
            fullUsername = null,
            isOnChain = false
        )
    }
}
