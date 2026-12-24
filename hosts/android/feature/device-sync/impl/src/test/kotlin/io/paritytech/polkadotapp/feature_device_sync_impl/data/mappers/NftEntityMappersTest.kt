package io.paritytech.polkadotapp.feature_device_sync_impl.data.mappers

import io.paritytech.polkadotapp.feature_device_sync_impl.data.model.scale.NftChequeScale
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftCheque
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftHandoff
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftPurse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.truapi.InstanceRevision

class NftEntityMappersTest {
    // Several fields share a type, so a swapped pair would compile and move items to another purse or key.
    @Test
    fun `every NFT field survives the way to the other phone`() {
        val purse = nftPurse()
        val handoff = nftHandoff().copy(revision = InstanceRevision(instance = 5uL, stateNonce = 6uL))
        val cheque = nftCheque()

        assertEquals(purse, purse.toScale().toDomain())
        assertEquals(handoff, handoff.toScale().toDomain())
        assertEquals(cheque, cheque.toScale().toDomainOrNull())
    }

    @Test
    fun `drops a cheque whose creator is not a product id`() {
        val cheque = NftChequeScale(creator = "", purseId = 3u, createdAt = 0uL, destination = byteArrayOf(), cheque = byteArrayOf())

        assertNull(cheque.toDomainOrNull())
    }
}
