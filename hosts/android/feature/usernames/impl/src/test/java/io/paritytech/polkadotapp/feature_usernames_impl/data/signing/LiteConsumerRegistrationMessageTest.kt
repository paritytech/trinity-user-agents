@file:OptIn(ExperimentalStdlibApi::class)

package io.paritytech.polkadotapp.feature_usernames_impl.data.signing

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import org.junit.Assert.assertEquals
import org.junit.Test

class LiteConsumerRegistrationMessageTest {
    @Test
    fun `payload is account, verifier and identifier key with no username`() {
        val payload = LiteConsumerRegistrationMessage.signingPayload(
            account = ByteArray(32) { 1 }.toDataByteArray(),
            verifier = ByteArray(32) { 2 }.toDataByteArray(),
            identifierKey = ByteArray(65) { 3 }.toDataByteArray(),
        )

        val expected = "01".repeat(32) + "02".repeat(32) + "03".repeat(65)

        assertEquals(expected, payload.toHexString())
    }
}
