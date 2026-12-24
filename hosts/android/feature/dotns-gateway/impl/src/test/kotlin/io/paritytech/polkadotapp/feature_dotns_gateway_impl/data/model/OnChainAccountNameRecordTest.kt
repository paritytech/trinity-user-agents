package io.paritytech.polkadotapp.feature_dotns_gateway_impl.data.model

import io.paritytech.polkadotapp.common.domain.model.AccountEcdhKey
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.scale.AccountEcdhKeyScale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OnChainAccountNameRecordTest {
    @Test
    fun `takes the chat key from the lite entry and ignores the full entry key`() {
        val record = OnChainAccountNameRecord(
            lite = OnChainNameEntry(label = "alice.42", chat = AccountEcdhKeyScale.X25519(LITE_KEY)),
            full = OnChainNameEntry(label = "alice", chat = AccountEcdhKeyScale.X25519(FULL_KEY)),
        )

        val names = record.toDomain()

        assertEquals(LITE_KEY, (names.liteChatKey as AccountEcdhKey.X25519).key.bytes)
    }

    @Test
    fun `has no chat key when the lite entry has none`() {
        val record = OnChainAccountNameRecord(
            lite = OnChainNameEntry(label = "alice.42", chat = null),
            full = OnChainNameEntry(label = "alice", chat = AccountEcdhKeyScale.X25519(FULL_KEY)),
        )

        assertNull(record.toDomain().liteChatKey)
    }

    private companion object {
        val LITE_KEY = ByteArray(32) { 1 }.toDataByteArray()
        val FULL_KEY = ByteArray(32) { 2 }.toDataByteArray()
    }
}
