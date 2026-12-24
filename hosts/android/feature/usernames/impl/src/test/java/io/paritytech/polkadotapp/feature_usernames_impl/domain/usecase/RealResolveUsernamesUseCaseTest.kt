package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

class RealResolveUsernamesUseCaseTest {
    private val dotNsGatewayRepository: DotNsGatewayRepository = mockk()
    private val useCase = RealResolveUsernamesUseCase(dotNsGatewayRepository)

    @Test
    fun `full name wins over lite name`() = runTest {
        stubNames(mapOf(ALICE to DotNsAccountNames(liteLabel = "alice.42", fullLabel = "alice", liteChatKey = null)))

        val result = useCase(listOf(ALICE)).getOrThrow()

        assertEquals(Username.fromFullValue("alice"), result[ALICE])
    }

    @Test
    fun `lite name is used when there is no full name`() = runTest {
        stubNames(mapOf(ALICE to DotNsAccountNames(liteLabel = "alice.42", fullLabel = null, liteChatKey = null)))

        val result = useCase(listOf(ALICE)).getOrThrow()

        assertEquals(Username.fromParts("alice", 42), result[ALICE])
    }

    @Test
    fun `account without a record maps to null`() = runTest {
        stubNames(emptyMap())

        val result = useCase(listOf(ALICE)).getOrThrow()

        assertEquals(mapOf(ALICE to null), result)
    }

    private fun stubNames(namesByAccount: Map<AccountId, DotNsAccountNames>) {
        coEvery { dotNsGatewayRepository.getAccountNames(any()) } returns Result.success(namesByAccount)
    }

    private companion object {
        val ALICE: AccountId = ByteArray(32) { 1 }.toDataByteArray()
    }
}
