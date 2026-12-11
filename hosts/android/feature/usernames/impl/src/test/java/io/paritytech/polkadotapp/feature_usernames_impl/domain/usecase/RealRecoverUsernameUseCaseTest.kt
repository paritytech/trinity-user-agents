package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.ChainRegistry
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.data.LocalUsernameStorage
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RealRecoverUsernameUseCaseTest {
    private val knownChains = KnownChains(people = "", assetHub = ASSET_HUB_ID, bulletIn = "", hydration = null)
    private val chain: Chain = mockk()
    private val chainRegistry: ChainRegistry = mockk {
        coEvery { getChain(ASSET_HUB_ID) } returns chain
    }
    private val walletAccount: MetaAccount = mockk {
        every { accountIdIn(chain) } returns ALICE
    }
    private val accountRepository: AccountRepository = mockk {
        coEvery { getWalletAccount() } returns walletAccount
    }
    private val localUsernameStorage: LocalUsernameStorage = mockk(relaxed = true)
    private val dotNsGatewayRepository: DotNsGatewayRepository = mockk()

    private val useCase = RealRecoverUsernameUseCase(
        knownChains = knownChains,
        chainRegistry = chainRegistry,
        localUsernameStorage = localUsernameStorage,
        dotNsGatewayRepository = dotNsGatewayRepository,
        accountRepository = accountRepository,
    )

    @Test
    fun `saves the lite name read from dotNS`() = runTest {
        stubNames(DotNsAccountNames(liteLabel = "alice.42", fullLabel = "alice", liteChatKey = null))

        val found = useCase().getOrThrow()

        assertTrue(found)
        coVerify { localUsernameStorage.saveValue(Username.fromParts("alice", 42)) }
    }

    @Test
    fun `reports nothing found when the account has no lite name`() = runTest {
        stubNames(null)

        val found = useCase().getOrThrow()

        assertFalse(found)
        coVerify(exactly = 0) { localUsernameStorage.saveValue(any()) }
    }

    private fun stubNames(names: DotNsAccountNames?) {
        coEvery { dotNsGatewayRepository.getAccountName(ALICE) } returns Result.success(names)
    }

    private companion object {
        const val ASSET_HUB_ID = "asset-hub"
        val ALICE: AccountId = ByteArray(32) { 1 }.toDataByteArray()
    }
}
