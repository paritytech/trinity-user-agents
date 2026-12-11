package io.paritytech.polkadotapp.feature_chats_impl.domain.usecase

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.AccountEcdhKey
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_dotns_gateway_api.domain.model.DotNsAccountNames
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RealGetChatPeerContactDataUseCaseTest {
    private val dotNsGatewayRepository = mockk<DotNsGatewayRepository>()
    private val useCase = RealGetChatPeerContactDataUseCase(dotNsGatewayRepository)

    @Test
    fun `builds the peer from one record with the preferred name and the lite chat key`() = runTest {
        val names = DotNsAccountNames(liteLabel = "alice.42", fullLabel = "alice", liteChatKey = AccountEcdhKey.X25519(ALICE_KEY))
        coEvery { dotNsGatewayRepository.getAccountName(ALICE) } returns Result.success(names)

        val peer = useCase.getPeer(ALICE).getOrThrow()!!

        assertEquals(ALICE, peer.accountId)
        assertEquals(Username.fromFullValue("alice"), peer.username)
        assertEquals(ALICE_KEY, peer.chatKey)
    }

    @Test
    fun `peer without an X25519 lite chat key is not chattable`() = runTest {
        val unknownKey = AccountEcdhKey.Unknown(ByteArray(65) { 4 }.toDataByteArray())
        val namesByAccount = mapOf(
            ALICE to DotNsAccountNames(liteLabel = "alice.42", fullLabel = null, liteChatKey = null),
            BOB to DotNsAccountNames(liteLabel = "bob.07", fullLabel = null, liteChatKey = unknownKey),
        )
        coEvery { dotNsGatewayRepository.getAccountNames(listOf(ALICE, BOB)) } returns Result.success(namesByAccount)

        val peers = useCase.getPeers(listOf(ALICE, BOB)).getOrThrow()

        assertTrue(peers.isEmpty())
    }

    @Test
    fun `peer without a username is not chattable`() = runTest {
        val names = DotNsAccountNames(liteLabel = null, fullLabel = null, liteChatKey = AccountEcdhKey.X25519(ALICE_KEY))
        coEvery { dotNsGatewayRepository.getAccountName(ALICE) } returns Result.success(names)

        assertNull(useCase.getPeer(ALICE).getOrThrow())
    }

    @Test
    fun `requirePeer fails when the account has no DotNS record`() = runTest {
        coEvery { dotNsGatewayRepository.getAccountName(ALICE) } returns Result.success(null)

        assertNull(useCase.getPeer(ALICE).getOrThrow())
        assertTrue(useCase.requirePeer(ALICE).isFailure)
    }

    private companion object {
        val ALICE: AccountId = ByteArray(32) { 1 }.toDataByteArray()
        val BOB: AccountId = ByteArray(32) { 2 }.toDataByteArray()
        val ALICE_KEY: X25519PublicKey = X25519PublicKey.fromBytes(ByteArray(32) { 3 }.toDataByteArray()).getOrThrow()
    }
}
